use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct Assets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[$(($name, include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*];
    };
}

icons![
    "arrow-left",
    "arrow-right",
    "arrow-up-down",
    "book-open",
    "bookmark",
    "bookmark-check",
    "calendar",
    "check",
    "check-check",
    "chevron-left",
    "chevron-right",
    "circle-check",
    "circle-x",
    "clock",
    "download",
    "ellipsis-vertical",
    "expand",
    "external-link",
    "fast-forward",
    "file-down",
    "flag",
    "flask-conical",
    "folder",
    "folder-open",
    "hash",
    "history",
    "house",
    "info",
    "key",
    "komado",
    "layers",
    "library",
    "link",
    "list",
    "list-checks",
    "list-filter",
    "log-out",
    "maximize",
    "minus",
    "palette",
    "panel-left",
    "pause",
    "pencil",
    "picture-in-picture",
    "play",
    "plus",
    "puzzle",
    "refresh-cw",
    "rewind",
    "rotate-ccw",
    "save",
    "search",
    "settings",
    "shuffle",
    "shield-check",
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
    "volume-2",
    "volume-x",
    "x",
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| SharedString::from(*name)).collect())
    }
}

pub fn fonts() -> Vec<Cow<'static, [u8]>> {
    vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/BricolageGrotesque-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/BricolageGrotesque-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/BricolageGrotesque-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/BricolageGrotesque-Bold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Jersey20-Regular.ttf")),
    ]
}
