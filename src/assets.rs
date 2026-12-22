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
    "blocks",
    "book-open",
    "bookmark",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "columns-2",
    "compass",
    "download",
    "external-link",
    "house",
    "library",
    "list",
    "maximize",
    "pause",
    "play",
    "plus",
    "refresh-cw",
    "scroll-text",
    "search",
    "settings",
    "skip-back",
    "skip-forward",
    "subtitles",
    "trash-2",
    "triangle-alert",
    "tv",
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
        Cow::Borrowed(include_bytes!("../assets/fonts/ZenKakuGothicNew-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/ZenKakuGothicNew-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/ZenKakuGothicNew-Bold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/ZenOldMincho-Black.ttf")),
    ]
}
