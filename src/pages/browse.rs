use crate::anilist::{self, Listing, listings};
use crate::app::{Route, Tab, go};
use crate::core::Core;
use crate::extensions::{Installed, Items, Source, sources};
use crate::input::{FieldEvent, TextField};
use crate::model::{Kind, Work};
use crate::pages::home::work_card;
use crate::theme::palette;
use crate::ui::*;
use anyhow::Result;
use gpui::{prelude::*, *};
use serde_json::json;
use std::time::Duration;

pub struct Browse {
    field: Entity<TextField>,
    kind: Kind,
    /// What AniList shows while nothing is searched for.
    listing: &'static Listing,
    sources: Vec<(Installed, Source)>,
    /// The source being browsed, or AniList.
    source: Option<(Installed, Source)>,
    found: Vec<Work>,
    page: usize,
    more: bool,
    loading: bool,
    error: Option<String>,
    list: ListState,
    columns: usize,
    search: Task<()>,
    _typed: Subscription,
}

impl Browse {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextField::new("Search", cx));
        let typed = cx.subscribe_in(&field, window, |browse, _, event, _, cx| match event {
            FieldEvent::Changed => browse.start(Duration::from_millis(350), cx),
            FieldEvent::Submitted => browse.start(Duration::ZERO, cx),
        });
        Self {
            field,
            kind: Kind::Anime,
            listing: first_listing(Kind::Anime),
            sources: Vec::new(),
            source: None,
            found: Vec::new(),
            page: 0,
            more: false,
            loading: false,
            error: None,
            list: ListState::new(1, ListAlignment::Top, px(700.)),
            columns: 1,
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
    }

    pub fn show_listing(&mut self, listing: &'static Listing, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_text("", window, cx));
        self.kind = listing.kind;
        self.listing = listing;
        self.show_source(None, cx);
    }

    fn show_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.listing = first_listing(kind);
        self.sources = sources(&Core::get(cx), kind);
        self.show_source(None, cx);
    }

    fn show_source(&mut self, source: Option<(Installed, Source)>, cx: &mut Context<Self>) {
        self.source = source;
        self.start(Duration::ZERO, cx);
    }

    /// A new search. The one before is dropped with its task.
    fn start(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        cx.notify();
        self.search = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |browse, cx| {
                browse.found.clear();
                browse.page = 0;
                browse.list.scroll_to(ListOffset::default());
                browse.load(cx);
            })
            .ok();
        });
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let page = self.page + 1;
        let text = self.field.read(cx).text().trim().to_owned();
        let request = find(Core::get(cx), self.listing, self.source.clone(), text, page);
        self.loading = true;
        self.error = None;
        self.search = cx.spawn(async move |this, cx| {
            let found = request.await;
            this.update(cx, |browse, cx| {
                browse.loading = false;
                match found {
                    Ok((works, more)) => {
                        browse.page = page;
                        // Sources repeat titles across pages when their lists move.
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
        let (count, width, gap) = columns(window);
        let start = (ix - 1) * count;
        if start >= self.found.len() {
            return self.footer(window, cx).pl(left).pr(right).into_any_element();
        }
        let works = &self.found[start..(start + count).min(self.found.len())];
        let cards: Vec<_> =
            works.iter().enumerate().map(|(at, work)| work_card(start + at, work, width, window, cx)).collect();
        div().flex().gap(gap).pl(left).pr(right).pb(px(26.)).children(cards).into_any_element()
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
        let kinds = [Kind::Manga, Kind::Anime].map(|kind| (kind, kind.shelf()));
        let kinds =
            segmented("kind", &kinds, self.kind, cx, cx.listener(|browse, kind, _, cx| browse.show_kind(*kind, cx)));
        let row = |id: &'static str| {
            div().id(id).flex().w_full().gap(px(8.)).overflow_x_scroll().restrict_scroll_to_axis().pr(right)
        };
        let from_anilist = chip("anilist", "AniList", self.source.is_none(), cx)
            .on_click(cx.listener(|browse, _, _, cx| browse.show_source(None, cx)));
        let from_sources = self.sources.iter().enumerate().map(|(ix, entry)| {
            let chosen = entry.clone();
            let label = if entry.1.lang.is_empty() || entry.1.lang == "all" {
                entry.1.name.clone()
            } else {
                format!("{} {}", entry.1.name, entry.1.lang.to_uppercase())
            };
            chip(("source", ix), label, self.source.as_ref() == Some(entry), cx)
                .on_click(cx.listener(move |browse, _, _, cx| browse.show_source(Some(chosen.clone()), cx)))
        });
        let listed = listings(self.kind).enumerate().map(|(ix, listing)| {
            chip(("listing", ix), listing.title, self.listing.id == listing.id, cx).on_click(cx.listener(
                move |browse, _, _, cx| {
                    browse.listing = listing;
                    browse.start(Duration::ZERO, cx);
                },
            ))
        });
        div()
            .pb(px(24.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .pr(right)
                    .child(page_title("Browse", Some(about), window, cx))
                    .child(
                        icon_button("extensions", "puzzle", "Extensions", cx)
                            .bg(colors.raised)
                            .on_click(|_, window, cx| go(Route::Tab(Tab::Extensions), window, cx)),
                    ),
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
            .when(count > 0, |el| el.child(row("sources").child(from_anilist).children(from_sources)))
            .when(self.source.is_none() && !searching, |el| el.child(row("listings").children(listed)))
    }

    fn footer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        // Reaching the end asks for the next page.
        if self.more && !self.loading {
            self.loading = true;
            cx.spawn(async move |this, cx| this.update(cx, |browse, cx| browse.load(cx)).ok()).detach();
        }
        let page = div().pb(safe_bottom(window));
        if let Some(error) = &self.error {
            let retry = button("retry", "Try again", Some("refresh-cw"), Tone::Quiet, cx)
                .on_click(cx.listener(|browse, _, _, cx| browse.load(cx)));
            page.child(notice("triangle-alert", "That did not load", error.clone(), cx))
                .child(div().flex().child(retry))
        } else if self.loading {
            page.child(loading("browse-loading", cx))
        } else if self.found.is_empty() {
            let text = "Check the spelling, or try the title in another language.";
            page.child(notice("search", "No titles found", text, cx))
        } else {
            page
        }
    }
}

/// A search box around a text field.
pub fn field(symbol: &'static str, field: &Entity<TextField>, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .flex()
        .items_center()
        .gap(px(11.))
        .h(px(50.))
        .px(px(17.))
        .rounded_full()
        .bg(colors.raised)
        .border_1()
        .border_color(colors.line)
        .text_size(px(16.))
        .child(icon(symbol, 18., colors.muted))
        .child(div().flex_1().min_w_0().child(field.clone()))
}

fn first_listing(kind: Kind) -> &'static Listing {
    listings(kind).next().expect("each kind has listings")
}

/// What was searched for. With no text, a source shows what is popular and AniList the listing.
async fn find(
    core: Core,
    listing: &'static Listing,
    source: Option<(Installed, Source)>,
    text: String,
    page: usize,
) -> Result<(Vec<Work>, bool)> {
    let Some((extension, source)) = source else {
        return blocking::unblock(move || {
            if text.is_empty() {
                anilist::browse(&core, listing, page)
            } else {
                anilist::search(&core, listing.kind, &text, page)
            }
        })
        .await;
    };
    let method = if text.is_empty() { "popular" } else { "search" };
    let params = json!({ "query": text, "page": page });
    let found: Items = core.host.source(&extension, &source.id, method, params).await?;
    let works = found.items.iter().map(|item| extension.work(&source, item)).collect();
    Ok((works, found.has_next_page))
}

impl Render for Browse {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (count, ..) = columns(window);
        // The header, the rows, and the end.
        let rows = 2 + self.found.len().div_ceil(count);
        if self.columns != count || rows < self.list.item_count() {
            self.columns = count;
            self.list.reset(rows);
        } else if rows > self.list.item_count() {
            let end = self.list.item_count() - 1;
            self.list.splice(end..end + 1, rows - end);
        }
        list(self.list.clone(), cx.processor(Self::row)).size_full()
    }
}
