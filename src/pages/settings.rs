use crate::app::refresh;
use crate::core::Core;
use crate::input::field::{FieldEvent, TextField};
use crate::library::downloads;
use crate::library::updates::{EVERY, ONLY};
use crate::lists::anilist_sync;
use crate::look::art;
use crate::look::mascot::Pose;
use crate::look::overlay::{Item, menu, say};
use crate::look::pixel::{STEP, block, stepped};
use crate::look::theme::{ACCENTS, Base, DISPLAY, Theme, palette, palette_in};
use crate::look::ui::*;
use crate::pages::{
    browse::field,
    keeping::{backups, locking, own_files, pictures, words},
    listen, subtitles,
    tracking::accounts,
};
use crate::read::aloud;
use crate::read::search;
use crate::read::voice::{self, Model};
use crate::sources::extensions;
use crate::system::presence;
use crate::system::release::{self, Step, can_renew};
use gpui::{prelude::*, *};
use serde_json::{Map, Value};
use std::rc::Rc;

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
    Look,
    Reading,
    Watching,
    Library,
    Downloads,
    Sync,
    Privacy,
    About,
}

const PARTS: [(Part, &str, &str, &str); 8] = [
    (Part::Look, "Look", "palette", "look"),
    (Part::Reading, "Reading", "book-open", "reading"),
    (Part::Watching, "Watching", "tv", "watching"),
    (Part::Library, "Library", "library", "library"),
    (Part::Downloads, "Downloads", "download", "downloads"),
    (Part::Sync, "Sync", "refresh-cw", "sync"),
    (Part::Privacy, "Privacy", "shield-check", "privacy"),
    (Part::About, "About", "info", "about"),
];

pub struct Settings {
    part: Part,
    scroll: ScrollHandle,
    wanted: Entity<TextField>,
    all_events: bool,
    _typed: Subscription,
}

impl Settings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let wanted = cx.new(|cx| TextField::new("Find a setting", cx));
        let typed = cx.subscribe(&wanted, |page, _, event, cx| {
            if matches!(event, FieldEvent::Changed) {
                page.scroll.set_offset(Point::default());
                cx.notify();
            }
        });
        Self { part: Part::Look, scroll: ScrollHandle::new(), wanted, all_events: false, _typed: typed }
    }

    fn show(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        self.part = part;
        self.scroll.set_offset(Point::default());
        if !self.wanted.read(cx).text().is_empty() {
            self.wanted.update(cx, |field, cx| field.set_text("", window, cx));
        }
        cx.notify();
    }

    pub fn show_named(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((part, ..)) = PARTS.into_iter().find(|(.., own)| *own == name) {
            self.show(part, window, cx);
        }
    }

    pub fn show_all_events(&mut self, cx: &mut Context<Self>) {
        self.all_events = !self.all_events;
        cx.notify();
    }
}

pub struct Row {
    title: SharedString,
    text: SharedString,
    control: Option<AnyElement>,
    wide: bool,
    below: Option<AnyElement>,
}

impl Row {
    pub fn new(title: impl Into<SharedString>, text: impl Into<SharedString>) -> Self {
        Self { title: title.into(), text: text.into(), control: None, wide: false, below: None }
    }

    pub fn bare(what: impl IntoElement) -> Self {
        Self::new("", "").below(what)
    }

    pub fn control(self, control: impl IntoElement) -> Self {
        Self { control: Some(control.into_any_element()), ..self }
    }

    pub fn wide(self, control: impl IntoElement) -> Self {
        Self { wide: true, ..self.control(control) }
    }

    pub fn below(self, what: impl IntoElement) -> Self {
        Self { below: Some(what.into_any_element()), ..self }
    }

    fn says(&self, wanted: &str) -> bool {
        let text = format!("{} {}", self.title, self.text).to_lowercase();
        !self.title.is_empty() && wanted.split_whitespace().all(|word| text.contains(word))
    }

    fn draw(self, first: bool, narrow: bool, cx: &App) -> Div {
        let colors = palette(cx);
        let under = narrow && self.wide;
        let words = (!self.title.is_empty()).then(|| {
            let title = div().text_size(px(15.)).line_height(px(21.)).font_weight(FontWeight::SEMIBOLD);
            div().min_w_0().when(!under, |el| el.flex_1()).child(title.child(self.title)).when(
                !self.text.is_empty(),
                |el| {
                    el.child(
                        div()
                            .max_w(px(560.))
                            .text_size(px(13.5))
                            .line_height(px(20.))
                            .text_color(colors.muted)
                            .child(self.text),
                    )
                },
            )
        });
        let head = words.map(|words| {
            div()
                .flex()
                .gap(px(if under { 10. } else { 20. }))
                .map(|el| if under { el.flex_col().items_start() } else { el.items_center() })
                .child(words)
                .children(self.control.map(|control| div().flex_none().max_w_full().child(control)))
        });
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(14.))
            .py(px(14.))
            .when(!first, |el| el.border_t_1().border_color(colors.line))
            .children(head)
            .children(self.below)
    }
}

pub struct Group {
    title: &'static str,
    about: Option<&'static str>,
    rows: Vec<Row>,
}

impl Group {
    pub fn new(title: &'static str, rows: Vec<Row>) -> Self {
        Self { title, about: None, rows }
    }

    pub fn about(self, text: &'static str) -> Self {
        Self { about: Some(text), ..self }
    }

    fn draw(self, narrow: bool, cx: &App) -> Div {
        let about = self
            .about
            .map(|text| div().text_size(px(14.)).line_height(px(21.)).text_color(palette(cx).muted).child(text));
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(heading(self.title, cx))
            .children(about)
            .child(div().pt(px(8.)).child(listed(self.rows, narrow, cx)))
    }
}

pub fn listed(rows: Vec<Row>, narrow: bool, cx: &App) -> Div {
    let rows = rows.into_iter().enumerate().map(|(ix, row)| row.draw(ix == 0, narrow, cx));
    panel(cx).py(px(4.)).children(rows)
}

type Choice = (&'static str, &'static str);

fn save(key: &str, value: &str, cx: &mut App) {
    let core = Core::get(cx);
    if let Err(error) = core.store.set_setting(key, value) {
        return say(format!("That was not kept. {error}"), cx);
    }
    cx.global_mut::<Theme>().read(&core.store);
    match key {
        "language" => keep_own(cx),
        "look.calm" => cx.set_reduce_motion(value == "1"),
        key if key.starts_with("voice.") => aloud::again(),
        "art.space" => art::keep_within(&core),
        anilist_sync::LIBRARY | anilist_sync::REMOVE => anilist_sync::shortly(),
        _ => {}
    }
    cx.refresh_windows();
}

fn picker(
    id: &'static str,
    title: &'static str,
    choices: &'static [Choice],
    now: String,
    cx: &App,
    on_pick: impl Fn(&'static str, &mut App) + 'static,
) -> AnyElement {
    let longest = choices.iter().map(|(_, label)| label.chars().count()).max().unwrap_or(0);
    if choices.len() as f32 * (longest as f32 * 7.8 + 36.) < 310. {
        let chosen = choices.iter().find(|(value, _)| *value == now).map_or("", |(value, _)| *value);
        return segmented(id, choices, chosen, cx, move |value, _, cx| on_pick(value, cx)).into_any_element();
    }
    let label = choices.iter().find(|(value, _)| *value == now).map_or(now.clone(), |(_, label)| label.to_string());
    let on_pick = Rc::new(on_pick);
    let colors = palette(cx);
    stepped(pressable(div().id(id), format!("{title}: {label}"), cx), colors.raised, colors.text.opacity(0.08))
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(40.))
        .pl(px(14.))
        .pr(px(6.))
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(label)
        .child(icon("arrow-up-down", 24., colors.accent))
        .on_click(move |event, window, cx| {
            let (now, on_pick) = (now.clone(), on_pick.clone());
            menu(title, event.position(), window, cx, move |_| {
                let items = choices.iter().map(|(value, label)| {
                    let on_pick = on_pick.clone();
                    Item::choice(*label, *value == now, move |_, cx| on_pick(value, cx))
                });
                items.collect()
            });
        })
        .into_any_element()
}

fn kept(key: &str, fallback: &str, cx: &App) -> String {
    Core::get(cx).store.setting(key).unwrap_or_else(|| fallback.to_owned())
}

pub fn pick(
    key: &'static str,
    title: &'static str,
    text: &'static str,
    choices: &'static [Choice],
    fallback: &str,
    cx: &App,
) -> Row {
    Row::new(title, text).wide(picker(key, title, choices, kept(key, fallback, cx), cx, move |v, cx| save(key, v, cx)))
}

fn toggle(key: &'static str, title: &'static str, text: &'static str, usual: bool, cx: &App) -> Row {
    let on = kept(key, if usual { "1" } else { "0" }, cx) == "1";
    let switch = switch(key, title, on, cx).on_click(move |_, _, cx| save(key, if on { "0" } else { "1" }, cx));
    Row::new(title, text).control(switch)
}

const PAPER: &str = "reader.look";

fn paper(cx: &App) -> Map<String, Value> {
    serde_json::from_str(&kept(PAPER, "{}", cx)).unwrap_or_default()
}

fn change_paper(name: &str, value: Value, cx: &mut App) {
    let mut all = paper(cx);
    all.insert(name.into(), value);
    save(PAPER, &Value::Object(all).to_string(), cx);
}

fn paper_toggle(name: &'static str, title: &'static str, text: &'static str, cx: &App) -> Row {
    let on = paper(cx).get(name).and_then(Value::as_bool).unwrap_or(false);
    let switch = switch(name, title, on, cx).on_click(move |_, _, cx| change_paper(name, Value::Bool(!on), cx));
    Row::new(title, text).control(switch)
}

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

pub fn language(cx: &App) -> Row {
    pick(
        "language",
        "Language of sources",
        "Only sources in this language, and those with several, are searched.",
        LANGUAGES,
        "en",
        cx,
    )
}

pub fn look(cx: &App) -> Vec<Row> {
    let colors = palette(cx);
    let store = &Core::get(cx).store;
    let (base, _) = crate::look::theme::chosen(store);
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
            .max_w(px(230.))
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
    let artwork =
        chip("artwork", "From the artwork", accent.is_empty(), cx).on_click(|_, _, cx| save("look.accent", "", cx));
    vec![
        Row::bare(div().flex().gap(px(8.)).mx(px(-4.)).children(bases)),
        Row::new("Colour", "Komado takes the colour of the title it shows, unless you choose one.")
            .below(div().flex().flex_wrap().items_center().gap(px(8.)).child(artwork).children(swatches)),
    ]
}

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

fn keys(cx: &App) -> Div {
    let colors = palette(cx);
    let search = if cfg!(target_os = "macos") { "⌘F or /" } else { "Ctrl F or /" };
    let sidebar = if cfg!(target_os = "macos") { "⌘B" } else { "Ctrl B" };
    let surprise = if cfg!(target_os = "macos") { "⌘R" } else { "Ctrl R" };
    let undo = if cfg!(target_os = "macos") { "⌘Z" } else { "Ctrl Z" };
    let places: [(&str, &[(&str, &str)]); 5] = [
        (
            "Everywhere",
            &[
                (search, "Search"),
                ("← → ↑ ↓", "Move, and Enter opens"),
                ("Tab", "Next control"),
                ("Esc", "Back"),
                (sidebar, "Show or hide the sidebar"),
                (surprise, "A title at random"),
                (undo, "Undo, while the message is there"),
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
                ("R, held", "Look back, when reading together"),
                ("S", "Settings"),
                ("F", "Whole screen"),
                ("V", "Mute yourself, when watching together"),
            ],
        ),
        (
            "Novels",
            &[
                ("Space, ↑ ↓", "Go down and up"),
                ("L", "Read aloud, and a click on a sentence moves the voice"),
                ("M, or hold", "Mark a sentence, or write a note"),
                ("R, held", "Look back, when reading together"),
                ("/", "Search, and everything marked"),
                ("N, P", "Next and previous chapter"),
                ("+ −", "Size of the letters"),
                ("A", "Move on by itself"),
                ("S", "Settings"),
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
                ("V", "Mute yourself, when watching together"),
                ("C", "Write to the others, when watching together"),
            ],
        ),
        (
            "Controller",
            &[
                ("Cross, stick", "Move, turn pages, volume"),
                ("A", "Open, play and pause"),
                ("B", "Back"),
                ("X", "Search"),
                ("Y", "Whole screen"),
                ("LB, RB", "Controls of a video or a chapter"),
                ("LT, RT", "Back and on"),
                ("Right stick", "Scroll"),
            ],
        ),
    ];
    div().flex().flex_col().gap(px(16.)).py(px(6.)).children(places.map(|(place, keys)| {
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

fn folder(cx: &mut Context<Settings>) -> Row {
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
    Row::new("Folder", format!("{now}. What is downloaded already stays where it is."))
        .wide(button("folder", "Choose", Some("folder-open"), Tone::Quiet, cx).on_click(choose))
}

fn looks(cx: &App) -> Vec<Group> {
    vec![
        Group::new("Theme", look(cx)),
        Group::new(
            "Motion",
            vec![
                pick(
                    "look.waves",
                    "Waves behind the pages",
                    "They rest by themselves when you do nothing, or use another window.",
                    &[("", "Moving"), ("still", "Still"), ("off", "None")],
                    "",
                    cx,
                ),
                toggle("look.opening", "Opening", "The cat that builds itself when Komado starts.", true, cx),
                toggle(
                    "look.calm",
                    "Less movement",
                    "Pages, menus and pictures appear without sliding or fading.",
                    false,
                    cx,
                ),
            ],
        ),
        Group::new(
            "Layout",
            vec![
                pick(
                    "look.covers",
                    "Size of covers",
                    "On shelves, in the library and in search.",
                    &[("small", "Small"), ("", "Normal"), ("large", "Large")],
                    "",
                    cx,
                ),
                pick(
                    "look.start",
                    "Open on",
                    "The page Komado starts with.",
                    &[
                        ("", "Home"),
                        ("manga", "Manga"),
                        ("novels", "Novels"),
                        ("anime", "Anime"),
                        ("library", "Library"),
                    ],
                    "",
                    cx,
                ),
            ],
        ),
    ]
}

fn reading(cx: &App) -> Vec<Group> {
    let backdrop = paper(cx).get("backdrop").and_then(Value::as_str).unwrap_or("App").to_owned();
    let backdrops = &[("App", "As the app"), ("Black", "Black"), ("Grey", "Grey"), ("White", "White")];
    let backdrop = picker("backdrop", "Behind the pages", backdrops, backdrop, cx, |value, cx| {
        change_paper("backdrop", value.into(), cx)
    });
    let mut turning = vec![
        pick(
            "reader.layout",
            "Layout",
            "Komado picks one from the shape of the pages. A series keeps what you choose while reading it.",
            &[("", "Automatic"), ("pages", "One page"), ("double", "Two pages"), ("strip", "One long strip")],
            "",
            cx,
        ),
        pick(
            "reader.direction",
            "Direction",
            "Which side the next page is on.",
            &[("rtl", "Right to left"), ("ltr", "Left to right")],
            "rtl",
            cx,
        ),
    ];
    if cfg!(target_os = "android") {
        turning.push(pick(
            "reader.volume",
            "Volume buttons",
            "What they do while you read.",
            &[("", "Volume"), ("turn", "Turn pages")],
            "",
            cx,
        ));
    }
    turning.push(pick(
        "reader.ahead",
        "Pages loaded ahead",
        "More of them hide a slow connection. Fewer save data.",
        &[("2", "2"), ("4", "4"), ("8", "8"), ("16", "16")],
        "4",
        cx,
    ));
    vec![
        Group::new("Pages", turning),
        Group::new("Novels, read aloud", reading_aloud(cx)),
        Group::new(
            "Paper",
            vec![
                Row::new("Behind the pages", "The colour around them.").wide(backdrop),
                paper_toggle("trim", "Cut off empty borders", "Makes the drawing larger on small screens.", cx),
                paper_toggle(
                    "split",
                    "Wide pages in halves",
                    "One side after the other, when pages come one at a time.",
                    cx,
                ),
                paper_toggle("grey", "Black and white", "Takes the colour out of pages.", cx),
                paper_toggle("invert", "White pages in black", "Easier on the eyes in the dark.", cx),
            ],
        ),
    ]
}

fn reading_aloud(cx: &App) -> Vec<Row> {
    let core = Core::get(cx);
    let chosen = Model::chosen(&core);
    let mut rows: Vec<Row> =
        Model::ALL.into_iter().enumerate().map(|(ix, model)| engine(ix, model, chosen, cx)).collect();
    let people = chosen.people();
    rows.extend([
        pick(chosen.who(), "Who reads", "Press the headphones in a novel to hear them.", people, people[0].0, cx),
        pick(
            chosen.said(),
            "Who speaks",
            "Reads what people in the story say, between quotes.",
            chosen.others(),
            "",
            cx,
        ),
        pick(voice::SPEED, "How fast", "The voice stays as high as it is.", voice::SPEEDS, "1", cx),
        pick(voice::PAUSES, "Pauses", "Between sentences and paragraphs.", voice::REST, "1", cx),
    ]);
    if chosen.is_here(&core) {
        let hear =
            button("hear-voice", "Hear it", Some("play"), Tone::Quiet, cx).on_click(|_, _, cx| listen::hear_sample(cx));
        rows.push(Row::new("Try it", "Three sentences, with what is chosen here.").control(hear));
    }
    if search::is_here(&core) {
        let remove = icon_button("remove-meaning", "trash-2", "Remove search by meaning", cx).on_click(|_, _, cx| {
            if let Err(error) = search::remove(&Core::get(cx)) {
                say(format!("It was not removed. {error}"), cx);
            }
            cx.refresh_windows();
        });
        let about = format!("Finds passages in novels by what they are about. {} MB.", search::size() / 1_000_000);
        rows.push(Row::new("Search by meaning", about).control(remove));
    }
    rows
}

fn engine(ix: usize, model: Model, chosen: Model, cx: &App) -> Row {
    let about = format!("{} {} MB.", model.about(), model.size() / 1_000_000);
    let row = Row::new(model.name(), about);
    if !model.is_here(&Core::get(cx)) {
        let get = button(("get-model", ix), "Get", Some("download"), Tone::Quiet, cx)
            .on_click(move |_, window, cx| listen::get(model, window, cx));
        return row.control(get);
    }
    let remove = icon_button(("remove-model", ix), "trash-2", format!("Remove {}", model.name()), cx).on_click(
        move |_, _, cx| {
            aloud::stop();
            if let Err(error) = model.remove(&Core::get(cx)) {
                say(format!("The voice was not removed. {error}"), cx);
            }
            cx.refresh_windows();
        },
    );
    let in_use = model == chosen;
    let using = chip(("use-model", ix), if in_use { "In use" } else { "Use" }, in_use, cx)
        .on_click(move |_, _, cx| save(voice::MODEL, model.key(), cx));
    row.control(div().flex().items_center().gap(px(6.)).child(using).child(remove))
}

fn watching(cx: &App) -> Vec<Group> {
    let style = button("subtitle-style", "Change", Some("pencil"), Tone::Quiet, cx)
        .on_click(|_, window, cx| subtitles::edit(window, cx));
    vec![
        Group::new(
            "Subtitles",
            vec![
                Row::new("Style", "Font, size, colour, edge, box and place, for every video.")
                    .control(style)
                    .below(subtitles::sample(px(150.), cx)),
            ],
        ),
        Group::new(
            "Video",
            vec![
                pick(
                    "player.quality",
                    "Picture quality",
                    "The best one up to this is played first. Fewer lines need less data.",
                    &[("", "Source’s choice"), ("2160", "Best"), ("1080", "1080p"), ("720", "720p"), ("480", "480p")],
                    "",
                    cx,
                ),
                pick(
                    "player.voice",
                    "Voices",
                    "Which kind of episode to start with, for sources that have both.",
                    &[("", "Source’s choice"), ("sub", "Original"), ("dub", "Dubbed")],
                    "",
                    cx,
                ),
                words(cx),
                pick(
                    "player.decoder",
                    "Video decoding",
                    "The graphics card is faster. Change this if the picture is broken or green.",
                    &[("", "Graphics card"), ("cpu", "Processor")],
                    "",
                    cx,
                ),
            ],
        ),
        Group::new(
            "Playing",
            vec![
                pick(
                    "player.speed",
                    "Speed",
                    "For titles you have not watched yet. Each keeps the one it was watched at.",
                    &[
                        ("0.5", "0.5×"),
                        ("0.75", "0.75×"),
                        ("1", "1×"),
                        ("1.25", "1.25×"),
                        ("1.5", "1.5×"),
                        ("1.75", "1.75×"),
                        ("2", "2×"),
                    ],
                    "1",
                    cx,
                ),
                pick(
                    "player.step",
                    "One jump",
                    if cfg!(target_os = "android") {
                        "How far a double tap on a side goes."
                    } else {
                        "How far the left and right arrow keys go."
                    },
                    &[
                        ("3", "3 seconds"),
                        ("5", "5 seconds"),
                        ("10", "10 seconds"),
                        ("15", "15 seconds"),
                        ("30", "30 seconds"),
                    ],
                    if cfg!(target_os = "android") { "10" } else { "5" },
                    cx,
                ),
                pick(
                    "player.skip",
                    "Openings and endings",
                    "Where they are comes from the source, or from AniSkip.",
                    &[("button", "Show a button"), ("auto", "Skip them"), ("off", "Leave them")],
                    "button",
                    cx,
                ),
                pick(
                    "player.next",
                    "At the end of an episode",
                    "After a few that started by themselves, Komado asks if you are still there.",
                    &[("1", "Next one in 5 seconds"), ("now", "Next one at once"), ("0", "Stop")],
                    "1",
                    cx,
                ),
                toggle(
                    "player.filler",
                    "Skip filler and recaps",
                    "The next episode is then the next one of the story. Not every source says which are which.",
                    false,
                    cx,
                ),
                pick(
                    "player.finished",
                    "Counts as watched",
                    "How much of an episode it takes. Then it is marked here, and on your lists.",
                    &[("75", "75 %"), ("80", "80 %"), ("85", "85 %"), ("90", "90 %"), ("95", "95 %")],
                    "90",
                    cx,
                ),
            ],
        ),
    ]
}

fn library(cx: &App) -> Vec<Group> {
    vec![
        Group::new(
            "New episodes and chapters",
            vec![
                pick(
                    "updates.every",
                    "Look for them",
                    "For the titles in your library, when Komado opens. What is new is listed under Activity.",
                    EVERY,
                    "12",
                    cx,
                ),
                pick(
                    "updates.only",
                    "Which titles",
                    "Those that have ended are left alone. A list can be left out too: press and hold it in the library.",
                    ONLY,
                    "",
                    cx,
                ),
                toggle("updates.notify", "Notifications", "Tells you when something new is out.", true, cx),
            ],
        ),
        Group::new("Sources", vec![language(cx)]),
        Group::new("Your own files", vec![own_files(cx)]),
        Group::new("Backups", vec![backups(cx)]),
    ]
}

fn downloading(cx: &mut Context<Settings>) -> Vec<Group> {
    let mut place = vec![pick(
        "art.space",
        "Room for pictures",
        "Covers and pages are kept, so they show at once. The ones seen longest ago go first.",
        &[("256", "256 MB"), ("512", "512 MB"), ("1024", "1 GB"), ("2048", "2 GB"), ("5120", "5 GB")],
        art::SPACE,
        cx,
    )];
    place.push(pictures(cx));
    let mut rules = vec![
        toggle(
            "downloads.new",
            "Download what is new",
            "Episodes and chapters of the titles in your library, as they are found.",
            false,
            cx,
        ),
        pick(
            "downloads.ahead",
            "Download ahead",
            "Once you finish one, the next ones are downloaded.",
            &[("0", "Off"), ("1", "Next one"), ("2", "Next 2"), ("3", "Next 3"), ("5", "Next 5")],
            "0",
            cx,
        ),
        toggle(
            "downloads.clear",
            "Remove what you finished",
            "Makes room as soon as you leave a finished episode or chapter.",
            false,
            cx,
        ),
    ];
    if cfg!(target_os = "android") {
        rules.push(toggle(
            "downloads.wifi",
            "Only over Wi-Fi",
            "Mobile data may cost you. Downloads wait until there is Wi-Fi.",
            false,
            cx,
        ));
    } else {
        rules.push(folder(cx));
    }
    vec![Group::new("Downloads", rules), Group::new("Kept pictures", place)]
}

fn on_discord(cx: &App) -> Group {
    let mut rows = vec![toggle(
        presence::ON,
        "Show on Discord",
        if cfg!(target_os = "android") {
            "Your profile there says what you are watching or reading, through the Discord app on this device. \
             Not while you are incognito."
        } else {
            "Your profile there says what you are watching or reading. Not while you are incognito."
        },
        false,
        cx,
    )];
    if kept(presence::ON, "0", cx) == "1" {
        rows.extend([
            toggle(presence::TITLE, "Title", "Without it, only that it is anime, manga or a novel.", true, cx),
            toggle(presence::PART, "Episode or chapter", "Which one you have open.", true, cx),
            toggle(
                presence::COVER,
                "Cover",
                "Only together with the title, because it gives the title away.",
                true,
                cx,
            ),
            toggle(presence::TIME, "How far you are", "A bar that fills while a video plays.", true, cx),
        ]);
    }
    Group::new("Discord", rows)
}

fn privacy(cx: &App) -> Vec<Group> {
    let shown = vec![
        toggle(
            "incognito",
            "Incognito",
            "While it is on, nothing you open is remembered: no history and no progress.",
            false,
            cx,
        ),
        toggle("adult", "18+ extensions", "Whether repositories list the ones marked as adult.", false, cx),
    ];
    vec![
        Group::new(
            "Lock",
            vec![
                locking(cx),
                pick(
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
        ),
        Group::new("What is remembered and shown", shown),
        on_discord(cx),
    ]
}

fn new_version(cx: &App) -> Row {
    let look = || button("look-now", "Look now", None, Tone::Quiet, cx).on_click(|_, _, cx| release::look_now(cx));
    let changes = || {
        button("what-changed", "What changed", Some("external-link"), Tone::Quiet, cx)
            .on_click(|_, _, cx| cx.open_url(release::PAGE))
    };
    let act = |label: &'static str, icon: &'static str| {
        button("renew", label, Some(icon), Tone::Primary, cx).on_click(|_, _, cx| release::renew(cx))
    };
    let both = |act: Stateful<Div>| div().flex().flex_wrap().gap(px(10.)).child(changes()).child(act);
    match cx.global::<Step>() {
        Step::Unknown => Row::new("New versions", "Komado comes from GitHub, and looks there.").control(look()),
        Step::Looking => Row::new("New versions", "Looking."),
        Step::Newest => Row::new("New versions", "This is the newest one.").control(look()),
        Step::Known(new) if !can_renew() => {
            let about = "This one did not come from GitHub. Update it the way you got it.";
            Row::new(format!("Komado {} is here", new.version), about).control(changes())
        }
        Step::Known(new) => {
            let size = new.size / 1_000_000;
            let about = format!("{size} MB. Your library and settings stay as they are.");
            Row::new(format!("Komado {} is here", new.version), about).wide(both(act("Update", "download")))
        }
        Step::Getting(new, percent) => {
            let size = new.size / 1_000_000;
            let done = size * u64::from(*percent) / 100;
            let text = match percent {
                100 => "It is here, and being made ready.".into(),
                _ => format!("{done} of {size} MB. You can go on in the meantime."),
            };
            Row::new(format!("Getting Komado {}", new.version), text)
                .below(bar(f32::from(*percent) / 100., &palette(cx)))
        }
        Step::Ready(new) => Row::new(format!("Komado {} is ready", new.version), release::NEXT)
            .wide(both(act(release::ACT, "refresh-cw"))),
    }
}

fn about(cx: &App) -> Vec<Group> {
    let code = button("source-code", "Source code", Some("external-link"), Tone::Quiet, cx)
        .on_click(|_, _, cx| cx.open_url(env!("CARGO_PKG_REPOSITORY")));
    let komado = Row::new(
        concat!("Komado ", env!("CARGO_PKG_VERSION")),
        "Free software under the GPL, version 3 or later. Titles and artwork come from AniList. The extension host comes from SCANCORE.",
    );
    let by_itself = toggle(
        release::BY_ITSELF,
        "Look for new versions",
        "Each time Komado opens. Nothing is changed before you say so.",
        true,
        cx,
    );
    let mut groups = vec![Group::new("About", vec![komado.wide(code), new_version(cx), by_itself])];
    if !cfg!(target_os = "android") {
        groups.push(Group::new("Keyboard", vec![Row::bare(keys(cx))]));
    }
    groups
}

impl Settings {
    fn groups(&self, part: Part, window: &Window, cx: &mut Context<Self>) -> Vec<Group> {
        match part {
            Part::Look => looks(cx),
            Part::Reading => reading(cx),
            Part::Watching => watching(cx),
            Part::Library => library(cx),
            Part::Downloads => downloading(cx),
            Part::Sync => accounts(self.all_events, window, cx),
            Part::Privacy => privacy(cx),
            Part::About => about(cx),
        }
    }

    fn shown(&self, narrow: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let wanted = self.wanted.read(cx).text().trim().to_lowercase();
        let page = div().flex().flex_col().gap(px(30.));
        if wanted.is_empty() {
            let groups = self.groups(self.part, window, cx);
            return page.children(groups.into_iter().map(|group| group.draw(narrow, cx)).collect::<Vec<_>>());
        }
        let mut found = Vec::new();
        for (part, ..) in PARTS {
            for mut group in self.groups(part, window, cx) {
                let whole = group.title.to_lowercase().contains(&wanted);
                group.rows.retain(|row| whole || row.says(&wanted));
                if !group.rows.is_empty() {
                    found.push(group.draw(narrow, cx));
                }
            }
        }
        if found.is_empty() {
            return page.child(notice(Pose::Worry, "No setting like that", "Try a shorter word.", cx));
        }
        page.children(found)
    }

    fn part(
        &self,
        (part, label, name, _): (Part, &'static str, &'static str, &str),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let colors = palette(cx);
        let on = part == self.part && self.wanted.read(cx).text().is_empty();
        let ground = if on { colors.accent.opacity(0.16) } else { transparent_black() };
        let over = if on { transparent_black() } else { colors.text.opacity(0.06) };
        stepped(pressable(div().id(label), label, cx), ground, over)
            .aria_selected(on)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(44.))
            .px(px(12.))
            .text_size(px(15.))
            .whitespace_nowrap()
            .font_weight(if on { FontWeight::BOLD } else { FontWeight::MEDIUM })
            .text_color(if on { colors.text } else { colors.muted })
            .hover(|s| s.text_color(colors.text))
            .active(|s| s.opacity(0.7))
            .child(icon(name, 24., if on { colors.accent } else { colors.muted }))
            .child(label)
            .on_click(cx.listener(move |page, _, window, cx| page.show(part, window, cx)))
    }

    fn tile(
        &self,
        (part, label, name, _): (Part, &'static str, &'static str, &str),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let colors = palette(cx);
        let on = part == self.part && self.wanted.read(cx).text().is_empty();
        let ground = if on { colors.accent } else { colors.raised };
        let over = if on { transparent_black() } else { colors.text.opacity(0.08) };
        let ink = if on { colors.on_accent } else { colors.text };
        stepped(pressable(div().id(label), label, cx), ground, over)
            .aria_selected(on)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .min_w_0()
            .h(px(64.))
            .text_size(px(13.))
            .line_height(px(17.))
            .whitespace_nowrap()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink)
            .child(icon(name, 24., if on { ink } else { colors.muted }))
            .child(label)
            .on_click(cx.listener(move |page, _, window, cx| page.show(part, window, cx)))
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (left, right) = column(window);
        let narrow = !two_abreast(window);
        let shown = self.shown(compact(window), window, cx);
        let search = field("search", &self.wanted, cx);
        if narrow {
            let across = if page_width(window) < px(640.) { 4 } else { 8 };
            let parts = PARTS.map(|part| self.tile(part, cx));
            let parts = div().grid().grid_cols(across).gap(px(8.)).pl(left).pr(right).py(px(16.)).children(parts);
            return div()
                .id("settings")
                .size_full()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&self.scroll)
                .pb(safe_bottom(window))
                .child(page_title("Settings", None::<&str>, None, window, cx).px(left))
                .child(div().pl(left).pr(right).pt(px(12.)).child(search))
                .child(parts)
                .child(div().pl(left).pr(right).pt(px(8.)).child(shown));
        }
        let top = safe_top(window) + px(32.);
        let name = div().font_family(DISPLAY).text_size(px(58.)).line_height(CONTROL).pb(px(20.)).child("Settings");
        let parts = PARTS.map(|part| self.part(part, cx));
        let parts = div().flex().flex_col().gap(px(4.)).pt(px(14.)).children(parts);
        let side = div().flex_none().w(px(236.)).pt(top).child(name).child(search).child(parts);
        div().id("settings").size_full().flex().pl(left).child(side).child(
            div()
                .id("shown")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&self.scroll)
                .pl(px(36.))
                .pr(right)
                .pt(top + px(6.))
                .pb(safe_bottom(window))
                .child(shown),
        )
    }
}
