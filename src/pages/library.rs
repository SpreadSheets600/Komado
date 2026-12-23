use crate::anilist_sync;
use crate::app::{Route, Tab, go, refresh};
use crate::core::Core;
use crate::downloads;
use crate::input::{FieldEvent, TextField};
use crate::mascot::Pose;
use crate::model::{Entry, Kind, Work, story_order};
use crate::overlay::{Ask, Item, dialog, form, menu, say};
use crate::pages::{
    browse::field,
    entry::edit,
    health::{Health, fold},
    home::work_card,
};
use crate::store::Saved;
use crate::theme::palette;
use crate::trackers;
use crate::ui::*;
use crate::updates;
use gpui::{prelude::*, *};
use std::{cmp::Reverse, collections::HashSet};

const SORTS: [(&str, &str); 5] = [
    ("opened", "Last opened"),
    ("added", "Last added"),
    ("found", "Newest episode or chapter"),
    ("left", "Most left"),
    ("title", "Title"),
];
/// What is kept when each of them is on.
const FILTERS: [(&str, &str); 4] = [
    ("library.left", "With something left"),
    ("library.started", "Started"),
    ("library.finished", "Finished"),
    ("library.kept", "With downloads"),
];
/// Lists whose titles are only shown in them.
const APART: &str = "lists.apart";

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
    /// The keys of the titles chosen to do something with, while choosing.
    chosen: Option<HashSet<String>>,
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
            chosen: None,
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
        let wanted = fold(self.field.read(cx).text());
        let apart = core.store.lists_with(APART);
        let fits = |saved: &Saved| {
            self.kind.is_none_or(|kind| saved.work.kind == kind)
                && match self.category {
                    Some(id) => saved.categories.contains(&id),
                    // Looking for a title finds it wherever it is.
                    None => !wanted.is_empty() || !saved.categories.iter().any(|id| apart.contains(id)),
                }
                && (!on[0] || saved.left() > 0)
                && (!on[1] || saved.opened > 0)
                && (!on[2] || saved.total > 0 && saved.left() == 0)
                && (!on[3] || saved.kept > 0)
                && (wanted.is_empty()
                    || std::iter::once(&saved.work.title)
                        .chain(&saved.work.aliases)
                        .any(|name| fold(name).contains(&wanted)))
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
        let (count, width, gap) = columns(window, cx);
        let start = (ix - 1) * count;
        if start >= self.shown.len() {
            return self.footer(window, cx).pl(left).pr(right).pb(safe_bottom(window)).into_any_element();
        }
        let cards: Vec<_> = self.shown[start..(start + count).min(self.shown.len())]
            .iter()
            .map(|ix| {
                let saved = &self.saved[*ix];
                let badge = Some(saved.left()).filter(|left| *left > 0);
                let key = saved.work.key.clone();
                let Some(chosen) = &self.chosen else {
                    return work_card(key, &saved.work, badge, width, window, cx);
                };
                let on = chosen.contains(&key);
                card(key.clone(), &saved.work, None, badge, width, window, cx)
                    .aria_selected(on)
                    .relative()
                    .when(!on, |el| el.opacity(0.55))
                    .when(on, |el| el.child(picked(width, cx)))
                    .on_click(cx.listener(move |library, _, _, cx| library.choose(&key, cx)))
                    .into_any_element()
            })
            .collect();
        div().flex().gap(gap).pl(left).pr(right).pb(px(24.)).children(cards).into_any_element()
    }

    fn choose(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(chosen) = &mut self.chosen
            && !chosen.remove(key)
        {
            chosen.insert(key.to_owned());
        }
        cx.notify();
    }

    fn picked(&self) -> Vec<Work> {
        let chosen = self.chosen.iter().flatten().collect::<HashSet<_>>();
        self.saved.iter().map(|saved| &saved.work).filter(|work| chosen.contains(&work.key)).cloned().collect()
    }

    /// Whether something was being chosen until now.
    pub fn stop_choosing(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.chosen.take().is_some()
    }

    /// What can be done with those chosen.
    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let count = self.chosen.as_ref()?.len();
        let text = if count == 0 { "Choose titles".to_owned() } else { format!("{count} chosen") };
        let on = |id: &'static str, name: &'static str, label: &'static str, cx: &App| {
            icon_button(id, name, label, cx).when(count == 0, |el| el.opacity(0.35))
        };
        let all =
            icon_button("all", "list-checks", "Choose all shown", cx).on_click(cx.listener(|library, _, _, cx| {
                let shown = library.shown.iter().map(|ix| library.saved[*ix].work.key.clone()).collect();
                library.chosen = Some(if library.chosen.as_ref() == Some(&shown) { HashSet::new() } else { shown });
                cx.notify();
            }));
        let finish = on("finish", "check-check", "Mark as finished", cx).on_click(cx.listener(
            |library, event: &ClickEvent, window, cx| {
                let works = library.picked();
                menu(some(works.len()), event.position(), window, cx, move |_| {
                    [("Mark as finished", "check-check", true), ("Mark as not finished", "rotate-ccw", false)]
                        .map(|(label, name, done)| {
                            let works = works.clone();
                            Item::new(label, name, move |_, cx| {
                                for work in &works {
                                    mark_all(work, done, cx);
                                }
                                refresh(cx);
                            })
                        })
                        .into()
                });
            },
        ));
        let lists =
            on("lists", "tag", "Put in lists", cx).on_click(cx.listener(|library, event: &ClickEvent, window, cx| {
                lists_menu(library.picked(), event.position(), window, cx)
            }));
        let download = on("download", "download", "Download", cx).on_click(cx.listener(
            |library, event: &ClickEvent, window, cx| download_menu(library.picked(), event.position(), window, cx),
        ));
        let remove = on("remove", "trash-2", "Remove from library", cx).on_click(cx.listener(
            |library, event: &ClickEvent, window, cx| {
                let works = library.picked();
                let library = cx.weak_entity();
                menu(some(works.len()), event.position(), window, cx, move |_| {
                    let (works, library) = (works.clone(), library.clone());
                    vec![Item::new("Remove from library", "trash-2", move |_, cx| {
                        for work in &works {
                            if let Err(error) = Core::get(cx).store.set_in_library(work, false) {
                                say(error.to_string(), cx);
                            }
                        }
                        anilist_sync::shortly();
                        library.update(cx, |library, _| library.chosen = None).ok();
                        refresh(cx);
                    })]
                });
            },
        ));
        let done = icon_button("done", "x", "Stop choosing", cx).on_click(cx.listener(|library, _, _, cx| {
            library.chosen = None;
            cx.notify();
        }));
        let acts = div().flex().child(all).child(finish).child(lists).child(download).child(remove).child(done);
        Some(choosing_bar(text, acts, window, cx))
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
            filled_icon_button(id, name, label, colors.raised, cx)
        };
        let actions = div()
            .flex()
            .flex_none()
            .gap(px(8.))
            .child(
                action("look", "refresh-cw", "Look for new episodes and chapters")
                    .on_click(|_, _, cx| updates::check(true, cx)),
            )
            .when(!self.saved.is_empty(), |el| {
                el.child(action("choose", "list-checks", "Choose several").on_click(cx.listener(
                    |library, _, _, cx| {
                        library.chosen = if library.chosen.is_some() { None } else { Some(HashSet::new()) };
                        cx.notify();
                    },
                )))
            })
            .child(
                action("activity", "history", "What is new, and history")
                    .on_click(|_, window, cx| go(Route::Tab(Tab::Activity), window, cx)),
            );
        let title = page_title("Library", about, Some(actions.into_any_element()), window, cx).pr(right);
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
            .child(icon("sliders-horizontal", 24., if filtered { colors.on_accent } else { colors.muted }))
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
            .child(icon("plus", 24., colors.muted))
            .on_click(|_, window, cx| new_category(window, cx));
        div()
            .pb(px(24.))
            .flex()
            .flex_col()
            .gap(px(16.))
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
            return div().child(notice(Pose::Sleep, "Nothing to show", text, cx));
        }
        let text = "Add a series from its page to keep it here, with the episodes and chapters you are on.";
        div().pt(px(if compact(window) { 10. } else { 20. })).child(
            notice(Pose::Wait, "Nothing saved yet", text, cx).child(
                button("find", "Find something", Some("search"), Tone::Primary, cx)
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
        let look = Item::new("Look after the library", "shield-check", |window, cx| {
            let view = cx.new(Health::new);
            dialog(view, window, cx);
        });
        sorts.into_iter().chain(filters).chain([look]).collect()
    });
}

fn category_menu(id: i64, name: String, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu(name.clone(), at, window, cx, move |cx| {
        let name = name.clone();
        let store = &Core::get(cx).store;
        let named = |setting: &'static str, label: &'static str, inside: bool| {
            let there = store.lists_with(setting).contains(&id);
            Item::toggle(label, there == inside, move |_, cx| {
                if let Err(error) = Core::get(cx).store.set_list_with(setting, id, !there) {
                    say(error.to_string(), cx);
                }
                refresh(cx);
            })
        };
        vec![
            named(APART, "Show its titles among all", false),
            named("lists.unasked", "Look for new ones by itself", false),
            Item::new("Move to the front", "arrow-left", move |_, cx| {
                Core::get(cx).store.set_list_with("lists.front", id, true).ok();
                refresh(cx);
            }),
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

fn new_category(window: &Window, cx: &mut App) {
    let about = "Lists keep part of the library together, such as what to read next.";
    form("New list", about, vec![Ask::new("Name")], "Make it", window, cx, move |texts, _, cx| {
        let store = &Core::get(cx).store;
        if texts[0].is_empty() {
            return;
        }
        if let Err(error) = store.add_category(&texts[0]) {
            log::error!("making a list: {error}");
        }
        refresh(cx);
    });
}

fn some(count: usize) -> String {
    if count == 1 { "1 title".into() } else { format!("{count} titles") }
}

/// Lies over a card that is chosen.
fn picked(width: Pixels, cx: &App) -> Div {
    let colors = palette(cx);
    let mark = div().absolute().right(px(8.)).top(px(8.)).size(px(34.)).flex().items_center().justify_center();
    div()
        .absolute()
        .top_0()
        .left_0()
        .w(width)
        .h(width * 1.5)
        .rounded(RADIUS)
        .border_3()
        .border_color(colors.accent)
        .child(mark.child(crate::pixel::block(colors.accent, crate::pixel::STEP)).child(icon(
            "check",
            24.,
            colors.on_accent,
        )))
}

/// Every episode or chapter known of a title.
fn mark_all(work: &Work, done: bool, cx: &mut App) {
    let core = Core::get(cx);
    let entries = core.store.entries(&work.key).unwrap_or_default();
    let all: Vec<&Entry> = entries.iter().collect();
    if let Err(error) = core.store.set_done(work, &all, done) {
        say(error.to_string(), cx);
    } else if done {
        trackers::reached(&core, work, all);
    } else {
        anilist_sync::went_back(&core, work);
    }
}

fn lists_menu(works: Vec<Work>, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu(some(works.len()), at, window, cx, move |cx| {
        let store = &Core::get(cx).store;
        let lists: Vec<Vec<i64>> =
            works.iter().map(|work| store.categories_of(&work.key).unwrap_or_default()).collect();
        let own = store.categories().unwrap_or_default().into_iter().map(|(id, name)| {
            let on = !lists.is_empty() && lists.iter().all(|lists| lists.contains(&id));
            let works = works.clone();
            Item::toggle(name, on, move |_, cx| {
                for work in &works {
                    Core::get(cx).store.set_category(&work.key, id, !on).ok();
                }
                anilist_sync::shortly();
                refresh(cx);
            })
        });
        own.chain([Item::new("New list", "plus", |window, cx| new_category(window, cx))]).collect()
    });
}

/// Those not finished and not there, as many of each title as asked for.
fn download_menu(works: Vec<Work>, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu(some(works.len()), at, window, cx, move |_| {
        [("The next of each", 1), ("The next 5 of each", 5), ("Everything not finished", usize::MAX)]
            .map(|(label, count)| {
                let works = works.clone();
                Item::new(label, "download", move |_, cx| {
                    for work in &works {
                        let core = Core::get(cx);
                        let entries = core.store.entries(&work.key).unwrap_or_default();
                        let progress = core.store.progress(&work.key).unwrap_or_default();
                        let there = core.store.downloads_of(&work.key).unwrap_or_default();
                        let there: HashSet<String> = there.iter().map(|download| download.entry.key()).collect();
                        let mut seen = HashSet::new();
                        let next: Vec<&Entry> = story_order(&entries)
                            .into_iter()
                            .map(|ix| &entries[ix])
                            .filter(|entry| {
                                let key = entry.key();
                                !progress.get(&key).is_some_and(|p| p.done) && !there.contains(&key) && seen.insert(key)
                            })
                            .take(count)
                            .collect();
                        if let Err(error) = downloads::add(&core, work, &next) {
                            say(format!("{}: {error}", work.title), cx);
                        }
                    }
                    refresh(cx);
                })
            })
            .into()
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
            anilist_sync::shortly();
            refresh(cx);
        }));
        let own = work.clone();
        items.push(Item::new("Edit", "pencil", move |window, cx| edit(own.clone(), window, cx)));
        if !entries.is_empty() {
            for (label, name, done) in
                [("Mark all as finished", "check-check", true), ("Mark all as not finished", "rotate-ccw", false)]
            {
                let own = work.clone();
                items.push(Item::new(label, name, move |_, cx| {
                    mark_all(&own, done, cx);
                    refresh(cx);
                }));
            }
        }
        items
    });
}

impl Render for Library {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (count, ..) = columns(window, cx);
        // The header, the rows, and the end.
        let rows = 2 + self.shown.len().div_ceil(count);
        if self.columns != count {
            self.columns = count;
            self.list.reset(rows);
        } else if rows != self.list.item_count() {
            self.list.splice(1..self.list.item_count(), rows - 1);
        }
        let bar = self.bar(window, cx);
        div().relative().size_full().child(list(self.list.clone(), cx.processor(Self::row)).size_full()).children(bar)
    }
}
