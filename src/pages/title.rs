use crate::anilist::{self, Details};
use crate::app::{Route, Tab, back, go};
use crate::art::{self, ArtKey, Fit};
use crate::core::Core;
use crate::extensions::{Installed, Item, Items, Source, find, sources};
use crate::input::{FieldEvent, TextField};
use crate::model::{Entry, Kind, Link, Progress, Work, resume_index, story_order};
use crate::pages::{
    browse::field,
    home::{save_button, works},
};
use crate::store::now;
use crate::theme::{DISPLAY, palette};
use crate::ui::*;
use anyhow::Result;
use futures::stream::{FuturesUnordered, StreamExt};
use gpui::{prelude::*, *};
use serde::Deserialize;
use serde_json::json;
use std::{collections::HashMap, sync::Arc};

const DETAILS_FRESH: i64 = 6 * 3600;
/// Enough to find a title without asking every site someone has installed.
const MAX_SOURCES: usize = 12;

enum Stage {
    /// Looking for the title in the installed sources.
    Looking,
    Loading,
    Ready,
    NoSources,
    NotFound,
    Failed(String),
}

/// What the lower half of the page shows.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Entries,
    Related,
}

pub struct TitlePage {
    work: Work,
    details: Details,
    saved: bool,
    stage: Stage,
    entries: Arc<Vec<Entry>>,
    /// Entry indices in the order shown.
    order: Vec<usize>,
    newest_first: bool,
    progress: HashMap<String, Progress>,
    resume: bool,
    whole_blurb: bool,
    part: Part,
    picker: Option<Picker>,
    field: Entity<TextField>,
    list: ListState,
    shelves: [ScrollHandle; 2],
    work_task: Task<()>,
    window: AnyWindowHandle,
    _typed: Subscription,
}

/// Choosing where the episodes or chapters come from.
struct Picker {
    source: (Installed, Source),
    found: Vec<Item>,
    loading: bool,
    error: Option<String>,
    search: Task<()>,
}

impl TitlePage {
    pub fn new(mut work: Work, resume: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let core = Core::get(cx);
        if work.link.is_none() {
            work.link = core.store.work(&work.key).ok().flatten().and_then(|saved| saved.link);
        }
        let field = cx.new(|cx| TextField::new("Search this source", cx));
        let typed = cx.subscribe(&field, |page, _, event, cx| {
            if matches!(event, FieldEvent::Submitted) {
                page.search_source(cx);
            }
        });
        let mut page = Self {
            newest_first: work.kind == Kind::Manga,
            work,
            details: Details::default(),
            saved: false,
            stage: Stage::Looking,
            entries: Arc::default(),
            order: Vec::new(),
            progress: HashMap::new(),
            resume,
            whole_blurb: false,
            part: Part::Entries,
            picker: None,
            field,
            list: ListState::new(3, ListAlignment::Top, px(600.)),
            shelves: Default::default(),
            work_task: Task::ready(()),
            window: window.window_handle(),
            _typed: typed,
        };
        page.refresh(cx);
        page.load_details(cx);
        page.connect(cx);
        page
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        self.progress = store.progress(&self.work.key).unwrap_or_default();
        self.saved = store.in_library(&self.work.key).unwrap_or_default();
        // Someone may have gone to install a source and come back.
        if matches!(self.stage, Stage::NoSources) && !sources(&Core::get(cx), self.work.kind).is_empty() {
            self.connect(cx);
        }
        cx.notify();
    }

    pub fn seed(&self) -> Option<Hsla> {
        tint(&self.work)
    }

    fn load_details(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let Some(id) = self.work.anilist else {
            return self.load_source_details(cx);
        };
        let key = format!("details:{id}");
        if let Some((details, age)) = core.store.cached::<Details>(&key) {
            self.show_details(details, cx);
            if age < DETAILS_FRESH {
                return;
            }
        }
        cx.spawn(async move |this, cx| {
            let found = blocking::unblock(move || {
                let found = anilist::details(&core, id)?;
                core.store.cache(&key, &found)?;
                anyhow::Ok(found)
            })
            .await;
            this.update(cx, |page, cx| match found {
                Ok(details) => page.show_details(details, cx),
                Err(error) if page.work.title.is_empty() => {
                    page.stage = Stage::Failed(error.to_string());
                    cx.notify();
                }
                Err(error) => log::warn!("details of {id}: {error}"),
            })
            .ok();
        })
        .detach();
    }

    fn show_details(&mut self, mut details: Details, cx: &mut Context<Self>) {
        let was_unknown = self.work.title.is_empty();
        if let Some(work) = details.work.take() {
            self.work = Work { link: self.work.link.take(), ..work };
        }
        self.details = details;
        if self.saved {
            Core::get(cx).store.save_work(&self.work).ok();
        }
        if was_unknown {
            self.newest_first = self.work.kind == Kind::Manga;
            self.connect(cx);
        }
        cx.notify();
    }

    /// Titles opened from a source have only what that source says about them.
    fn load_source_details(&mut self, cx: &mut Context<Self>) {
        #[derive(Deserialize)]
        struct Found {
            cover: Option<String>,
            background: Option<String>,
            description: Option<String>,
            author: Option<String>,
            #[serde(default)]
            genres: Vec<String>,
        }
        let core = Core::get(cx);
        let Some(link) = self.work.link.clone() else { return };
        cx.spawn(async move |this, cx| {
            let found: Result<Found> = async {
                let extension = core.store.extension(&link.pkg)?;
                let params = json!({ "url": link.url, "title": link.title });
                core.host.source(&extension, &link.source, "details", params).await
            }
            .await;
            this.update(cx, |page, cx| {
                let found = match found {
                    Ok(found) => found,
                    Err(error) => return log::warn!("details of {}: {error}", page.work.title),
                };
                let work = &mut page.work;
                work.cover = found.cover.or(work.cover.take());
                work.banner = found.background;
                work.blurb = found.description.as_deref().map(anilist::plain_text);
                work.genres = found.genres;
                work.credit = found.author;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Finds the title in a source if it has none, then lists its episodes or chapters.
    fn connect(&mut self, cx: &mut Context<Self>) {
        if self.work.title.is_empty() {
            return;
        }
        let core = Core::get(cx);
        if self.work.link.as_ref().is_some_and(|link| core.store.extension(&link.pkg).is_ok()) {
            return self.load_entries(cx);
        }
        let mut sources = sources(&core, self.work.kind);
        sources.truncate(MAX_SOURCES);
        if sources.is_empty() {
            self.stage = Stage::NoSources;
            return cx.notify();
        }
        self.stage = Stage::Looking;
        cx.notify();
        let work = self.work.clone();
        self.work_task = cx.spawn(async move |this, cx| {
            let found = best_match(&core, &work, &sources).await;
            this.update(cx, |page, cx| match found {
                Ok(Some(link)) => page.choose(link, cx),
                Ok(None) => {
                    page.stage = Stage::NotFound;
                    cx.notify();
                }
                Err(error) => {
                    page.stage = Stage::Failed(error.to_string());
                    cx.notify();
                }
            })
            .ok();
        });
    }

    fn choose(&mut self, link: Link, cx: &mut Context<Self>) {
        self.work.link = Some(link);
        if let Err(error) = Core::get(cx).store.save_work(&self.work) {
            log::error!("saving {}: {error}", self.work.title);
        }
        self.picker = None;
        self.load_entries(cx);
    }

    fn load_entries(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.work.link.clone() else { return };
        let (core, kind) = (Core::get(cx), self.work.kind);
        self.stage = Stage::Loading;
        cx.notify();
        self.work_task = cx.spawn(async move |this, cx| {
            let found = fetch_entries(&core, kind, &link).await;
            this.update(cx, |page, cx| match found {
                Ok(entries) => page.show_entries(entries, cx),
                Err(error) => {
                    page.stage = Stage::Failed(error.to_string());
                    cx.notify();
                }
            })
            .ok();
        });
    }

    fn show_entries(&mut self, entries: Vec<Entry>, cx: &mut Context<Self>) {
        self.entries = Arc::new(entries);
        self.stage = Stage::Ready;
        self.sort();
        cx.notify();
        if std::mem::take(&mut self.resume) && !self.entries.is_empty() {
            let ix = self.next_up();
            let route = self.route(ix);
            cx.defer({
                let window = self.window;
                move |cx| {
                    window.update(cx, |_, window, cx| go(route, window, cx)).ok();
                }
            });
        }
    }

    fn sort(&mut self) {
        self.order = if self.part == Part::Entries { story_order(&self.entries) } else { Vec::new() };
        if self.newest_first {
            self.order.reverse();
        }
        let shown = self.list.item_count() - 3;
        self.list.splice(2..2 + shown, self.order.len());
    }

    fn next_up(&self) -> usize {
        resume_index(&self.entries, |key| self.progress.get(key).cloned())
    }

    fn route(&self, ix: usize) -> Route {
        Route::Entry { work: self.work.clone(), entries: self.entries.clone(), ix }
    }

    fn toggle_saved(&mut self, cx: &mut Context<Self>) {
        match Core::get(cx).store.set_in_library(&self.work, !self.saved) {
            Ok(()) => self.saved = !self.saved,
            Err(error) => log::error!("saving {}: {error}", self.work.title),
        }
        cx.notify();
    }

    fn toggle_done(&mut self, ix: usize, cx: &mut Context<Self>) {
        let entry = &self.entries[ix];
        let done = self.progress.get(&entry.key()).is_some_and(|p| p.done);
        let progress =
            Progress { entry: entry.key(), label: entry.label(self.work.kind), done: !done, ..Default::default() };
        if let Err(error) = Core::get(cx).store.set_progress(&self.work, &progress) {
            log::error!("saving progress: {error}");
        }
        self.refresh(cx);
    }

    // The source picker

    fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            return cx.notify();
        }
        let all = sources(&Core::get(cx), self.work.kind);
        let current = self.work.link.as_ref().map(|link| link.source.as_str());
        let Some(source) = all.iter().find(|(_, s)| Some(s.id.as_str()) == current).or(all.first()).cloned() else {
            return go(Route::Tab(Tab::Extensions), window, cx);
        };
        let title = self.work.title.clone();
        self.field.update(cx, |field, cx| field.set_text(title, window, cx));
        self.pick_from(source, cx);
    }

    fn pick_from(&mut self, source: (Installed, Source), cx: &mut Context<Self>) {
        self.picker = Some(Picker { source, found: Vec::new(), loading: false, error: None, search: Task::ready(()) });
        self.search_source(cx);
    }

    fn search_source(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let text = self.field.read(cx).text().trim().to_owned();
        let Some(picker) = &mut self.picker else { return };
        picker.loading = true;
        picker.error = None;
        let (extension, source) = picker.source.clone();
        picker.search = cx.spawn(async move |this, cx| {
            let found: Result<Items> =
                core.host.source(&extension, &source.id, "search", json!({ "query": text })).await;
            this.update(cx, |page, cx| {
                let Some(picker) = &mut page.picker else { return };
                picker.loading = false;
                match found {
                    Ok(found) => picker.found = found.items,
                    Err(error) => picker.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn picker(&self, picker: &Picker, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (extension, source) = &picker.source;
        let choices = sources(&Core::get(cx), self.work.kind);
        let chips: Vec<_> = choices
            .into_iter()
            .enumerate()
            .map(|(ix, choice)| {
                chip(("pick", ix), choice.1.name.clone(), choice.1.id == source.id, cx)
                    .on_click(cx.listener(move |page, _, _, cx| page.pick_from(choice.clone(), cx)))
            })
            .collect();
        let found: Vec<_> = picker
            .found
            .iter()
            .take(24)
            .enumerate()
            .map(|(ix, item)| {
                let link = extension.link(source, item);
                card(("match", ix), &extension.work(source, item), Some(String::new()), px(112.), window, cx)
                    .on_click(cx.listener(move |page, _, _, cx| page.choose(link.clone(), cx)))
            })
            .collect();
        let empty = found.is_empty();
        panel(cx)
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().flex().flex_wrap().gap(px(8.)).children(chips))
            .child(div().max_w(px(520.)).child(field("search", &self.field, cx)))
            .child(if let Some(error) = &picker.error {
                div().text_color(colors.muted).child(error.clone()).into_any_element()
            } else if picker.loading {
                loading("picker-loading", cx).into_any_element()
            } else if empty {
                div().text_color(colors.muted).child("Nothing by that name here.").into_any_element()
            } else {
                div()
                    .id("matches")
                    .flex()
                    .gap(px(14.))
                    .p(px(3.))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .children(found)
                    .into_any_element()
            })
    }

    // Drawing

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match ix {
            0 => self.header(window, cx).into_any_element(),
            1 => self.about(window, cx).into_any_element(),
            ix if ix < 2 + self.order.len() => self.entry(self.order[ix - 2], window, cx),
            _ => {
                let end = div().child(div().h(safe_bottom(window)));
                if self.part == Part::Entries {
                    return end.into_any_element();
                }
                let related = works("related", "Related", None, &self.shelves[0], &self.details.related, window, cx);
                let similar =
                    works("similar", "More like this", None, &self.shelves[1], &self.details.similar, window, cx);
                div().child(related).child(similar).child(end).into_any_element()
            }
        }
    }

    fn header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let (left, right) = gutters(window);
        let height = px(if narrow { 440. } else { 520. });
        let art = if narrow {
            let haze = ArtKey::cover(&self.work, Fit::Haze);
            picture(haze.as_ref(), px(0.), colors.bg, window, cx).opacity(0.75)
        } else {
            backdrop(&self.work, window, cx)
        };
        let width = px(if narrow { 164. } else { 224. });
        let key = ArtKey::cover(&self.work, Fit::Thumb);
        let cover = div().flex_none().w(width).h(width * 1.5).rounded(PANEL).shadow(vec![lift()]).child(picture(
            key.as_ref(),
            PANEL,
            colors.raised,
            window,
            cx,
        ));
        let info = self.info(window, cx);
        div()
            .relative()
            .w_full()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(height)
                    .child(art)
                    .child(scrim(0., colors.bg, 1.).top(relative(0.1)))
                    .when(!narrow, |el| el.child(scrim(0., colors.bg, 0.5)).child(scrim(90., colors.bg, 0.8))),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .pl(left)
                    .pr(right)
                    .map(|el| {
                        if narrow {
                            el.flex_col()
                                .gap(px(22.))
                                .pt(safe_top(window) + px(58.))
                                .child(div().flex().justify_center().child(cover))
                        } else {
                            el.items_start().gap(px(36.)).pt(px(112.)).child(cover)
                        }
                    })
                    .child(info),
            )
            .child(
                icon_button("back", "arrow-left", "Back", cx)
                    .absolute()
                    .top(safe_top(window) + px(if narrow { 10. } else { 24. }))
                    .left(left - px(4.))
                    .bg(colors.bg.opacity(0.7))
                    .on_click(|_, window, cx| back(window, cx)),
            )
    }

    /// Everything about the title besides its pictures.
    fn info(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let ready = matches!(self.stage, Stage::Ready) && !self.entries.is_empty();
        let start = ready.then(|| {
            let ix = self.next_up();
            let entry = &self.entries[ix];
            let started = self.progress.values().any(|p| p.done || p.position > 0.);
            let verb = if started { "Continue" } else { self.work.kind.verb() };
            let label = if entry.number >= 0. {
                format!("{verb} {}", entry.label(self.work.kind).to_lowercase())
            } else {
                verb.to_owned()
            };
            button("start", label, Some(self.work.kind.icon()), Tone::Primary, cx)
                .on_click(cx.listener(move |page, _, window, cx| go(page.route(ix), window, cx)))
        });
        let save = save_button(self.saved, cx).on_click(cx.listener(|page, _, _, cx| page.toggle_saved(cx)));
        let whole = self.whole_blurb;
        let blurb = self.work.blurb.clone().filter(|blurb| !blurb.is_empty()).map(|blurb| {
            pressable(div().id("blurb"), if whole { "Show less" } else { "Show all of it" }, cx)
                // In line with the text around it, border and all.
                .mx(px(-2.))
                .max_w(px(760.))
                .rounded(RADIUS)
                .text_size(px(15.))
                .line_height(px(24.))
                .text_color(colors.muted)
                .when(!whole, |el| el.line_clamp(if narrow { 4 } else { 3 }).text_ellipsis())
                .child(if whole { blurb } else { blurb.replace('\n', " ") })
                .on_click(cx.listener(|page, _, _, cx| {
                    page.whole_blurb = !page.whole_blurb;
                    cx.notify();
                }))
        });
        let mut facts = self.work.facts.iter();
        let above = [Some(self.work.kind.shelf()), facts.next().map(String::as_str)];
        let above = above.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let facts: Vec<_> = facts.map(|text| fact(text, cx)).collect();
        let tags = self
            .work
            .genres
            .iter()
            .take(8)
            .map(|genre| div().child(format!("#{}", genre.to_lowercase().replace(' ', "-"))));
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .when(!narrow, |el| el.flex_1().pt(px(10.)))
            .gap(px(13.))
            .child(kicker(&above, cx))
            .child(series_title(&self.work.title, if narrow { [32., 27., 23.] } else { [46., 38., 30.] }, cx))
            .when(!facts.is_empty(), |el| el.child(div().flex().flex_wrap().gap(px(7.)).children(facts)))
            .children(
                self.work.credit.clone().map(|name| div().text_size(px(14.)).text_color(colors.muted).child(name)),
            )
            .child(div().flex().flex_wrap().gap(px(10.)).py(px(3.)).children(start).child(save))
            .children(blurb)
            .when(!self.work.genres.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x(px(12.))
                        .gap_y(px(4.))
                        .text_size(px(13.))
                        .text_color(colors.muted)
                        .children(tags),
                )
            })
    }

    fn about(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (left, right) = gutters(window);
        let entries = match self.work.kind {
            Kind::Anime => "Episodes",
            Kind::Manga => "Chapters",
        };
        let related = !self.details.related.is_empty() || !self.details.similar.is_empty();
        let parts = segmented(
            "part",
            &[(Part::Entries, entries), (Part::Related, "Related")],
            self.part,
            cx,
            cx.listener(|page, part, _, cx| {
                page.part = *part;
                page.sort();
                cx.notify();
            }),
        );
        let row = div().flex().flex_wrap().items_center().gap(px(10.));
        let row = if related { row.child(parts) } else { row.child(heading(entries, cx).pr(px(8.))) };
        let page = div().pl(left).pr(right).pt(px(34.)).pb(px(12.)).flex().flex_col().gap(px(16.));
        if self.part == Part::Related {
            return page.child(row);
        }
        let source = self.work.link.as_ref().map(|link| link.source_name.clone());
        let row = row
            .when(!matches!(self.stage, Stage::NoSources), |el| {
                el.child(
                    chip("source", source.unwrap_or_else(|| "Choose a source".into()), false, cx)
                        .aria_expanded(self.picker.is_some())
                        .child(icon("chevron-down", 16., colors.muted))
                        .on_click(cx.listener(|page, _, window, cx| page.open_picker(window, cx))),
                )
            })
            .when(self.entries.len() > 1, |el| {
                let label = if self.newest_first { "Newest first" } else { "Oldest first" };
                el.child(chip("order", label, false, cx).child(icon("arrow-up-down", 15., colors.muted)).on_click(
                    cx.listener(|page, _, _, cx| {
                        page.newest_first = !page.newest_first;
                        page.sort();
                        cx.notify();
                    }),
                ))
            });
        let picker = self.picker.as_ref().map(|picker| self.picker(picker, window, cx));
        let state = self.state(cx);
        page.child(row).children(picker).children(state)
    }

    /// What stands in for the list while there is none.
    fn state(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kind = self.work.kind;
        let unit = kind.unit().to_lowercase();
        let again = |cx: &mut Context<Self>| {
            button("again", "Try again", Some("refresh-cw"), Tone::Quiet, cx).on_click(cx.listener(|page, _, _, cx| {
                if page.work.title.is_empty() { page.load_details(cx) } else { page.connect(cx) }
            }))
        };
        let (note, action) = match &self.stage {
            Stage::Looking | Stage::Loading => return Some(loading("entries-loading", cx).into_any_element()),
            Stage::Ready if self.entries.is_empty() => (
                notice("list", format!("No {unit}s here"), "This source has the title but nothing in it yet.", cx),
                None,
            ),
            Stage::Ready => return None,
            Stage::NoSources => (
                notice(
                    "puzzle",
                    format!("No sources for {} yet", kind.shelf().to_lowercase()),
                    format!("Komado comes without any. Add an extension repository and its {unit}s show up here."),
                    cx,
                ),
                Some(
                    button("add", "Add extensions", Some("plus"), Tone::Primary, cx)
                        .on_click(|_, window, cx| go(Route::Tab(Tab::Extensions), window, cx)),
                ),
            ),
            Stage::NotFound => (
                notice("search", "Not in your sources", "Choose a source above to look for it by another name.", cx),
                None,
            ),
            Stage::Failed(error) => (notice("triangle-alert", "That did not load", error.clone(), cx), Some(again(cx))),
        };
        Some(note.children(action).into_any_element())
    }

    fn entry(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let narrow = compact(window);
        let (left, right) = gutters(window);
        let entry = &self.entries[ix];
        let progress = self.progress.get(&entry.key());
        let done = progress.is_some_and(|p| p.done);
        let started = progress.filter(|p| !p.done && p.position > 0.).map(Progress::fraction);
        let label = entry.label(self.work.kind);
        let name = if entry.name.is_empty() { label.clone() } else { entry.name.clone() };
        let when = (entry.uploaded > 0).then(|| relative_time((entry.uploaded / 1000 - now()).min(-1)));
        let mut meta: Vec<String> = when.into_iter().collect();
        meta.extend(entry.scanlator.clone().filter(|name| !name.is_empty()));

        let lead = match self.work.kind {
            Kind::Anime => {
                let stills = &self.details.stills;
                let still = stills.iter().find(|(number, _)| *number == entry.number).map(|(_, url)| url.clone());
                let still = entry.preview.clone().or(still).map(|url| ArtKey::url(url, Fit::Thumb));
                let width = if narrow { px(124.) } else { px(184.) };
                div()
                    .relative()
                    .flex_none()
                    .w(width)
                    .h(width * 0.5625)
                    .rounded(RADIUS)
                    .bg(colors.raised)
                    .child(if still.is_some() {
                        picture(still.as_ref(), RADIUS, colors.raised, window, cx)
                    } else {
                        div().size_full().flex().items_center().justify_center().child(numeral(entry, 26., cx))
                    })
                    .children(started.map(|fraction| {
                        div().absolute().left(px(8.)).right(px(8.)).bottom(px(8.)).child(bar(fraction, &colors))
                    }))
            }
            Kind::Manga => div().flex_none().w(px(50.)).text_center().child(numeral(entry, 20., cx)),
        };
        div()
            .pl(left - px(10.))
            .pr(right - px(10.))
            .child(
                pressable(div().id(("entry", ix)), format!("{} {name}", self.work.kind.verb()), cx)
                    .flex()
                    .items_center()
                    .gap(px(if narrow { 12. } else { 20. }))
                    .max_w(px(1000.))
                    .px(px(8.))
                    .py(px(7.))
                    .rounded(PANEL)
                    .hover(|s| s.bg(colors.raised))
                    .child(lead)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .line_height(px(22.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .text_color(if done { colors.muted } else { colors.text })
                                    .child(name),
                            )
                            .when(!meta.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(px(13.))
                                        .truncate()
                                        .text_color(colors.muted)
                                        .child(meta.join(" · ")),
                                )
                            })
                            .children(
                                started
                                    .filter(|_| self.work.kind == Kind::Manga)
                                    .map(|fraction| div().pt(px(5.)).max_w(px(220.)).child(bar(fraction, &colors))),
                            ),
                    )
                    .child(
                        icon_button(
                            ("done", ix),
                            "check",
                            if done {
                                format!("Mark {label} as not finished")
                            } else {
                                format!("Mark {label} as finished")
                            },
                            cx,
                        )
                        .opacity(if done { 1. } else { 0.28 })
                        .on_click(cx.listener(move |page, _, _, cx| {
                            cx.stop_propagation();
                            page.toggle_done(ix, cx);
                        })),
                    )
                    .on_click(cx.listener(move |page, _, window, cx| go(page.route(ix), window, cx))),
            )
            .into_any_element()
    }
}

fn numeral(entry: &Entry, size: f32, cx: &App) -> Div {
    div()
        .font_family(DISPLAY)
        .font_weight(FontWeight::BOLD)
        .text_size(px(size))
        .text_color(palette(cx).accent)
        .child(entry.number_label())
}

/// Asks every source at once, and takes the first that surely has it, else the closest.
async fn best_match(core: &Core, work: &Work, sources: &[(Installed, Source)]) -> Result<Option<Link>> {
    let mut asked: FuturesUnordered<_> =
        sources.iter().map(|(extension, source)| find(core, work, extension, source)).collect();
    let mut best: Option<(f32, Link)> = None;
    let mut failure = None;
    while let Some(found) = asked.next().await {
        match found {
            Ok(Some((score, link))) if score > 0.95 => return Ok(Some(link)),
            Ok(Some((score, link))) if best.as_ref().is_none_or(|(top, _)| score > *top) => best = Some((score, link)),
            Ok(_) => {}
            Err(error) => failure = Some(error),
        }
    }
    match (best, failure) {
        (Some((_, link)), _) => Ok(Some(link)),
        (None, Some(error)) => Err(error),
        (None, None) => Ok(None),
    }
}

async fn fetch_entries(core: &Core, kind: Kind, link: &Link) -> Result<Vec<Entry>> {
    let extension = core.store.extension(&link.pkg)?;
    let params = json!({ "url": link.url, "title": link.title });
    let ask = |method: &'static str, params| core.host.source(&extension, &link.source, method, params);
    if kind == Kind::Manga {
        return ask("chapters", params).await;
    }
    if !link.seasons {
        return ask("episodes", params).await;
    }
    let seasons: Vec<Item> = core.host.source(&extension, &link.source, "seasons", params).await?;
    let mut entries = Vec::new();
    // Newest first, like the episodes inside each.
    for season in seasons.iter().rev() {
        let params = json!({ "url": season.url, "title": season.title });
        let episodes: Vec<Entry> = ask("episodes", params).await?;
        entries.extend(episodes.into_iter().map(|episode| Entry {
            name: format!("{} · {}", season.title, episode.name),
            // Every season starts at 1 again.
            number: -1.,
            ..episode
        }));
    }
    Ok(entries)
}

impl Render for TitlePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Covers from sources come without a colour. Theirs is read from the picture.
        if self.work.color.is_none()
            && let Some(cover) = ArtKey::cover(&self.work, Fit::Thumb)
            && let Some(Ok(art)) = art::art(&cover, window, cx)
        {
            let c = Rgba::from(art.accent);
            let byte = |v: f32| (v * 255.).round() as u8;
            self.work.color = Some(format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b)));
        }
        list(self.list.clone(), cx.processor(Self::row)).size_full()
    }
}
