mod bars;
mod bookmarks;
mod draw;
mod hands;
mod options;
mod pictures;
mod shared;

pub use bars::{bookmarks_menu, bottom_bar, chapter_end, chapters_menu, top_bar};
use pictures::{copy, downloaded, make_cover, save};

use crate::app::{Back, NextControl, PreviousControl, Route, back, swap};
use crate::core::Core;
use crate::input::steer::{self, Way};
use crate::library::downloads;
use crate::library::local::{self, LOCAL};
use crate::library::model::{Entry, Progress, Work, neighbour, story_order};
use crate::library::store::{Bookmark, Own, now};
use crate::library::undo;
use crate::look::art::{self, Art, ArtKey, Fit, Origin};
use crate::look::mascot::Pose;
use crate::look::overlay::{Ask, Item, form, menu, say};
use crate::look::theme::{Backdrop, WARMTH, palette};
use crate::look::ui::{self, *};
use crate::pages::company::{self, Company, Held, Shared, View};
use crate::pages::stay_awake;
use crate::party::{Book, Contents};
use crate::sources::extensions::from_fastest;
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

const AHEAD: usize = 4;
const NEAR_END: usize = 12;
const WAITS: [u64; 4] = [5, 15, 45, 120];
const STRIP_RATIO: f32 = 2.2;
const LOOKED_AT: usize = 3;
const USUAL_RATIO: f32 = 0.69;
const MAX_ZOOM: f32 = 5.;
const CROSSING: f32 = 0.7;
const TURN: Pixels = px(56.);
pub const PAST_END: Pixels = px(320.);
const PAUSE: Duration = Duration::from_millis(250);
const REST: Duration = Duration::from_millis(500);
const NOTCH: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Page,
    Spread,
    Strip,
}

impl Layout {
    fn from(name: &str) -> Option<Self> {
        match name {
            "pages" => Some(Self::Page),
            "double" => Some(Self::Spread),
            "strip" => Some(Self::Strip),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Page => "pages",
            Self::Spread => "double",
            Self::Strip => "strip",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Size {
    #[default]
    Screen,
    Width,
    Height,
    Own,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Taps {
    #[default]
    Sides,
    Corner,
    Wide,
    Off,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Look {
    size: Size,
    backdrop: Backdrop,
    gap: u16,
    width: u8,
    taps: Taps,
    trim: bool,
    split: bool,
    grey: bool,
    invert: bool,
    flip: bool,
    dim: u8,
    warm: u8,
    pace: u8,
}

struct Pull {
    far: Point<Pixels>,
    spent: bool,
    rested: bool,
    from_end: bool,
    seen: Instant,
    turned: Instant,
}

impl Pull {
    fn new(now: Instant) -> Self {
        Self { far: Point::default(), spent: true, rested: false, from_end: false, seen: now, turned: now }
    }

    fn begins(&mut self, started: bool, now: Instant) -> bool {
        let quiet = now - std::mem::replace(&mut self.seen, now);
        let begins = started || quiet > PAUSE;
        if begins {
            *self = Self { far: Point::default(), spent: false, rested: quiet > REST, ..*self };
        }
        begins
    }

    fn turns(&mut self, delta: Point<Pixels>, notch: bool, now: Instant) -> bool {
        self.far = if notch { delta } else { self.far + delta };
        let turns = if notch {
            now - self.turned >= NOTCH
        } else {
            !self.spent && self.far.x.abs().max(self.far.y.abs()) > TURN
        };
        if turns {
            self.used(now);
        }
        turns
    }

    fn used(&mut self, now: Instant) {
        self.spent = true;
        self.turned = now;
    }
}

struct Part {
    ix: usize,
    base: usize,
    pages: Vec<ArtKey>,
}

pub struct Reader {
    pub focus: FocusHandle,
    pub work: Work,
    entries: Arc<Vec<Entry>>,
    ix: usize,
    pages: Vec<ArtKey>,
    parts: Vec<Part>,
    part: usize,
    loading: Option<Task<()>>,
    error: Option<String>,
    at: usize,
    start: Option<usize>,
    second: bool,
    between: bool,
    layout: Layout,
    undecided: bool,
    right_to_left: bool,
    look: Look,
    own: bool,
    wide: HashSet<usize>,
    zoom: f32,
    pan: Point<Pixels>,
    drawn: Bounds<Pixels>,
    from: f32,
    turns: usize,
    pull: Pull,
    leaving: Option<bool>,
    controls: bool,
    settings: bool,
    auto: Option<Task<()>>,
    hiding: Task<()>,
    ahead: Option<Task<()>>,
    list: ListState,
    done: bool,
    finished: HashSet<usize>,
    bookmarks: Vec<Bookmark>,
    company: Company,
    _closed: Subscription,
    _awake: Task<()>,
}

impl Reader {
    pub fn new(work: Work, entries: Arc<Vec<Entry>>, ix: usize, start: Option<usize>, cx: &mut Context<Self>) -> Self {
        let store = &Core::get(cx).store;
        let either = |name: &str| {
            let own = store.setting(&format!("reader.{name}:{}", work.key));
            own.or_else(|| store.setting(&format!("reader.{name}")))
        };
        let layout = either("layout").and_then(|name| Layout::from(&name));
        let own = store.setting(&format!("reader.look:{}", work.key)).is_some_and(|text| !text.is_empty());
        let look = if own { either("look") } else { store.setting("reader.look") };
        let list = ListState::new(0, ListAlignment::Top, px(1600.));
        list.set_scroll_handler({
            let reader = cx.weak_entity();
            move |event, _, cx| {
                if !event.is_scrolled {
                    return;
                }
                let reader = reader.clone();
                cx.defer(move |cx| {
                    reader.update(cx, |reader, cx| reader.scrolled(cx)).ok();
                });
            }
        });
        let mut reader = Self {
            focus: cx.focus_handle(),
            layout: layout.unwrap_or(if work.is_strip() { Layout::Strip } else { Layout::Page }),
            undecided: layout.is_none() && !work.is_strip(),
            right_to_left: either("direction").as_deref() != Some("ltr"),
            look: look.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default(),
            own,
            bookmarks: store.bookmarks(&work.key).unwrap_or_default(),
            company: Company::of(&work),
            work,
            entries,
            ix,
            pages: Vec::new(),
            parts: Vec::new(),
            part: 0,
            loading: None,
            error: None,
            at: 0,
            start,
            second: false,
            between: false,
            wide: HashSet::new(),
            zoom: 1.,
            pan: Point::default(),
            drawn: Bounds::default(),
            from: 0.,
            turns: 0,
            pull: Pull::new(Instant::now()),
            leaving: None,
            controls: true,
            settings: false,
            auto: None,
            hiding: Task::ready(()),
            ahead: None,
            list,
            done: false,
            finished: HashSet::new(),
            _closed: cx.on_release(|reader, cx| {
                reader.leave(cx);
                company::closed(&reader.company, cx);
            }),
            _awake: stay_awake("Reading", cx),
        };
        reader.load(cx);
        reader
    }

    pub fn entry(&self) -> &Entry {
        &self.entries[self.ix]
    }

    fn strip(&self) -> bool {
        self.layout == Layout::Strip
    }

    fn fit(&self) -> Fit {
        match (self.look.trim, self.look.invert) {
            (false, false) => Fit::Page,
            (true, false) => Fit::Trimmed,
            (false, true) => Fit::Dark,
            (true, true) => Fit::TrimmedDark,
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = None;
        self.error = None;
        cx.notify();
        match self.company.received() {
            Some(Ok(book)) => {
                if book.strip {
                    self.layout = Layout::Strip;
                }
                (self.undecided, self.right_to_left) = (false, book.right_to_left);
                return self.show(company::borrowed_pages(book), cx);
            }
            Some(Err(error)) => return self.error = Some(error.to_string()),
            None => {}
        }
        let core = Core::get(cx);
        let (work, entry) = (self.work.clone(), self.entry().clone());
        if let Some(pages) = downloaded(&core, &work, &entry).or_else(|| core.pages.take(&work, &entry)) {
            return self.show(pages, cx);
        }
        self.loading = Some(cx.spawn(async move |this, cx| {
            let ask = async |work: &Work, entry: &Entry| fetch_pages(&core, work, entry).await;
            let found = from_fastest(&core, &work, &entry, ask).await;
            this.update(cx, |reader, cx| {
                reader.loading = None;
                match found {
                    Ok(pages) => reader.show(pages, cx),
                    Err(error) => reader.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn prepare_next(&self, cx: &mut Context<Self>) -> Option<Task<()>> {
        if self.company.is_guest() {
            return None;
        }
        let (core, work) = (Core::get(cx), self.work.clone());
        let ix = neighbour(&self.entries, self.ix, true)?;
        let entry = self.entries[ix].clone();
        Some(cx.spawn(async move |this, cx| {
            let ask = async |work: &Work, entry: &Entry| fetch_pages(&core, work, entry).await;
            let mut found = downloaded(&core, &work, &entry).or_else(|| core.pages.take(&work, &entry));
            let mut waits = WAITS.into_iter();
            while found.is_none() {
                match from_fastest(&core, &work, &entry, &ask).await {
                    Ok(pages) => found = Some(pages),
                    Err(error) => {
                        log::warn!("getting the next chapter ready: {error}");
                        let Some(wait) = waits.next() else { break };
                        cx.background_executor().timer(Duration::from_secs(wait)).await;
                    }
                }
            }
            this.update(cx, |reader, cx| match found {
                Some(pages) => reader.prepared(ix, pages, cx),
                None if reader.strip() => reader.auto = None,
                None => {}
            })
            .ok();
        }))
    }

    fn prepared(&mut self, ix: usize, pages: Vec<Origin>, cx: &mut Context<Self>) {
        let keys = self.keys(&pages);
        for key in keys.iter().take(AHEAD) {
            art::preload(key, cx);
        }
        if !self.strip() {
            return Core::get(cx).pages.keep(&self.work, &self.entries[ix], pages);
        }
        let base = self.list.item_count();
        self.list.splice(base - 1..base, keys.len() + 2);
        self.parts.push(Part { ix, base, pages: keys });
        cx.notify();
    }

    fn keys(&self, pages: &[Origin]) -> Vec<ArtKey> {
        let fit = self.fit();
        pages.iter().map(|origin| ArtKey { origin: origin.clone(), fit }).collect()
    }

    fn show(&mut self, pages: Vec<Origin>, cx: &mut Context<Self>) {
        let progress = Core::get(cx).store.progress(&self.work.key).unwrap_or_default();
        let left = progress.get(&self.entry().key()).filter(|p| !p.done).map_or(0, |p| p.position as usize);
        self.pages = self.keys(&pages);
        self.parts = vec![Part { ix: self.ix, base: 0, pages: self.pages.clone() }];
        self.part = 0;
        self.list.reset(self.pages.len() + 1);
        let start = self.start.take().unwrap_or(left.saturating_sub(1));
        company::quietly(self, |reader| reader.turn_to(start, cx));
        self.second = start >= self.pages.len();
        self.hide_soon(cx);
        company::opened(self, cx);
    }

    fn together(&self, page: usize) -> std::ops::RangeInclusive<usize> {
        if self.layout == Layout::Spread { spread(page, self.pages.len(), &self.wide) } else { page..=page }
    }

    fn turn_to(&mut self, page: usize, cx: &mut Context<Self>) {
        let page = page.min(self.pages.len().saturating_sub(1));
        let row = self.parts.get(self.part).map_or(0, |part| part.base) + page;
        self.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.) });
        self.second = false;
        self.between = false;
        if !self.strip() {
            self.zoom = 1.;
            self.pan = point(if self.right_to_left { px(1e6) } else { px(0.) }, px(0.));
        }
        let shown = self.together(page);
        self.reached(*shown.start(), !self.strip() && *shown.end() + 1 >= self.pages.len(), cx);
        company::moved(self, cx);
    }

    fn scrolled(&mut self, cx: &mut Context<Self>) {
        if !self.strip() || self.pages.is_empty() {
            return;
        }
        if self.controls && !self.settings && self.auto.is_none() {
            self.controls = false;
            cx.notify();
        }
        self.passed(cx);
        company::moved(self, cx);
    }

    pub fn heard(&mut self, cx: &mut Context<Self>) {
        company::heard(self, cx);
        if let Some(ix) = company::wish(self).and_then(|forward| neighbour(&self.entries, self.ix, forward)) {
            self.open(ix, None, cx);
        }
        cx.notify();
    }

    pub fn is_guest(&self) -> bool {
        self.company.is_guest()
    }

    fn passed(&mut self, cx: &mut Context<Self>) {
        let top = self.list.logical_scroll_top().item_ix;
        let part = part_at(self.parts.iter().map(|part| part.base), self.part, top);
        if part != self.part && self.company.is_peeking() {
            let edge = if part < self.part { 0. } else { self.pages.len() as f32 };
            company::scroll_to_spot(&self.list, self.parts[self.part].base, edge);
            return self.passed(cx);
        }
        if part != self.part {
            if part > self.part {
                self.reached(self.pages.len() - 1, true, cx);
            }
            self.enter(part, cx);
        }
        let (base, count) = (self.parts[part].base, self.pages.len());
        let over = self.list.bounds_for_item(base + count);
        let end = over.is_some_and(|row| row.top() < self.list.viewport_bounds().bottom());
        let page = if end { count - 1 } else { top.saturating_sub(base).min(count - 1) };
        if page != self.at || end && !self.done {
            self.reached(page, end, cx);
        }
        company::share(self, cx);
    }

    fn enter(&mut self, part: usize, cx: &mut Context<Self>) {
        self.leave(cx);
        self.part = part;
        self.ix = self.parts[part].ix;
        self.pages = self.parts[part].pages.clone();
        self.at = usize::MAX;
        self.between = false;
        self.wide.clear();
        self.ahead = None;
    }

    fn leave(&mut self, cx: &App) {
        if std::mem::take(&mut self.done) && !self.is_guest() && self.finished.insert(self.ix) {
            Core::get(cx).finished(&self.work, &self.entries, self.ix);
        }
    }

    fn reached(&mut self, page: usize, end: bool, cx: &mut Context<Self>) {
        self.at = page;
        self.leaving = None;
        self.done |= end;
        let ahead = Core::get(cx).store.setting("reader.ahead").and_then(|text| text.parse().ok()).unwrap_or(AHEAD);
        for key in self.pages.iter().skip(page).take(ahead) {
            art::preload(key, cx);
        }
        if page + NEAR_END >= self.pages.len() && self.ahead.is_none() && self.part + 1 == self.parts.len() {
            self.ahead = self.prepare_next(cx);
        }
        if self.is_guest() {
            return cx.notify();
        }
        let progress = Progress {
            entry: self.entry().key(),
            label: self.entry().label(self.work.kind),
            position: (page + 1) as f64,
            total: self.pages.len() as f64,
            done: end,
        };
        if let Err(error) = Core::get(cx).store.set_progress(&self.work, &progress) {
            log::error!("saving progress: {error}");
        }
        cx.notify();
    }

    fn open_beside(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.company.is_peeking() {
            return;
        }
        match neighbour(&self.entries, self.ix, forward) {
            Some(_) if self.is_guest() => company::ask(self, forward, cx),
            Some(ix) => self.open(ix, (!forward).then_some(usize::MAX), cx),
            None if forward => back(window, cx),
            None => {}
        }
    }

    fn open(&mut self, ix: usize, start: Option<usize>, cx: &mut Context<Self>) {
        if !self.between
            && let Some(gap) = gap(&self.entries, self.ix, ix)
        {
            say(gap, cx);
        }
        self.controls = true;
        self.pull = Pull::new(Instant::now());
        if let Some(part) = self.parts.iter().position(|part| part.ix == ix) {
            self.enter(part, cx);
            self.turn_to(start.unwrap_or(0), cx);
            company::share(self, cx);
            return self.hide_soon(cx);
        }
        self.leave(cx);
        self.ix = ix;
        self.start = start;
        self.pages.clear();
        self.at = 0;
        self.between = false;
        self.zoom = 1.;
        self.wide.clear();
        self.ahead = None;
        self.load(cx);
    }
}

fn part_at(bases: impl DoubleEndedIterator<Item = usize> + ExactSizeIterator, now: usize, top: usize) -> usize {
    let mut bases = bases.enumerate().rev();
    let on_the_way_back = |(part, base): &(usize, usize)| *part == now && top + 1 == *base;
    bases.find(|part| part.1 <= top || on_the_way_back(part)).map_or(0, |(part, _)| part)
}

fn spread(page: usize, count: usize, wide: &HashSet<usize>) -> std::ops::RangeInclusive<usize> {
    let mut start = 0;
    loop {
        let alone = start == 0 || start + 1 >= count || wide.contains(&start) || wide.contains(&(start + 1));
        let end = if alone { start } else { start + 1 };
        if page <= end || end + 1 >= count {
            return start..=end;
        }
        start = end + 1;
    }
}

fn zone(taps: Taps, strip: bool, x: f32, y: f32) -> Option<bool> {
    match taps {
        Taps::Sides if strip => None,
        Taps::Sides => (!(0.33..0.67).contains(&x)).then_some(x > 0.5),
        Taps::Corner => match (x, y) {
            _ if y > 0.7 || x > 0.7 && y > 0.3 => Some(true),
            _ if y < 0.3 || x < 0.3 => Some(false),
            _ => None,
        },
        Taps::Wide if y < 0.2 => None,
        Taps::Wide => Some(x > 0.3),
        Taps::Off => None,
    }
}

fn gap(entries: &[Entry], ix: usize, next: usize) -> Option<String> {
    let (from, to) = (entries[ix].number, entries[next].number);
    let (first, last) = (from.floor() + 1., to.ceil() - 1.);
    if from < 0. || first > last {
        return None;
    }
    let missing = if first == last { format!("Chapter {first} is") } else { format!("Chapters {first} to {last} are") };
    Some(format!("{missing} missing here."))
}

pub async fn fetch_pages(core: &Core, work: &Work, entry: &Entry) -> Result<Vec<Origin>> {
    let link = work.link.as_ref().ok_or_else(|| anyhow::anyhow!("This series has no source."))?;
    if link.pkg == LOCAL {
        let (core, entry) = (core.clone(), entry.clone());
        let pages = blocking::unblock(move || local::pages(&core, &entry)).await?;
        return Ok(pages.into_iter().map(|page| Origin::File(page.into())).collect());
    }
    let extension = core.store.extension(&link.pkg)?;
    let params = json!({ "url": entry.url, "name": entry.name });
    let pages: Vec<Value> = core.host.source(&extension, &link.source, "pages", params).await?;
    ensure!(!pages.is_empty(), "This chapter has no pages.");
    let (pkg, source) = (SharedString::from(link.pkg.clone()), SharedString::from(link.source.clone()));
    let origin = |page| Origin::Source { pkg: pkg.clone(), source: source.clone(), page, cover: false };
    Ok(pages.into_iter().map(origin).collect())
}

impl Render for Reader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let body = if let Some(error) = self.error.clone() {
            let again = button("again", "Try again", Some("refresh-cw"), Tone::Quiet, cx)
                .on_click(cx.listener(|reader, _, _, cx| reader.load(cx)));
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.))
                .child(notice(Pose::Worry, "This chapter did not load", error, cx).child(again))
                .into_any_element()
        } else if self.loading.is_some() {
            let waiting = loading("pages-loading", cx);
            div().size_full().flex().items_center().justify_center().child(waiting).into_any_element()
        } else if self.strip() {
            list(self.list.clone(), cx.processor(Self::strip_row)).size_full().into_any_element()
        } else {
            self.paged(window, cx)
        };
        let controls = self.controls || self.pages.is_empty();
        let bars = controls.then(|| self.controls(window, cx));
        let company = (controls || self.company.is_peeking()).then(|| company::bar(self, window, cx)).flatten();
        let said = company::said(self, controls, window, cx);
        let settings = (controls && self.settings).then(|| self.settings(window, cx));
        let fraction = (self.at + 1) as f32 / self.pages.len().max(1) as f32;
        let over = |color: Hsla, percent: u8| div().absolute().inset_0().bg(color.opacity(percent as f32 / 100.));
        let (dim, warm) = (self.look.dim, self.look.warm);
        let zooming = window.modifiers().secondary(cx) && !self.pages.is_empty();
        div()
            .id("reader")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(company::key_up))
            .capture_action(cx.listener(|reader, _: &NextControl, _, cx| reader.show_controls(true, cx)))
            .capture_action(cx.listener(|reader, _: &PreviousControl, _, cx| reader.show_controls(true, cx)))
            .capture_key_down(cx.listener(|reader, _, window, cx| {
                if reader.controls && !reader.focus.is_focused(window) {
                    reader.show_controls(true, cx);
                }
            }))
            .on_modifiers_changed(cx.listener(|_, _, _, cx| cx.notify()))
            .on_action(cx.listener(|reader, _: &Back, window, cx| company::step_back(reader, window, cx)))
            .relative()
            .size_full()
            .bg(if self.pages.is_empty() { colors.bg } else { self.look.backdrop.color(&colors) })
            .child(
                div()
                    .id("pages")
                    .size_full()
                    .child(body)
                    .on_scroll(cx.listener(Self::pulled))
                    .on_pinch(cx.listener(Self::pinched))
                    .on_click(cx.listener(Self::tapped))
                    .on_aux_click(cx.listener(|reader, event: &ClickEvent, window, cx| {
                        reader.page_menu(event.position(), window, cx)
                    })),
            )
            .when(warm > 0, |el| el.child(over(WARMTH, warm / 2)))
            .when(dim > 0, |el| el.child(over(black(), dim)))
            .when(zooming, |el| {
                el.child(div().id("zoom").absolute().inset_0().occlude().on_scroll(cx.listener(
                    |reader, event: &ScrollEvent, _, cx| {
                        let by = event.delta.pixel_delta(px(24.)).y / px(400.);
                        reader.zoom_to(reader.zoom * (1. + by.clamp(-0.3, 0.3)), event.position, cx);
                    },
                )))
            })
            .when(!controls, |el| {
                el.child(div().absolute().left_0().bottom_0().h(px(2.)).w(relative(fraction)).bg(colors.accent))
            })
            .children(bars.into_iter().flatten())
            .children(company)
            .children(said)
            .children(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::part_at;

    #[test]
    fn a_chapter_is_left_only_once_the_page_between_is_behind() {
        let bases = [0, 11, 22];
        let at = |now, top| part_at(bases.into_iter(), now, top);
        assert_eq!(at(0, 10), 0, "the page between still belongs to the chapter before");
        assert_eq!(at(0, 11), 1);
        assert_eq!(at(1, 10), 1, "scrolling back over it does not leave the chapter yet");
        assert_eq!(at(1, 9), 0);
        assert_eq!(at(0, 30), 2);
    }
}
