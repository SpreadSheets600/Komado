use crate::anilist;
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
        let field = cx.new(|cx| TextField::new("Search by title", cx));
        let typed = cx.subscribe_in(&field, window, |browse, _, event, _, cx| match event {
            FieldEvent::Changed => browse.start(Duration::from_millis(350), cx),
            FieldEvent::Submitted => browse.start(Duration::ZERO, cx),
        });
        Self {
            field,
            kind: Kind::Anime,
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

    fn show_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.source = None;
        self.sources = sources(&Core::get(cx), kind);
        self.start(Duration::ZERO, cx);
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
        let request = find(Core::get(cx), self.kind, self.source.clone(), self.field.read(cx).text().to_owned(), page);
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
        let kinds = [("Anime", Kind::Anime), ("Manga", Kind::Manga)];
        let from_anilist = chip("anilist", "AniList", self.source.is_none(), cx)
            .on_click(cx.listener(|browse, _, _, cx| browse.show_source(None, cx)));
        let from_sources: Vec<_> = self
            .sources
            .iter()
            .enumerate()
            .map(|(ix, entry)| {
                let chosen = entry.clone();
                let label = if entry.1.lang.is_empty() || entry.1.lang == "all" {
                    entry.1.name.clone()
                } else {
                    format!("{} {}", entry.1.name, entry.1.lang.to_uppercase())
                };
                chip(("source", ix), label, self.source.as_ref() == Some(entry), cx)
                    .on_click(cx.listener(move |browse, _, _, cx| browse.show_source(Some(chosen.clone()), cx)))
            })
            .collect();
        div()
            .pt(safe_top(window) + px(44.))
            .pb(px(28.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(14.))
                    .pr(right)
                    .child(div().flex_1().min_w(px(240.)).max_w(px(620.)).child(field(&self.field, cx)))
                    .child(div().flex().gap(px(8.)).children(kinds.map(|(label, kind)| {
                        chip(label, label, self.kind == kind, cx)
                            .on_click(cx.listener(move |browse, _, _, cx| browse.show_kind(kind, cx)))
                    }))),
            )
            .child(
                div()
                    .id("sources")
                    .flex()
                    .gap(px(8.))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .child(from_anilist)
                    .children(from_sources)
                    .when(self.sources.is_empty(), |el| {
                        el.child(
                            chip("add-source", "Add sources", false, cx)
                                .on_click(|_, window, cx| go(Route::Tab(Tab::Extensions), window, cx)),
                        )
                    })
                    .child(div().flex_none().w(right - px(8.))),
            )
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
pub fn field(field: &Entity<TextField>, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .h(px(48.))
        .px(px(14.))
        .rounded(RADIUS)
        .bg(colors.text.opacity(0.08))
        .text_size(px(16.))
        .child(icon("search", 18., colors.muted))
        .child(div().flex_1().min_w_0().child(field.clone()))
}

async fn find(
    core: Core,
    kind: Kind,
    source: Option<(Installed, Source)>,
    text: String,
    page: usize,
) -> Result<(Vec<Work>, bool)> {
    let Some((extension, source)) = source else {
        return blocking::unblock(move || anilist::search(&core, kind, &text, page)).await;
    };
    let method = if text.trim().is_empty() { "popular" } else { "search" };
    let params = json!({ "query": text.trim(), "page": page });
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
