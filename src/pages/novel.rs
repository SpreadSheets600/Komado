use crate::aloud::{self, Now};
use crate::app::{Route, back, swap};
use crate::art::{self, ArtKey, Fit, Origin};
use crate::assets;
use crate::core::Core;
use crate::downloads;
use crate::extensions::from_fastest;
use crate::mascot::Pose;
use crate::model::{Block, BlockKind, Entry, Progress, Work, neighbour};
use crate::pages::listen;
use crate::pages::reader::{PAST_END, bottom_bar, chapter_end, chapters_menu, top_bar};
use crate::pages::stay_awake;
use crate::theme::{Paper, READING, SANS, WARMTH, palette};
use crate::ui::*;
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    ops::Range,
    sync::{Arc, Once},
    time::Duration,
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

pub struct Novel {
    pub focus: FocusHandle,
    work: Work,
    entries: Arc<Vec<Entry>>,
    ix: usize,
    blocks: Vec<Block>,
    loading: bool,
    error: Option<String>,
    at: usize,
    look: Look,
    controls: bool,
    settings: bool,
    auto: Option<Task<()>>,
    hiding: Task<()>,
    list: ListState,
    pulled: Pixels,
    spent: bool,
    done: bool,
    ahead: Option<Task<()>>,
    aloud: Option<Now>,
    _closed: Subscription,
    _awake: Task<()>,
}

impl Novel {
    pub fn new(work: Work, entries: Arc<Vec<Entry>>, ix: usize, cx: &mut Context<Self>) -> Self {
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
        let mut novel = Self {
            focus: cx.focus_handle(),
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
            _closed: cx.on_release(|novel, cx| {
                if novel.done {
                    Core::get(cx).finished(&novel.work, &novel.entries, novel.ix);
                }
            }),
            _awake: stay_awake("Reading", cx),
        };
        novel.heard(cx);
        if novel.blocks.is_empty() && !novel.loading {
            novel.load(cx);
        }
        novel
    }

    pub fn is_heard(&self) -> bool {
        self.aloud.is_some()
    }

    pub fn heard(&mut self, cx: &mut Context<Self>) {
        let here = |now: &Now| now.work.key == self.work.key;
        let before = std::mem::replace(&mut self.aloud, aloud::now().filter(here));
        cx.notify();
        let Some(now) = &self.aloud else { return };
        let key = now.entries[now.ix].key();
        if key != self.entry().key() {
            let Some(ix) = self.entries.iter().position(|entry| entry.key() == key) else { return };
            self.ix = ix;
            self.done = false;
            self.ahead = None;
            self.blocks.clear();
            return self.load(cx);
        }
        let place = |now: &Now| now.place.as_ref().map(|(block, _)| *block);
        let Some(block) = place(now).filter(|block| *block < self.blocks.len()) else { return };
        if before.as_ref().and_then(place) != Some(block) {
            self.at = block;
            self.list.scroll_to_reveal_item(block + 1);
        }
    }

    fn listen(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.aloud.is_some() {
            return aloud::toggle();
        }
        self.auto = None;
        self.settings = false;
        listen::listen(self.work.clone(), self.entries.clone(), self.ix, self.at, window, cx);
    }

    fn entry(&self) -> &Entry {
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
        cx.spawn(async move |this, cx| {
            let ask = async |work: &Work, entry: &Entry| fetch_text(&core, work, entry).await;
            let found = from_fastest(&core, &work, &entry, ask).await;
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
        self.go_to(heard.unwrap_or(left).saturating_sub(1), cx);
        self.hide_soon(cx);
    }

    fn go_to(&mut self, block: usize, cx: &mut Context<Self>) {
        let block = block.min(self.blocks.len().saturating_sub(1));
        let item_ix = if block == 0 { 0 } else { block + 1 };
        self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
        self.reached(block, false, cx);
    }

    fn scrolled(&mut self, range: Range<usize>, scrolled: bool, cx: &mut Context<Self>) {
        if !scrolled || self.blocks.is_empty() {
            return;
        }
        if self.controls && !self.settings && self.auto.is_none() {
            self.controls = false;
        }
        self.reached(range.start.saturating_sub(1), range.end > self.blocks.len() + 1, cx);
    }

    fn reached(&mut self, block: usize, end: bool, cx: &mut Context<Self>) {
        self.at = block.min(self.blocks.len().saturating_sub(1));
        self.done |= end;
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
        if forward && self.list.is_scrolled_to_end() == Some(true) {
            self.reached(self.at, true, cx);
        }
        match neighbour(&self.entries, self.ix, forward) {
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

    fn toggle_auto(&mut self, cx: &mut Context<Self>) {
        if self.auto.take().is_some() {
            return cx.notify();
        }
        self.settings = false;
        self.controls = false;
        self.auto = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let moved = this.update(cx, |novel, cx| {
                    if novel.blocks.is_empty() || novel.settings {
                        return;
                    }
                    let pace = [14., 26., 42., 70.][novel.look.pace.min(3) as usize];
                    novel.scroll(px(pace * 0.016), cx);
                    if novel.list.is_scrolled_to_end() == Some(true) {
                        novel.auto = None;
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
        if !self.focus.is_focused(window) || event.keystroke.modifiers.modified() || self.blocks.is_empty() {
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
            "a" => self.toggle_auto(cx),
            "l" => self.listen(window, cx),
            "s" => {
                self.settings = !self.settings;
                self.show_controls(true, cx);
            }
            "=" | "+" => self.resize(1, cx),
            "-" => self.resize(-1, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (_, ink) = self.look.paper.colors(&palette(cx));
        let size = self.look.size as f32;
        let column = div().w_full().max_w(px(self.look.width as f32));
        let content = match ix {
            0 => self.name(column, cx),
            ix if ix <= self.blocks.len() => self.block(ix - 1, column, window, cx),
            _ => {
                let end = chapter_end(&self.work, &self.entries, self.ix, cx).on_click(cx.listener(
                    |novel, _, window, cx| {
                        cx.stop_propagation();
                        novel.open_beside(true, window, cx);
                    },
                ));
                column.flex().justify_center().pt(px(70.)).pb(safe_bottom(window)).child(end)
            }
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(if compact(window) { 22. } else { 40. }))
            .font_family(if self.look.sans { SANS } else { READING })
            .text_size(px(size))
            .line_height(px(size * self.look.leading as f32 / 100.))
            .text_color(ink)
            .child(content)
            .into_any_element()
    }

    fn name(&self, column: Div, cx: &App) -> Div {
        let (_, ink) = self.look.paper.colors(&palette(cx));
        let entry = self.entry();
        let size = self.look.size as f32 * 1.75;
        let name = if entry.name.is_empty() { entry.label(self.work.kind) } else { entry.name.clone() };
        column
            .flex()
            .flex_col()
            .gap(px(10.))
            .pt(px(116.))
            .pb(px(self.look.size as f32 * 1.6))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(ink.opacity(0.6))
                    .child(self.work.title.clone()),
            )
            .child(div().text_size(px(size)).line_height(px(size * 1.25)).font_weight(FontWeight::BOLD).child(name))
            .child(div().mt(px(12.)).w(px(44.)).h(px(4.)).bg(ink.opacity(0.35)))
    }

    fn block(&self, ix: usize, column: Div, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (_, ink) = self.look.paper.colors(&palette(cx));
        let size = self.look.size as f32;
        let block = &self.blocks[ix];
        let column = column.pb(px(size));
        let place = self.aloud.as_ref().and_then(|now| now.place.as_ref());
        let mark = palette(cx).accent.opacity(0.3);
        let said = place.filter(|(at, _)| *at == ix).map(|(_, range)| (range.clone(), mark));
        match block.kind {
            BlockKind::Text => column.child(styled(block, said)),
            BlockKind::Heading => {
                let large = size * 1.3;
                let text = styled(block, said);
                column
                    .pt(px(size))
                    .text_size(px(large))
                    .line_height(px(large * 1.35))
                    .font_weight(FontWeight::BOLD)
                    .child(text)
            }
            BlockKind::Quote => {
                let bar = div().flex_none().w(px(4.)).bg(ink.opacity(0.3));
                let text = div().flex_1().min_w_0().text_color(ink.opacity(0.8)).child(styled(block, said));
                column.flex().gap(px(16.)).child(bar).child(text)
            }
            BlockKind::Break => {
                let square = || div().size(px(6.)).bg(ink.opacity(0.5));
                column.flex().justify_center().gap(px(14.)).py(px(size)).children([square(), square(), square()])
            }
            BlockKind::Image => {
                let Some(key) = self.picture(block) else { return column };
                match art::art(&key, window, cx) {
                    Some(Ok(art)) => {
                        let shape = art.height as f32 / art.width as f32;
                        let room = window.viewport_size().width.min(px(self.look.width as f32)) - px(44.);
                        let width = room.min(px(art.width as f32));
                        column.flex().justify_center().child(div().w(width).h(width * shape).child(picture(
                            Some(&key),
                            RADIUS,
                            ink.opacity(0.08),
                            window,
                            cx,
                        )))
                    }
                    Some(Err(_)) => {
                        column.text_size(px(14.)).text_color(ink.opacity(0.6)).child("A picture did not load.")
                    }
                    None => column.child(div().w_full().h(px(280.)).rounded(RADIUS).bg(ink.opacity(0.08))),
                }
            }
        }
    }

    fn picture(&self, block: &Block) -> Option<ArtKey> {
        let url = block.url.as_ref()?;
        let origin = if url.starts_with("http") {
            let link = self.work.link.as_ref()?;
            let page = json!({ "index": 0, "url": "", "imageUrl": url });
            Origin::Source { pkg: link.pkg.clone().into(), source: link.source.clone().into(), page, cover: false }
        } else {
            Origin::File(std::path::PathBuf::from(url).into())
        };
        Some(ArtKey { origin, fit: Fit::Page })
    }

    fn settings(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = &self.look;
        let colors = palette(cx);
        let levels = [(0, "Off"), (15, "A little"), (35, "Some"), (55, "A lot")];
        let smaller = filled_icon_button("smaller", "minus", "Smaller letters", colors.raised, cx)
            .on_click(cx.listener(|novel, _, _, cx| novel.resize(-1, cx)));
        let larger = filled_icon_button("larger", "plus", "Larger letters", colors.raised, cx)
            .on_click(cx.listener(|novel, _, _, cx| novel.resize(1, cx)));
        popover("novel-settings", window, cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_1().text_size(px(13.)).text_color(colors.muted).child("Size of the letters"))
                    .child(smaller)
                    .child(
                        div().w(px(30.)).text_center().font_weight(FontWeight::SEMIBOLD).child(look.size.to_string()),
                    )
                    .child(larger),
            )
            .child(choices(
                "Paper",
                &[(Paper::App, "The app's"), (Paper::Black, "Black"), (Paper::Sepia, "Sepia"), (Paper::White, "White")],
                look.paper,
                cx,
                cx.listener(|novel, paper, _, cx| novel.set_look(Look { paper: *paper, ..novel.look.clone() }, cx)),
            ))
            .child(choices(
                "Letters",
                &[(false, "Book"), (true, "Plain")],
                look.sans,
                cx,
                cx.listener(|novel, sans, _, cx| novel.set_look(Look { sans: *sans, ..novel.look.clone() }, cx)),
            ))
            .child(choices(
                "Space between lines",
                &[(140, "Small"), (165, "Medium"), (190, "Large"), (220, "Double")],
                look.leading,
                cx,
                cx.listener(|novel, leading, _, cx| {
                    novel.set_look(Look { leading: *leading, ..novel.look.clone() }, cx)
                }),
            ))
            .when(!compact(window), |el| {
                el.child(choices(
                    "Width",
                    &[(540, "Narrow"), (680, "Medium"), (860, "Wide"), (1200, "Widest")],
                    look.width,
                    cx,
                    cx.listener(|novel, width, _, cx| novel.set_look(Look { width: *width, ..novel.look.clone() }, cx)),
                ))
            })
            .child(choices(
                "Moving on by itself",
                &[(0, "Slow"), (1, "Normal"), (2, "Fast"), (3, "Faster")],
                look.pace,
                cx,
                cx.listener(|novel, pace, _, cx| novel.set_look(Look { pace: *pace, ..novel.look.clone() }, cx)),
            ))
            .child(choices(
                "Darker",
                &levels,
                look.dim,
                cx,
                cx.listener(|novel, dim, _, cx| novel.set_look(Look { dim: *dim, ..novel.look.clone() }, cx)),
            ))
            .child(choices(
                "Warmer",
                &levels,
                look.warm,
                cx,
                cx.listener(|novel, warm, _, cx| novel.set_look(Look { warm: *warm, ..novel.look.clone() }, cx)),
            ))
    }

    fn fraction(&self) -> f32 {
        if self.done { 1. } else { self.at as f32 / self.blocks.len().max(1) as f32 }
    }

    fn controls(&self, window: &mut Window, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let colors = palette(cx);
        let count = self.blocks.len();
        let novel = cx.weak_entity();
        let track = slider("place", "Place in the chapter", self.fraction(), cx, move |to, _, cx| {
            novel
                .update(cx, |novel, cx| {
                    novel.go_to((to * count.saturating_sub(1) as f32).round() as usize, cx);
                    novel.hide_soon(cx);
                })
                .ok();
        });
        let beside = |id: &'static str, name: &'static str, label: &'static str, forward: bool| {
            icon_button(id, name, label, cx)
                .on_click(cx.listener(move |novel, _, window, cx| novel.open_beside(forward, window, cx)))
        };
        let top = top_bar(&self.work, self.entry(), window, cx).child(
            icon_button("chapters", "list", "Chapters", cx).on_click(cx.listener(
                |novel, event: &ClickEvent, window, cx| {
                    chapters_menu(&novel.work, &novel.entries, novel.ix, event.position(), window, cx)
                },
            )),
        );
        let ground = if self.settings { colors.text.opacity(0.14) } else { transparent_black() };
        let ears = icon_button("listen", "headphones", "Read aloud", cx)
            .on_click(cx.listener(|novel, _, window, cx| novel.listen(window, cx)));
        let row = [
            beside("previous", "skip-back", "Previous chapter", false),
            track.flex_1().mx(px(8.)),
            div()
                .id("percent")
                .flex_none()
                .min_w(px(44.))
                .text_center()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(format!("{:.0}%", self.fraction() * 100.)),
            beside("following", "skip-forward", "Next chapter", true),
            ears,
            icon_button("auto", "arrow-down", "Move on by itself", cx)
                .on_click(cx.listener(|novel, _, _, cx| novel.toggle_auto(cx))),
            filled_icon_button("look", "type", "How the text looks", ground, cx).aria_expanded(self.settings).on_click(
                cx.listener(|novel, _, _, cx| {
                    novel.settings = !novel.settings;
                    novel.show_controls(true, cx);
                }),
            ),
        ];
        let row = match &self.aloud {
            Some(now) => div().children(listen::controls(now.paused, now.sleep, cx)),
            None => div().children(row),
        };
        [appear(top, "novel-top"), appear(bottom_bar(row, window, cx), "novel-bottom")]
    }
}

fn styled(block: &Block, said: Option<(Range<usize>, Hsla)>) -> StyledText {
    let mut text = String::new();
    let mut marks = Vec::new();
    for run in &block.runs {
        let start = text.len();
        text.push_str(&run.text);
        if run.bold || run.italic {
            let style = HighlightStyle {
                font_weight: run.bold.then_some(FontWeight::BOLD),
                font_style: run.italic.then_some(FontStyle::Italic),
                ..Default::default()
            };
            marks.push((start..text.len(), style));
        }
    }
    let said = said.filter(|(range, _)| text.get(range.clone()).is_some()).map(|(range, color)| {
        let end = range.start + text[range.clone()].trim_end().len();
        (range.start..end, HighlightStyle { background_color: Some(color), ..Default::default() })
    });
    StyledText::new(text).with_highlights(combine_highlights(marks, said))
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
        let settings = (controls && self.settings).then(|| self.settings(window, cx));
        let over = |color: Hsla, percent: u8| div().absolute().inset_0().bg(color.opacity(percent as f32 / 100.));
        let (dim, warm) = (self.look.dim, self.look.warm);
        div()
            .id("novel")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .relative()
            .size_full()
            .bg(if self.blocks.is_empty() { colors.bg } else { self.look.paper.colors(&colors).0 })
            .child(div().id("text").size_full().child(body).on_scroll(cx.listener(Self::pulled)).on_click(cx.listener(
                |novel, _, _, cx| {
                    let stopped = novel.auto.take().is_some();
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
            .children(settings)
    }
}
