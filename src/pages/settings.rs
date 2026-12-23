use crate::core::Core;
use crate::theme::palette;
use crate::ui::*;
use crate::updates::EVERY;
use gpui::{prelude::*, *};

const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("ja", "日本語"),
    ("es", "Español"),
    ("pt-BR", "Português (Brasil)"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("id", "Indonesia"),
    ("tr", "Türkçe"),
    ("ru", "Русский"),
    ("ar", "العربية"),
    ("hi", "हिन्दी"),
    ("ko", "한국어"),
    ("zh", "中文"),
];

pub struct Settings;

impl Settings {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self
    }
}

type Choice = (&'static str, &'static str);

/// One setting: what it is, and the values it can have.
fn setting(
    key: &'static str,
    title: &'static str,
    about: &'static str,
    choices: &[Choice],
    fallback: &str,
    cx: &mut Context<Settings>,
) -> Div {
    let colors = palette(cx);
    let now = Core::get(cx).store.setting(key).unwrap_or_else(|| fallback.to_owned());
    panel(cx)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(heading(title, cx).text_size(px(17.)))
        .child(div().text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(about))
        .child(div().flex().flex_wrap().gap(px(8.)).pt(px(12.)).children(choices.iter().enumerate().map(
            |(ix, (value, label))| {
                let value = *value;
                chip((key, ix), *label, now == value, cx).on_click(cx.listener(move |_, _, _, cx| {
                    if let Err(error) = Core::get(cx).store.set_setting(key, value) {
                        log::error!("saving {key}: {error}");
                    }
                    cx.notify();
                }))
            },
        )))
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let (left, right) = gutters(window);
        div()
            .id("settings")
            .size_full()
            .overflow_y_scroll()
            .pl(left)
            .pr(right)
            .pb(safe_bottom(window))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .max_w(px(760.))
                    .child(page_title("Settings", None::<&str>, window, cx).pb(px(8.)))
                    .child(setting(
                        "language",
                        "Language of sources",
                        "Only sources in this language, and those with several, are searched.",
                        LANGUAGES,
                        "en",
                        cx,
                    ))
                    .child(setting(
                        "reader.layout",
                        "Comic pages",
                        "Komado picks one from the shape of the pages. A series keeps what you choose while reading it.",
                        &[("", "Automatic"), ("pages", "One at a time"), ("strip", "One long strip")],
                        "",
                        cx,
                    ))
                    .child(setting(
                        "reader.direction",
                        "Reading direction",
                        "Which side the next page is on.",
                        &[("rtl", "Right to left"), ("ltr", "Left to right")],
                        "rtl",
                        cx,
                    ))
                    .child(setting(
                        "updates.every",
                        "Look for new episodes and chapters",
                        "Of the titles in your library, when Komado opens. What is new is listed under Activity.",
                        EVERY,
                        "12",
                        cx,
                    ))
                    .child(setting(
                        "updates.notify",
                        "Notifications",
                        "Tells you through the system when something new is out.",
                        &[("1", "On"), ("0", "Off")],
                        "1",
                        cx,
                    ))
                    .child(setting(
                        "incognito",
                        "Incognito",
                        "While it is on, nothing you open is remembered: no history and no progress.",
                        &[("0", "Off"), ("1", "On")],
                        "0",
                        cx,
                    ))
                    .child(setting(
                        "adult",
                        "18+ extensions",
                        "Whether repositories list the ones marked as adult.",
                        &[("0", "Hide"), ("1", "Show")],
                        "0",
                        cx,
                    ))
                    .child(
                        panel(cx)
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(px(12.))
                            .child(heading("About", cx).text_size(px(17.)))
                            .child(
                                div().text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(concat!(
                                    "Komado ",
                                    env!("CARGO_PKG_VERSION"),
                                    ". Free software under the GPL, version 3 or later. Titles and artwork come from AniList. The extension host comes from SCANCORE."
                                )),
                            )
                            .child(
                                button("source-code", "Source code", Some("external-link"), Tone::Quiet, cx)
                                    .on_click(|_, _, cx| cx.open_url(env!("CARGO_PKG_REPOSITORY"))),
                            ),
                    ),
            )
    }
}
