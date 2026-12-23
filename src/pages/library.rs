use crate::anilist_sync;
use crate::app::{Route, Tab, go, refresh};
use crate::core::Core;
use crate::input::{FieldEvent, TextField};
use crate::model::{Entry, Kind, Work};
use crate::overlay::{Ask, Item, form, menu, say};
use crate::pages::{browse::field, home::work_card};
use crate::store::Saved;
use crate::theme::palette;
use crate::trackers;
use crate::ui::*;
use crate::updates;
use gpui::{prelude::*, *};
use std::cmp::Reverse;

const SORTS: [(&str, &str); 5] = [
    ("opened", "Last opened"),
    ("added", "Last added"),
    ("found", "Newest episode or chapter"),
    ("left", "Most left"),
    ("title", "Title"),
];
/// What is kept when each of them is on.
const FILTERS: [(&str, &str); 3] =
    [("library.left", "With something left"), ("library.started", "Started"), ("library.finished", "Finished")];

pub struct Library {
    saved: Vec<Saved>,
    categories: Vec<(i64, String)>,
    kind: Option<Kind>,
    category: Option<i64>,
    field: Entity<TextField>,
    /// Places in `saved` in the order shown.
    shown: Vec<usize>,
    list: ListState,
    columns: usize,
    _typed: Subscription,
}

impl Library {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextField::new("Find in your library", cx));
        let typed = cx.subscribe(&field, |library: &mut Self, _, event, cx| {
            if matches!(event, FieldEvent::Changed) {
                library.arrange(cx);
            }
        });
        let mut library = Self {
            saved: Vec::new(),
            categories: Vec::new(),
            kind: None,
            category: None,
            field,
            shown: Vec::new(),
            list: ListState::new(2, ListAlignment::Top, px(700.)),
            columns: 1,
            _typed: typed,
        };
        library.refresh(cx);
        library
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        self.saved = store.library().unwrap_or_default();
        self.categories = store.categories().unwrap_or_default();
        if self.category.is_some_and(|id| self.categories.iter().all(|(known, _)| *known != id)) {
            self.category = None;
        }
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let on = FILTERS.map(|(key, _)| core.flag(key));
        let wanted = self.field.read(cx).text().trim().to_lowercase();
        let fits = |saved: &Saved| {
            self.kind.is_none_or(|kind| saved.work.kind == kind)
                && self.category.is_none_or(|id| saved.categories.contains(&id))
                && (!on[0] || saved.left() > 0)
                && (!on[1] || saved.opened > 0)
                && (!on[2] || saved.total > 0 && saved.left() == 0)
                && (wanted.is_empty()
                    || std::iter::once(&saved.work.title)
                        .chain(&saved.work.aliases)
                        .any(|name| name.to_lowercase().contains(&wanted)))
        };
        let mut shown: Vec<usize> = (0..self.saved.len()).filter(|ix| fits(&self.saved[*ix])).collect();
        let saved = |ix: &usize| &self.saved[*ix];
        match sort(&core).0 {
            "title" => shown.sort_by_key(|ix| saved(ix).work.title.to_lowercase()),
            "left" => shown.sort_by_key(|ix| Reverse(saved(ix).left())),
            "found" => shown.sort_by_key(|ix| Reverse(saved(ix).found)),
            "added" => {}
            // Never opened: by when they were added, after the rest.
            _ => shown.sort_by_key(|ix| Reverse(saved(ix).opened)),
        }
        self.shown = shown;
        cx.notify();
    }

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (left, right) = gutters(window);
        if ix == 0 {
            return self.header(window, cx).w_full().pl(left).into_any_element();
        }
        let (count, width, gap) = columns(window);
        let start = (ix - 1) * count;
        if start >= self.shown.len() {
            return self.footer(window, cx).pl(left).pr(right).pb(safe_bottom(window)).into_any_element();
        }
        let colors = palette(cx);
        let cards: Vec<_> = self.shown[start..(start + count).min(self.shown.len())]
            .iter()
            .map(|ix| {
                let saved = &self.saved[*ix];
                let left = saved.left();
                let badge = (left > 0).then(|| {
                    div()
                        .absolute()
                        .top(px(8.))
                        .left(px(8.))
                        .h(px(22.))
                        .min_w(px(22.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(colors.accent)
                        .text_color(colors.on_accent)
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .child(left.to_string())
                });
                div()
                    .relative()
                    .child(work_card(saved.work.key.clone(), &saved.work, width, window, cx))
                    .children(badge)
            })
            .collect();
        div().flex().gap(gap).pl(left).pr(right).pb(px(26.)).children(cards).into_any_element()
    }

    fn header(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (_, right) = gutters(window);
        let colors = palette(cx);
        let narrow = compact(window);
        let core = Core::get(cx);
        let about = match (updates::running(cx), self.saved.len()) {
            (Some((done, total)), _) => Some(format!("Looking for new ones, {done} of {total}")),
            (_, 0) => None,
            (_, 1) => Some("1 title".into()),
            (_, count) => Some(format!("{count} titles")),
        };
        let action = |id: &'static str, name: &'static str, label: &'static str| {
            icon_button(id, name, label, cx).bg(colors.raised)
        };
        let actions = div()
            .flex()
            .flex_none()
            .gap(px(8.))
            .child(
                action("look", "refresh-cw", "Look for new episodes and chapters")
                    .on_click(|_, _, cx| updates::check(true, cx)),
            )
            .child(
                action("activity", "history", "What is new, and history")
                    .on_click(|_, window, cx| go(Route::Tab(Tab::Activity), window, cx)),
            );
        let title = div()
            .flex()
            .items_end()
            .justify_between()
            .pr(right)
            .child(page_title("Library", about, window, cx))
            .child(actions);
        if self.saved.is_empty() {
            return title;
        }
        let kinds: Vec<_> =
            std::iter::once((None, "All")).chain(Kind::ALL.map(|kind| (Some(kind), kind.shelf()))).collect();
        let kinds = segmented(
            "kind",
            &kinds,
            self.kind,
            cx,
            cx.listener(|library, kind, _, cx| {
                library.kind = *kind;
                library.arrange(cx);
            }),
        );
        let (_, order) = sort(&core);
        let filtered = FILTERS.iter().any(|(key, _)| core.flag(key));
        let arrange = chip("arrange", order, filtered, cx)
            .aria_label("Sort and filter")
            .child(icon("sliders-horizontal", 15., if filtered { colors.on_accent } else { colors.muted }))
            .on_click(|event, window, cx| arrange_menu(event.position(), window, cx));
        let categories = self.categories.iter().map(|(id, name)| {
            let (id, name) = (*id, name.clone());
            let label = name.clone();
            chip(("category", id as usize), label, self.category == Some(id), cx)
                .on_click(cx.listener(move |library, _, _, cx| {
                    library.category = (library.category != Some(id)).then_some(id);
                    library.arrange(cx);
                }))
                .on_aux_click(move |event, window, cx| {
                    category_menu(id, name.clone(), event.position(), window, cx);
                })
        });
        let new = chip("new-category", "New list", false, cx)
            .child(icon("plus", 15., colors.muted))
            .on_click(|_, window, cx| new_category(None, window, cx));
        div()
            .pb(px(24.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(title)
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
            .child(
                div()
                    .id("categories")
                    .flex()
                    .w_full()
                    .gap(px(8.))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .pr(right)
                    .child(arrange)
                    .children(categories)
                    .child(new),
            )
    }

    fn footer(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        if !self.shown.is_empty() {
            return div();
        }
        if !self.saved.is_empty() {
            let text = "Nothing in your library is like that. Take a filter off, or look in another list.";
            return div().child(notice("list-filter", "Nothing to show", text, cx));
        }
        let text = "Add a series from its page to keep it here, with the episodes and chapters you are on.";
        div()
            .pt(px(if compact(window) { 10. } else { 20. }))
            .child(notice("bookmark", "Nothing saved yet", text, cx))
            .child(
                div().flex().child(
                    button("find", "Find something", Some("search"), Tone::Quiet, cx)
                        .on_click(|_, window, cx| go(Route::Tab(Tab::Browse), window, cx)),
                ),
            )
    }
}

fn sort(core: &Core) -> (&'static str, &'static str) {
    let chosen = core.store.setting("library.sort");
    SORTS.into_iter().find(|(key, _)| chosen.as_deref() == Some(key)).unwrap_or(SORTS[0])
}

fn set(key: &str, value: &str, cx: &mut App) {
    if let Err(error) = Core::get(cx).store.set_setting(key, value) {
        log::error!("saving {key}: {error}");
    }
    refresh(cx);
}

fn arrange_menu(at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu("Sort by, and show only", at, window, cx, |cx| {
        let core = Core::get(cx);
        let (now, _) = sort(&core);
        let sorts =
            SORTS.map(|(key, label)| Item::toggle(label, key == now, move |_, cx| set("library.sort", key, cx)));
        let filters = FILTERS.map(|(key, label)| {
            let on = core.flag(key);
            Item::toggle(label, on, move |_, cx| set(key, if on { "0" } else { "1" }, cx))
        });
        sorts.into_iter().chain(filters).collect()
    });
}

fn category_menu(id: i64, name: String, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu(name.clone(), at, window, cx, move |_| {
        let name = name.clone();
        vec![
            Item::new("Rename", "pencil", move |window, cx| {
                let ask = Ask { text: name.clone(), ..Ask::new("Name") };
                form("Rename this list", "", vec![ask], "Rename", window, cx, move |texts, _, cx| {
                    if !texts[0].is_empty() {
                        Core::get(cx).store.rename_category(id, &texts[0]).ok();
                        refresh(cx);
                    }
                });
            }),
            Item::new("Delete, and keep its titles", "trash-2", move |_, cx| {
                Core::get(cx).store.remove_category(id).ok();
                refresh(cx);
            }),
        ]
    });
}

/// Makes a list, with `work` in it from the start.
fn new_category(work: Option<Work>, window: &Window, cx: &mut App) {
    let about = "Lists keep part of the library together, such as what to read next.";
    form("New list", about, vec![Ask::new("Name")], "Make it", window, cx, move |texts, _, cx| {
        let store = &Core::get(cx).store;
        if texts[0].is_empty() {
            return;
        }
        let made = store.add_category(&texts[0]).and_then(|id| match &work {
            Some(work) => store.set_in_library(work, true).and_then(|()| store.set_category(&work.key, id, true)),
            None => Ok(()),
        });
        if let Err(error) = made {
            log::error!("making a list: {error}");
        }
        refresh(cx);
    });
}

/// Which lists a title is in.
pub fn lists_menu(work: Work, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu("In these lists", at, window, cx, move |cx| {
        let store = &Core::get(cx).store;
        let own = store.categories_of(&work.key).unwrap_or_default();
        let mut items: Vec<_> = store
            .categories()
            .unwrap_or_default()
            .into_iter()
            .map(|(id, name)| {
                let (on, work) = (own.contains(&id), work.clone());
                Item::toggle(name, on, move |_, cx| {
                    let store = &Core::get(cx).store;
                    // A list is part of the library.
                    if !on && !store.in_library(&work.key).unwrap_or_default() {
                        store.set_in_library(&work, true).ok();
                    }
                    store.set_category(&work.key, id, !on).ok();
                    refresh(cx);
                })
            })
            .collect();
        let work = work.clone();
        items.push(Item::new("New list", "plus", move |window, cx| new_category(Some(work.clone()), window, cx)));
        items
    });
}

/// What can be done with a title from its card.
pub fn work_menu(work: Work, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu(work.title.clone(), at, window, cx, move |cx| {
        let store = &Core::get(cx).store;
        // The one already kept knows its source.
        let work = store.work(&work.key).ok().flatten().unwrap_or_else(|| work.clone());
        let saved = store.in_library(&work.key).unwrap_or_default();
        let entries = store.entries(&work.key).unwrap_or_default();
        let resume = work.clone();
        let mut items = vec![Item::new(work.kind.verb(), work.kind.icon(), move |window, cx| {
            go(Route::Title { work: resume.clone(), resume: true }, window, cx)
        })];
        let (label, name) =
            if saved { ("Remove from library", "bookmark-check") } else { ("Add to library", "bookmark") };
        let own = work.clone();
        items.push(Item::new(label, name, move |_, cx| {
            Core::get(cx).store.set_in_library(&own, !saved).ok();
            anilist_sync::soon();
            refresh(cx);
        }));
        let own = work.clone();
        items.push(Item::new("Lists", "tag", move |window, cx| lists_menu(own.clone(), at, window, cx)));
        if !entries.is_empty() {
            for (label, name, done) in
                [("Mark all as finished", "check-check", true), ("Mark all as not finished", "rotate-ccw", false)]
            {
                let (own, entries) = (work.clone(), entries.clone());
                items.push(Item::new(label, name, move |_, cx| {
                    let all: Vec<&Entry> = entries.iter().collect();
                    if let Err(error) = Core::get(cx).store.set_done(&own, &all, done) {
                        say(error.to_string(), cx);
                    } else if done {
                        trackers::reached(&Core::get(cx), &own, all);
                    }
                    refresh(cx);
                }));
            }
        }
        items
    });
}

impl Render for Library {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (count, ..) = columns(window);
        // The header, the rows, and the end.
        let rows = 2 + self.shown.len().div_ceil(count);
        if self.columns != count {
            self.columns = count;
            self.list.reset(rows);
        } else if rows != self.list.item_count() {
            self.list.splice(1..self.list.item_count(), rows - 1);
        }
        list(self.list.clone(), cx.processor(Self::row)).size_full()
    }
}
