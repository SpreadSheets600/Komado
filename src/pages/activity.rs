use crate::app::{Route, Tab, go, refresh};
use crate::art::{ArtKey, Fit};
use crate::core::Core;
use crate::model::{Kind, Progress, Work};
use crate::overlay::{Item, menu};
use crate::pages::library::work_menu;
use crate::store::{Found, now};
use crate::theme::palette;
use crate::ui::*;
use crate::updates;
use gpui::{prelude::*, *};
use std::sync::Arc;

/// Enough to scroll through for a while.
const LIMIT: usize = 400;

#[derive(Clone, Copy, PartialEq)]
enum Part {
    New,
    History,
}

#[derive(Clone)]
enum Row {
    Top,
    Day(String),
    New(Box<Found>),
    Opened(Box<(Work, Progress, i64)>),
    Bottom,
}

/// New episodes and chapters of the library, and what was opened when.
pub struct Activity {
    part: Part,
    rows: Vec<Row>,
    list: ListState,
}

impl Activity {
    pub fn new() -> Self {
        Self { part: Part::New, rows: Vec::new(), list: ListState::new(0, ListAlignment::Top, px(500.)) }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        let mut rows = vec![Row::Top];
        let mut day = i64::MIN;
        let mut place = |at: i64, row: Row, rows: &mut Vec<Row>| {
            let age = days_ago(at);
            if age != day {
                day = age;
                rows.push(Row::Day(day_name(age)));
            }
            rows.push(row);
        };
        match self.part {
            Part::New => {
                for found in store.found(LIMIT).unwrap_or_default() {
                    place(found.at, Row::New(Box::new(found)), &mut rows);
                }
            }
            Part::History => {
                for opened in store.history(LIMIT).unwrap_or_default() {
                    place(opened.2, Row::Opened(Box::new(opened)), &mut rows);
                }
            }
        }
        rows.push(Row::Bottom);
        self.list.splice(0..self.list.item_count(), rows.len());
        self.rows = rows;
        cx.notify();
    }

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (left, right) = gutters(window);
        let row = match self.rows[ix].clone() {
            Row::Top => self.top(window, cx),
            Row::Day(name) => heading(name, cx).pt(px(24.)).pb(px(8.)),
            Row::New(found) => {
                let label = found.entry.label(found.work.kind);
                let about = if found.entry.name.is_empty() || found.entry.name.starts_with(&label) {
                    label
                } else {
                    format!("{label} · {}", found.entry.name)
                };
                let (work, key) = (found.work.clone(), found.entry.key());
                let line = line(ix, &found.work, about, found.at, found.done, window, cx)
                    .on_click(move |_, window, cx| open(&work, &key, window, cx))
                    .on_aux_click({
                        let work = found.work.clone();
                        move |event, window, cx| work_menu(work.clone(), event.position(), window, cx)
                    });
                div().child(line)
            }
            Row::Opened(opened) => {
                let (work, progress, at) = *opened;
                let how_far = match work.kind {
                    _ if progress.done => "finished".to_owned(),
                    Kind::Anime => format!("{} min left", ((progress.total - progress.position) / 60.).ceil().max(1.)),
                    // Backups of other apps do not say how many pages there are.
                    Kind::Manga if progress.total == 0. => format!("page {}", progress.position),
                    Kind::Manga => format!("page {} of {}", progress.position, progress.total),
                };
                let about = format!("{} · {how_far}", progress.label);
                let (target, key) = (work.clone(), progress.entry.clone());
                let line = line(ix, &work, about, at, false, window, cx)
                    .on_click(move |_, window, cx| open(&target, &key, window, cx))
                    .on_aux_click(move |event, window, cx| {
                        history_menu(work.clone(), progress.clone(), event.position(), window, cx)
                    });
                div().child(line)
            }
            Row::Bottom => self.bottom(cx).pb(safe_bottom(window)),
        };
        div().pl(left).pr(right).child(row.w_full().max_w(px(860.))).into_any_element()
    }

    fn top(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let about = updates::running(cx).map(|(done, total)| format!("Looking for new ones, {done} of {total}"));
        let parts = segmented(
            "part",
            &[(Part::New, "New"), (Part::History, "History")],
            self.part,
            cx,
            cx.listener(|page, part, _, cx| {
                page.part = *part;
                page.refresh(cx);
            }),
        );
        let action = match self.part {
            Part::New => icon_button("look", "refresh-cw", "Look for new episodes and chapters", cx)
                .on_click(|_, _, cx| updates::check(true, cx)),
            Part::History => icon_button("clear", "trash-2", "Clear history", cx).on_click(|event, window, cx| {
                menu("What you finished stays finished", event.position(), window, cx, |_| {
                    vec![Item::new("Clear all of history", "trash-2", |_, cx| forget(None, None, cx))]
                })
            }),
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_end()
                    .justify_between()
                    .child(page_title("Activity", about, window, cx))
                    .child(action.bg(colors.raised)),
            )
            .child(parts)
    }

    fn bottom(&self, cx: &mut Context<Self>) -> Div {
        // The top and the bottom only.
        if self.rows.len() > 2 {
            return div();
        }
        match self.part {
            Part::New => div()
                .pt(px(20.))
                .child(notice(
                    "bell",
                    "Nothing new yet",
                    "Komado looks for new episodes and chapters of the titles in your library, and lists them here.",
                    cx,
                ))
                .child(
                    div().flex().child(
                        button("library", "Open library", Some("library"), Tone::Quiet, cx)
                            .on_click(|_, window, cx| go(Route::Tab(Tab::Library), window, cx)),
                    ),
                ),
            Part::History => {
                let text = "What you read and watch shows up here, so you can go back to it.";
                div().pt(px(20.)).child(notice("history", "No history", text, cx))
            }
        }
    }
}

/// One episode or chapter of a title: its cover, what it is, and when.
fn line(
    ix: usize,
    work: &Work,
    about: String,
    at: i64,
    faded: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let colors = palette(cx);
    let cover = ArtKey::cover(work, Fit::Thumb);
    pressable(div().id(("line", ix)), format!("{}, {about}", work.title), cx)
        .flex()
        .items_center()
        .gap(px(14.))
        .mx(px(-10.))
        .p(px(8.))
        .rounded(PANEL)
        .hover(|s| s.bg(colors.raised))
        .active(|s| s.opacity(0.8))
        .when(faded, |el| el.opacity(0.55))
        .child(div().flex_none().w(px(46.)).h(px(66.)).child(picture(
            cover.as_ref(),
            px(8.),
            colors.raised,
            window,
            cx,
        )))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).truncate().child(work.title.clone()))
                .child(div().text_size(px(14.)).truncate().text_color(colors.muted).child(about)),
        )
        .child(div().flex_none().text_size(px(13.)).text_color(colors.muted).child(relative_time((at - now()).min(-1))))
}

/// Straight to the episode or chapter, if the list it is in is known.
fn open(work: &Work, key: &str, window: &Window, cx: &mut App) {
    let entries = Core::get(cx).store.entries(&work.key).unwrap_or_default();
    let route = match entries.iter().position(|entry| entry.key() == key) {
        Some(ix) => Route::Entry { work: work.clone(), entries: Arc::new(entries), ix },
        None => Route::Title { work: work.clone(), resume: false },
    };
    go(route, window, cx);
}

fn forget(work: Option<&str>, entry: Option<&str>, cx: &mut App) {
    if let Err(error) = Core::get(cx).store.forget(work, entry) {
        log::error!("changing history: {error}");
    }
    refresh(cx);
}

fn history_menu(work: Work, progress: Progress, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu(work.title.clone(), at, window, cx, move |_| {
        let (page, key, entry) = (work.clone(), work.key.clone(), progress.entry.clone());
        let all = work.key.clone();
        vec![
            Item::new("Open its page", "info", move |window, cx| {
                go(Route::Title { work: page.clone(), resume: false }, window, cx)
            }),
            Item::new("Take this out of history", "x", move |_, cx| forget(Some(&key), Some(&entry), cx)),
            Item::new("Take the whole title out", "trash-2", move |_, cx| forget(Some(&all), None, cx)),
        ]
    });
}

/// shortcut: days in UTC, use the system's time zone if "Today" is noticed to turn at the wrong hour.
fn days_ago(at: i64) -> i64 {
    now().div_euclid(86_400) - at.div_euclid(86_400)
}

fn day_name(age: i64) -> String {
    match age {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => format!("{age} days ago"),
        7..=13 => "Last week".into(),
        14..=30 => format!("{} weeks ago", age / 7),
        31..=60 => "Last month".into(),
        _ => format!("{} months ago", age / 30),
    }
}

impl Render for Activity {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rows.is_empty() {
            self.refresh(cx);
        }
        list(self.list.clone(), cx.processor(Self::row)).size_full()
    }
}
