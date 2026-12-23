use crate::app::refresh;
use crate::core::Core;
use crate::downloads;
use crate::extensions;
use crate::overlay::say;
use crate::pages::{
    keeping::{backups, locking, own_files, pictures, words},
    tracking::accounts,
};
use crate::pixel::{STEP, block};
use crate::theme::{ACCENTS, Base, Theme, palette, palette_in};
use crate::ui::*;
use crate::updates::{EVERY, ONLY};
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

#[derive(Clone, Copy, PartialEq)]
enum Part {
    General,
    Reading,
    Watching,
    Library,
    Accounts,
    About,
}

const PARTS: [(Part, &str, &str); 6] = [
    (Part::General, "General", "palette"),
    (Part::Reading, "Reading", "book-open"),
    (Part::Watching, "Watching", "tv"),
    (Part::Library, "Library", "library"),
    (Part::Accounts, "Accounts", "user"),
    (Part::About, "About", "info"),
];

pub struct Settings {
    part: Part,
    scroll: ScrollHandle,
}

impl Settings {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self { part: Part::General, scroll: ScrollHandle::new() }
    }

    fn show(&mut self, part: Part, cx: &mut Context<Self>) {
        self.part = part;
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    /// Opens on the keyboard's shortcuts.
    pub fn show_keys(&mut self, cx: &mut Context<Self>) {
        self.show(Part::About, cx);
    }
}

type Choice = (&'static str, &'static str);

fn save(key: &str, value: &str, cx: &mut App) {
    let core = Core::get(cx);
    if let Err(error) = core.store.set_setting(key, value) {
        log::error!("saving {key}: {error}");
    }
    cx.global_mut::<Theme>().read(&core.store);
    cx.refresh_windows();
    if key == "language" {
        keep_own(cx);
    }
}

/// Has what comes with Komado here, in the language chosen.
pub fn keep_own(cx: &mut App) {
    let core = Core::get(cx);
    cx.spawn(async move |cx| {
        if let Err(error) = extensions::keep_own(core).await {
            log::warn!("installing what comes with Komado: {error}");
        }
        cx.update(refresh);
    })
    .detach();
}

/// A box with the name of a setting and what it does.
fn about(title: &'static str, text: &'static str, cx: &App) -> Div {
    panel(cx)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(heading(title, cx).text_size(px(25.)))
        .child(div().text_size(px(14.)).line_height(px(21.)).text_color(palette(cx).muted).child(text))
}

/// One setting: what it is, and the values it can have.
fn setting(
    key: &'static str,
    title: &'static str,
    text: &'static str,
    choices: &[Choice],
    fallback: &str,
    cx: &App,
) -> Div {
    let now = Core::get(cx).store.setting(key).unwrap_or_else(|| fallback.to_owned());
    about(title, text, cx).child(div().flex().flex_wrap().gap(px(8.)).pt(px(12.)).children(
        choices.iter().enumerate().map(|(ix, (value, label))| {
            let value = *value;
            chip((key, ix), *label, now == value, cx).on_click(move |_, _, cx| save(key, value, cx))
        }),
    ))
}

pub fn language(cx: &App) -> Div {
    setting(
        "language",
        "Language of sources",
        "Only sources in this language, and those with several, are searched.",
        LANGUAGES,
        "en",
        cx,
    )
}

/// How light the app is, and its colour.
pub fn look(cx: &App) -> Div {
    let colors = palette(cx);
    let store = &Core::get(cx).store;
    let (base, _) = crate::theme::chosen(store);
    let accent = store.setting("look.accent").unwrap_or_default();
    let bases = [(Base::Dark, "", "Dark"), (Base::Black, "black", "Black"), (Base::Light, "light", "Light")];
    let bases = bases.map(|(own, value, label)| {
        let on = own == base;
        pressable(div().id(label), label, cx)
            .aria_selected(on)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .max_w(px(200.))
            .gap(px(8.))
            .rounded(PANEL)
            .p(px(4.))
            .active(|s| s.opacity(0.8))
            .child(sketch(own, on, cx))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_center()
                    .text_color(if on { colors.text } else { colors.muted })
                    .child(label),
            )
            .on_click(move |_, _, cx| save("look.theme", value, cx))
    });
    let swatches = ACCENTS.iter().map(|(id, name, color)| {
        let on = accent == *id;
        let shown = palette_in(base, cx).surface;
        pressable(div().id(*id), *name, cx)
            .aria_selected(on)
            .size(px(38.))
            .flex_none()
            .p(px(4.))
            .active(|s| s.opacity(0.7))
            .child(
                div()
                    .relative()
                    .size_full()
                    .child(block(*color, STEP))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on, |el| el.child(icon("check", 24., shown))),
            )
            .on_click(move |_, _, cx| save("look.accent", id, cx))
    });
    about("Look", "By default the app takes the colour of the title it shows.", cx)
        .child(div().flex().gap(px(8.)).pt(px(12.)).mx(px(-4.)).children(bases))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .pt(px(12.))
                .child(
                    chip("artwork", "From the artwork", accent.is_empty(), cx)
                        .on_click(|_, _, cx| save("look.accent", "", cx)),
                )
                .children(swatches),
        )
}

/// The app this light, in small.
fn sketch(base: Base, on: bool, cx: &App) -> Div {
    let own = palette_in(base, cx);
    let covers = (0..4).map(|ix| {
        div().flex_1().h(px(34.)).rounded(SMALL).bg(if ix == 0 { own.accent.opacity(0.75) } else { own.raised })
    });
    div()
        .h(px(104.))
        .rounded(PANEL)
        .overflow_hidden()
        .border_2()
        .border_color(if on { palette(cx).accent } else { palette(cx).line })
        .bg(own.bg)
        .p(px(12.))
        .flex()
        .flex_col()
        .justify_end()
        .gap(px(8.))
        .child(div().w(relative(0.62)).h(px(9.)).bg(own.text))
        .child(div().w(relative(0.4)).h(px(6.)).bg(own.muted))
        .child(div().flex().gap(px(6.)).pt(px(4.)).children(covers))
}

/// What the keyboard does where.
fn keys(cx: &App) -> Div {
    let colors = palette(cx);
    let search = if cfg!(target_os = "macos") { "⌘F or /" } else { "Ctrl F or /" };
    let sidebar = if cfg!(target_os = "macos") { "⌘B" } else { "Ctrl B" };
    let places: [(&str, &[(&str, &str)]); 3] = [
        (
            "Everywhere",
            &[
                (search, "Search"),
                ("Tab", "Next control"),
                ("Esc", "Back"),
                (sidebar, "Show or hide the sidebar"),
                ("?", "This list"),
                ("Right click", "More about a title"),
            ],
        ),
        (
            "Manga",
            &[
                ("← →", "Turn the page"),
                ("Space, ↑ ↓", "Go down and up"),
                ("N, P", "Next and previous chapter"),
                ("+ − 0", "Zoom"),
                ("A", "Scroll by itself"),
                ("B", "Bookmark the page"),
                ("S", "Settings"),
                ("F", "Whole screen"),
            ],
        ),
        (
            "Anime",
            &[
                ("Space or K", "Play and pause"),
                ("← →", "5 seconds back and on"),
                ("J, L", "10 seconds back and on"),
                ("↑ ↓, M", "Volume and mute"),
                ("N, P", "Next and previous episode"),
                ("Z, X", "Subtitles earlier and later"),
                ("[ ]", "Slower and faster"),
                ("0 to 9", "Jump to a tenth of it"),
                (", .", "One picture back and on, while paused"),
                ("S", "Save the picture"),
                ("I", "Small window over the others"),
                ("F", "Whole screen"),
            ],
        ),
    ];
    panel(cx).flex().flex_col().gap(px(16.)).child(heading("Keyboard", cx)).children(places.map(|(place, keys)| {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(13.)).text_color(colors.muted).child(place.to_owned()))
            .children(keys.iter().map(|(key, does)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .text_size(px(14.))
                    .child(
                        div().w(px(130.)).flex_none().flex().child(
                            div()
                                .px(px(8.))
                                .rounded(SMALL)
                                .bg(colors.raised)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(key.to_string()),
                        ),
                    )
                    .child(div().child(does.to_string()))
            }))
    }))
}

/// Where downloads go.
fn folder(cx: &mut Context<Settings>) -> Div {
    let colors = palette(cx);
    let now = downloads::root(&Core::get(cx)).display().to_string();
    let choose = cx.listener(|_, _, _, cx| {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Download here".into()),
        });
        cx.spawn(async move |page, cx| {
            let saved = match chosen.await {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.first() else { return };
                    let core = cx.update(|cx| Core::get(cx));
                    core.store.set_setting("downloads.folder", &path.to_string_lossy())
                }
                Ok(Err(error)) => Err(error),
                _ => return,
            };
            page.update(cx, |_, cx| {
                if let Err(error) = saved {
                    say(format!("The folder was not changed. {error}"), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    });
    panel(cx)
        .flex()
        .flex_col()
        .items_start()
        .gap(px(4.))
        .child(heading("Downloads folder", cx).text_size(px(25.)))
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(21.))
                .text_color(colors.muted)
                .child(format!("{now}. What is downloaded already stays where it is.")),
        )
        .child(
            div()
                .pt(px(12.))
                .child(button("folder", "Choose a folder", Some("folder-open"), Tone::Quiet, cx).on_click(choose)),
        )
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let (left, right) = column(window);
        let parts = PARTS.map(|(part, label, name)| {
            let on = part == self.part;
            let color = if on { colors.on_accent } else { colors.muted };
            chip(label, label, on, cx)
                .flex_row_reverse()
                .child(icon(name, 24., color))
                .on_click(cx.listener(move |page, _, _, cx| page.show(part, cx)))
        });
        let shown = match self.part {
            Part::General => vec![
                look(cx),
                language(cx),
                setting(
                    "look.start",
                    "Open on",
                    "The page Komado starts with.",
                    &[("", "Home"), ("manga", "Manga"), ("anime", "Anime"), ("library", "Library")],
                    "",
                    cx,
                ),
                setting(
                    "incognito",
                    "Incognito",
                    "While it is on, nothing you open is remembered: no history and no progress.",
                    &[("0", "Off"), ("1", "On")],
                    "0",
                    cx,
                ),
                setting(
                    "adult",
                    "18+ extensions",
                    "Whether repositories list the ones marked as adult.",
                    &[("0", "Hide"), ("1", "Show")],
                    "0",
                    cx,
                ),
                locking(cx),
                setting(
                    "lock.after",
                    "Lock again",
                    "Once a PIN is set, how long you can be away before it is asked for.",
                    &[
                        ("0", "At once"),
                        ("5", "After 5 minutes"),
                        ("60", "After an hour"),
                        ("start", "Only when it opens"),
                    ],
                    "5",
                    cx,
                ),
            ],
            Part::Reading => vec![
                setting(
                    "reader.layout",
                    "Manga pages",
                    "Komado picks one from the shape of the pages. A series keeps what you choose while reading it.",
                    &[
                        ("", "Automatic"),
                        ("pages", "One at a time"),
                        ("double", "Two at a time"),
                        ("strip", "One long strip"),
                    ],
                    "",
                    cx,
                ),
                setting(
                    "reader.direction",
                    "Reading direction",
                    "Which side the next page is on.",
                    &[("rtl", "Right to left"), ("ltr", "Left to right")],
                    "rtl",
                    cx,
                ),
            ]
            .into_iter()
            .chain(cfg!(target_os = "android").then(|| {
                setting(
                    "reader.volume",
                    "Volume buttons",
                    "What they do while you read.",
                    &[("", "Change the volume"), ("turn", "Turn pages")],
                    "",
                    cx,
                )
            }))
            .collect(),
            Part::Watching => vec![
                setting(
                    "player.quality",
                    "Picture quality",
                    "The best one up to this is played first. Fewer lines need less data.",
                    &[("", "Source's choice"), ("2160", "Best"), ("1080", "1080p"), ("720", "720p"), ("480", "480p")],
                    "",
                    cx,
                ),
                setting(
                    "player.voice",
                    "Voices",
                    "Which kind of episode to start with, for sources that have both.",
                    &[("", "Source's choice"), ("sub", "Original"), ("dub", "Dubbed")],
                    "",
                    cx,
                ),
                words(cx),
                setting(
                    "player.skip",
                    "Openings and endings",
                    "Where they are comes from the source, or from AniSkip.",
                    &[("button", "Show a button"), ("auto", "Skip them"), ("off", "Leave them")],
                    "button",
                    cx,
                ),
                setting(
                    "player.next",
                    "At the end of an episode",
                    "Whether the next one starts by itself. After a few of them Komado asks if you are still there.",
                    &[("1", "Play the next in 5 seconds"), ("now", "At once"), ("0", "Stop")],
                    "1",
                    cx,
                ),
                setting(
                    "player.subtitle-color",
                    "Colour of subtitles",
                    "Those drawn by the people who made them keep their own.",
                    &[("", "White"), ("yellow", "Yellow"), ("blue", "Light blue"), ("grey", "Grey")],
                    "",
                    cx,
                ),
                setting(
                    "player.subtitle-edge",
                    "Edge of subtitles",
                    "What sets them apart from the picture.",
                    &[("", "Outline"), ("thick", "Thick outline"), ("box", "Dark box")],
                    "",
                    cx,
                ),
                setting(
                    "player.decoder",
                    "Video decoding",
                    "The graphics card is faster. Change this if the picture is broken or green.",
                    &[("", "Graphics card"), ("cpu", "Processor")],
                    "",
                    cx,
                ),
            ],
            Part::Library => {
                let mut shown = vec![
                    setting(
                        "updates.every",
                        "Look for new episodes and chapters",
                        "Of the titles in your library, when Komado opens. What is new is listed under Activity.",
                        EVERY,
                        "12",
                        cx,
                    ),
                    setting(
                        "updates.only",
                        "Which titles to look at",
                        "Those that have ended are left alone. A list can be left out too: press and hold it in the library.",
                        ONLY,
                        "",
                        cx,
                    ),
                    setting(
                        "updates.notify",
                        "Notifications",
                        "Tells you through the system when something new is out.",
                        &[("1", "On"), ("0", "Off")],
                        "1",
                        cx,
                    ),
                    setting(
                        "downloads.new",
                        "Download what is new",
                        "New episodes and chapters of the titles in your library, as they are found.",
                        &[("0", "Off"), ("1", "On")],
                        "0",
                        cx,
                    ),
                    setting(
                        "downloads.ahead",
                        "Download ahead",
                        "Once you finish one, the next ones are downloaded.",
                        &[("0", "Off"), ("1", "Next one"), ("2", "Next 2"), ("3", "Next 3"), ("5", "Next 5")],
                        "0",
                        cx,
                    ),
                    setting(
                        "downloads.clear",
                        "Remove downloads you finished",
                        "Makes room as soon as you leave a finished episode or chapter.",
                        &[("0", "Off"), ("1", "On")],
                        "0",
                        cx,
                    ),
                ];
                if cfg!(target_os = "android") {
                    shown.push(setting(
                        "downloads.wifi",
                        "Download over",
                        "Mobile data may cost you. With Wi-Fi only, downloads wait until there is some.",
                        &[("0", "Any connection"), ("1", "Wi-Fi only")],
                        "0",
                        cx,
                    ));
                } else {
                    shown.push(folder(cx));
                }
                shown.extend([own_files(cx), pictures(cx)]);
                shown
            }
            Part::Accounts => vec![accounts(cx), backups(cx)],
            Part::About => {
                let about =
                        panel(cx)
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(px(12.))
                            .child(heading("About", cx))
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
                            );
                // Phones can have keyboards too, but few do.
                if cfg!(target_os = "android") { vec![about] } else { vec![about, keys(cx)] }
            }
        };
        div()
            .id("settings")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pb(safe_bottom(window))
            .child(page_title("Settings", None::<&str>, None, window, cx).px(left))
            .child(
                div()
                    .id("parts")
                    .flex()
                    .gap(px(8.))
                    .py(px(16.))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .child(div().flex_none().w(left - px(8.)))
                    .children(parts)
                    .child(div().flex_none().w(right - px(8.))),
            )
            .child(div().pl(left).pr(right).child(if two_abreast(window) {
                let (mut first, mut second) = (Vec::new(), Vec::new());
                for (ix, one) in shown.into_iter().enumerate() {
                    if ix % 2 == 0 { first.push(one) } else { second.push(one) }
                }
                let side = |shown| div().flex_1().min_w_0().flex().flex_col().gap(px(12.)).children(shown);
                div().flex().items_start().gap(px(12.)).child(side(first)).child(side(second))
            } else {
                div().flex().flex_col().gap(px(12.)).children(shown)
            }))
    }
}
