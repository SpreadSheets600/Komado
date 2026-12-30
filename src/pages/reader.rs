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

    fn scroll_strip(&mut self, distance: Pixels, cx: &mut Context<Self>) {
        self.list.scroll_by(distance);
        self.passed(cx);
        company::moved(self, cx);
        cx.notify();
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.strip() {
            if forward && self.list.is_scrolled_to_end() == Some(true) {
                return self.open_beside(true, window, cx);
            }
            let top = self.list.logical_scroll_top();
            if !forward && top.item_ix == 0 && top.offset_in_item <= px(0.) {
                return self.open_beside(false, window, cx);
            }
            let distance = window.viewport_size().height * 0.85;
            return self.scroll_strip(if forward { distance } else { -distance }, cx);
        }
        let shown = self.together(self.at);
        self.slide_in(forward);
        if self.between && forward {
            return self.open_beside(true, window, cx);
        }
        if self.between {
            self.between = false;
            company::moved(self, cx);
            return cx.notify();
        }
        if self.splits(self.at) && self.second != forward {
            self.second = forward;
            self.pan = point(if self.right_to_left { px(1e6) } else { px(0.) }, px(0.));
            return cx.notify();
        }
        if forward && *shown.end() + 1 >= self.pages.len() {
            self.show_between(cx);
        } else if forward {
            self.turn_to(*shown.end() + 1, cx);
        } else if *shown.start() == 0 {
            self.open_beside(false, window, cx);
        } else {
            self.turn_to(*shown.start() - 1, cx);
            self.second = true;
        }
    }

    fn slide_in(&mut self, forward: bool) {
        self.from = if forward == self.right_to_left { -1. } else { 1. };
        self.turns += 1;
    }

    fn show_between(&mut self, cx: &mut Context<Self>) {
        self.between = true;
        self.leaving = None;
        self.zoom = 1.;
        company::moved(self, cx);
        cx.notify();
    }

    fn splits(&self, page: usize) -> bool {
        self.look.split && self.layout == Layout::Page && self.wide.contains(&page)
    }

    fn go_down(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let room = window.viewport_size().height;
        let below = (self.drawn.size.height - room).max(px(0.));
        let to = (self.pan.y + if down { room * 0.8 } else { room * -0.8 }).clamp(px(0.), below);
        if self.strip() || self.between || (to - self.pan.y).abs() < px(2.) {
            return self.step(down, window, cx);
        }
        self.pan.y = to;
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

    fn zoom_to(&mut self, zoom: f32, at: Point<Pixels>, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(if self.strip() { 0.4 } else { 1. }, MAX_ZOOM);
        let grown = zoom / self.zoom;
        let held = |at: Pixels, start: Pixels| (at - start) * grown - at;
        self.pan.x = held(at.x, self.drawn.left());
        if !self.strip() {
            self.pan.y = held(at.y, self.drawn.top());
        }
        self.zoom = zoom;
        if self.strip() {
            self.list.remeasure();
        }
        cx.notify();
    }

    fn pinched(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.pull.spent = true;
        self.zoom_to(self.zoom * (1. + event.delta), event.position, cx);
    }

    fn pulled(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let delta = event.delta.pixel_delta(px(24.));
        let touch = event.source == ScrollSource::Touch;
        let notch = matches!(event.delta, ScrollDelta::Lines(lines) if lines.x.abs().max(lines.y.abs()) >= 1.);
        let began = self.pull.begins(event.touch_phase == TouchPhase::Started, now);
        if self.pages.is_empty() || event.modifiers.secondary(cx) {
            return;
        }
        let room = window.viewport_size();
        self.pan.x -= delta.x;
        if self.strip() {
            let at_end = self.list.is_scrolled_to_end() == Some(true);
            if began {
                self.pull.from_end = at_end;
            }
            self.pull.far.y = if at_end && self.pull.from_end { self.pull.far.y - delta.y } else { px(0.) };
            let more = neighbour(&self.entries, self.ix, true).is_some();
            if more && self.pull.far.y > PAST_END && !std::mem::replace(&mut self.pull.spent, true) {
                self.open_beside(true, window, cx);
            }
            return cx.notify();
        }
        let larger = self.drawn.size.width > room.width + px(1.) || self.drawn.size.height > room.height + px(1.);
        let before = self.pan.y;
        self.pan.y = (self.pan.y - delta.y).clamp(px(0.), (self.drawn.size.height - room.height).max(px(0.)));
        cx.notify();
        if self.zoom > 1. {
            return;
        }
        if larger && self.pan.y != before {
            return self.pull.used(now);
        }
        if !self.pull.turns(delta, notch, now) {
            return;
        }
        let far = self.pull.far;
        let across = far.x.abs() > far.y.abs();
        if touch && !across {
            return;
        }
        let forward = if across { (far.x > px(0.)) == self.right_to_left } else { far.y < px(0.) };
        let beside = neighbour(&self.entries, self.ix, forward);
        let leaves = if forward {
            self.between && beside.is_none()
        } else {
            !self.between && *self.together(self.at).start() == 0
        };
        if !leaves || touch || self.leaving == Some(forward) && self.pull.rested {
            return self.step(forward, window, cx);
        }
        self.leaving = Some(forward);
        self.pull.rested = false;
        match beside {
            Some(ix) => {
                let next = self.entries[ix].label(self.work.kind).to_lowercase();
                say(format!("Scroll once more for {next}"), cx)
            }
            None if forward => say("That was the last chapter. Scroll once more to go back to the series", cx),
            None => {}
        }
    }

    fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        self.layout = layout;
        self.undecided = false;
        self.zoom = 1.;
        if self.strip() && self.part + 1 == self.parts.len() {
            self.ahead = None;
        }
        self.keep("layout", layout.name(), cx);
        self.turn_to(self.at, cx);
    }

    fn set_direction(&mut self, right_to_left: bool, cx: &mut Context<Self>) {
        self.right_to_left = right_to_left;
        self.keep("direction", if right_to_left { "rtl" } else { "ltr" }, cx);
        cx.notify();
    }

    fn keep(&self, name: &str, value: &str, cx: &App) {
        if self.is_guest() {
            return;
        }
        if let Err(error) = Core::get(cx).store.set_setting(&format!("reader.{name}:{}", self.work.key), value) {
            log::error!("saving how {} is read: {error}", self.work.title);
        }
    }

    fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        if (look.trim, look.invert) != (self.look.trim, self.look.invert) {
            (self.look.trim, self.look.invert) = (look.trim, look.invert);
            let fit = self.fit();
            let parts = self.parts.iter_mut().flat_map(|part| &mut part.pages);
            self.pages.iter_mut().chain(parts).for_each(|page| page.fit = fit);
        }
        self.look = look;
        let text = json!(self.look).to_string();
        if self.own {
            self.keep("look", &text, cx);
        } else if let Err(error) = Core::get(cx).store.set_setting("reader.look", &text) {
            log::error!("saving how pages look: {error}");
        }
        self.list.remeasure();
        cx.notify();
    }

    fn set_own(&mut self, own: bool, cx: &mut Context<Self>) {
        self.own = own;
        let look = self.look.clone();
        if own {
            return self.set_look(look, cx);
        }
        self.keep("look", "", cx);
        let shared = Core::get(cx).store.setting("reader.look").and_then(|text| serde_json::from_str(&text).ok());
        self.set_look(shared.unwrap_or(look), cx);
    }

    fn toggle_auto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auto.take().is_some() {
            return cx.notify();
        }
        self.settings = false;
        self.controls = false;
        self.auto = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(wait) = this.read_with(cx, |reader, _| match reader.layout {
                    Layout::Strip => Duration::from_millis(16),
                    _ => Duration::from_secs([20, 12, 7, 4][reader.look.pace.min(3) as usize]),
                }) else {
                    return;
                };
                cx.background_executor().timer(wait).await;
                let moved = this.update_in(cx, |reader, window, cx| {
                    if reader.pages.is_empty() || reader.settings || reader.company.is_peeking() {
                        return;
                    }
                    if !reader.strip() {
                        return reader.step(true, window, cx);
                    }
                    let pace = [40., 80., 140., 230.][reader.look.pace.min(3) as usize];
                    reader.scroll_strip(px(pace * 0.016), cx);
                    let more = !reader.is_guest() && neighbour(&reader.entries, reader.ix, true).is_some();
                    if !more && reader.list.is_scrolled_to_end() == Some(true) {
                        reader.auto = None;
                    }
                });
                if moved.is_err() {
                    return;
                }
            }
        }));
        cx.notify();
    }

    fn hide_soon(&mut self, cx: &mut Context<Self>) {
        self.hiding = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            this.update(cx, |reader, cx| {
                reader.controls = reader.settings;
                cx.notify();
            })
            .ok();
        });
    }

    fn show_controls(&mut self, on: bool, cx: &mut Context<Self>) {
        self.controls = on;
        self.settings &= on;
        if on {
            self.hide_soon(cx);
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        if self.pages.is_empty() && !matches!(event.keystroke.key.as_str(), "n" | "p" | "f") {
            return;
        }
        let shown = self.together(self.at);
        if event.is_held && (*shown.start() == 0 || *shown.end() + 1 >= self.pages.len()) {
            return cx.stop_propagation();
        }
        let forward_is_left = self.right_to_left && !self.strip();
        let size = window.viewport_size();
        let middle = point(size.width / 2., size.height / 2.);
        match event.keystroke.key.as_str() {
            "left" => self.step(forward_is_left, window, cx),
            "right" => self.step(!forward_is_left, window, cx),
            "volumeup" | "volumedown" if Core::get(cx).store.setting("reader.volume").as_deref() != Some("turn") => {
                return;
            }
            "space" | "down" | "pagedown" | "volumedown" => self.go_down(true, window, cx),
            "up" | "pageup" | "volumeup" => self.go_down(false, window, cx),
            "home" => self.turn_to(0, cx),
            "end" => self.turn_to(self.pages.len() - 1, cx),
            "n" => self.open_beside(true, window, cx),
            "p" => self.open_beside(false, window, cx),
            "f" => window.toggle_fullscreen(),
            "a" => self.toggle_auto(window, cx),
            "b" if !self.is_guest() => self.toggle_bookmark(cx),
            "c" if self.company.is_shared() => {
                company::toggle_chat(self, window, cx);
            }
            "r" if self.company.is_shared() => company::peek(self, Held::Key, window, cx),
            "s" => {
                self.settings = !self.settings;
                self.show_controls(true, cx);
            }
            "enter" => {
                self.show_controls(true, cx);
                steer::go(Way::Next, window);
            }
            "=" | "+" => self.zoom_to(self.zoom * 1.2, middle, cx),
            "-" => self.zoom_to(self.zoom / 1.2, middle, cx),
            "0" => self.zoom_to(1., middle, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn tapped(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings {
            return self.show_controls(false, cx);
        }
        if self.auto.take().is_some() {
            return self.show_controls(true, cx);
        }
        let size = window.viewport_size();
        let (mut x, y) = (event.position().x / size.width, event.position().y / size.height);
        if (self.right_to_left && !self.strip()) != self.look.flip {
            x = 1. - x;
        }
        let turn =
            if self.pages.is_empty() || self.zoom > 1. { None } else { zone(self.look.taps, self.strip(), x, y) };
        match turn {
            Some(forward) => self.step(forward, window, cx),
            None if event.click_count() == 2 => {
                self.show_controls(false, cx);
                let zoom = if self.zoom == 1. { 2.2 } else { 1. };
                self.zoom_to(zoom, event.position(), cx);
            }
            None => self.show_controls(!self.controls, cx),
        }
    }

    fn page_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.pages.get(self.at).cloned() else { return };
        let name = format!("{} {} page {}", self.work.title, self.entry().label(self.work.kind), self.at + 1);
        let reader = cx.weak_entity();
        let (work, entries, any) = (self.work.clone(), self.entries.clone(), !self.bookmarks.is_empty());
        let guest = self.is_guest();
        menu(format!("Page {}", self.at + 1), at, window, cx, move |_| {
            let (saved, again, copied) = (key.clone(), key.clone(), key.clone());
            let (name, reader, noted) = (name.clone(), reader.clone(), reader.clone());
            let mut items = vec![Item::new("Save this picture", "download", move |_, cx| save(&saved, &name, cx))];
            if !cfg!(target_os = "android") {
                items.push(Item::new("Copy it", "layers", move |_, cx| copy(&copied, cx)));
            }
            if guest {
                return items;
            }
            items.push(Item::new("Bookmark it with a note", "pencil", move |window, cx| {
                noted.update(cx, |reader, cx| reader.write_note(window, cx)).ok();
            }));
            if any {
                let (work, entries) = (work.clone(), entries.clone());
                items.push(Item::new("All bookmarks", "bookmark", move |window, cx| {
                    bookmarks_menu(&work, &entries, at, swap, window, cx)
                }));
            }
            let (own, work) = (key.clone(), work.clone());
            items.push(Item::new("Make it the cover", "bookmark-check", move |_, cx| make_cover(&own, &work, cx)));
            items.push(Item::new("Load it again", "refresh-cw", move |_, cx| {
                art::retry(&again, cx);
                reader.update(cx, |_, cx| cx.notify()).ok();
            }));
            items
        });
    }

    fn bookmark(&self) -> Option<&Bookmark> {
        let key = self.entry().key();
        self.bookmarks.iter().find(|mark| mark.entry == key && mark.page == self.at)
    }

    fn toggle_bookmark(&mut self, cx: &mut Context<Self>) {
        match self.bookmark().is_some() {
            true => self.set_bookmark(None, cx),
            false => self.set_bookmark(Some(String::new()), cx),
        }
    }

    fn set_bookmark(&mut self, note: Option<String>, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let mark = Bookmark {
            entry: self.entry().key(),
            label: self.entry().label(self.work.kind),
            page: self.at,
            note: note.clone().unwrap_or_default(),
            at: now(),
        };
        if note.is_none() {
            let key = self.work.key.clone();
            let remove = |core: &Core| core.store.remove_bookmark(&key, &mark);
            undo::change("The bookmark is gone.", std::slice::from_ref(&key), remove, |_| (), cx);
        } else if let Err(error) = core.store.set_bookmark(&self.work, &mark) {
            say(format!("That was not saved. {error}"), cx);
        }
        self.read_bookmarks(cx);
    }

    pub fn read_bookmarks(&mut self, cx: &mut Context<Self>) {
        self.bookmarks = Core::get(cx).store.bookmarks(&self.work.key).unwrap_or_default();
        cx.notify();
    }

    fn write_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.bookmark().map(|mark| mark.note.clone()).unwrap_or_default();
        let asks = vec![Ask { text, ..Ask::new("A note, if you like") }];
        let reader = cx.weak_entity();
        form(format!("Bookmark page {}", self.at + 1), "", asks, "Save", window, cx, move |texts, _, cx| {
            let note = texts.into_iter().next().unwrap_or_default();
            reader.update(cx, |reader, cx| reader.set_bookmark(Some(note), cx)).ok();
        });
    }

    fn page(&mut self, key: ArtKey, ix: usize, width: Pixels, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let blank = div().w(width).h(width / USUAL_RATIO).flex().items_center().justify_center().bg(colors.surface);
        match art::art(&key, window, cx) {
            Some(Ok(art)) => stack(&art, width, self.look.grey),
            Some(Err(error)) => blank.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .p(px(20.))
                    .child(div().text_color(colors.muted).child(format!("Page {} did not load. {error}", ix + 1)))
                    .child(button(("page-again", ix), "Try again", Some("refresh-cw"), Tone::Quiet, cx).on_click(
                        cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            art::retry(&key, cx);
                            cx.notify();
                        }),
                    )),
            ),
            None => blank.child(loading(("page-loading", ix), cx)),
        }
    }

    fn decide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let near: Vec<ArtKey> = self.pages.iter().skip(self.at).take(LOOKED_AT).cloned().collect();
        let tall = near.iter().any(|key| {
            let art = art::art(key, window, cx).and_then(Result::ok);
            art.is_some_and(|art| art.height as f32 > art.width as f32 * STRIP_RATIO)
        });
        if tall {
            self.undecided = false;
            self.layout = Layout::Strip;
            self.ahead = None;
            self.turn_to(self.at, cx);
            window.request_animation_frame();
        }
    }

    fn strip_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let room = window.viewport_size().width;
        let at = self.parts.iter().rposition(|part| part.base <= row).unwrap_or(0);
        let part = &self.parts[at];
        let (chapter, ix) = (part.ix, row - part.base);
        if let Some(key) = part.pages.get(ix).cloned() {
            let width = match self.look.width {
                0 => room.min(px(860.)),
                percent => room * (percent as f32 / 100.),
            };
            let width = width * self.zoom;
            let over = (width - room).max(px(0.));
            self.pan.x = self.pan.x.clamp(px(0.), over);
            let left = if over > px(0.) { -self.pan.x } else { (room - width) / 2. };
            self.drawn = Bounds::new(point(left, px(0.)), size(width, px(0.)));
            let page = self.page(key, ix, width, window, cx).flex_none();
            return div()
                .w_full()
                .overflow_hidden()
                .flex()
                .pl(left.max(px(0.)))
                .when(ix > 0, |el| el.pt(px(self.look.gap as f32)))
                .child(page.ml(left.min(px(0.))))
                .into_any_element();
        }
        let last = at + 1 == self.parts.len();
        div()
            .w_full()
            .h(window.viewport_size().height * CROSSING)
            .child(self.crossing(chapter, last, cx))
            .into_any_element()
    }

    fn crossing(&self, chapter: usize, asks: bool, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let next = neighbour(&self.entries, chapter, true);
        let quiet = |text: String| div().text_size(px(14.)).text_color(colors.muted).child(text);
        let label = |ix: usize| self.entries[ix].label(self.work.kind);
        let title = next.map_or("That was the last chapter".into(), |next| format!("{} starts", label(next)));
        let act = if next.is_some() { "Read on" } else { "Back to the series" };
        let text = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .child(quiet(format!("End of {}", label(chapter).to_lowercase())))
            .child(heading(title, cx))
            .children(next.and_then(|next| gap(&self.entries, chapter, next)).map(quiet));
        div().size_full().p(px(20.)).flex().items_center().justify_center().child(
            panel(cx).px(px(30.)).py(px(24.)).flex().flex_col().items_center().gap(px(20.)).child(text).when(
                asks,
                |el| {
                    el.child(button("next", act, None, Tone::Primary, cx).on_click(cx.listener(
                        |reader, _, window, cx| {
                            cx.stop_propagation();
                            reader.open_beside(true, window, cx);
                        },
                    )))
                },
            ),
        )
    }

    fn paged(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.undecided {
            self.decide(window, cx);
        }
        if self.between {
            self.drawn = Bounds::default();
            let page = self.crossing(self.ix, true, cx);
            return self.turning(page);
        }
        let room = window.viewport_size();
        let mut shown: Vec<usize> = self.together(self.at).collect();
        let mut shapes = Vec::new();
        let mut own = None;
        for ix in &shown {
            shapes.push(match art::art(&self.pages[*ix], window, cx) {
                Some(Ok(art)) => {
                    if art.width > art.height && self.wide.insert(*ix) && self.layout == Layout::Spread {
                        window.request_animation_frame();
                    }
                    own.get_or_insert(px(art.height as f32 / window.scale_factor()));
                    art.width as f32 / art.height as f32
                }
                _ => USUAL_RATIO,
            });
        }
        if self.right_to_left {
            shown.reverse();
            shapes.reverse();
        }
        let split = self.splits(self.at);
        let shape = shapes.iter().sum::<f32>() / if split { 2. } else { 1. };
        let whole = room.height.min(room.width / shape);
        let height = match self.look.size {
            Size::Screen => whole,
            Size::Width => room.width / shape,
            Size::Height => room.height,
            Size::Own => own.unwrap_or(whole),
        } * self.zoom;
        let width = height * shape;
        let place = |room: Pixels, size: Pixels, pan: &mut Pixels| {
            *pan = (*pan).clamp(px(0.), (size - room).max(px(0.)));
            if size > room { -*pan } else { (room - size) / 2. }
        };
        let left = place(room.width, width, &mut self.pan.x);
        let top = place(room.height, height, &mut self.pan.y);
        self.drawn = Bounds::new(point(left, top), size(width, height));
        let pages: Vec<_> = shown
            .iter()
            .zip(&shapes)
            .map(|(ix, shape)| {
                let key = self.pages[*ix].clone();
                self.page(key, *ix, height * *shape, window, cx).flex_none().h(height)
            })
            .collect();
        let away = if split && self.second != self.right_to_left { -width } else { px(0.) };
        let page = div().size_full().overflow_hidden().child(
            div()
                .absolute()
                .left(left)
                .top(top)
                .w(width)
                .h(height)
                .overflow_hidden()
                .child(div().absolute().left(away).top_0().flex().children(pages)),
        );
        self.turning(page)
    }

    fn turning(&self, page: Div) -> AnyElement {
        let from = self.from;
        page.relative()
            .with_animation(
                ("turn", self.turns),
                Animation::new(Duration::from_millis(if self.turns == 0 { 1 } else { 220 }))
                    .with_easing(ease_out_quint()),
                move |el, t| el.left(px(from * 70. * (1. - t))).opacity(0.3 + 0.7 * t),
            )
            .into_any_element()
    }

    fn choices<T: Copy + PartialEq + 'static>(
        &self,
        title: &'static str,
        choices: &[(T, &'static str)],
        now: T,
        cx: &mut Context<Self>,
        choose: fn(&mut Self, T, &mut Context<Self>),
    ) -> Div {
        ui::choices(title, choices, now, cx, cx.listener(move |reader, value, _, cx| choose(reader, *value, cx)))
    }

    fn settings(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = &self.look;
        let onoff = [(false, "Off"), (true, "On")];
        let strip = self.strip();
        let levels = [(0, "Off"), (15, "A little"), (35, "Some"), (55, "A lot")];
        popover("reader-settings", window, cx)
            .child(self.choices(
                "Layout",
                &[(Layout::Page, "One page"), (Layout::Spread, "Two pages"), (Layout::Strip, "Long strip")],
                self.layout,
                cx,
                Self::set_layout,
            ))
            .when(!strip, |el| {
                el.child(self.choices(
                    "Direction",
                    &[(true, "Right to left"), (false, "Left to right")],
                    self.right_to_left,
                    cx,
                    Self::set_direction,
                ))
                .child(self.choices(
                    "Size",
                    &[
                        (Size::Screen, "Whole page"),
                        (Size::Width, "Fill width"),
                        (Size::Height, "Fill height"),
                        (Size::Own, "Original"),
                    ],
                    look.size,
                    cx,
                    |reader, size, cx| reader.set_look(Look { size, ..reader.look.clone() }, cx),
                ))
            })
            .when(strip, |el| {
                el.child(self.choices(
                    "Width",
                    &[(0, "Automatic"), (40, "40%"), (60, "60%"), (80, "80%"), (100, "100%")],
                    look.width,
                    cx,
                    |reader, width, cx| reader.set_look(Look { width, ..reader.look.clone() }, cx),
                ))
                .child(self.choices(
                    "Space between pages",
                    &[(0, "None"), (8, "Small"), (24, "Medium"), (60, "Large")],
                    look.gap,
                    cx,
                    |reader, gap, cx| reader.set_look(Look { gap, ..reader.look.clone() }, cx),
                ))
            })
            .child(self.choices(
                "Tapping",
                &[(Taps::Sides, "Sides"), (Taps::Corner, "L shape"), (Taps::Wide, "Kindle"), (Taps::Off, "Off")],
                look.taps,
                cx,
                |reader, taps, cx| reader.set_look(Look { taps, ..reader.look.clone() }, cx),
            ))
            .when(look.taps != Taps::Off, |el| {
                el.child(self.choices("Sides swapped", &onoff, look.flip, cx, |reader, flip, cx| {
                    reader.set_look(Look { flip, ..reader.look.clone() }, cx)
                }))
            })
            .child(self.choices(
                "Moving on by itself",
                &[(0, "Slow"), (1, "Normal"), (2, "Fast"), (3, "Faster")],
                look.pace,
                cx,
                |reader, pace, cx| reader.set_look(Look { pace, ..reader.look.clone() }, cx),
            ))
            .child(self.choices(
                "Around the page",
                &[
                    (Backdrop::App, "Dark"),
                    (Backdrop::Black, "Black"),
                    (Backdrop::Grey, "Grey"),
                    (Backdrop::White, "White"),
                ],
                look.backdrop,
                cx,
                |reader, backdrop, cx| reader.set_look(Look { backdrop, ..reader.look.clone() }, cx),
            ))
            .child(self.choices("Darker", &levels, look.dim, cx, |reader, dim, cx| {
                reader.set_look(Look { dim, ..reader.look.clone() }, cx)
            }))
            .child(self.choices("Warmer", &levels, look.warm, cx, |reader, warm, cx| {
                reader.set_look(Look { warm, ..reader.look.clone() }, cx)
            }))
            .child(self.choices("Cut off empty borders", &onoff, look.trim, cx, |reader, trim, cx| {
                reader.set_look(Look { trim, ..reader.look.clone() }, cx)
            }))
            .when(self.layout == Layout::Page, |el| {
                el.child(self.choices("Wide pages", &[(false, "Whole"), (true, "In halves")], look.split, cx, {
                    |reader, split, cx| reader.set_look(Look { split, ..reader.look.clone() }, cx)
                }))
            })
            .child(self.choices("Black and white", &onoff, look.grey, cx, |reader, grey, cx| {
                reader.set_look(Look { grey, ..reader.look.clone() }, cx)
            }))
            .child(self.choices("White pages in black", &onoff, look.invert, cx, |reader, invert, cx| {
                reader.set_look(Look { invert, ..reader.look.clone() }, cx)
            }))
            .child(self.choices(
                "These settings are for",
                &[(false, "Everything"), (true, "Only this series")],
                self.own,
                cx,
                Self::set_own,
            ))
    }

    fn controls(&self, window: &mut Window, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let colors = palette(cx);
        let count = self.pages.len();
        let backwards = self.right_to_left && !self.strip();
        let fraction = if count > 1 { self.at as f32 / (count - 1) as f32 } else { 1. };
        let step = 1. / count.saturating_sub(1).clamp(1, 20) as f32;
        let reader = cx.weak_entity();
        let track = slider_from("page", "Page", fraction, step, backwards, cx, move |to, _, cx| {
            reader
                .update(cx, |reader, cx| {
                    reader.turn_to((to * (count.max(1) - 1) as f32).round() as usize, cx);
                    reader.hide_soon(cx);
                })
                .ok();
        });
        let beside = |id: &'static str, name: &'static str, label: &'static str, forward: bool| {
            icon_button(id, name, label, cx)
                .on_click(cx.listener(move |reader, _, window, cx| reader.open_beside(forward, window, cx)))
        };
        let shown = self.together(self.at);
        let place = match (shown.start() + 1, shown.end() + 1) {
            (first, last) if first == last || self.strip() => format!("{first} / {count}"),
            (first, last) => format!("{first}-{last} / {count}"),
        };
        let marked = self.bookmark().is_some();
        let (mark, label) =
            if marked { ("bookmark-check", "Remove the bookmark") } else { ("bookmark", "Bookmark this page") };
        let top = top_bar(&self.work, self.entry(), window, cx)
            .when(count > 0 && !self.is_guest(), |el| {
                el.child(
                    icon_button("bookmark", mark, label, cx)
                        .on_click(cx.listener(|reader, _, _, cx| reader.toggle_bookmark(cx))),
                )
            })
            .when(!self.is_guest(), |el| {
                el.child(icon_button("chapters", "list", "Chapters", cx).on_click(cx.listener(
                    |reader, event: &ClickEvent, window, cx| {
                        chapters_menu(&reader.work, &reader.entries, reader.ix, event.position(), window, cx)
                    },
                )))
            })
            .when(!cfg!(target_os = "android"), |el| {
                el.child(
                    icon_button("full", "maximize", "Full screen", cx)
                        .on_click(|_, window, _| window.toggle_fullscreen()),
                )
            });
        let ground = if self.settings { colors.text.opacity(0.14) } else { transparent_black() };
        let row = div()
            .child(beside("previous", "skip-back", "Previous chapter", false))
            .child(track.flex_1().mx(px(8.)))
            .child(
                div()
                    .flex_none()
                    .min_w(px(52.))
                    .text_center()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .when(count > 0, |el| el.child(place)),
            )
            .child(beside("following", "skip-forward", "Next chapter", true))
            .child(
                icon_button("auto", "play", "Move on by itself", cx)
                    .on_click(cx.listener(|reader, _, window, cx| reader.toggle_auto(window, cx))),
            )
            .child(
                filled_icon_button("look", "sliders-horizontal", "How pages look", ground, cx)
                    .aria_expanded(self.settings)
                    .on_click(cx.listener(|reader, _, _, cx| {
                        reader.settings = !reader.settings;
                        reader.show_controls(true, cx);
                    })),
            );
        [appear(top, "reader-top"), appear(bottom_bar(row, window, cx), "reader-bottom")]
    }
}

pub fn chapters_menu(
    work: &Work,
    entries: &Arc<Vec<Entry>>,
    now: usize,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let order = story_order(entries);
    let here = order.iter().position(|ix| *ix == now).unwrap_or(0);
    let near: Vec<usize> = order.into_iter().skip(here.saturating_sub(4)).take(60).collect();
    let (work, entries) = (work.clone(), entries.clone());
    menu("Chapters", at, window, cx, move |_| {
        let item = |ix: &usize| {
            let entry = &entries[*ix];
            let label = if entry.name.is_empty() { entry.label(work.kind) } else { entry.name.clone() };
            let route = Route::Entry { work: work.clone(), entries: entries.clone(), ix: *ix, page: None };
            Item::choice(label, *ix == now, move |window, cx| swap(route.clone(), window, cx))
        };
        near.iter().map(item).collect()
    });
}

pub fn bookmarks_menu(
    work: &Work,
    entries: &Arc<Vec<Entry>>,
    at: Point<Pixels>,
    show: fn(Route, &Window, &mut App),
    window: &Window,
    cx: &mut App,
) {
    let marks = Core::get(cx).store.bookmarks(&work.key).unwrap_or_default();
    let (work, entries) = (work.clone(), entries.clone());
    menu("Bookmarks", at, window, cx, move |_| {
        let item = |mark: &Bookmark| {
            let ix = entries.iter().position(|entry| entry.key() == mark.entry)?;
            let place = format!("{}, page {}", mark.label, mark.page + 1);
            let label = if mark.note.is_empty() { place } else { format!("{place}: {}", mark.note) };
            let route = Route::Entry { work: work.clone(), entries: entries.clone(), ix, page: Some(mark.page) };
            Some(Item::new(label, "bookmark", move |window, cx| show(route.clone(), window, cx)))
        };
        marks.iter().filter_map(item).collect()
    });
}

fn shade(angle: f32, cx: &App) -> Background {
    let bg = palette(cx).bg;
    linear_gradient(angle, linear_color_stop(bg.opacity(0.98), 0.72), linear_color_stop(bg.opacity(0.), 1.))
}

fn bar_side(window: &Window) -> Pixels {
    if compact(window) { px(10.) } else { px(28.) }
}

pub fn top_bar(work: &Work, entry: &Entry, window: &Window, cx: &App) -> Div {
    let names = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .px(px(6.))
        .child(div().text_size(px(16.)).font_weight(FontWeight::BOLD).truncate().child(work.title.clone()))
        .child(div().text_size(px(13.)).truncate().text_color(palette(cx).muted).child(entry.label(work.kind)));
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .occlude()
        .pt(safe_top(window) + px(if has_titlebar(window) { 2. } else { 12. }))
        .pb(px(30.))
        .px(bar_side(window))
        .bg(shade(180., cx))
        .flex()
        .items_center()
        .gap(px(4.))
        .child(icon_button("back", "arrow-left", "Back", cx).on_click(|_, window, cx| back(window, cx)))
        .child(names)
}

pub fn bottom_bar(row: Div, window: &Window, cx: &App) -> Div {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .occlude()
        .pt(px(32.))
        .pb(window.insets().safe_area.bottom + px(14.))
        .px(bar_side(window))
        .bg(shade(0., cx))
        .flex()
        .justify_center()
        .child(row.flex().items_center().gap(px(4.)).w_full().max_w(px(900.)))
}

pub fn chapter_end(work: &Work, entries: &[Entry], ix: usize, cx: &App) -> Stateful<Div> {
    let label = match neighbour(entries, ix, true) {
        Some(next) => format!("Next: {}", entries[next].label(work.kind).to_lowercase()),
        None => "Back to the series".into(),
    };
    button("next", label, None, Tone::Primary, cx)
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

fn copy(key: &ArtKey, cx: &mut App) {
    let path = art::file(&Core::get(cx), key);
    cx.spawn(async move |cx| {
        let read = blocking::unblock(move || -> Result<Image> {
            let format = image::ImageReader::open(&path)?.with_guessed_format()?.format();
            let bytes = std::fs::read(&path)?;
            Ok(match format {
                Some(image::ImageFormat::Png) => Image::from_bytes(ImageFormat::Png, bytes),
                Some(image::ImageFormat::Jpeg) => Image::from_bytes(ImageFormat::Jpeg, bytes),
                _ => {
                    let mut png = std::io::Cursor::new(Vec::new());
                    image::load_from_memory(&bytes)?.write_to(&mut png, image::ImageFormat::Png)?;
                    Image::from_bytes(ImageFormat::Png, png.into_inner())
                }
            })
        })
        .await;
        cx.update(|cx| match read {
            Ok(picture) => {
                cx.write_to_clipboard(ClipboardItem::new_image(&picture));
                say("Copied.", cx)
            }
            Err(error) => say(format!("The page was not copied. {error}"), cx),
        });
    })
    .detach();
}

fn downloaded(core: &Core, work: &Work, entry: &Entry) -> Option<Vec<Origin>> {
    let pages = downloads::pages(core, work, entry)?;
    Some(pages.into_iter().map(|path| Origin::File(path.into())).collect())
}

fn save(key: &ArtKey, name: &str, cx: &mut App) {
    let from = art::file(&Core::get(cx), key);
    let name: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let saved = async move {
        blocking::unblock(move || -> Result<String> {
            let format = image::ImageReader::open(&from)?.with_guessed_format()?.format();
            let kind = format.and_then(|format| format.extensions_str().first().copied()).unwrap_or("jpg");
            let name = format!("{name}.{kind}");
            #[cfg(target_os = "android")]
            {
                crate::system::android::save_picture(&from, &name)?;
                Ok("Saved to your pictures.".into())
            }
            #[cfg(not(target_os = "android"))]
            {
                let folder = crate::pages::pictures()?;
                std::fs::copy(from, folder.join(name))?;
                Ok(format!("Saved to {}.", folder.display()))
            }
        })
        .await
    };
    cx.spawn(async move |cx| {
        let text = saved.await.unwrap_or_else(|error| format!("The page was not saved. {error}"));
        cx.update(|cx| say(text, cx));
    })
    .detach();
}

fn make_cover(key: &ArtKey, work: &Work, cx: &mut App) {
    let (core, work, file) = (Core::get(cx), work.clone(), art::file(&Core::get(cx), key));
    cx.spawn(async move |cx| {
        let made = blocking::unblock(move || -> Result<()> {
            let cover = local::cover_from(&core, &work.key, &std::fs::read(file)?)?;
            core.store.set_own(&work.key, &Own { cover, ..core.store.own(&work.key) })?;
            core.store.save_work(&work)
        })
        .await;
        let text = match made {
            Ok(()) => "This page is the cover now. Edit the title to go back to the one before.".to_owned(),
            Err(error) => format!("The cover was not changed. {error}"),
        };
        cx.update(|cx| say(text, cx));
    })
    .detach();
}

fn stack(art: &Art, width: Pixels, grey: bool) -> Div {
    let scale = width / px(art.width as f32);
    div().flex().flex_col().w(width).h(px(art.height as f32 * scale)).children(art.slices.iter().map(|slice| {
        img(slice.clone())
            .w(width)
            .h(px(slice.size(0).height.0 as f32 * scale))
            .object_fit(ObjectFit::Fill)
            .grayscale(grey)
    }))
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

impl Shared for Reader {
    fn company(&self) -> &Company {
        &self.company
    }

    fn company_mut(&mut self) -> &mut Company {
        &mut self.company
    }

    fn keys(&self) -> &FocusHandle {
        &self.focus
    }

    fn chapter(&self) -> Option<String> {
        (!self.pages.is_empty()).then(|| self.entry().key())
    }

    fn spot(&self) -> f32 {
        if !self.strip() {
            return if self.between { self.pages.len() } else { self.at } as f32;
        }
        company::spot_in(&self.list, self.parts.get(self.part).map_or(0, |part| part.base))
    }

    fn go(&mut self, spot: f32, cx: &mut Context<Self>) {
        if self.strip() {
            let part = &self.parts[self.part];
            company::scroll_to_spot(&self.list, part.base, spot.min(part.pages.len() as f32));
            return self.passed(cx);
        }
        let page = spot as usize;
        if page >= self.pages.len() {
            if !self.between {
                self.slide_in(true);
                self.show_between(cx);
            }
        } else if self.between || !self.together(self.at).contains(&page) {
            self.slide_in(page > self.at);
            self.turn_to(page, cx);
        }
    }

    fn turn(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.step(forward, window, cx);
    }

    fn view(&self) -> View {
        (self.zoom, self.second, self.pan)
    }

    fn set_view(&mut self, view: View) {
        (self.zoom, self.second, self.pan) = view;
    }

    fn flows(&self) -> bool {
        self.strip()
    }

    fn lend(&self) -> (Book, Contents) {
        let pages = self.pages.iter().map(|page| page.origin.clone()).collect();
        let book = Book {
            strip: self.strip(),
            right_to_left: self.right_to_left,
            ..company::lent(&self.work, &self.entries, self.ix)
        };
        (book, Contents::Pages(pages))
    }

    fn called(&self, spot: f32) -> String {
        format!("{} / {}", (spot as usize + 1).min(self.pages.len()), self.pages.len())
    }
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
