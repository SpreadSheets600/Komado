use crate::app::{Route, Tab, go};
use crate::core::Core;
use crate::library::model::{Progress, Work};
use crate::library::store::{Found, now};
use crate::library::undo;
use crate::library::updates;
use crate::library::year::{Year, years};
use crate::look::art::{ArtKey, Fit};
use crate::look::mascot::Pose;
use crate::look::overlay::{Item, menu};
use crate::look::theme::{DISPLAY, palette};
use crate::look::ui::*;
use crate::pages::library::work_menu;
use crate::pages::year;
use gpui::{prelude::*, *};
use std::sync::Arc;

const LIMIT: usize = 400;

#[derive(Clone, Copy, PartialEq)]
enum Part {
    New,
    History,
    Year,
}

#[derive(Clone)]
enum Row {
    Top,
    Day(String),
    New(Box<Found>),
    Opened(Box<(Work, Progress, i64)>),
    Year,
    Bottom,
}

pub struct Activity {
    part: Part,
    rows: Vec<Row>,
    list: ListState,
    years: Option<Vec<Year>>,
    year: usize,
    counting: Task<()>,
}

impl Activity {
    pub fn new() -> Self {
        Self {
            part: Part::New,
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(500.)),
            years: None,
            year: 0,
            counting: Task::ready(()),
        }
    }

    pub fn show_year(&mut self, cx: &mut Context<Self>) {
        self.part = Part::Year;
        self.refresh(cx);
        self.list.scroll_to(ListOffset::default());
    }

    fn count(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        self.counting = cx.spawn(async move |this, cx| {
            let counted = blocking::unblock(move || {
                years(core.store.history(i64::MAX as usize).unwrap_or_default(), core.store.clock_offset())
            })
            .await;
            this.update(cx, |page, cx| {
                page.year = page.year.min(counted.len().saturating_sub(1));
                page.years = Some(counted);
                page.list.remeasure();
                cx.notify();
            })
            .ok();
        });
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        let mut rows = vec![Row::Top];
        let offset = store.clock_offset();
        let mut day = i64::MIN;
        let mut place = |at: i64, row: Row, rows: &mut Vec<Row>| {
            let age = days_ago(at, offset);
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
            Part::Year => {
                rows.push(Row::Year);
                self.count(cx);
            }
        }
        rows.push(Row::Bottom);
        replace_rows(&self.list, 0..self.list.item_count(), rows.len());
        self.rows = rows;
        cx.notify();
    }

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (left, right) = column(window);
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
                    kind => progress.place(kind),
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
            Row::Year => self.year(window, cx),
            Row::Bottom => self.bottom(cx).pb(safe_bottom(window)),
        };
        div().pl(left).pr(right).child(row.w_full()).into_any_element()
    }

    fn top(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let about = updates::running(cx).map(|(done, total)| format!("Looking for new ones, {done} of {total}"));
        let parts = segmented(
            "part",
            &[(Part::New, "New"), (Part::History, "History"), (Part::Year, "Year")],
            self.part,
            cx,
            cx.listener(|page, part, _, cx| {
                page.part = *part;
                page.refresh(cx);
            }),
        );
        let action = match self.part {
            Part::New => Some(
                icon_button("look", "refresh-cw", "Look for new episodes and chapters", cx)
                    .on_click(|_, _, cx| updates::check(true, cx)),
            ),
            Part::History => {
                Some(icon_button("clear", "trash-2", "Clear history", cx).on_click(|_, _, cx| forget(None, None, cx)))
            }
            Part::Year => None,
        };
        let action = action.map(|action| action.bg(colors.raised).into_any_element());
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(16.))
            .child(page_title("Activity", about, action, window, cx))
            .child(parts)
    }

    fn bottom(&self, cx: &mut Context<Self>) -> Div {
        if self.rows.len() > 2 {
            return div();
        }
        match self.part {
            Part::New => div().pt(px(20.)).child(
                notice(
                    Pose::Sleep,
                    "Nothing new yet",
                    "Komado looks for new episodes and chapters of the titles in your library, and lists them here.",
                    cx,
                )
                .child(
                    button("library", "Open library", Some("library"), Tone::Quiet, cx)
                        .on_click(|_, window, cx| go(Route::Tab(Tab::Library), window, cx)),
                ),
            ),
            Part::History => {
                let text = "What you read and watch shows up here, so you can go back to it.";
                div().pt(px(20.)).child(notice(Pose::Wait, "No history", text, cx))
            }
            Part::Year => div(),
        }
    }

    fn year(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(years) = &self.years else { return div().child(loading("counting", cx)) };
        let Some(year) = years.get(self.year).cloned() else {
            let text = "What you watch and read is counted on this device, and becomes a look back at your year here.";
            return div().pt(px(20.)).child(notice(Pose::Wait, "Nothing to look back at", text, cx));
        };
        let (newest, oldest) = (self.year == 0, self.year + 1 == years.len());
        let step = |id: &'static str, sign: &'static str, name: &'static str, over: bool| {
            icon_button(id, sign, name, cx).when(over, |el| el.opacity(0.3).tab_stop(false).cursor_default())
        };
        let earlier = step("earlier", "chevron-left", "The year before", oldest).when(!oldest, |el| {
            el.on_click(cx.listener(|page, _, _, cx| {
                page.year += 1;
                page.list.remeasure();
                cx.notify();
            }))
        });
        let later = step("later", "chevron-right", "The year after", newest).when(!newest, |el| {
            el.on_click(cx.listener(|page, _, _, cx| {
                page.year -= 1;
                page.list.remeasure();
                cx.notify();
            }))
        });
        let shown = year.clone();
        let keep = button("keep", "Save as a picture", Some("download"), Tone::Quiet, cx)
            .on_click(move |_, _, cx| year::save(&shown, cx));
        let number = div()
            .font_family(DISPLAY)
            .text_size(px(48.))
            .line_height(CONTROL)
            .min_w(px(90.))
            .text_center()
            .child(year.number.to_string());
        let top = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(div().flex().items_center().gap(px(4.)).ml(px(-10.)).child(earlier).child(number).child(later));
        let said = year.sentences().into_iter().map(|sentence| div().text_size(px(16.)).child(sentence));
        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .pt(px(24.))
            .child(top.child(keep))
            .child(year::figures(&year, window, cx))
            .child(year::days(&year, window, cx))
            .child(div().flex().flex_col().gap(px(6.)).children(said))
            .when(!year.titles.is_empty(), |el| {
                el.child(heading("Most of it went to", cx)).child(year::titles(&year, window, cx))
            })
    }
}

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
        .gap(px(16.))
        .mx(px(-10.))
        .p(px(8.))
        .rounded(PANEL)
        .hover(|s| s.bg(colors.raised))
        .active(|s| s.opacity(0.8))
        .when(faded, |el| el.opacity(0.55))
        .child(div().flex_none().w(px(46.)).h(px(66.)).child(picture(cover.as_ref(), SMALL, colors.raised, window, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).truncate().child(work.title.clone()))
                .child(div().text_size(px(14.)).truncate().text_color(colors.muted).child(about)),
        )
        .child(div().flex_none().text_size(px(13.)).text_color(colors.muted).child(relative_time((at - now()).min(-1))))
}

fn open(work: &Work, key: &str, window: &Window, cx: &mut App) {
    let entries = Core::get(cx).store.entries(&work.key).unwrap_or_default();
    let route = match entries.iter().position(|entry| entry.key() == key) {
        Some(ix) => Route::Entry { work: work.clone(), entries: Arc::new(entries), ix, page: None },
        None => Route::Title { work: work.clone(), resume: false },
    };
    go(route, window, cx);
}

fn forget(work: Option<&str>, entry: Option<&str>, cx: &mut App) {
    let works = match work {
        Some(work) => vec![work.to_owned()],
        None => Core::get(cx).store.opened().unwrap_or_default(),
    };
    let text = "Out of history. What you finished stays finished.";
    undo::change(text, &works, |core| core.store.forget(work, entry), |_| (), cx);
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

fn days_ago(at: i64, offset: i64) -> i64 {
    (now() + offset).div_euclid(86_400) - (at + offset).div_euclid(86_400)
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rows.is_empty() {
            self.refresh(cx);
        }
        let rows = list(self.list.clone(), cx.processor(Self::row));
        tall(&self.list, rows, None, window, cx)
    }
}
