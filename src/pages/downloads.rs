use crate::app::{Route, go, refresh};
use crate::art::{ArtKey, Fit};
use crate::core::Core;
use crate::downloads::{self, Download, State, size};
use crate::mascot::Pose;
use crate::model::Work;
use crate::overlay::{Item, menu, say};
use crate::theme::palette;
use crate::ui::*;
use anyhow::Result;
use gpui::{prelude::*, *};

/// What is on the device of one title.
#[derive(Clone)]
struct Kept {
    work: Work,
    keys: Vec<String>,
    bytes: u64,
}

#[derive(Clone)]
enum Row {
    Top,
    Heading(&'static str),
    Coming(Box<Download>),
    Kept(Box<Kept>),
    Bottom,
}

pub struct Downloads {
    rows: Vec<Row>,
    list: ListState,
}

impl Downloads {
    pub fn new() -> Self {
        Self { rows: Vec::new(), list: ListState::new(0, ListAlignment::Top, px(500.)) }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let all = Core::get(cx).store.downloads().unwrap_or_default();
        let mut kept: Vec<Kept> = Vec::new();
        let mut rows = vec![Row::Top];
        for download in all {
            if download.state != State::Done {
                if rows.len() == 1 {
                    rows.push(Row::Heading("On the way"));
                }
                rows.push(Row::Coming(Box::new(download)));
                continue;
            }
            let (key, bytes) = (download.entry.key(), download.bytes);
            match kept.iter_mut().find(|kept| kept.work.key == download.work.key) {
                Some(kept) => {
                    kept.keys.push(key);
                    kept.bytes += bytes;
                }
                None => kept.push(Kept { work: download.work, keys: vec![key], bytes }),
            }
        }
        if !kept.is_empty() {
            rows.push(Row::Heading("On this device"));
            rows.extend(kept.into_iter().map(|kept| Row::Kept(Box::new(kept))));
        }
        rows.push(Row::Bottom);
        // The same rows with other numbers keep their place.
        if rows.len() != self.rows.len() {
            self.list.splice(0..self.list.item_count(), rows.len());
        }
        self.rows = rows;
        cx.notify();
    }

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (left, right) = column(window);
        let row = match self.rows[ix].clone() {
            Row::Top => self.top(window, cx),
            Row::Heading(name) => heading(name, cx).pt(px(24.)).pb(px(8.)),
            Row::Coming(download) => coming(ix, *download, window, cx),
            Row::Kept(kept) => on_device(ix, *kept, window, cx),
            Row::Bottom => {
                let empty = self.rows.len() == 2;
                let text = "Use the arrow beside a chapter or an episode, and it can be read or watched without a \
                            connection.";
                let end = div().pb(safe_bottom(window));
                if empty { end.pt(px(20.)).child(notice(Pose::Sleep, "Nothing downloaded", text, cx)) } else { end }
            }
        };
        div().pl(left).pr(right).child(row.w_full()).into_any_element()
    }

    fn top(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let core = Core::get(cx);
        let waiting = self.rows.iter().any(|row| matches!(row, Row::Coming(d) if d.state == State::Waiting));
        let bytes: u64 = self.rows.iter().map(|row| if let Row::Kept(kept) = row { kept.bytes } else { 0 }).sum();
        let paused = core.flag("downloads.paused");
        let (name, label) = if paused { ("play", "Go on downloading") } else { ("pause", "Pause downloads") };
        let about = (bytes > 0).then(|| format!("{} on this device", size(bytes)));
        let failed: Vec<(String, String)> = self
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Coming(download) if download.state == State::Failed => {
                    Some((download.work.key.clone(), download.entry.key()))
                }
                _ => None,
            })
            .collect();
        let acts = div()
            .flex()
            .flex_none()
            .gap(px(8.))
            .when(!failed.is_empty(), |el| {
                let again = failed.clone();
                el.child(filled_icon_button("retry", "refresh-cw", "Try the failed again", colors.raised, cx).on_click(
                    move |_, _, cx| {
                        let core = Core::get(cx);
                        settle(again.iter().try_for_each(|(work, key)| downloads::retry(&core, work, key)), cx);
                    },
                ))
                .child(
                    filled_icon_button("clear", "circle-x", "Take the failed off the list", colors.raised, cx)
                        .on_click(move |_, _, cx| {
                            let core = Core::get(cx);
                            let gone = failed
                                .iter()
                                .try_for_each(|(work, key)| downloads::remove(&core, work, std::slice::from_ref(key)));
                            settle(gone, cx);
                        }),
                )
            })
            .when(waiting, |el| {
                el.child(
                    filled_icon_button("pause", name, label, colors.raised, cx)
                        .on_click(move |_, _, cx| settle(downloads::set_paused(&Core::get(cx), !paused), cx)),
                )
            });
        page_title("Downloads", about, Some(acts.into_any_element()), window, cx)
    }
}

/// Says why something did not work, and draws the page again.
fn settle(result: Result<()>, cx: &mut App) {
    if let Err(error) = result {
        say(error.to_string(), cx);
    }
    refresh(cx);
}

fn line(ix: usize, work: &Work, about: String, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let colors = palette(cx);
    let cover = ArtKey::cover(work, Fit::Thumb);
    let target = work.clone();
    pressable(div().id(("line", ix)), format!("{}, {about}", work.title), cx)
        .flex()
        .items_center()
        .gap(px(16.))
        .mx(px(-10.))
        .p(px(8.))
        .rounded(PANEL)
        .hover(|s| s.bg(colors.raised))
        .active(|s| s.opacity(0.8))
        .child(div().flex_none().w(px(46.)).h(px(66.)).child(picture(cover.as_ref(), SMALL, colors.raised, window, cx)))
        .on_click(move |_, window, cx| go(Route::Title { work: target.clone(), resume: false }, window, cx))
}

fn words(title: &str, about: String, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).truncate().child(title.to_owned()))
        .child(div().text_size(px(14.)).line_clamp(2).text_ellipsis().text_color(colors.muted).child(about))
}

fn coming(ix: usize, download: Download, window: &mut Window, cx: &mut App) -> Div {
    let colors = palette(cx);
    let core = Core::get(cx);
    let Download { work, entry, state, error, bytes, .. } = &download;
    let label = entry.label(work.kind);
    let about = match (state, error) {
        (State::Failed, Some(error)) => format!("{label} · {error}"),
        _ if *bytes > 0 => format!("{label} · {} so far", size(*bytes)),
        _ if core.queue.is_running() => label,
        _ if downloads::waits_for_wifi(&core) => format!("{label} · waits for Wi-Fi"),
        _ => format!("{label} · paused"),
    };
    let (key, id) = (work.key.clone(), entry.key());
    let again = (*state == State::Failed).then(|| {
        let (key, id) = (key.clone(), id.clone());
        icon_button(("again", ix), "refresh-cw", "Try again", cx).on_click(move |_, _, cx| {
            cx.stop_propagation();
            settle(downloads::retry(&Core::get(cx), &key, &id), cx);
        })
    });
    let cancel = icon_button(("cancel", ix), "x", "Do not download this", cx).on_click(move |_, _, cx| {
        cx.stop_propagation();
        settle(downloads::remove(&Core::get(cx), &key, std::slice::from_ref(&id)), cx);
    });
    let progress = (*bytes > 0 && *state == State::Waiting)
        .then(|| div().pt(px(4.)).max_w(px(420.)).child(bar(download.fraction(), &colors)));
    div().child(
        line(ix, work, about.clone(), window, cx)
            .child(words(&work.title, about, cx).children(progress))
            .children(again)
            .child(cancel),
    )
}

fn on_device(ix: usize, kept: Kept, window: &mut Window, cx: &mut App) -> Div {
    let unit = kept.work.kind.unit().to_lowercase();
    let count = match kept.keys.len() {
        1 => format!("1 {unit}"),
        count => format!("{count} {unit}s"),
    };
    let about = format!("{count} · {}", size(kept.bytes));
    let (title, keys, key) = (kept.work.title.clone(), kept.keys, kept.work.key.clone());
    let own = key.clone();
    let show = (!cfg!(target_os = "android")).then(|| {
        icon_button(("folder", ix), "folder-open", "Show in its folder", cx).on_click(move |_, _, cx| {
            cx.stop_propagation();
            let there = Core::get(cx).store.downloads_of(&own).unwrap_or_default();
            if let Some(download) = there.iter().find(|download| download.state == State::Done) {
                cx.reveal_path(std::path::Path::new(&download.folder));
            }
        })
    });
    let remove = icon_button(("remove", ix), "trash-2", "Remove from this device", cx).on_click(
        move |event: &ClickEvent, window, cx| {
            cx.stop_propagation();
            let (key, keys, label) = (key.clone(), keys.clone(), format!("Remove {count}"));
            menu(title.clone(), event.position(), window, cx, move |_| {
                let (key, keys) = (key.clone(), keys.clone());
                vec![Item::new(label.clone(), "trash-2", move |_, cx| {
                    settle(downloads::remove(&Core::get(cx), &key, &keys), cx)
                })]
            });
        },
    );
    div().child(
        line(ix, &kept.work, about.clone(), window, cx)
            .child(words(&kept.work.title, about, cx))
            .children(show)
            .child(remove),
    )
}

impl Render for Downloads {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rows.is_empty() {
            self.refresh(cx);
        }
        list(self.list.clone(), cx.processor(Self::row)).size_full()
    }
}
