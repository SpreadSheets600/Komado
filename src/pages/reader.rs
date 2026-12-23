use crate::app::{Route, back, swap};
use crate::art::{self, Art, ArtKey, Fit, Origin};
use crate::core::Core;
use crate::downloads;
use crate::extensions::from_fastest;
use crate::local::{self, LOCAL};
use crate::mascot::Pose;
use crate::model::{Entry, Progress, Work, neighbour, story_order};
use crate::overlay::{Ask, Item, form, menu, say};
use crate::pages::stay_awake;
use crate::store::{Bookmark, Own};
use crate::theme::{Backdrop, WARMTH, palette};
use crate::ui::{self, *};
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

/// Pages fetched ahead of the one being read.
const AHEAD: usize = 4;
/// Pages from the end at which the next chapter is got ready.
const NEAR_END: usize = 6;
/// Pages this much taller than wide belong to a strip.
const STRIP_RATIO: f32 = 2.2;
/// A strip can have a page of the usual shape, such as its cover, so this many are looked at.
const LOOKED_AT: usize = 3;
/// The shape of a page nobody has seen yet.
const USUAL_RATIO: f32 = 0.69;
const MAX_ZOOM: f32 = 5.;
/// How far a finger or a wheel goes to turn a page, and past the end of a strip to open the next.
const TURN: Pixels = px(56.);
pub const PAST_END: Pixels = px(320.);
/// A touchpad rolls on after the fingers left it. Only what comes after a pause is meant anew.
const PAUSE: Duration = Duration::from_millis(250);
/// And only after a rest does it leave the chapter.
const REST: Duration = Duration::from_millis(500);
/// The least time between two pages turned by the notches of a wheel.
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
    /// The whole page.
    #[default]
    Screen,
    Width,
    Height,
    /// The size it was made at.
    Own,
}

/// Which parts of the screen turn pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Taps {
    #[default]
    Sides,
    /// The bottom and the far side go on, the rest of the edges go back.
    Corner,
    /// Nearly everywhere goes on.
    Wide,
    Off,
}

/// How pages look and are turned. Kept for everything, or for one title of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Look {
    size: Size,
    backdrop: Backdrop,
    /// Between the pages of a strip, in pixels.
    gap: u16,
    /// Of a strip, in percent of the window. 0 is as wide as reads well.
    width: u8,
    taps: Taps,
    trim: bool,
    /// One half of a wide page after the other.
    split: bool,
    grey: bool,
    /// Black where it is white, for reading in the dark.
    invert: bool,
    /// What turns pages on one side turns them on the other.
    flip: bool,
    /// Percent taken off the brightness.
    dim: u8,
    warm: u8,
    /// 0 to 3.
    pace: u8,
}

/// One movement of a wheel, a touchpad or a finger, however many events it comes in.
struct Pull {
    far: Point<Pixels>,
    /// It has turned its page.
    spent: bool,
    /// It began after a rest.
    rested: bool,
    /// It began at the end of the strip.
    from_end: bool,
    seen: Instant,
    turned: Instant,
}

impl Pull {
    /// What moves already when a chapter opens was not meant for it.
    fn new(now: Instant) -> Self {
        Self { far: Point::default(), spent: true, rested: false, from_end: false, seen: now, turned: now }
    }

    /// Takes in the time of an event. True if a new movement begins with it.
    fn begins(&mut self, started: bool, now: Instant) -> bool {
        let quiet = now - std::mem::replace(&mut self.seen, now);
        let begins = started || quiet > PAUSE;
        if begins {
            *self = Self { far: Point::default(), spent: false, rested: quiet > REST, ..*self };
        }
        begins
    }

    /// Adds to the movement and says whether a page turns: one for a movement, or for each notch of a wheel.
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

/// A chapter in the strip. Those read before stay above, and the next one follows.
struct Part {
    ix: usize,
    /// The row of its first page. After the last comes one that says it is over.
    base: usize,
    pages: Vec<ArtKey>,
}

pub struct Reader {
    pub focus: FocusHandle,
    work: Work,
    entries: Arc<Vec<Entry>>,
    ix: usize,
    pages: Vec<ArtKey>,
    parts: Vec<Part>,
    /// Which of them is being read.
    part: usize,
    loading: Option<Task<()>>,
    error: Option<String>,
    at: usize,
    /// The page to open next, instead of the one reached before.
    start: Option<usize>,
    /// The second half of a wide page is shown.
    second: bool,
    layout: Layout,
    /// Nobody chose a layout for this title, so its pages may.
    undecided: bool,
    right_to_left: bool,
    look: Look,
    /// The look is this title's own.
    own: bool,
    /// Pages wider than tall, which stand alone.
    wide: HashSet<usize>,
    zoom: f32,
    /// How far into a page larger than the window one has gone.
    pan: Point<Pixels>,
    /// Where the page was drawn last.
    drawn: Bounds<Pixels>,
    /// Which side a turned page comes from, and how many were turned.
    from: f32,
    turns: usize,
    pull: Pull,
    /// Scrolling this way once more leaves the chapter.
    leaving: Option<bool>,
    controls: bool,
    settings: bool,
    /// Moves on by itself.
    auto: Option<Task<()>>,
    hiding: Task<()>,
    /// Getting the next chapter ready.
    ahead: Option<Task<()>>,
    list: ListState,
    /// The end was reached.
    done: bool,
    /// The chapters left that way.
    finished: HashSet<usize>,
    bookmarks: Vec<Bookmark>,
    _closed: Subscription,
    _awake: Task<()>,
}

impl Reader {
    /// `start` is the page to open, instead of the one reached before.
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
                // Deferred: jumping to a page scrolls the list from inside an update.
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
            _closed: cx.on_release(|reader, cx| reader.leave(cx)),
            _awake: stay_awake("Reading", cx),
        };
        reader.load(cx);
        reader
    }

    fn entry(&self) -> &Entry {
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

    /// The next chapter's pages, and the pictures of its first ones.
    fn prepare_next(&self, cx: &mut Context<Self>) -> Option<Task<()>> {
        let (core, work) = (Core::get(cx), self.work.clone());
        let ix = neighbour(&self.entries, self.ix, true)?;
        let entry = self.entries[ix].clone();
        Some(cx.spawn(async move |this, cx| {
            let ask = async |work: &Work, entry: &Entry| fetch_pages(&core, work, entry).await;
            let pages = match downloaded(&core, &work, &entry) {
                Some(pages) => Ok(pages),
                None => from_fastest(&core, &work, &entry, ask).await,
            };
            let Ok(pages) = pages else { return };
            this.update(cx, |reader, cx| reader.prepared(ix, pages, cx)).ok();
        }))
    }

    /// The next chapter follows in the strip. In the other layouts it waits for its turn.
    fn prepared(&mut self, ix: usize, pages: Vec<Origin>, cx: &mut Context<Self>) {
        let keys = self.keys(&pages);
        for key in keys.iter().take(2) {
            art::preload(key, cx);
        }
        if !self.strip() {
            return Core::get(cx).pages.keep(&self.work, &self.entries[ix], pages);
        }
        let base = self.list.item_count();
        // The row before says something else now.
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
        self.turn_to(start, cx);
        // Turned back to.
        self.second = start >= self.pages.len();
        self.hide_soon(cx);
    }

    /// The pages side by side that `page` is one of, in reading order.
    fn together(&self, page: usize) -> std::ops::RangeInclusive<usize> {
        if self.layout == Layout::Spread { spread(page, self.pages.len(), &self.wide) } else { page..=page }
    }

    fn turn_to(&mut self, page: usize, cx: &mut Context<Self>) {
        let page = page.min(self.pages.len().saturating_sub(1));
        let row = self.parts.get(self.part).map_or(0, |part| part.base) + page;
        self.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.) });
        self.second = false;
        if !self.strip() {
            self.zoom = 1.;
            // Pages read from the right start there. Drawing keeps it within the page.
            self.pan = point(if self.right_to_left { px(1e6) } else { px(0.) }, px(0.));
        }
        let shown = self.together(page);
        self.reached(*shown.start(), !self.strip() && *shown.end() + 1 >= self.pages.len(), cx);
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
    }

    /// Notes where the strip was scrolled to.
    fn passed(&mut self, cx: &mut Context<Self>) {
        let top = self.list.logical_scroll_top().item_ix;
        let part = self.parts.iter().rposition(|part| part.base <= top).unwrap_or(0);
        if part != self.part {
            if part > self.part {
                self.reached(self.pages.len() - 1, true, cx);
            }
            self.enter(part, cx);
        }
        let (base, count) = (self.parts[part].base, self.pages.len());
        let over = self.list.bounds_for_item(base + count);
        let end = over.is_some_and(|row| row.top() < self.list.viewport_bounds().bottom());
        let page = if end { count - 1 } else { (top - base).min(count - 1) };
        // This happens with every frame, and writes to the disk.
        if page != self.at || end && !self.done {
            self.reached(page, end, cx);
        }
    }

    /// Goes on in another chapter of the strip.
    fn enter(&mut self, part: usize, cx: &mut Context<Self>) {
        self.leave(cx);
        self.part = part;
        self.ix = self.parts[part].ix;
        self.pages = self.parts[part].pages.clone();
        self.at = usize::MAX;
        self.wide.clear();
        self.ahead = None;
    }

    /// What follows from having read a chapter, once.
    fn leave(&mut self, cx: &App) {
        if std::mem::take(&mut self.done) && self.finished.insert(self.ix) {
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
        cx.notify();
    }

    /// Forward or back through the chapter, and into the one beside it.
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
        self.from = if forward == self.right_to_left { -1. } else { 1. };
        self.turns += 1;
        if self.splits(self.at) && self.second != forward {
            self.second = forward;
            self.pan = point(if self.right_to_left { px(1e6) } else { px(0.) }, px(0.));
            return cx.notify();
        }
        if forward && *shown.end() + 1 >= self.pages.len() {
            self.open_beside(true, window, cx);
        } else if forward {
            self.turn_to(*shown.end() + 1, cx);
        } else if *shown.start() == 0 {
            self.open_beside(false, window, cx);
        } else {
            self.turn_to(*shown.start() - 1, cx);
            self.second = true;
        }
    }

    /// Whether this page is shown one half after the other.
    fn splits(&self, page: usize) -> bool {
        self.look.split && self.layout == Layout::Page && self.wide.contains(&page)
    }

    /// Down a page that is taller than the window, then on to the next.
    fn go_down(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let room = window.viewport_size().height;
        let below = (self.drawn.size.height - room).max(px(0.));
        let to = (self.pan.y + if down { room * 0.8 } else { room * -0.8 }).clamp(px(0.), below);
        if self.strip() || (to - self.pan.y).abs() < px(2.) {
            return self.step(down, window, cx);
        }
        self.pan.y = to;
        cx.notify();
    }

    fn open_beside(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        match neighbour(&self.entries, self.ix, forward) {
            // Going back is for reading on from there.
            Some(ix) => self.open(ix, (!forward).then_some(usize::MAX), cx),
            None if forward => back(window, cx),
            None => {}
        }
    }

    /// Changes to another chapter without leaving the reader.
    fn open(&mut self, ix: usize, start: Option<usize>, cx: &mut Context<Self>) {
        if let Some(gap) = gap(&self.entries, self.ix, ix) {
            say(gap, cx);
        }
        self.controls = true;
        self.pull = Pull::new(Instant::now());
        if let Some(part) = self.parts.iter().position(|part| part.ix == ix) {
            self.enter(part, cx);
            self.turn_to(start.unwrap_or(0), cx);
            return self.hide_soon(cx);
        }
        self.leave(cx);
        self.ix = ix;
        self.start = start;
        self.pages.clear();
        self.at = 0;
        self.zoom = 1.;
        self.wide.clear();
        self.ahead = None;
        self.load(cx);
    }

    fn zoom_to(&mut self, zoom: f32, at: Point<Pixels>, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(if self.strip() { 0.4 } else { 1. }, MAX_ZOOM);
        let grown = zoom / self.zoom;
        // What is under the fingers stays there.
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
        // The second finger may have counted as a pull before.
        self.pull.spent = true;
        self.zoom_to(self.zoom * (1. + event.delta), event.position, cx);
    }

    /// A wheel, a trackpad or a finger. The strip scrolls by itself, so only what it lacks is here.
    fn pulled(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let delta = event.delta.pixel_delta(px(24.));
        let touch = event.source == ScrollSource::Touch;
        // Touchpads report parts of a line, and wheels whole ones.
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
            // Arriving at the foot of a page does not turn it as well.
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
        let shown = self.together(self.at);
        let leaves = if forward { *shown.end() + 1 >= self.pages.len() } else { *shown.start() == 0 };
        if !leaves || touch || self.leaving == Some(forward) && self.pull.rested {
            return self.step(forward, window, cx);
        }
        self.leaving = Some(forward);
        self.pull.rested = false;
        match neighbour(&self.entries, self.ix, forward) {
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
        self.keep("layout", layout.name(), cx);
        self.turn_to(self.at, cx);
    }

    fn set_direction(&mut self, right_to_left: bool, cx: &mut Context<Self>) {
        self.right_to_left = right_to_left;
        self.keep("direction", if right_to_left { "rtl" } else { "ltr" }, cx);
        cx.notify();
    }

    /// Remembers something for this title.
    fn keep(&self, name: &str, value: &str, cx: &App) {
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
                    if reader.pages.is_empty() || reader.settings {
                        return;
                    }
                    if !reader.strip() {
                        return reader.step(true, window, cx);
                    }
                    let pace = [40., 80., 140., 230.][reader.look.pace.min(3) as usize];
                    reader.scroll_strip(px(pace * 0.016), cx);
                    if reader.list.is_scrolled_to_end() == Some(true) {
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
                // Someone choosing something needs them.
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
        // A focused control keeps its own keys.
        if !self.focus.is_focused(window) || event.keystroke.modifiers.modified() || self.pages.is_empty() {
            return;
        }
        // A key held down goes through a chapter, and stops at its end.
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
            // Only phones have these, where they change the volume unless asked not to.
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
            "b" => self.toggle_bookmark(cx),
            "s" => {
                self.settings = !self.settings;
                self.show_controls(true, cx);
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
        menu(format!("Page {}", self.at + 1), at, window, cx, move |_| {
            let (saved, again, copied) = (key.clone(), key.clone(), key.clone());
            let (name, reader, noted) = (name.clone(), reader.clone(), reader.clone());
            let mut items = vec![Item::new("Save this picture", "download", move |_, cx| save(&saved, &name, cx))];
            // Android copies text only.
            if !cfg!(target_os = "android") {
                items.push(Item::new("Copy it", "layers", move |_, cx| copy(&copied, cx)));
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

    /// Marks the page on screen, or takes its mark away.
    fn set_bookmark(&mut self, note: Option<String>, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        let mark = Bookmark {
            entry: self.entry().key(),
            label: self.entry().label(self.work.kind),
            page: self.at,
            note: note.clone().unwrap_or_default(),
        };
        let saved = match note {
            Some(_) => store.set_bookmark(&self.work, &mark),
            None => store.remove_bookmark(&self.work.key, &mark),
        };
        if let Err(error) = saved {
            say(format!("That was not saved. {error}"), cx);
        }
        self.bookmarks = store.bookmarks(&self.work.key).unwrap_or_default();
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

    // Drawing

    /// A page at the given width, or what stands in for it.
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

    /// Chooses the strip once one of the first pages looks like a part of one.
    fn decide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let near: Vec<ArtKey> = self.pages.iter().skip(self.at).take(LOOKED_AT).cloned().collect();
        let tall = near.iter().any(|key| {
            let art = art::art(key, window, cx).and_then(Result::ok);
            art.is_some_and(|art| art.height as f32 > art.width as f32 * STRIP_RATIO)
        });
        if tall {
            self.undecided = false;
            self.layout = Layout::Strip;
            // The next chapter was for turning to, and is to follow in the strip now.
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
        let row = div().w_full().flex().justify_center();
        if let Some(next) = self.parts.get(at + 1) {
            let colors = palette(cx);
            let label = self.entries[next.ix].label(self.work.kind);
            return row
                .flex_col()
                .items_center()
                .gap(px(8.))
                .py(px(56.))
                .child(heading(label, cx))
                .children(
                    gap(&self.entries, chapter, next.ix)
                        .map(|gap| div().text_size(px(14.)).text_color(colors.muted).child(gap)),
                )
                .into_any_element();
        }
        row.py(px(90.))
            .child(
                panel(cx)
                    .px(px(30.))
                    .py(px(24.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(16.))
                    .child(heading(
                        format!("End of {}", self.entries[chapter].label(self.work.kind).to_lowercase()),
                        cx,
                    ))
                    .child(chapter_end(&self.work, &self.entries, chapter, cx).on_click(cx.listener(
                        |reader, _, window, cx| {
                            cx.stop_propagation();
                            reader.open_beside(true, window, cx);
                        },
                    ))),
            )
            .into_any_element()
    }

    /// One page, or two side by side, at the size asked for.
    fn paged(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.undecided {
            self.decide(window, cx);
        }
        let room = window.viewport_size();
        // A page found to be wide changes which ones go together.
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
        // The other half is outside of it.
        let away = if split && self.second != self.right_to_left { -width } else { px(0.) };
        let from = self.from;
        div()
            .size_full()
            .overflow_hidden()
            .relative()
            .child(
                div()
                    .absolute()
                    .left(left)
                    .top(top)
                    .w(width)
                    .h(height)
                    .overflow_hidden()
                    .child(div().absolute().left(away).top_0().flex().children(pages)),
            )
            .with_animation(
                ("turn", self.turns),
                Animation::new(Duration::from_millis(if self.turns == 0 { 1 } else { 220 }))
                    .with_easing(ease_out_quint()),
                move |el, t| el.left(px(from * 70. * (1. - t))).opacity(0.3 + 0.7 * t),
            )
            .into_any_element()
    }

    /// A row of choices in the settings.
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
        let reader = cx.weak_entity();
        let track = slider("page", "Page", if backwards { 1. - fraction } else { fraction }, cx, move |to, _, cx| {
            let to = if backwards { 1. - to } else { to };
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
            .when(count > 0, |el| {
                el.child(
                    icon_button("bookmark", mark, label, cx)
                        .on_click(cx.listener(|reader, _, _, cx| reader.toggle_bookmark(cx))),
                )
            })
            .child(icon_button("chapters", "list", "Chapters", cx).on_click(cx.listener(
                |reader, event: &ClickEvent, window, cx| {
                    chapters_menu(&reader.work, &reader.entries, reader.ix, event.position(), window, cx)
                },
            )))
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

/// The chapters around the one being read.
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

/// The bookmarked pages of a title. `show` opens one of them.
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

/// Darkens the page under a bar, from the edge at `angle`.
fn shade(angle: f32, cx: &App) -> Background {
    let bg = palette(cx).bg;
    linear_gradient(angle, linear_color_stop(bg.opacity(0.96), 0.4), linear_color_stop(bg.opacity(0.), 1.))
}

fn bar_side(window: &Window) -> Pixels {
    if compact(window) { px(10.) } else { px(28.) }
}

/// The way back and what is being read. Buttons go after.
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

/// The bar with the place in a chapter and its buttons.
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

/// The button to the next chapter, or back to the series after the last.
pub fn chapter_end(work: &Work, entries: &[Entry], ix: usize, cx: &App) -> Stateful<Div> {
    let label = match neighbour(entries, ix, true) {
        Some(next) => format!("Next: {}", entries[next].label(work.kind).to_lowercase()),
        None => "Back to the series".into(),
    };
    button("next", label, None, Tone::Primary, cx)
}

/// The pages that lie open together: the cover and wide ones alone, the others in twos.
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

/// Whether a tap goes on, goes back, or neither. `x` is from the side reading starts at.
fn zone(taps: Taps, strip: bool, x: f32, y: f32) -> Option<bool> {
    match taps {
        // A strip is scrolled, so its middle is all there is.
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

/// Says which chapters the source has not got between two that follow each other.
fn gap(entries: &[Entry], ix: usize, next: usize) -> Option<String> {
    let (from, to) = (entries[ix].number, entries[next].number);
    let (first, last) = (from.floor() + 1., to.ceil() - 1.);
    if from < 0. || first > last {
        return None;
    }
    let missing = if first == last { format!("Chapter {first} is") } else { format!("Chapters {first} to {last} are") };
    Some(format!("{missing} missing here."))
}

/// Puts a page on the clipboard.
fn copy(key: &ArtKey, cx: &mut App) {
    let path = art::file(&Core::get(cx), key);
    cx.spawn(async move |cx| {
        let read = blocking::unblock(move || -> Result<Image> {
            let format = image::ImageReader::open(&path)?.with_guessed_format()?.format();
            let bytes = std::fs::read(&path)?;
            Ok(match format {
                Some(image::ImageFormat::Png) => Image::from_bytes(ImageFormat::Png, bytes),
                Some(image::ImageFormat::Jpeg) => Image::from_bytes(ImageFormat::Jpeg, bytes),
                // Few programs paste the other kinds.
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

/// Copies a page to where pictures go.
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
                crate::android::save_picture(&from, &name)?;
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

/// A page drawn from its slices, with no seams between them.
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
        // Always there when there is nothing to read, so there is a way out.
        let controls = self.controls || self.pages.is_empty();
        let bars = controls.then(|| self.controls(window, cx));
        let settings = (controls && self.settings).then(|| self.settings(window, cx));
        let fraction = (self.at + 1) as f32 / self.pages.len().max(1) as f32;
        let over = |color: Hsla, percent: u8| div().absolute().inset_0().bg(color.opacity(percent as f32 / 100.));
        let (dim, warm) = (self.look.dim, self.look.warm);
        // The strip would scroll along while the wheel zooms.
        let zooming = window.modifiers().secondary(cx) && !self.pages.is_empty();
        div()
            .id("reader")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_modifiers_changed(cx.listener(|_, _, _, cx| cx.notify()))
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
            .children(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::{Pull, Taps, gap, spread, zone};
    use crate::model::Entry;
    use gpui::{point, px};
    use std::collections::HashSet;
    use std::time::{Duration, Instant};

    #[test]
    fn one_movement_turns_one_page() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let down = |by: f32| point(px(0.), px(-by));
        let mut pull = Pull::new(start);
        // What is left of the movement that opened the chapter.
        let roll = |pull: &mut Pull, from: u64, count: u64, by: f32| {
            let turned = (0..count).filter(|n| {
                pull.begins(false, at(from + n * 16));
                pull.turns(down(by), false, at(from + n * 16))
            });
            turned.count()
        };
        assert_eq!(roll(&mut pull, 16, 60, 30.), 0);
        // A touchpad rolls for a second and a half.
        assert_eq!(roll(&mut pull, 2000, 90, 30.), 1);
        assert!(pull.rested);
        assert_eq!(roll(&mut pull, 3800, 3, 30.), 1, "again after a pause");
        assert!(!pull.rested, "but that is no rest");
        // Ten notches of a wheel in a second.
        let turned = (0..10).filter(|n| {
            pull.begins(false, at(6000 + n * 100));
            pull.turns(down(72.), true, at(6000 + n * 100))
        });
        assert_eq!(turned.count(), 5);
    }

    #[test]
    fn missing_chapters_are_named() {
        let entries = [5., 5.5, 6., 7., 9., 13.5].map(Entry::numbered);
        let after = |ix: usize| gap(&entries, ix, ix + 1);
        assert_eq!((after(0), after(1), after(2)), (None, None, None));
        assert_eq!(after(3).unwrap(), "Chapter 8 is missing here.");
        assert_eq!(after(4).unwrap(), "Chapters 10 to 13 are missing here.");
        assert_eq!(gap(&entries, 5, 0), None, "going back");
    }

    #[test]
    fn pages_lie_open_in_twos() {
        let none = HashSet::new();
        assert_eq!(spread(0, 6, &none), 0..=0);
        assert_eq!((spread(1, 6, &none), spread(2, 6, &none)), (1..=2, 1..=2));
        assert_eq!(spread(5, 6, &none), 5..=5);
        // One wide page moves the ones after it.
        let wide = HashSet::from([2]);
        assert_eq!([1, 2, 3, 4].map(|page| spread(page, 6, &wide)), [1..=1, 2..=2, 3..=4, 3..=4]);
        assert_eq!(spread(0, 1, &none), 0..=0);
    }

    #[test]
    fn taps_turn_pages() {
        assert_eq!(zone(Taps::Sides, false, 0.1, 0.5), Some(false));
        assert_eq!(zone(Taps::Sides, false, 0.9, 0.5), Some(true));
        assert_eq!(zone(Taps::Sides, false, 0.5, 0.5), None);
        assert_eq!(zone(Taps::Corner, true, 0.5, 0.9), Some(true));
        assert_eq!(zone(Taps::Wide, false, 0.5, 0.1), None);
        assert_eq!(zone(Taps::Off, false, 0.9, 0.5), None);
    }
}
