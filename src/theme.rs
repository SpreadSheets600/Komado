//! Colour. Everything on screen comes from one accent, normally taken from the artwork of the
//! title being shown, so each series tints the whole app.

use crate::store::Store;
use crate::waves::Motion;
use gpui::{App, Global, Hsla, Rgba, hsla};
use serde::{Deserialize, Serialize};
use std::time::Instant;

pub const SANS: &str = "Bricolage Grotesque";
/// The text of novels.
pub const READING: &str = "Literata";
/// Titles, headings and numerals, in the letters of old games. Low for its size: use it a third larger.
pub const DISPLAY: &str = "Jersey 20";

/// Seal-stamp vermilion, used until artwork sets another colour.
pub const VERMILION: Hsla = hsla(0.028, 0.78, 0.58, 1.);

/// Colours to have instead of the artwork's, by the name they are stored under.
pub const ACCENTS: [(&str, &str, Hsla); 7] = [
    ("vermilion", "Vermilion", VERMILION),
    ("amber", "Amber", hsla(0.11, 0.85, 0.58, 1.)),
    ("moss", "Moss", hsla(0.28, 0.45, 0.55, 1.)),
    ("jade", "Jade", hsla(0.44, 0.55, 0.5, 1.)),
    ("azure", "Azure", hsla(0.57, 0.75, 0.6, 1.)),
    ("iris", "Iris", hsla(0.7, 0.7, 0.7, 1.)),
    ("plum", "Plum", hsla(0.88, 0.6, 0.65, 1.)),
];

/// Laid over pages in the evening.
pub const WARMTH: Hsla = hsla(0.08, 1., 0.45, 1.);

/// What is around the pages of a manga.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Backdrop {
    /// The app's own.
    #[default]
    App,
    Black,
    Grey,
    White,
}

impl Backdrop {
    pub fn color(self, colors: &Palette) -> Hsla {
        match self {
            Self::App => colors.bg,
            Self::Black => gpui::black(),
            Self::Grey => hsla(0., 0., 0.22, 1.),
            Self::White => gpui::white(),
        }
    }
}

/// What a novel is printed on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Paper {
    /// The app's own.
    #[default]
    App,
    Black,
    Sepia,
    White,
}

impl Paper {
    /// The paper and the ink.
    pub fn colors(self, colors: &Palette) -> (Hsla, Hsla) {
        match self {
            Self::App => (colors.bg, colors.text.opacity(0.88)),
            Self::Black => (gpui::black(), hsla(0., 0., 0.7, 1.)),
            Self::Sepia => (hsla(0.11, 0.42, 0.87, 1.), hsla(0.07, 0.35, 0.18, 1.)),
            Self::White => (hsla(0.12, 0.2, 0.97, 1.), hsla(0., 0., 0.13, 1.)),
        }
    }
}

/// How light the app is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Base {
    #[default]
    Dark,
    /// Nothing but black behind things, for screens that light each pixel.
    Black,
    Light,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub bg: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub line: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    /// Under what floats over the page.
    pub shadow: Hsla,
}

impl Palette {
    pub fn new(seed: Hsla, base: Base) -> Self {
        let hue = seed.h;
        // Grey artwork keeps a grey app instead of an arbitrary hue.
        let tint = (seed.s / 0.35).clamp(0., 1.);
        if base == Base::Light {
            return Self::light(seed, tint);
        }
        let depth = if base == Base::Black { 0.03 } else { 0. };
        let mut accent = hsla(hue, (seed.s * 1.1).min(0.86), seed.l.clamp(0.55, 0.78), 1.);
        while luminance(accent) < 0.32 && accent.l < 0.9 {
            accent.l += 0.02;
        }
        Self {
            accent,
            on_accent: hsla(hue, 0.5 * tint, 0.07, 1.),
            // Close to neutral, so only the artwork and the accent bring colour.
            bg: hsla(hue, 0.09 * tint, if base == Base::Black { 0. } else { 0.047 }, 1.),
            surface: hsla(hue, 0.08 * tint, 0.078 - depth, 1.),
            raised: hsla(hue, 0.07 * tint, 0.118 - depth, 1.),
            line: hsla(hue, 0.07 * tint, 0.17 - depth, 1.),
            text: hsla(hue, 0.1 * tint, 0.95, 1.),
            muted: hsla(hue, 0.05 * tint, 0.66, 1.),
            shadow: gpui::black().opacity(0.55),
        }
    }

    /// What is behind pages, from the faintest. Text is read on all of it.
    pub fn waves(&self) -> [Hsla; 3] {
        let mut most = 0.18;
        while contrast(self.muted, self.over(most)) < 4.5 && most > 0.02 {
            most -= 0.01;
        }
        [most / 3., most * 2. / 3., most].map(|part| self.over(part))
    }

    fn over(&self, part: f32) -> Hsla {
        self.bg.blend(self.accent.opacity(part))
    }

    fn light(seed: Hsla, tint: f32) -> Self {
        let hue = seed.h;
        let mut accent = hsla(hue, (seed.s * 1.1).min(0.8), seed.l.clamp(0.3, 0.5), 1.);
        while luminance(accent) > 0.15 && accent.l > 0.1 {
            accent.l -= 0.02;
        }
        Self {
            accent,
            on_accent: gpui::white(),
            bg: hsla(hue, 0.3 * tint, 0.965, 1.),
            surface: hsla(hue, 0.3 * tint, 0.99, 1.),
            raised: hsla(hue, 0.22 * tint, 0.925, 1.),
            line: hsla(hue, 0.2 * tint, 0.86, 1.),
            text: hsla(hue, 0.2 * tint, 0.1, 1.),
            muted: hsla(hue, 0.08 * tint, 0.36, 1.),
            shadow: gpui::black().opacity(0.18),
        }
    }
}

fn luminance(color: Hsla) -> f32 {
    let c = Rgba::from(color);
    let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

pub fn parse_hex(hex: &str) -> Option<Hsla> {
    let value = u32::from_str_radix(hex.strip_prefix('#')?, 16).ok()?;
    (hex.len() == 7).then(|| gpui::rgb(value).into())
}

/// The seed on screen now, on its way to the current page's.
pub struct Theme {
    seed: Hsla,
    stepped: Instant,
    /// The base chosen, and the one in use: a video is always in the dark.
    chosen: Base,
    base: Base,
    /// The colour chosen over the artwork's.
    fixed: Option<Hsla>,
    /// How the waves behind pages move, if there are any.
    pub waves: Option<Motion>,
    /// How large covers are, 1 being usual.
    pub covers: f32,
}

impl Global for Theme {}

/// How light the app is, and the colour it has instead of the artwork's, as they are stored.
pub fn chosen(store: &Store) -> (Base, Option<Hsla>) {
    let base = match store.setting("look.theme").as_deref() {
        Some("black") => Base::Black,
        Some("light") => Base::Light,
        _ => Base::Dark,
    };
    let accent = store.setting("look.accent");
    (base, ACCENTS.iter().find(|(id, ..)| Some(*id) == accent.as_deref()).map(|(.., color)| *color))
}

fn waves(store: &Store) -> Option<Motion> {
    match store.setting("look.waves").as_deref() {
        Some("off") => None,
        Some("still") => Some(Motion::Still),
        _ => Some(Motion::Moving),
    }
}

fn covers(store: &Store) -> f32 {
    match store.setting("look.covers").as_deref() {
        Some("small") => 0.82,
        Some("large") => 1.3,
        _ => 1.,
    }
}

impl Theme {
    pub fn new(store: &Store) -> Self {
        let (base, fixed) = chosen(store);
        Self {
            seed: fixed.unwrap_or(VERMILION),
            stepped: Instant::now(),
            chosen: base,
            base,
            fixed,
            waves: waves(store),
            covers: covers(store),
        }
    }

    /// What is chosen now.
    pub fn read(&mut self, store: &Store) {
        (self.chosen, self.fixed) = chosen(store);
        self.waves = waves(store);
        self.covers = covers(store);
    }

    /// Moves one frame towards `target`. True while there is more to go.
    pub fn step(&mut self, target: Hsla, dark: bool, instant: bool) -> bool {
        self.base = if dark { Base::Dark } else { self.chosen };
        let target = self.fixed.unwrap_or(target);
        let dt = self.stepped.elapsed().as_secs_f32().min(0.05);
        self.stepped = Instant::now();
        let mut hue = target.h - self.seed.h;
        if hue.abs() > 0.5 {
            hue -= hue.signum();
        }
        let distance = hue.abs() + (target.s - self.seed.s).abs() + (target.l - self.seed.l).abs();
        if instant || distance < 0.004 {
            self.seed = target;
            return false;
        }
        let t = 1. - (-6. * dt).exp();
        self.seed = hsla(
            (self.seed.h + hue * t).rem_euclid(1.),
            self.seed.s + (target.s - self.seed.s) * t,
            self.seed.l + (target.l - self.seed.l) * t,
            1.,
        );
        true
    }
}

#[cfg(target_os = "android")]
pub fn is_light(cx: &App) -> bool {
    cx.global::<Theme>().base == Base::Light
}

pub fn palette(cx: &App) -> Palette {
    let theme = cx.global::<Theme>();
    Palette::new(theme.seed, theme.base)
}

/// What the app looks like, or would, this light.
pub fn palette_in(base: Base, cx: &App) -> Palette {
    Palette::new(cx.global::<Theme>().seed, base)
}

/// For what belongs to one title, in the colour of its artwork.
pub fn palette_of(seed: Option<Hsla>, cx: &App) -> Palette {
    let theme = cx.global::<Theme>();
    Palette::new(theme.fixed.or(seed).unwrap_or(theme.seed), theme.base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_accent_is_readable() {
        for base in [Base::Dark, Base::Black, Base::Light] {
            for hue in 0..36 {
                for l in [0.05, 0.3, 0.5, 0.95] {
                    let p = Palette::new(hsla(hue as f32 / 36., 0.9, l, 1.), base);
                    assert!(contrast(p.accent, p.bg) >= 4.5, "accent on bg at hue {hue}, l {l}, {base:?}");
                    assert!(contrast(p.accent, p.on_accent) >= 4.5, "label on accent at hue {hue}, l {l}, {base:?}");
                    assert!(contrast(p.muted, p.raised) >= 4.5, "muted text at hue {hue}, l {l}, {base:?}");
                    let [first, .., last] = p.waves();
                    assert!(contrast(p.muted, last) >= 4.5, "muted text on waves at hue {hue}, l {l}, {base:?}");
                    assert!(first != p.bg, "waves at hue {hue}, l {l}, {base:?}");
                }
            }
        }
    }

    #[test]
    fn hex_colours() {
        assert!(parse_hex("#f1e4c9").is_some());
        assert!(parse_hex("f1e4c9").is_none());
        assert!(parse_hex("#fff").is_none());
    }
}
