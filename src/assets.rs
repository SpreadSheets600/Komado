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
    "arrow-up-down",
    "book-open",
    "bookmark",
    "bookmark-check",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "columns-2",
    "compass",
    "download",
    "external-link",
    "house",
    "komado",
    "layers",
    "library",
    "list",
    "maximize",
    "pause",
    "play",
    "plus",
    "puzzle",
    "refresh-cw",
    "scroll-text",
    "search",
    "settings",
    "skip-back",
    "skip-forward",
    "star",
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
        Cow::Borrowed(include_bytes!("../assets/fonts/DMSans-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/DMSans-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/DMSans-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/DMSans-Bold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/SpaceGrotesk-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/SpaceGrotesk-Bold.ttf")),
    ]
}
