use crate::app::{Route, Tab, go, refresh};
use crate::core::Core;
use crate::input::field::{FieldEvent, TextField};
use crate::library::model::{Kind, Work};
use crate::lists::anilist::{self, Busy, Listing, listings};
use crate::look::mascot::Pose;
use crate::look::overlay::{Item, menu, say};
use crate::look::pixel::{STEP, framed};
use crate::look::theme::palette;
use crate::look::ui::*;
use crate::pages::{
    home::work_card,
    source::{Filters, check_button, filters_menu, source_settings},
};
use crate::read::search::in_library;
use crate::sources::extensions::{HIDDEN, Installed, Items, Source, all_sources, mark, marked, put_first, sources};
use anyhow::Result;
use futures::stream::{self, StreamExt};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{rc::Rc, time::Duration};

#[derive(Clone, Default)]
enum Show {
    #[default]
    Popular,
    Latest,
    Filtered(Filters),
}

const SAVED: &str = "browse.saved";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Search {
    kind: Option<Kind>,
    source: Option<(String, String)>,
    text: String,
    filters: Option<Value>,
}

impl Search {
    fn all(cx: &App) -> Vec<Self> {
        let text = Core::get(cx).store.setting(SAVED).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    fn keep(all: &[Self], cx: &mut App) {
        if let Err(error) = Core::get(cx).store.set_setting(SAVED, &json!(all).to_string()) {
            say(error.to_string(), cx);
        }
    }

    fn name(&self) -> String {
        let what = if self.text.is_empty() { "Filters" } else { &self.text };
        format!("{what} · {}", self.source.as_ref().map_or("AniList", |(_, name)| name))
    }
}

pub struct Browse {
    field: Entity<TextField>,
    kind: Option<Kind>,
    listing: &'static Listing,
    sources: Vec<(Installed, Source)>,
    source: Option<(Installed, Source)>,
    everywhere: bool,
    hits: Vec<(String, Vec<Work>, ScrollHandle)>,
    without: Vec<String>,
    show: Show,
    found: Vec<Work>,
    page: usize,
    more: bool,
    loading: bool,
    error: Option<String>,
    list: ListState,
    columns: usize,
    yours: Vec<Work>,
    yours_at: ScrollHandle,
    looking: Task<()>,
    search: Task<()>,
    _typed: Subscription,
}

impl Browse {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextField::new("Search", cx));
        let typed = cx.subscribe_in(&field, window, |browse, _, event, _, cx| match event {
            FieldEvent::Changed => {
                browse.look_at_yours(cx);
                if browse.everywhere || browse.source.is_some() {
                    Core::get(cx).host.wake();
                }
                browse.start(Duration::from_millis(350), cx);
            }
            FieldEvent::Submitted => browse.start(Duration::ZERO, cx),
        });
        Self {
            field,
            kind: None,
            listing: first_listing(None),
            sources: Vec::new(),
            source: None,
            everywhere: false,
            hits: Vec::new(),
            without: Vec::new(),
            show: Show::Popular,
            found: Vec::new(),
            page: 0,
            more: false,
            loading: false,
            error: None,
            list: ListState::new(1, ListAlignment::Top, px(700.)),
            columns: 1,
            yours: Vec::new(),
            yours_at: ScrollHandle::new(),
            looking: Task::ready(()),
            search: Task::ready(()),
            _typed: typed,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.sources = sources(&Core::get(cx), self.kind);
        let gone = self.source.as_ref().is_some_and(|chosen| !self.sources.contains(chosen));
        if gone {
            self.source = None;
        }
        if gone || self.page == 0 {
            self.start(Duration::ZERO, cx);
        }
        cx.notify();
    }

    pub fn focus_search(&self, window: &mut Window, cx: &mut App) {
        let focus = self.field.focus_handle(cx);
        window.focus(&focus, cx);
        self.field.update(cx, |field, cx| field.select_everything(window, cx));
    }

    pub fn show_listing(&mut self, listing: &'static Listing, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_text("", window, cx));
        self.kind = Some(listing.kind);
        self.listing = listing;
        self.show_source(None, cx);
    }

    fn show_kind(&mut self, kind: Option<Kind>, cx: &mut Context<Self>) {
        self.kind = kind;
        self.look_at_yours(cx);
        self.listing = first_listing(kind);
        self.sources = sources(&Core::get(cx), kind);
        self.show_source(None, cx);
    }

    fn show_source(&mut self, source: Option<(Installed, Source)>, cx: &mut Context<Self>) {
        self.source = source;
        self.everywhere = false;
        self.show = Show::Popular;
        self.start(Duration::ZERO, cx);
    }

    fn show_everywhere(&mut self, cx: &mut Context<Self>) {
        self.source = None;
        self.everywhere = true;
        self.start(Duration::ZERO, cx);
    }

    fn change(&mut self, show: Show, cx: &mut Context<Self>) {
        self.show = show;
        self.start(Duration::ZERO, cx);
    }

    fn current(&self, cx: &App) -> Option<Search> {
        let text = self.field.read(cx).text().trim().to_owned();
        let source = self.source.as_ref().map(|(_, source)| (source.id.clone(), label(source)));
        let filters = match &self.show {
            Show::Filtered(filters) if text.is_empty() => Some(filters.states()),
            _ => None,
        };
        let any = !self.everywhere && (!text.is_empty() || filters.is_some());
        any.then_some(Search { kind: self.kind, source, text, filters })
    }

    fn run(&mut self, search: Search, window: &mut Window, cx: &mut Context<Self>) {
        self.show_kind(search.kind, cx);
        if let Some((id, name)) = &search.source {
            let found = self.sources.iter().find(|(_, source)| source.id == *id).cloned();
            if found.is_none() {
                return say(format!("{name} is not here any more."), cx);
            }
            self.source = found;
        }
        if let Some(Value::Array(filters)) = search.filters {
            self.show = Show::Filtered(Filters::new(filters));
        }
        self.field.update(cx, |field, cx| field.set_text(search.text.clone(), window, cx));
        self.start(Duration::ZERO, cx);
    }

    fn saved_menu(&self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let (this, current) = (cx.weak_entity(), self.current(cx));
        menu("Kept searches", at, window, cx, move |cx| {
            let all = Search::all(cx);
            let kept = current.as_ref().is_some_and(|current| all.contains(current));
            let keep = current.clone().map(|search| {
                let mut then = all.clone();
                if kept {
                    then.retain(|other| *other != search);
                } else {
                    then.insert(0, search);
                }
                let (name, picture) = if kept { ("Forget this one", "trash-2") } else { ("Keep this one", "plus") };
                Item::new(name, picture, move |_, cx| Search::keep(&then, cx))
            });
            let runs = all.clone().into_iter().map(|search| {
                let this = this.clone();
                Item::new(search.name(), "search", move |window, cx| {
                    this.update(cx, |browse, cx| browse.run(search.clone(), window, cx)).ok();
                })
            });
            let runs: Vec<Item> = runs.collect();
            keep.into_iter().chain(runs).collect()
        });
    }

    fn choose_filters(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((extension, source)) = self.source.clone() else { return };
        let this = cx.weak_entity();
        let open = move |filters: Filters, window: &mut Window, cx: &mut App| {
            let own = filters.clone();
            let show = Rc::new(move |cx: &mut App| {
                this.update(cx, |browse, cx| browse.change(Show::Filtered(own.clone()), cx)).ok();
            });
            filters_menu(filters, show, at, window, cx);
        };
        if let Show::Filtered(filters) = &self.show {
            return open(filters.clone(), window, cx);
        }
        let core = Core::get(cx);
        cx.spawn_in(window, async move |_, cx| {
            let found: Result<Vec<Value>> = core.host.source(&extension, &source.id, "filters", json!({})).await;
            cx.update(|window, cx| match found {
                Ok(filters) if filters.is_empty() => say(format!("{} has no filters.", source.name), cx),
                Ok(filters) => open(Filters::new(filters), window, cx),
                Err(error) => say(error.to_string(), cx),
            })
            .ok();
        })
        .detach();
    }

    fn offers(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let colors = palette(cx);
        let Some((extension, source)) = self.source.clone() else { return Vec::new() };
        let searching = !self.field.read(cx).text().trim().is_empty();
        let popular = chip("popular", "Popular", matches!(self.show, Show::Popular) && !searching, cx)
            .on_click(cx.listener(|browse, _, _, cx| browse.change(Show::Popular, cx)));
        let latest = (source.supports_latest != Some(false)).then(|| {
            chip("latest", "Newest", matches!(self.show, Show::Latest) && !searching, cx)
                .on_click(cx.listener(|browse, _, _, cx| browse.change(Show::Latest, cx)))
        });
        let filtered = matches!(self.show, Show::Filtered(_));
        let color = if filtered { colors.on_accent } else { colors.muted };
        let filters = chip("filters", "Filters", filtered, cx).child(icon("list-filter", 24., color)).on_click(
            cx.listener(|browse, event: &ClickEvent, window, cx| browse.choose_filters(event.position(), window, cx)),
        );
        let settings = chip("source-settings", "Settings", false, cx)
            .child(icon("settings", 24., colors.muted))
            .on_click(move |event: &ClickEvent, window, cx| {
                source_settings(extension.clone(), source.clone(), event.position(), window, cx)
            });
        let site = self.source.as_ref().and_then(|(_, source)| source.base_url.clone()).filter(|url| !url.is_empty());
        let site = site.map(|url| {
            chip("site", "Its site", false, cx)
                .child(icon("external-link", 24., colors.muted))
                .on_click(move |_, _, cx| cx.open_url(&url))
        });
        [Some(popular), latest, Some(filters), Some(settings), site].into_iter().flatten().collect()
    }

    fn look_at_yours(&mut self, cx: &mut Context<Self>) {
        let (core, kind) = (Core::get(cx), self.kind);
        let asked = self.field.read(cx).text().trim().to_owned();
        self.looking = cx.spawn(async move |this, cx| {
            let fits = move |work: &Work| kind.is_none_or(|kind| work.kind == kind);
            let found = blocking::unblock(move || match asked.is_empty() {
                true => Vec::new(),
                false => in_library(&core, &asked, fits),
            });
            let found = found.await;
            this.update(cx, |browse, cx| {
                browse.yours = found;
                browse.yours_at.set_offset(Point::default());
                cx.notify();
            })
            .ok();
        });
    }

    fn start(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        cx.notify();
        self.search = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |browse, cx| {
                browse.found.clear();
                browse.hits.clear();
                browse.without.clear();
                browse.page = 0;
                browse.list.scroll_to(ListOffset::default());
                if browse.everywhere { browse.ask_all(cx) } else { browse.load(cx) }
            })
            .ok();
        });
    }

    fn ask_all(&mut self, cx: &mut Context<Self>) {
        self.page = 1;
        self.more = false;
        self.loading = false;
        cx.notify();
        let text = self.field.read(cx).text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.loading = true;
        let core = Core::get(cx);
        let asked = self.sources.clone().into_iter().map(move |(extension, source)| {
            let (core, params) = (core.clone(), json!({ "query": text, "page": 1 }));
            async move {
                let found: Result<Items> = core.host.source(&extension, &source.id, "search", params).await;
                if let Err(error) = &found {
                    log::warn!("searching {}: {error}", source.name);
                }
                let items = found.map(|found| found.items).unwrap_or_default();
                let works: Vec<_> = items.iter().map(|item| extension.work(&source, item)).collect();
                (label(&source), works)
            }
        });
        let mut asked = stream::iter(asked).buffer_unordered(6).boxed_local();
        self.search = cx.spawn(async move |this, cx| {
            while let Some((name, works)) = asked.next().await {
                let going = this.update(cx, |browse, cx| {
                    if works.is_empty() {
                        browse.without.push(name);
                    } else {
                        browse.hits.push((name, works, ScrollHandle::new()));
                    }
                    cx.notify();
                });
                if going.is_err() {
                    return;
                }
            }
            this.update(cx, |browse, cx| {
                browse.loading = false;
                cx.notify();
            })
            .ok();
        });
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let page = self.page + 1;
        let text = self.field.read(cx).text().trim().to_owned();
        let core = Core::get(cx);
        let key = self.source.as_ref().filter(|_| page == 1 && text.is_empty()).and_then(|(_, source)| {
            let shown = match self.show {
                Show::Popular => "popular",
                Show::Latest => "latest",
                Show::Filtered(_) => return None,
            };
            Some(format!("{shown}:{}", source.id))
        });
        if let Some((found, _)) = key.as_ref().and_then(|key| core.store.cached::<Vec<Work>>(key)) {
            self.found = found;
        }
        let (asks, kind, listing) = (core.clone(), self.kind, self.listing);
        let (source, show) = (self.source.clone(), self.show.clone());
        let ask = move || find(asks.clone(), kind, listing, source.clone(), show.clone(), text.clone(), page);
        self.loading = true;
        self.error = None;
        cx.notify();
        self.search = cx.spawn(async move |this, cx| {
            let found = loop {
                let found = ask().await;
                match found.as_ref().err().and_then(|error| error.downcast_ref::<Busy>()) {
                    Some(Busy(wait)) => cx.background_executor().timer(*wait).await,
                    None => break found,
                }
            };
            if let (Some(key), Ok((works, _))) = (key, &found)
                && let Err(error) = core.store.cache(&key, works)
            {
                log::warn!("keeping {key}: {error}");
            }
            this.update(cx, |browse, cx| {
                browse.loading = false;
                match found {
                    Ok((works, more)) => {
                        browse.page = page;
                        if page == 1 {
                            browse.found.clear();
                        }
                        let new: Vec<_> =
                            works.into_iter().filter(|new| browse.found.iter().all(|old| old.key != new.key)).collect();
                        browse.more = more && !new.is_empty();
                        browse.found.extend(new);
                    }
                    Err(error) => {
                        browse.more = false;
                        browse.error = Some(error.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (left, right) = gutters(window);
        if ix == 0 {
            return self.header(window, cx).w_full().pl(left).into_any_element();
        }
        if ix == 1 {
            if self.yours.is_empty() {
                return div().into_any_element();
            }
            let width = card_width(window, cx);
            let cards = self.yours.iter().enumerate();
            let cards = cards.map(|(at, work)| work_card(("yours", at), work, None, width, window, cx)).collect();
            let shelf = shelf("yours", "In your library", None, &self.yours_at, cards, window, cx);
            return shelf.pt_0().pb(px(16.)).into_any_element();
        }
        if self.everywhere {
            let Some((name, works, handle)) = self.hits.get(ix - 2).cloned() else {
                return self.end_of_all(window, cx).pl(left).pr(right).into_any_element();
            };
            let width = card_width(window, cx);
            let cards =
                works.iter().enumerate().map(|(at, work)| work_card(at, work, None, width, window, cx)).collect();
            let id = format!("{name}-{ix}");
            return shelf(id, name, None, &handle, cards, window, cx).pt_0().pb(px(16.)).into_any_element();
        }
        let (count, width, gap) = columns(window, cx);
        let start = (ix - 2) * count;
        if start >= self.found.len() {
            return self.footer(window, cx).pl(left).pr(right).into_any_element();
        }
        let works = &self.found[start..(start + count).min(self.found.len())];
        let cards: Vec<_> =
            works.iter().enumerate().map(|(at, work)| work_card(start + at, work, None, width, window, cx)).collect();
        div().flex().gap(gap).pl(left).pr(right).pb(px(24.)).children(cards).into_any_element()
    }

    fn header(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (_, right) = gutters(window);
        let colors = palette(cx);
        let narrow = compact(window);
        let searching = !self.field.read(cx).text().trim().is_empty();
        let count = self.sources.len();
        let about = match count {
            0 => "From AniList. No sources yet".to_owned(),
            1 => "From AniList and 1 source".to_owned(),
            _ => format!("From AniList and {count} sources"),
        };
        let kinds: Vec<_> =
            std::iter::once((None, "All")).chain(Kind::ALL.map(|kind| (Some(kind), kind.shelf()))).collect();
        let kinds =
            segmented("kind", &kinds, self.kind, cx, cx.listener(|browse, kind, _, cx| browse.show_kind(*kind, cx)));
        let row = |id: &'static str| div().id(id).flex().w_full().gap(px(8.)).map(sideways).pr(right);
        let from_anilist = chip("anilist", "AniList", self.source.is_none() && !self.everywhere, cx)
            .on_click(cx.listener(|browse, _, _, cx| browse.show_source(None, cx)));
        let everywhere = (count > 0).then(|| {
            chip("everywhere", "All sources", self.everywhere, cx)
                .on_click(cx.listener(|browse, _, _, cx| browse.show_everywhere(cx)))
        });
        let offers = self.offers(cx);
        let from_sources = self.sources.iter().enumerate().map(|(ix, entry)| {
            let chosen = entry.clone();
            chip(("source", ix), label(&entry.1), self.source.as_ref() == Some(entry), cx)
                .on_click(cx.listener(move |browse, _, _, cx| browse.show_source(Some(chosen.clone()), cx)))
                .on_aux_click({
                    let entry = entry.clone();
                    move |event, window, cx| source_menu(entry.clone(), event.position(), window, cx)
                })
        });
        let hidden = marked(&Core::get(cx), HIDDEN);
        let any = all_sources(&Core::get(cx), self.kind).iter().any(|(_, source)| hidden.contains(&source.id));
        let hidden = any.then(|| {
            chip("hidden", "Hidden", false, cx)
                .child(icon("ellipsis-vertical", 24., colors.muted))
                .on_click(|event, window, cx| hidden_menu(event.position(), window, cx))
        });
        let listed = listings(self.kind).enumerate().map(|(ix, listing)| {
            chip(("listing", ix), listing.title, self.listing.id == listing.id, cx).on_click(cx.listener(
                move |browse, _, _, cx| {
                    browse.listing = listing;
                    browse.start(Duration::ZERO, cx);
                },
            ))
        });
        let saved = (self.current(cx).is_some() || !Search::all(cx).is_empty()).then(|| {
            filled_icon_button("saved", "bookmark", "Kept searches", colors.raised, cx).on_click(
                cx.listener(|browse, event: &ClickEvent, window, cx| browse.saved_menu(event.position(), window, cx)),
            )
        });
        div()
            .pb(px(24.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                page_title(
                    "Browse",
                    Some(about),
                    Some(
                        div()
                            .flex()
                            .gap(px(8.))
                            .children(saved)
                            .child(
                                filled_icon_button("extensions", "puzzle", "Extensions", colors.raised, cx)
                                    .on_click(|_, window, cx| go(Route::Tab(Tab::Extensions), window, cx)),
                            )
                            .into_any_element(),
                    ),
                    window,
                    cx,
                )
                .pr(right),
            )
            .child(
                div()
                    .flex()
                    .pr(right)
                    .gap(px(12.))
                    .when(narrow, |el| el.flex_col())
                    .child(div().when(!narrow, |el| el.flex_1().max_w(px(520.))).child(field(
                        "search",
                        &self.field,
                        cx,
                    )))
                    .child(kinds),
            )
            .when(count > 0 || any, |el| {
                let row = row("sources").child(from_anilist).children(everywhere);
                el.child(row.children(from_sources).children(hidden))
            })
            .when(self.source.is_some(), |el| el.child(row("offers").children(offers)))
            .when(self.source.is_none() && !self.everywhere && !searching, |el| {
                el.child(row("listings").children(listed))
            })
    }

    fn end_of_all(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let page = div().pb(safe_bottom(window));
        let text = if self.field.read(cx).text().trim().is_empty() {
            "Type a name, and every source you have is asked for it."
        } else if self.loading {
            return page.child(loading("everywhere-loading", cx));
        } else if self.hits.is_empty() {
            "None of your sources has a title by that name."
        } else {
            let without = (!self.without.is_empty()).then(|| format!("Nothing in {}.", self.without.join(", ")));
            return page.text_size(px(14.)).text_color(palette(cx).muted).children(without);
        };
        page.child(notice(Pose::Wait, "Search all sources", text, cx))
    }

    fn footer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.more && !self.loading {
            self.loading = true;
            cx.spawn(async move |this, cx| this.update(cx, |browse, cx| browse.load(cx)).ok()).detach();
        }
        let page = div().pb(safe_bottom(window));
        if let Some(error) = &self.error {
            let retry = button("retry", "Try again", Some("refresh-cw"), Tone::Quiet, cx)
                .on_click(cx.listener(|browse, _, _, cx| browse.load(cx)));
            let error = error.clone();
            let pass = check_button(&error, cx, |browse: &mut Self, cx| browse.load(cx));
            let both = div().flex().flex_wrap().justify_center().gap(px(12.)).children(pass).child(retry);
            page.child(notice(Pose::Worry, "That did not load", error, cx).child(both))
        } else if self.loading {
            page.child(loading("browse-loading", cx))
        } else if self.found.is_empty() {
            let text = "Check the spelling, or try the title in another language.";
            let elsewhere = (self.source.is_none() && !self.sources.is_empty()).then(|| {
                button("elsewhere", "Search your sources", Some("layers"), Tone::Primary, cx)
                    .on_click(cx.listener(|browse, _, _, cx| browse.show_everywhere(cx)))
            });
            page.child(notice(Pose::Worry, "No titles found", text, cx).children(elsewhere))
        } else {
            page
        }
    }
}

fn hide(source: &str, on: bool, cx: &mut App) {
    show(mark(&Core::get(cx), HIDDEN, source, on), cx);
}

fn show(done: anyhow::Result<()>, cx: &mut App) {
    if let Err(error) = done {
        say(error.to_string(), cx);
    }
    refresh(cx);
}

fn source_menu((extension, source): (Installed, Source), at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu(label(&source), at, window, cx, move |_| {
        let (first, gone) = (extension.package.pkg.clone(), source.id.clone());
        let (extension, source) = (extension.clone(), source.clone());
        vec![
            Item::new("Put it first", "arrow-up", move |_, cx| {
                show(put_first(&Core::get(cx), vec![first.clone()]), cx);
            }),
            Item::new("Settings", "settings", move |window, cx| {
                source_settings(extension.clone(), source.clone(), at, window, cx)
            }),
            Item::new("Hide it, and ask it for nothing", "x", move |_, cx| hide(&gone, true, cx)),
        ]
    });
}

fn hidden_menu(at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu("Show again", at, window, cx, |cx| {
        let core = Core::get(cx);
        let hidden = marked(&core, HIDDEN);
        let there = all_sources(&core, None).into_iter().filter(|(_, source)| hidden.contains(&source.id));
        let items =
            there.map(|(_, source)| Item::new(label(&source), "plus", move |_, cx| hide(&source.id, false, cx)));
        items.collect()
    });
}

fn label(source: &Source) -> String {
    if source.lang.is_empty() || source.lang == "all" {
        return source.name.clone();
    }
    format!("{} {}", source.name, source.lang.to_uppercase())
}

pub fn field(symbol: &'static str, field: &Entity<TextField>, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .relative()
        .flex()
        .items_center()
        .gap(px(12.))
        .h(CONTROL)
        .px(px(14.))
        .child(framed(colors.raised, colors.line, STEP))
        .text_size(px(15.))
        .child(icon(symbol, 24., colors.muted))
        .child(div().flex_1().min_w_0().child(field.clone()))
}

fn first_listing(kind: Option<Kind>) -> &'static Listing {
    listings(kind).next().expect("each kind has listings")
}

async fn find(
    core: Core,
    kind: Option<Kind>,
    listing: &'static Listing,
    source: Option<(Installed, Source)>,
    show: Show,
    text: String,
    page: usize,
) -> Result<(Vec<Work>, bool)> {
    let Some((extension, source)) = source else {
        return blocking::unblock(move || {
            if text.is_empty() {
                anilist::browse(&core, listing, page)
            } else {
                anilist::search(&core, kind, &text, page)
            }
        })
        .await;
    };
    let mut params = json!({ "query": text, "page": page });
    let method = match show {
        Show::Filtered(filters) => {
            params["filters"] = filters.states();
            "search"
        }
        _ if !text.is_empty() => "search",
        Show::Popular => "popular",
        Show::Latest => "latest",
    };
    let found: Items = core.host.source(&extension, &source.id, method, params).await?;
    let works = found.items.iter().map(|item| extension.work(&source, item)).collect();
    Ok((works, found.has_next_page))
}

impl Render for Browse {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (count, ..) = columns(window, cx);
        let rows = 3 + if self.everywhere { self.hits.len() } else { self.found.len().div_ceil(count) };
        if self.columns != count || rows < self.list.item_count() {
            self.columns = count;
            self.list.reset(rows);
        } else if rows > self.list.item_count() {
            let end = self.list.item_count() - 1;
            self.list.splice(end..end + 1, rows - end);
        }
        let rows = list(self.list.clone(), cx.processor(Self::row));
        tall(&self.list, rows, None, window, cx)
    }
}
