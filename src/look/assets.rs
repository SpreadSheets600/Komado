use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct Assets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[$(($name, include_bytes!(concat!("../../assets/icons/", $name, ".svg")))),*];
    };
}

icons![
    "arrow-down",
    "arrow-left",
    "arrow-right",
    "arrow-up",
    "arrow-up-down",
    "bear",
    "book-open",
    "bookmark",
    "bookmark-check",
    "calendar",
    "cat",
    "check",
    "check-check",
    "chevron-left",
    "chevron-right",
    "circle-check",
    "circle-x",
    "clap",
    "clock",
    "crab",
    "cry",
    "dice",
    "download",
    "duck",
    "ellipsis-vertical",
    "expand",
    "external-link",
    "fast-forward",
    "file-down",
    "file-text",
    "flag",
    "flame",
    "flask-conical",
    "folder",
    "folder-open",
    "fox",
    "frog",
    "grip-vertical",
    "hash",
    "headphones",
    "heart",
    "history",
    "house",
    "info",
    "key",
    "komado",
    "laugh",
    "layers",
    "library",
    "link",
    "list",
    "list-checks",
    "list-filter",
    "log-out",
    "maximize",
    "message",
    "mic",
    "mic-off",
    "minus",
    "owl",
    "palette",
    "panel-left",
    "pause",
    "pencil",
    "picture-in-picture",
    "play",
    "plus",
    "puzzle",
    "rabbit",
    "refresh-cw",
    "rewind",
    "rotate-ccw",
    "save",
    "search",
    "settings",
    "shield-check",
    "shock",
    "shuffle",
    "skip-back",
    "skip-forward",
    "sliders-horizontal",
    "square",
    "star",
    "subtitles",
    "tag",
    "trash-2",
    "triangle-alert",
    "tv",
    "type",
    "user",
    "users",
    "volume-2",
    "volume-x",
    "x",
];

const DRAWN_WITH: [(&str, &[u8]); 2] = [
    ("fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf", include_bytes!("../../assets/fonts/Jersey20-Regular.ttf")),
    ("fonts/lilex/Lilex-Regular.ttf", include_bytes!("../../assets/fonts/BricolageGrotesque-SemiBold.ttf")),
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = DRAWN_WITH.iter().find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(*bytes)));
        }
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| SharedString::from(*name)).collect())
    }
}

pub fn reading_fonts() -> [&'static [u8]; 3] {
    [
        include_bytes!("../../assets/fonts/Literata-Regular.ttf"),
        include_bytes!("../../assets/fonts/Literata-Italic.ttf"),
        include_bytes!("../../assets/fonts/Literata-Bold.ttf"),
    ]
}

pub fn fonts() -> [&'static [u8]; 5] {
    [
        include_bytes!("../../assets/fonts/BricolageGrotesque-Regular.ttf"),
        include_bytes!("../../assets/fonts/BricolageGrotesque-Medium.ttf"),
        include_bytes!("../../assets/fonts/BricolageGrotesque-SemiBold.ttf"),
        include_bytes!("../../assets/fonts/BricolageGrotesque-Bold.ttf"),
        include_bytes!("../../assets/fonts/Jersey20-Regular.ttf"),
    ]
}
