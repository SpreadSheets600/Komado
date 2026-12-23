use crate::anilist::{self, Airing, civil};
use crate::app::{Route, go};
use crate::art::{ArtKey, Fit};
use crate::core::Core;
use crate::mascot::Pose;
use crate::pages::library::work_menu;
use crate::pixel::stepped;
use crate::store::now;
use crate::theme::{DISPLAY, palette};
use crate::ui::*;
use gpui::{prelude::*, *};
use std::collections::HashSet;

const DAY: i64 = 86_400;
/// Broadcasts move now and then.
const FRESH: i64 = 3 * 3600;

/// What airs on each day of the week.
pub struct Calendar {
    /// Days from today.
    day: i64,
    /// Only titles in the library.
    own: bool,
    library: HashSet<String>,
    /// Seconds the clock here is ahead of UTC.
    offset: i64,
    airing: Vec<Airing>,
    error: Option<String>,
    loading: bool,
    list: ListState,
    load: Task<()>,
}

impl Calendar {
    pub fn new() -> Self {
        Self {
            day: 0,
            own: false,
            library: HashSet::new(),
            offset: 0,
            airing: Vec::new(),
            error: None,
            loading: false,
            list: ListState::new(0, ListAlignment::Top, px(500.)),
            load: Task::ready(()),
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        self.library = store.library().unwrap_or_default().into_iter().map(|saved| saved.work.key).collect();
        self.offset = store.clock_offset();
        self.show(self.day, cx);
    }

    /// When a day here starts.
    fn start(&self, day: i64) -> i64 {
        ((now() + self.offset).div_euclid(DAY) + day) * DAY - self.offset
    }

    fn show(&mut self, day: i64, cx: &mut Context<Self>) {
        if day != self.day {
            self.airing.clear();
        }
        self.day = day;
        self.error = None;
        self.loading = false;
        self.load = Task::ready(());
        cx.notify();
        let core = Core::get(cx);
        let from = self.start(day);
        let key = format!("airing:{from}");
        if let Some((airing, age)) = core.store.cached::<Vec<Airing>>(&key) {
            self.airing = airing;
            if age < FRESH {
                return;
            }
        }
        self.loading = true;
        self.load = cx.spawn(async move |this, cx| {
            let found = blocking::unblock(move || {
                let found = anilist::airing_day(&core, from)?;
                core.store.cache(&key, &found)?;
                anyhow::Ok(found)
            })
            .await;
            this.update(cx, |page, cx| {
                page.loading = false;
                match found {
                    Ok(found) => page.airing = found,
                    Err(error) => page.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn shown(&self) -> Vec<Airing> {
        self.airing.iter().filter(|a| !self.own || self.library.contains(&a.work.key)).cloned().collect()
    }

    fn top(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (left, right) = column(window);
        let days = (-1..=6).map(|day| {
            let at = self.start(day) + self.offset;
            let name = match day {
                0 => "Today",
                _ => weekday(at),
            };
            let on = day == self.day;
            let (bg, name_color, color) = if on {
                (colors.accent, colors.on_accent, colors.on_accent)
            } else {
                (colors.raised, colors.muted, colors.text)
            };
            let (_, _, number) = civil(at);
            let el = pressable(div().id(("day", (day + 1) as usize)), format!("{name} {number}"), cx);
            stepped(el, bg, colors.text.opacity(if on { 0. } else { 0.06 }))
                .aria_selected(on)
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(68.))
                .h(px(76.))
                .active(|s| s.opacity(0.8))
                .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(name_color).child(name))
                .child(
                    div()
                        .font_family(DISPLAY)
                        .text_size(px(34.))
                        .line_height(px(32.))
                        .text_color(color)
                        .child(number.to_string()),
                )
                .on_click(cx.listener(move |page, _, _, cx| {
                    page.show(day, cx);
                    page.list.scroll_to(ListOffset::default());
                }))
        });
        let own = segmented(
            "own",
            &[(false, "Everything"), (true, "In my library")],
            self.own,
            cx,
            cx.listener(|page, own, _, cx| {
                page.own = *own;
                cx.notify();
            }),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .pb(px(16.))
            .child(page_title("Calendar", Some("When episodes air, in your time."), None, window, cx).pl(left))
            .child(
                div()
                    .id("days")
                    .flex()
                    .gap(px(8.))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .child(div().flex_none().w(left - px(8.)))
                    .children(days)
                    .child(div().flex_none().w(right - px(8.))),
            )
            .child(div().flex().pl(left).child(own))
    }

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if ix == 0 {
            return self.top(window, cx).w_full().into_any_element();
        }
        let (left, right) = column(window);
        let shown = self.shown();
        let abreast = if two_abreast(window) { 2 } else { 1 };
        let from = (ix - 1) * abreast;
        let row = if from < shown.len() {
            let cells = (from..from + abreast).map(|ix| {
                let cell = shown.get(ix).map(|airing| {
                    // Side by side, each line of them says when it is.
                    let first = ix == 0 || ix == from && abreast > 1 || shown[ix - 1].at != airing.at;
                    self.airing(ix, airing.clone(), first, window, cx)
                });
                div().flex_1().min_w_0().children(cell)
            });
            div().flex().gap(px(24.)).children(cells.collect::<Vec<_>>())
        } else {
            self.bottom(shown.is_empty(), cx).pb(safe_bottom(window))
        };
        div().w_full().pl(left).pr(right).child(row).into_any_element()
    }

    fn airing(&self, ix: usize, airing: Airing, first: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let Airing { work, episode, at } = airing;
        let past = at <= now();
        let clock = (at + self.offset).rem_euclid(DAY);
        let clock = format!("{:02}:{:02}", clock / 3600, clock % 3600 / 60);
        let when = if past { "out now".into() } else { relative_time(at - now()) };
        let kept = self.library.contains(&work.key);
        let cover = ArtKey::cover(&work, Fit::Thumb);
        let (target, held) = (work.clone(), work.clone());
        let line = pressable(div().id(("airing", ix)), format!("{} episode {episode}, {clock}", work.title), cx)
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(16.))
            .p(px(8.))
            .rounded(PANEL)
            .hover(|s| s.bg(colors.raised))
            .active(|s| s.opacity(0.8))
            .child(div().flex_none().w(px(54.)).h(px(78.)).child(picture(
                cover.as_ref(),
                SMALL,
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
                    .gap(px(4.))
                    .child(
                        div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).truncate().child(work.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .truncate()
                            .text_color(colors.muted)
                            .child(format!("Episode {episode} · {when}")),
                    ),
            )
            .when(kept, |el| el.child(icon("bookmark-check", 24., colors.accent)))
            .on_click(move |_, window, cx| go(Route::Title { work: target.clone(), resume: false }, window, cx))
            .on_aux_click(move |event, window, cx| work_menu(held.clone(), event.position(), window, cx));
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_none()
                    .w(px(52.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(if past { colors.muted } else { colors.text })
                    .when(first, |el| el.child(clock)),
            )
            .child(line)
    }

    fn bottom(&self, empty: bool, cx: &mut Context<Self>) -> Div {
        if let Some(error) = self.error.clone() {
            return div().child(
                notice(Pose::Worry, "The calendar did not load", error, cx).child(
                    button("retry", "Try again", Some("refresh-cw"), Tone::Quiet, cx)
                        .on_click(cx.listener(|page, _, _, cx| page.show(page.day, cx))),
                ),
            );
        }
        if self.loading && self.airing.is_empty() {
            return div().child(loading("calendar-loading", cx));
        }
        let text = if self.own { "Nothing in your library airs this day." } else { "Nothing airs this day." };
        div().when(empty, |el| el.child(notice(Pose::Sleep, "A quiet day", text, cx)))
    }
}

fn weekday(at: i64) -> &'static str {
    // 1 January 1970 was a Thursday.
    ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][at.div_euclid(DAY).rem_euclid(7) as usize]
}

impl Render for Calendar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The top, the episodes, and the end.
        let rows = 2 + self.shown().len().div_ceil(if two_abreast(window) { 2 } else { 1 });
        if rows != self.list.item_count() {
            self.list.splice(0..self.list.item_count(), rows);
        }
        list(self.list.clone(), cx.processor(Self::row)).size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::weekday;

    #[test]
    fn days_have_names() {
        assert_eq!(weekday(1_798_000_000), "Wed"); // 23 December 2026
        assert_eq!(weekday(-1), "Wed");
    }
}
