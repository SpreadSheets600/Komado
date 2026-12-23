use crate::app::{Route, back, swap};
use crate::art::{self, Art, ArtKey, Fit, Origin};
use crate::core::Core;
use crate::downloads;
use crate::extensions::from_any;
use crate::model::{Entry, Progress, Work, neighbour};
use crate::theme::palette;
use crate::ui::*;
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

/// Pages fetched ahead of the one being read.
const AHEAD: usize = 4;
/// Pages this much taller than wide belong to a strip.
const STRIP_RATIO: f32 = 2.2;

pub struct Reader {
    pub focus: FocusHandle,
    work: Work,
    entries: Arc<Vec<Entry>>,
    ix: usize,
    pages: Vec<ArtKey>,
    loading: bool,
    error: Option<String>,
    at: usize,
    strip: bool,
    /// Nobody chose a layout for this title, so its first page may.
    undecided: bool,
    right_to_left: bool,
    controls: bool,
    hiding: Task<()>,
    list: ListState,
    /// The end was reached.
    done: bool,
    _closed: Subscription,
}

impl Reader {
    pub fn new(work: Work, entries: Arc<Vec<Entry>>, ix: usize, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = &Core::get(cx).store;
        let chosen =
            store.setting(&layout_key(&work)).or_else(|| store.setting("reader.layout")).filter(|c| !c.is_empty());
        let list = ListState::new(0, ListAlignment::Top, px(1600.));
        list.set_scroll_handler({
            let reader = cx.weak_entity();
            move |event, _, cx| {
                let (range, scrolled) = (event.visible_range.clone(), event.is_scrolled);
                // Deferred: jumping to a page scrolls the list from inside an update.
                let reader = reader.clone();
                cx.defer(move |cx| {
                    reader.update(cx, |reader, cx| reader.scrolled(range, scrolled, cx)).ok();
                });
            }
        });
        let mut reader = Self {
            focus: cx.focus_handle(),
            strip: chosen.as_deref() == Some("strip"),
            undecided: chosen.is_none(),
            right_to_left: store.setting("reader.direction").as_deref() != Some("ltr"),
            work,
            entries,
            ix,
            pages: Vec::new(),
            loading: false,
            error: None,
            at: 0,
            controls: true,
            hiding: Task::ready(()),
            list,
            done: false,
            _closed: cx.on_release(|reader, cx| {
                if reader.done {
                    downloads::finished(Core::get(cx), reader.work.clone(), reader.entries.clone(), reader.ix);
                }
            }),
        };
        reader.load(cx);
        reader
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
        if let Some(pages) = downloads::pages(&core, &work, &entry) {
            self.loading = false;
            let page = |path: std::path::PathBuf| ArtKey { origin: Origin::File(path.into()), fit: Fit::Page };
            return self.show(pages.into_iter().map(page).collect(), cx);
        }
        cx.spawn(async move |this, cx| {
            let ask = async |work: &Work, entry: &Entry| fetch_pages(&core, work, entry).await;
            let found = from_any(&core, &work, &entry, ask).await;
            this.update(cx, |reader, cx| {
                reader.loading = false;
                match found {
                    Ok(pages) => reader.show(pages, cx),
                    Err(error) => reader.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show(&mut self, pages: Vec<ArtKey>, cx: &mut Context<Self>) {
        let progress = Core::get(cx).store.progress(&self.work.key).unwrap_or_default();
        let left = progress.get(&self.entry().key()).filter(|p| !p.done).map_or(0, |p| p.position as usize);
        self.pages = pages;
        self.list.reset(self.pages.len() + 1);
        self.turn_to(left.saturating_sub(1), cx);
        self.hide_soon(cx);
    }

    fn turn_to(&mut self, page: usize, cx: &mut Context<Self>) {
        let page = page.min(self.pages.len().saturating_sub(1));
        self.list.scroll_to(ListOffset { item_ix: page, offset_in_item: px(0.) });
        self.reached(page, !self.strip && page + 1 == self.pages.len(), cx);
    }

    fn scrolled(&mut self, range: std::ops::Range<usize>, scrolled: bool, cx: &mut Context<Self>) {
        if !self.strip || !scrolled || self.pages.is_empty() {
            return;
        }
        // The end of the chapter is the item after its last page.
        let end = range.end > self.pages.len();
        let page = if end { self.pages.len() - 1 } else { range.start.min(self.pages.len() - 1) };
        if self.controls {
            self.controls = false;
        }
        self.reached(page, end, cx);
    }

    fn reached(&mut self, page: usize, end: bool, cx: &mut Context<Self>) {
        self.at = page;
        self.done |= end;
        for key in self.pages.iter().skip(page).take(AHEAD) {
            art::preload(key, cx);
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

    /// Forward or back through the chapter, and into the one beside it.
    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.strip {
            let distance = window.viewport_size().height * 0.85;
            self.list.scroll_by(if forward { distance } else { -distance });
            let page = self.list.logical_scroll_top().item_ix.min(self.pages.len() - 1);
            self.reached(page, self.list.is_scrolled_to_end() == Some(true), cx);
        } else if forward && self.at + 1 >= self.pages.len() {
            self.open_beside(true, window, cx);
        } else if forward {
            self.turn_to(self.at + 1, cx);
        } else if self.at == 0 {
            self.open_beside(false, window, cx);
        } else {
            self.turn_to(self.at - 1, cx);
        }
    }

    fn open_beside(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = neighbour(&self.entries, self.ix, forward) {
            swap(Route::Entry { work: self.work.clone(), entries: self.entries.clone(), ix }, window, cx);
        } else if forward {
            back(window, cx);
        }
    }

    fn set_strip(&mut self, strip: bool, cx: &mut Context<Self>) {
        self.strip = strip;
        self.undecided = false;
        let layout = if strip { "strip" } else { "pages" };
        Core::get(cx).store.set_setting(&layout_key(&self.work), layout).ok();
        self.turn_to(self.at, cx);
    }

    fn hide_soon(&mut self, cx: &mut Context<Self>) {
        self.hiding = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            this.update(cx, |reader, cx| {
                reader.controls = false;
                cx.notify();
            })
            .ok();
        });
    }

    fn show_controls(&mut self, on: bool, cx: &mut Context<Self>) {
        self.controls = on;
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
        let forward_is_left = self.right_to_left && !self.strip;
        match event.keystroke.key.as_str() {
            "left" => self.step(forward_is_left, window, cx),
            "right" => self.step(!forward_is_left, window, cx),
            "space" | "down" | "pagedown" => self.step(true, window, cx),
            "up" | "pageup" => self.step(false, window, cx),
            "home" => self.turn_to(0, cx),
            "end" => self.turn_to(self.pages.len() - 1, cx),
            "n" => self.open_beside(true, window, cx),
            "p" => self.open_beside(false, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn tapped(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let side = event.position().x / window.viewport_size().width;
        if self.strip || self.pages.is_empty() || (0.33..0.67).contains(&side) {
            return self.show_controls(!self.controls, cx);
        }
        self.step((side < 0.5) == self.right_to_left, window, cx);
    }

    // Drawing

    /// A page at the given width, or what stands in for it.
    fn page(&mut self, ix: usize, width: Pixels, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let key = self.pages[ix].clone();
        let blank = div().w(width).h(width * 1.45).flex().items_center().justify_center().bg(colors.surface);
        match art::art(&key, window, cx) {
            Some(Ok(art)) => {
                if ix == self.at && self.undecided {
                    self.undecided = false;
                    self.strip = art.height as f32 > art.width as f32 * STRIP_RATIO;
                    window.request_animation_frame();
                }
                stack(&art, width)
            }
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

    fn strip_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let width = window.viewport_size().width.min(px(860.));
        let row = div().w_full().flex().justify_center();
        if ix < self.pages.len() {
            return row.child(self.page(ix, width, window, cx)).into_any_element();
        }
        let next = neighbour(&self.entries, self.ix, true);
        let label = match next {
            Some(next) => format!("Next: {}", self.entries[next].label(self.work.kind).to_lowercase()),
            None => "Back to the series".into(),
        };
        row.py(px(90.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(18.))
                    .child(heading(format!("End of {}", self.entry().label(self.work.kind).to_lowercase()), cx))
                    .child(button("next", label, None, Tone::Primary, cx).on_click(cx.listener(
                        |reader, _, window, cx| {
                            cx.stop_propagation();
                            reader.open_beside(true, window, cx);
                        },
                    ))),
            )
            .into_any_element()
    }

    fn spread(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let room = window.viewport_size();
        // Fitted to the window once its shape is known.
        let shape = match art::art(&self.pages[self.at], window, cx) {
            Some(Ok(art)) => art.width as f32 / art.height as f32,
            _ => 0.69,
        };
        let width = room.width.min(room.height * shape);
        let page = self.page(self.at, width, window, cx);
        div().size_full().flex().items_center().justify_center().child(page).into_any_element()
    }

    fn controls(&self, window: &mut Window, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let colors = palette(cx);
        let safe = window.insets().safe_area;
        let side = if compact(window) { px(10.) } else { px(28.) };
        let count = self.pages.len();
        let backwards = self.right_to_left && !self.strip;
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
        let (layout, layout_label) =
            if self.strip { ("columns-2", "Read page by page") } else { ("scroll-text", "Read as one long strip") };
        let top = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .occlude()
            .pt(safe.top + px(12.))
            .pb(px(30.))
            .px(side)
            .bg(linear_gradient(180., linear_color_stop(colors.bg, 0.35), linear_color_stop(colors.bg.opacity(0.), 1.)))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(icon_button("back", "arrow-left", "Back", cx).on_click(|_, window, cx| back(window, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(self.work.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .truncate()
                            .text_color(colors.muted)
                            .child(self.entry().label(self.work.kind)),
                    ),
            )
            .when(!self.strip, |el| {
                let label = if self.right_to_left { "Right to left" } else { "Left to right" };
                el.child(chip("direction", label, false, cx).on_click(cx.listener(|reader, _, _, cx| {
                    reader.right_to_left = !reader.right_to_left;
                    let value = if reader.right_to_left { "rtl" } else { "ltr" };
                    Core::get(cx).store.set_setting("reader.direction", value).ok();
                    cx.notify();
                })))
            })
            .child(
                icon_button("layout", layout, layout_label, cx)
                    .on_click(cx.listener(|reader, _, _, cx| reader.set_strip(!reader.strip, cx))),
            );
        let bottom = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .occlude()
            .pt(px(34.))
            .pb(safe.bottom + px(14.))
            .px(side)
            .bg(linear_gradient(0., linear_color_stop(colors.bg, 0.45), linear_color_stop(colors.bg.opacity(0.), 1.)))
            .flex()
            .justify_center()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .w_full()
                    .max_w(px(860.))
                    .child(beside("previous", "skip-back", "Previous chapter", false))
                    .child(track.flex_1())
                    .child(
                        div()
                            .flex_none()
                            .min_w(px(58.))
                            .text_center()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .when(count > 0, |el| el.child(format!("{} / {count}", self.at + 1))),
                    )
                    .child(beside("following", "skip-forward", "Next chapter", true)),
            );
        let enter = |el: Div, id: &'static str| {
            el.with_animation(id, Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()), |el, t| {
                el.opacity(t)
            })
            .into_any_element()
        };
        [enter(top, "reader-top"), enter(bottom, "reader-bottom")]
    }
}

fn layout_key(work: &Work) -> String {
    format!("reader.layout:{}", work.key)
}

/// A page drawn from its slices, with no seams between them.
fn stack(art: &Art, width: Pixels) -> Div {
    let scale = width / px(art.width as f32);
    div().flex().flex_col().w(width).h(px(art.height as f32 * scale)).children(art.slices.iter().map(|slice| {
        img(slice.clone()).w(width).h(px(slice.size(0).height.0 as f32 * scale)).object_fit(ObjectFit::Fill)
    }))
}

async fn fetch_pages(core: &Core, work: &Work, entry: &Entry) -> Result<Vec<ArtKey>> {
    let link = work.link.as_ref().ok_or_else(|| anyhow::anyhow!("This series has no source."))?;
    let extension = core.store.extension(&link.pkg)?;
    let params = json!({ "url": entry.url, "name": entry.name });
    let pages: Vec<Value> = core.host.source(&extension, &link.source, "pages", params).await?;
    ensure!(!pages.is_empty(), "This chapter has no pages.");
    let (pkg, source) = (SharedString::from(link.pkg.clone()), SharedString::from(link.source.clone()));
    let origin = |page| Origin::Source { pkg: pkg.clone(), source: source.clone(), page, cover: false };
    Ok(pages.into_iter().map(|page| ArtKey { origin: origin(page), fit: Fit::Page }).collect())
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
                .child(notice("triangle-alert", "This chapter did not load", error, cx).child(again))
                .into_any_element()
        } else if self.loading {
            let waiting = loading("pages-loading", cx);
            div().size_full().flex().items_center().justify_center().child(waiting).into_any_element()
        } else if self.strip {
            list(self.list.clone(), cx.processor(Self::strip_row)).size_full().into_any_element()
        } else {
            self.spread(window, cx)
        };
        // Always there when there is nothing to read, so there is a way out.
        let controls = self.controls || self.pages.is_empty();
        let bars = controls.then(|| self.controls(window, cx));
        let fraction = (self.at + 1) as f32 / self.pages.len().max(1) as f32;
        div()
            .id("reader")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .relative()
            .size_full()
            .bg(colors.bg)
            .child(div().id("pages").size_full().child(body).on_click(cx.listener(Self::tapped)))
            .when(!controls, |el| {
                el.child(div().absolute().left_0().bottom_0().h(px(2.)).w(relative(fraction)).bg(colors.accent))
            })
            .children(bars.into_iter().flatten())
    }
}
