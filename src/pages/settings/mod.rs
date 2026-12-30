mod parts;
mod rows;

use parts::{about, downloading, library, looks, privacy, reading, watching};
pub use parts::{keep_own, language, look};
pub use rows::{Group, Row, listed, pick};
use rows::{change_paper, kept, paper, paper_toggle, picker, save, toggle};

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

const PAPER: &str = "reader.look";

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
