//! How subtitles look, in whichever player shows them, and the fonts there are for them.

use crate::assets;
use crate::core::Core;
use anyhow::{Context as _, Result};
use gpui::{App, Global};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use ttf_parser::name_id;

const SETTING: &str = "player.subtitles";
/// No font for reading is larger.
const FONT_LIMIT: u64 = 40 << 20;

/// The names of the fonts that come with Komado. The first is whatever the system has.
pub const FONTS: [(&str, &str); 6] = [
    ("", "The system's"),
    ("Bricolage Grotesque", "Bricolage"),
    ("Jersey 20", "Jersey"),
    ("Comic Neue", "Comic"),
    ("PT Serif", "Serif"),
    ("Courier Prime", "Typewriter"),
];
pub const COLORS: [(&str, &str); 8] = [
    ("#ffffff", "White"),
    ("#ffe14d", "Yellow"),
    ("#9bd8ff", "Light blue"),
    ("#b6f09c", "Green"),
    ("#ffb3d1", "Pink"),
    ("#ffb86b", "Orange"),
    ("#c8c8c8", "Grey"),
    ("#000000", "Black"),
];
pub const EDGE_COLORS: [(&str, &str); 5] = [
    ("#000000", "Black"),
    ("#1b2a6b", "Dark blue"),
    ("#6b1322", "Dark red"),
    ("#4a1d6b", "Violet"),
    ("#ffffff", "White"),
];
pub const EDGES: [(Edge, &str); 4] =
    [(Edge::None, "None"), (Edge::Outline, "Outline"), (Edge::Thick, "Thick"), (Edge::Shadow, "Shadow")];
/// How dark the box behind them is, in percent.
pub const GROUNDS: [(u8, &str); 4] = [(0, "None"), (45, "Faint"), (70, "Dark"), (100, "Solid")];
/// The smallest and the largest, of what is usual.
pub const SIZES: (f32, f32) = (0.5, 2.5);
/// In percent of the picture.
pub const HIGHEST: u8 = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    None,
    #[default]
    Outline,
    Thick,
    Shadow,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    /// A family. Empty is the system's own.
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    /// As "#ffffff".
    pub color: String,
    pub edge: Edge,
    pub edge_color: String,
    pub ground: u8,
    /// How far above the usual place, in percent of the picture.
    pub height: u8,
    /// Those that come with a look of their own get this one too.
    pub all: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            font: String::new(),
            size: 1.,
            bold: false,
            italic: false,
            color: COLORS[0].0.into(),
            edge: Edge::Outline,
            edge_color: EDGE_COLORS[0].0.into(),
            ground: 0,
            height: 0,
            all: false,
        }
    }
}

impl Global for Style {}

impl Style {
    pub fn read(core: &Core) -> Self {
        core.store.setting(SETTING).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn keep(&self, core: &Core) -> Result<()> {
        core.store.set_setting(SETTING, &serde_json::to_string(self)?)
    }

    /// The same as mpv's options.
    #[cfg(not(target_os = "android"))]
    pub fn options(&self) -> Vec<(&'static str, String)> {
        let yes = |on: bool| if on { "yes" } else { "no" }.to_owned();
        let boxed = self.ground > 0;
        let border = match self.edge {
            Edge::None | Edge::Shadow => 0.,
            Edge::Outline => 2.6,
            Edge::Thick => 4.5,
        };
        // A box has room around the words where others have a shadow.
        let shadow = if boxed {
            6.
        } else if self.edge == Edge::Shadow {
            3.
        } else {
            0.
        };
        let back = self.ground as u32 * 255 / 100;
        let shade = if boxed { back } else { 0xC0 };
        let hex = |color: &str| color.trim_start_matches('#').to_uppercase();
        vec![
            ("sub-font", if self.font.is_empty() { "sans-serif".into() } else { self.font.clone() }),
            ("sub-scale", self.size.to_string()),
            ("sub-bold", yes(self.bold)),
            ("sub-italic", yes(self.italic)),
            ("sub-color", format!("#FF{}", hex(&self.color))),
            ("sub-border-color", format!("#FF{}", hex(&self.edge_color))),
            ("sub-border-size", border.to_string()),
            ("sub-shadow-offset", shadow.to_string()),
            // One and the same for new versions of mpv, which take the last. Old ones make a box of the first.
            ("sub-back-color", format!("#{back:02X}000000")),
            ("sub-shadow-color", format!("#{shade:02X}000000")),
            ("sub-border-style", if boxed { "background-box" } else { "outline-and-shadow" }.into()),
            ("sub-pos", (100 - self.height.min(HIGHEST)).to_string()),
            ("sub-ass-override", if self.all { "force" } else { "scale" }.into()),
        ]
    }
}

// Fonts

/// Those that are not among the app's own fonts, and only there for subtitles.
const OURS: [(&str, &[u8]); 6] = [
    ("ComicNeue-Regular.ttf", include_bytes!("../assets/subtitles/ComicNeue-Regular.ttf")),
    ("ComicNeue-Bold.ttf", include_bytes!("../assets/subtitles/ComicNeue-Bold.ttf")),
    ("PTSerif-Regular.ttf", include_bytes!("../assets/subtitles/PTSerif-Regular.ttf")),
    ("PTSerif-Bold.ttf", include_bytes!("../assets/subtitles/PTSerif-Bold.ttf")),
    ("CourierPrime-Regular.ttf", include_bytes!("../assets/subtitles/CourierPrime-Regular.ttf")),
    ("CourierPrime-Bold.ttf", include_bytes!("../assets/subtitles/CourierPrime-Bold.ttf")),
];

/// The folder players find fonts in, with ours and those someone added. Blocks.
pub fn folder(core: &Core) -> Result<PathBuf> {
    let folder = core.data.join("fonts");
    std::fs::create_dir_all(&folder)?;
    let shared = ["BricolageGrotesque-Regular.ttf", "BricolageGrotesque-Bold.ttf", "Jersey20-Regular.ttf"];
    let [regular, _, _, bold, jersey] = assets::fonts();
    let shared = shared.into_iter().zip([regular, bold, jersey]);
    for (name, bytes) in OURS.into_iter().chain(shared) {
        let path = folder.join(name);
        if std::fs::metadata(&path).map_or(0, |about| about.len()) != bytes.len() as u64 {
            std::fs::write(&path, bytes)?;
        }
    }
    Ok(folder)
}

fn is_ours(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()).is_some_and(|name| {
        OURS.iter().any(|(own, _)| *own == name)
            || name.starts_with("BricolageGrotesque-")
            || name.starts_with("Jersey20-")
    })
}

fn files(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    std::fs::read_dir(folder).into_iter().flatten().flatten().map(|file| file.path())
}

/// The family of a font, and whether it is bold.
fn family(bytes: &[u8]) -> Option<(String, bool)> {
    let face = ttf_parser::Face::parse(bytes, 0).ok()?;
    let named = |id| face.names().into_iter().filter(|name| name.name_id == id).find_map(|name| name.to_string());
    let family = named(name_id::TYPOGRAPHIC_FAMILY).or_else(|| named(name_id::FAMILY))?;
    Some((family, face.is_bold()))
}

/// The families someone added.
pub fn added(core: &Core) -> Vec<String> {
    let own = files(&core.data.join("fonts")).filter(|path| !is_ours(path));
    let mut names: Vec<_> = own.filter_map(|path| Some(family(&std::fs::read(path).ok()?)?.0)).collect();
    names.sort();
    names.dedup();
    names
}

/// Takes in a font file, and says which family it is. Blocks.
pub fn add(core: &Core, path: &Path) -> Result<(String, Vec<u8>)> {
    let size = std::fs::metadata(path)?.len();
    let bytes = if size <= FONT_LIMIT { std::fs::read(path)? } else { Vec::new() };
    let (family, bold) = family(&bytes).context("That is not a font Komado can read. Use a TTF or OTF file.")?;
    let plain: String = family.chars().filter(|c| c.is_alphanumeric()).collect();
    let name = format!("own-{plain}{}.ttf", if bold { "-bold" } else { "" });
    std::fs::write(folder(core)?.join(name), &bytes)?;
    Ok((family, bytes))
}

/// Lets the app write in them too, from the first time one is shown.
pub fn show(cx: &App) {
    static SHOWN: AtomicBool = AtomicBool::new(false);
    if SHOWN.swap(true, Ordering::Relaxed) {
        return;
    }
    let own = files(&Core::get(cx).data.join("fonts")).filter(|path| !is_ours(path));
    let own = own.filter_map(|path| std::fs::read(path).ok()).filter(|bytes| family(bytes).is_some());
    let all = OURS.iter().map(|(_, bytes)| Cow::Borrowed(*bytes)).chain(own.map(Cow::Owned));
    if let Err(error) = cx.text_system().add_fonts(all.collect()) {
        log::error!("loading fonts for subtitles: {error}");
    }
}

// Android's player, whose choices are made while it plays

#[cfg(any(target_os = "android", test))]
mod phone {
    use super::*;
    use serde_json::{Value, json};

    const STEPS: [(f32, &str); 5] = [(0.75, "Small"), (1., "Normal"), (1.3, "Large"), (1.7, "Huge"), (2.2, "Giant")];
    const HEIGHTS: [(u8, &str); 4] = [(0, "Usual"), (8, "Higher"), (18, "High"), (30, "Middle")];

    impl Style {
        /// The font's file, if it is one of the app's.
        fn file(&self, core: &Core) -> Option<PathBuf> {
            let all: Vec<_> = files(&folder(core).ok()?)
                .filter_map(|path| {
                    let (family, bold) = family(&std::fs::read(&path).ok()?)?;
                    (family == self.font).then_some((bold != self.bold, path))
                })
                .collect();
            all.into_iter().min().map(|(_, path)| path)
        }

        /// What the player draws them with, and what it can offer instead.
        pub fn told(&self, core: &Core) -> Value {
            let groups: Vec<_> = self
                .groups(core)
                .into_iter()
                .map(|(title, styles)| {
                    let on = styles.iter().position(|(style, _)| style == self);
                    let names: Vec<_> = styles.into_iter().map(|(_, name)| name).collect();
                    json!({ "title": title, "names": names, "on": on.map_or(-1, |on| on as i32) })
                })
                .collect();
            let mut told = json!(self);
            told["file"] = json!(self.file(core));
            told["groups"] = json!(groups);
            told
        }

        /// The look once one of those was picked, as "2.1": the second choice of the third group.
        pub fn picked(&self, core: &Core, which: &str) -> Option<Self> {
            let (group, at) = which.split_once('.')?;
            let (_, mut styles) = self.groups(core).into_iter().nth(group.parse().ok()?)?;
            let at: usize = at.parse().ok()?;
            (at < styles.len()).then(|| styles.swap_remove(at).0)
        }

        fn groups(&self, core: &Core) -> Vec<(&'static str, Vec<(Self, String)>)> {
            fn each<T>(all: impl IntoIterator<Item = T>, made: impl Fn(T) -> (Style, String)) -> Vec<(Style, String)> {
                all.into_iter().map(made).collect()
            }
            let own = |font: String, name: String| (Self { font, ..self.clone() }, name);
            let mut fonts = each(FONTS, |(font, name)| own(font.into(), name.into()));
            fonts.extend(added(core).into_iter().map(|font| own(font.clone(), font)));
            vec![
                ("Subtitle size", each(STEPS, |(size, name)| (Self { size, ..self.clone() }, name.into()))),
                ("Subtitle font", fonts),
                (
                    "Subtitle letters",
                    each(
                        [(false, false, "Plain"), (true, false, "Bold"), (false, true, "Italic")],
                        |(bold, italic, name)| (Self { bold, italic, ..self.clone() }, name.into()),
                    ),
                ),
                (
                    "Subtitle colour",
                    each(COLORS, |(color, name)| (Self { color: color.into(), ..self.clone() }, name.into())),
                ),
                ("Subtitle edge", each(EDGES, |(edge, name)| (Self { edge, ..self.clone() }, name.into()))),
                ("Behind subtitles", each(GROUNDS, |(ground, name)| (Self { ground, ..self.clone() }, name.into()))),
                ("Subtitle place", each(HEIGHTS, |(height, name)| (Self { height, ..self.clone() }, name.into()))),
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Edge, FONTS, OURS, Style, add, added, family, folder};
    use crate::core::Core;

    #[test]
    fn looks_are_kept_and_fonts_found() {
        let place = std::env::temp_dir().join(format!("komado-subtitles-{}", std::process::id()));
        let core = Core::open(place.join("data"), place.join("cache")).unwrap();
        assert_eq!(Style::read(&core), Style::default());

        for (_, bytes) in OURS {
            let (family, _) = family(bytes).unwrap();
            assert!(FONTS.iter().any(|(font, _)| *font == family), "{family} is offered");
        }
        // One of someone's own: here ours, under a name that is not.
        let file = place.join("mine.ttf");
        std::fs::write(&file, OURS[0].1).unwrap();
        assert_eq!(add(&core, &file).unwrap().0, "Comic Neue");
        assert_eq!(added(&core), ["Comic Neue"]);
        std::fs::write(&file, "no font").unwrap();
        assert!(add(&core, &file).is_err());

        let style = Style { font: "PT Serif".into(), bold: true, edge: Edge::Shadow, ..Style::default() };
        style.keep(&core).unwrap();
        assert_eq!(Style::read(&core), style);

        // As Android's player hears of them.
        let told = style.told(&core);
        assert!(told["file"].as_str().unwrap().ends_with("PTSerif-Bold.ttf"), "{told}");
        assert_eq!(told["groups"][4]["on"], 3);
        assert_eq!(style.picked(&core, "0.2").unwrap().size, 1.3);
        assert!(style.picked(&core, "0.9").is_none() && style.picked(&core, "x").is_none());
        assert!(folder(&core).unwrap().join("Jersey20-Regular.ttf").is_file());

        drop(core);
        std::fs::remove_dir_all(place).ok();
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn mpv_understands_them() {
        let find = |style: &Style, name: &str| style.options().into_iter().find(|(own, _)| *own == name).unwrap().1;
        let plain = Style::default();
        assert_eq!(find(&plain, "sub-color"), "#FFFFFFFF");
        assert_eq!(find(&plain, "sub-border-style"), "outline-and-shadow");
        let boxed = Style { ground: 70, height: 200, ..plain };
        assert_eq!(find(&boxed, "sub-back-color"), "#B2000000");
        assert_eq!(find(&boxed, "sub-pos"), "60");
    }
}
