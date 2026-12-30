mod draw;
mod marking;
mod shared;

use crate::app::{Back, NextControl, PreviousControl, Route, Search, back, swap};
use crate::core::Core;
use crate::input::steer::{self, Way};
use crate::library::downloads;
use crate::library::model::{Block, BlockKind, Entry, Progress, Work, neighbour};
use crate::library::undo;
use crate::look::art::{self, ArtKey, Fit, Origin};
use crate::look::assets;
use crate::look::mascot::Pose;
use crate::look::overlay::{Ask, Item, form, menu, say};
use crate::look::theme::{MARKS, Paper, READING, SANS, WARMTH, palette};
use crate::look::ui::*;
use crate::pages::company::{self, Company, Held, Shared};
use crate::pages::find::{self, Here};
use crate::pages::reader::{PAST_END, bottom_bar, chapter_end, chapters_menu, top_bar};
use crate::pages::stay_awake;
use crate::pages::{give, listen};
use crate::party::{Book, Contents};
use crate::read::aloud::{self, Now, Sleep};
use crate::read::marks::{Mark, texts};
use crate::read::voice::sentence_at;
use crate::sources::extensions::from_fastest;
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    ops::Range,
    sync::{Arc, Once},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Look {
    sans: bool,
    size: u8,
    leading: u8,
    width: u16,
    paper: Paper,
    dim: u8,
    warm: u8,
    pace: u8,
}

impl Default for Look {
    fn default() -> Self {
        Self { sans: false, size: 19, leading: 165, width: 680, paper: Paper::App, dim: 0, warm: 0, pace: 1 }
    }
}

const SHORT: usize = 400;
const EARS: usize = 4;

struct Placed {
    block: usize,
    range: Range<usize>,
    mark: Mark,
}

pub struct Novel {
    pub focus: FocusHandle,
    pub work: Work,
    entries: Arc<Vec<Entry>>,
    ix: usize,
    blocks: Vec<Block>,
    loading: bool,
    error: Option<String>,
    at: usize,
    look: Look,
    controls: bool,
    settings: bool,
    auto: Option<Instant>,
    hiding: Task<()>,
    list: ListState,
    pulled: Pixels,
    spent: bool,
    done: bool,
    ahead: Option<Task<()>>,
    aloud: Option<Now>,
    moving: Option<Sleep>,
    marks: Vec<Placed>,
    pointed: Option<(usize, Range<usize>)>,
    sought: Option<usize>,
    found: Option<usize>,
    company: Company,
    _closed: Subscription,
    _awake: Task<()>,
}

impl Novel {
    pub fn new(work: Work, entries: Arc<Vec<Entry>>, ix: usize, sought: Option<usize>, cx: &mut Context<Self>) -> Self {
        static FONTS: Once = Once::new();
        FONTS.call_once(|| {
            if let Err(error) = cx.text_system().add_fonts(assets::reading_fonts().map(Into::into).into()) {
                log::error!("loading the letters of novels: {error}");
            }
        });
        let look = Core::get(cx).store.setting("novel.look").and_then(|text| serde_json::from_str(&text).ok());
        let list = ListState::new(0, ListAlignment::Top, px(1200.));
        list.set_scroll_handler({
            let novel = cx.weak_entity();
            move |event, _, cx| {
                let (range, scrolled) = (event.visible_range.clone(), event.is_scrolled);
                let novel = novel.clone();
                cx.defer(move |cx| {
                    novel.update(cx, |novel, cx| novel.scrolled(range, scrolled, cx)).ok();
                });
            }
        });
        let elsewhere = |now: &Now| now.work.key == work.key && now.entries[now.ix].key() != entries[ix].key();
        let moving = aloud::now().filter(elsewhere).and_then(|now| {
            aloud::stop();
            (!now.paused).then_some(now.sleep)
        });
        let mut novel = Self {
            focus: cx.focus_handle(),
            company: Company::of(&work),
            work,
            entries,
            ix,
            blocks: Vec::new(),
            loading: false,
            error: None,
            at: 0,
            look: look.unwrap_or_default(),
            controls: true,
            settings: false,
            auto: None,
            hiding: Task::ready(()),
            list,
            pulled: px(0.),
            spent: false,
            done: false,
            ahead: None,
            aloud: None,
            moving,
            marks: Vec::new(),
            pointed: None,
            sought,
            found: None,
            _closed: cx.on_release(|novel, cx| {
                novel.leave(cx);
                company::closed(&novel.company, cx);
            }),
            _awake: stay_awake("Reading", cx),
        };
        novel.heard(cx);
        if novel.blocks.is_empty() && !novel.loading {
            novel.load(cx);
        }
        novel
    }

    fn leave(&mut self, cx: &App) {
        if std::mem::take(&mut self.done) && !self.is_guest() {
            Core::get(cx).finished(&self.work, &self.entries, self.ix);
        }
    }

    pub fn is_guest(&self) -> bool {
        self.company.is_guest()
    }

    fn move_to(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.ix = ix;
        self.done = false;
        self.ahead = None;
        self.found = None;
        self.pointed = None;
        self.blocks.clear();
        self.load(cx);
    }

    pub fn heard(&mut self, cx: &mut Context<Self>) {
        company::heard(self, cx);
        if let Some(ix) = company::wish(self).and_then(|forward| neighbour(&self.entries, self.ix, forward)) {
            self.leave(cx);
            aloud::stop();
            return self.move_to(ix, cx);
        }
        let here = |now: &Now| now.work.key == self.work.key;
        let before = std::mem::replace(&mut self.aloud, aloud::now().filter(here));
        cx.notify();
        let Some(now) = &self.aloud else { return };
        let key = now.entries[now.ix].key();
        if key != self.entry().key() {
            let Some(ix) = self.entries.iter().position(|entry| entry.key() == key) else { return };
            return self.move_to(ix, cx);
        }
        let place = |now: &Now| now.place.as_ref().map(|(block, _)| *block);
        let Some(block) = place(now).filter(|block| *block < self.blocks.len()) else { return };
        if before.as_ref().and_then(place) != Some(block) && !self.company.is_peeking() {
            self.at = block;
            self.list.scroll_to_reveal_item(block + 1);
            company::moved(self, cx);
        }
    }

    fn listen(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.is_guest() {
            return;
        }
        if self.aloud.is_some() {
            return aloud::toggle();
        }
        self.auto = None;
        self.settings = false;
        listen::listen(self.work.clone(), self.entries.clone(), self.ix, (self.at, 0), window, cx);
    }

    fn listen_from(&mut self, block: usize, sentence: Range<usize>, window: &Window, cx: &mut Context<Self>) {
        if self.aloud.is_some() {
            return aloud::go_to(block, sentence);
        }
        self.auto = None;
        self.settings = false;
        listen::listen(self.work.clone(), self.entries.clone(), self.ix, (block, sentence.start), window, cx);
    }

    pub fn ix(&self) -> usize {
        self.ix
    }

    pub fn seek(&mut self, block: usize, cx: &mut Context<Self>) {
        let moved = self.marks.iter().find(|placed| placed.mark.block == block).map(|placed| placed.block);
        let block = moved.unwrap_or(block).min(self.blocks.len().saturating_sub(1));
        self.found = Some(block);
        self.controls = false;
        self.settings = false;
        self.go_to(block, cx);
        if block > 0 && self.blocks[block - 1].text().len() < SHORT {
            self.list.scroll_to(ListOffset { item_ix: block, offset_in_item: px(0.) });
        }
    }

    pub fn entry(&self) -> &Entry {
        &self.entries[self.ix]
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        cx.notify();
        let core = Core::get(cx);
        let (work, entry) = (self.work.clone(), self.entry().clone());
        if let Some(blocks) = downloads::text(&core, &work, &entry).or_else(|| core.texts.take(&work, &entry)) {
            self.loading = false;
            return self.show(blocks, cx);
        }
        let received = self.company.received();
        cx.spawn(async move |this, cx| {
            let ask = async |work: &Work, entry: &Entry| fetch_text(&core, work, entry).await;
            let found = match received {
                Some(Ok(book)) => company::borrowed_text(&core, book).await,
                Some(Err(error)) => Err(error),
                None => from_fastest(&core, &work, &entry, ask).await,
            };
            this.update(cx, |novel, cx| {
                novel.loading = false;
                match found {
                    Ok(blocks) => novel.show(blocks, cx),
                    Err(error) => novel.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show(&mut self, blocks: Vec<Block>, cx: &mut Context<Self>) {
        let progress = Core::get(cx).store.progress(&self.work.key).unwrap_or_default();
        let left = progress.get(&self.entry().key()).filter(|p| !p.done);
        let left = left.map_or(0, |p| (p.fraction() * blocks.len() as f32).round() as usize);
        let heard = self.aloud.as_ref().and_then(|now| now.place.as_ref()).map(|(block, _)| block + 1);
        self.blocks = blocks;
        self.list.reset(self.blocks.len() + 2);
        self.place_marks(cx);
        let sought = self.sought.take();
        company::quietly(self, |novel| match sought {
            Some(block) => novel.seek(block, cx),
            None => {
                novel.go_to(heard.unwrap_or(left).saturating_sub(1), cx);
                novel.hide_soon(cx);
            }
        });
        company::opened(self, cx);
        if let Some(sleep) = self.moving.take() {
            let from = (self.found.unwrap_or(self.at), 0);
            aloud::start(Core::get(cx), self.work.clone(), self.entries.clone(), self.ix, from);
            aloud::sleep(sleep);
            listen::follow(cx);
        }
    }

    fn go_to(&mut self, block: usize, cx: &mut Context<Self>) {
        let block = block.min(self.blocks.len().saturating_sub(1));
        let item_ix = if block == 0 { 0 } else { block + 1 };
        self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
        self.reached(block, false, cx);
        company::moved(self, cx);
    }

    fn scrolled(&mut self, range: Range<usize>, scrolled: bool, cx: &mut Context<Self>) {
        if !scrolled || self.blocks.is_empty() {
            return;
        }
        if self.controls && !self.settings && self.auto.is_none() {
            self.controls = false;
        }
        self.reached(range.start.saturating_sub(1), range.end > self.blocks.len() + 1, cx);
        company::moved(self, cx);
    }

    fn reached(&mut self, block: usize, end: bool, cx: &mut Context<Self>) {
        self.at = block.min(self.blocks.len().saturating_sub(1));
        self.done |= end;
        if self.is_guest() {
            return cx.notify();
        }
        if self.ahead.is_none() && self.at * 2 > self.blocks.len() {
            self.ahead = self.prepare_next(cx);
        }
        let progress = Progress {
            entry: self.entry().key(),
            label: self.entry().label(self.work.kind),
            position: (self.at + 1) as f64,
            total: self.blocks.len() as f64,
            done: end,
        };
        if let Err(error) = Core::get(cx).store.set_progress(&self.work, &progress) {
            log::error!("saving progress: {error}");
        }
        cx.notify();
    }

    fn prepare_next(&self, cx: &mut Context<Self>) -> Option<Task<()>> {
        let (core, work) = (Core::get(cx), self.work.clone());
        let entry = self.entries[neighbour(&self.entries, self.ix, true)?].clone();
        if downloads::text(&core, &work, &entry).is_some() {
            return None;
        }
        Some(cx.background_spawn(async move {
            if let Ok(blocks) = fetch_text(&core, &work, &entry).await {
                core.texts.keep(&work, &entry, blocks);
            }
        }))
    }

    fn scroll(&mut self, distance: Pixels, cx: &mut Context<Self>) {
        self.list.scroll_by(distance);
        self.passed(cx);
        company::moved(self, cx);
    }

    fn passed(&mut self, cx: &mut Context<Self>) {
        let top = self.list.logical_scroll_top().item_ix.saturating_sub(1);
        let end = self.list.is_scrolled_to_end() == Some(true);
        if top != self.at || end && !self.done {
            self.reached(top, end, cx);
        }
        cx.notify();
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if forward && self.list.is_scrolled_to_end() == Some(true) {
            return self.open_beside(true, window, cx);
        }
        let distance = window.viewport_size().height * 0.85;
        self.scroll(if forward { distance } else { -distance }, cx);
    }

    fn open_beside(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.company.is_peeking() {
            return;
        }
        if forward && self.list.is_scrolled_to_end() == Some(true) {
            self.reached(self.at, true, cx);
        }
        match neighbour(&self.entries, self.ix, forward) {
            Some(_) if self.is_guest() => company::ask(self, forward, cx),
            Some(ix) => {
                swap(
                    Route::Entry { work: self.work.clone(), entries: self.entries.clone(), ix, page: None },
                    window,
                    cx,
                );
            }
            None if forward => back(window, cx),
            None => {}
        }
    }

    fn pulled(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.touch_phase == TouchPhase::Started {
            self.pulled = px(0.);
            self.spent = false;
        }
        let at_end = !self.blocks.is_empty() && self.list.is_scrolled_to_end() == Some(true);
        self.pulled = if at_end { self.pulled - event.delta.pixel_delta(px(24.)).y } else { px(0.) };
        if self.pulled > PAST_END && !std::mem::replace(&mut self.spent, true) {
            self.open_beside(true, window, cx);
        }
    }

    fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        self.look = look;
        if let Err(error) = Core::get(cx).store.set_setting("novel.look", &json!(self.look).to_string()) {
            log::error!("saving how text looks: {error}");
        }
        self.list.remeasure();
        cx.notify();
    }

    fn resize(&mut self, by: i8, cx: &mut Context<Self>) {
        let size = self.look.size.saturating_add_signed(by).clamp(13, 34);
        self.set_look(Look { size, ..self.look.clone() }, cx);
    }

    fn toggle_auto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auto.take().is_some() {
            return cx.notify();
        }
        self.settings = false;
        self.controls = false;
        self.auto = Some(Instant::now());
        self.move_on(window, cx);
        cx.notify();
    }

    fn move_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, |novel, window, cx| {
            let Some(before) = novel.auto else { return };
            novel.auto = Some(Instant::now());
            if !novel.blocks.is_empty() && !novel.settings && !novel.company.is_peeking() {
                let pace = [14., 26., 42., 70.][novel.look.pace.min(3) as usize];
                novel.scroll(px(pace * before.elapsed().as_secs_f32().min(0.1)), cx);
                if novel.list.is_scrolled_to_end() == Some(true) {
                    novel.auto = None;
                    return;
                }
            }
            novel.move_on(window, cx);
        });
    }

    fn hide_soon(&mut self, cx: &mut Context<Self>) {
        self.hiding = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            this.update(cx, |novel, cx| {
                novel.controls = novel.settings;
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
        if self.blocks.is_empty() && !matches!(event.keystroke.key.as_str(), "n" | "p" | "f") {
            return;
        }
        match event.keystroke.key.as_str() {
            "space" if self.aloud.is_some() => aloud::toggle(),
            "space" | "pagedown" | "right" => self.step(true, window, cx),
            "pageup" | "left" => self.step(false, window, cx),
            "down" => self.scroll(px(90.), cx),
            "up" => self.scroll(px(-90.), cx),
            "home" => self.go_to(0, cx),
            "end" => self.go_to(self.blocks.len() - 1, cx),
            "n" => self.open_beside(true, window, cx),
            "p" => self.open_beside(false, window, cx),
            "f" => window.toggle_fullscreen(),
            "a" => self.toggle_auto(window, cx),
            "l" => self.listen(window, cx),
            "m" => self.mark_here(window, cx),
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
            "=" | "+" => self.resize(1, cx),
            "-" => self.resize(-1, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

pub async fn fetch_text(core: &Core, work: &Work, entry: &Entry) -> Result<Vec<Block>> {
    let link = work.link.as_ref().ok_or_else(|| anyhow::anyhow!("This novel has no source."))?;
    let extension = core.store.extension(&link.pkg)?;
    let params = json!({ "url": entry.url, "name": entry.name });
    let blocks: Vec<Block> = core.host.source(&extension, &link.source, "text", params).await?;
    ensure!(!blocks.is_empty(), "This chapter has no text.");
    Ok(blocks)
}

impl Render for Novel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let middle = || div().size_full().flex().items_center().justify_center().p(px(24.));
        let body = if let Some(error) = self.error.clone() {
            let again = button("again", "Try again", Some("refresh-cw"), Tone::Quiet, cx)
                .on_click(cx.listener(|novel, _, _, cx| novel.load(cx)));
            let note = notice(Pose::Worry, "This chapter did not load", error, cx);
            middle().child(note.child(again)).into_any_element()
        } else if self.loading {
            middle().child(loading("text-loading", cx)).into_any_element()
        } else {
            list(self.list.clone(), cx.processor(Self::row)).size_full().into_any_element()
        };
        let controls = self.controls || self.blocks.is_empty();
        let bars = controls.then(|| self.controls(window, cx));
        let company = (controls || self.company.is_peeking()).then(|| company::bar(self, window, cx)).flatten();
        let said = company::said(self, controls, window, cx);
        let settings = (controls && self.settings).then(|| self.settings(window, cx));
        let over = |color: Hsla, percent: u8| div().absolute().inset_0().bg(color.opacity(percent as f32 / 100.));
        let (dim, warm) = (self.look.dim, self.look.warm);
        div()
            .id("novel")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(company::key_up))
            .capture_action(cx.listener(|novel, _: &NextControl, _, cx| novel.show_controls(true, cx)))
            .capture_action(cx.listener(|novel, _: &PreviousControl, _, cx| novel.show_controls(true, cx)))
            .capture_key_down(cx.listener(|novel, _, window, cx| {
                if novel.controls && !novel.focus.is_focused(window) {
                    novel.show_controls(true, cx);
                }
            }))
            .on_action(cx.listener(|novel, _: &Search, window, cx| novel.find(window, cx)))
            .on_action(cx.listener(|novel, _: &Back, window, cx| company::step_back(novel, window, cx)))
            .relative()
            .size_full()
            .bg(if self.blocks.is_empty() { colors.bg } else { self.look.paper.colors(&colors).0 })
            .child(div().id("text").size_full().child(body).on_scroll(cx.listener(Self::pulled)).on_click(cx.listener(
                |novel, _, _, cx| {
                    let stopped = novel.auto.take().is_some();
                    novel.found = None;
                    novel.show_controls(stopped || !novel.controls, cx);
                },
            )))
            .when(warm > 0, |el| el.child(over(WARMTH, warm / 2)))
            .when(dim > 0, |el| el.child(over(black(), dim)))
            .when(!controls, |el| {
                let done = relative(self.fraction());
                el.child(div().absolute().left_0().bottom_0().h(px(2.)).w(done).bg(colors.accent))
            })
            .children(bars.into_iter().flatten())
            .children(company)
            .children(said)
            .children(settings)
    }
}
