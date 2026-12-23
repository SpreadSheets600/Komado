//! What needs a look in the library: titles nobody answers for, those whose extension is gone, and
//! those that are in it twice.

use crate::app::{Route, go, refresh};
use crate::art::{ArtKey, Fit};
use crate::core::Core;
use crate::local::LOCAL;
use crate::model::Work;
use crate::overlay::{self, say};
use crate::store::Saved;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::collections::HashMap;

/// A name without what people leave out or write differently.
pub fn fold(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Titles that are one and the same: the place of one from a source, and of the one to keep.
fn twins(library: &[Saved]) -> Vec<(usize, usize)> {
    let names =
        |work: &Work| std::iter::once(&work.title).chain(&work.aliases).map(|name| fold(name)).collect::<Vec<_>>();
    let mut known: HashMap<_, usize> = HashMap::new();
    let mut order: Vec<usize> = (0..library.len()).collect();
    // The one AniList knows is kept, or else the one read further.
    order.sort_by_key(|ix| (library[*ix].work.anilist.is_none(), std::cmp::Reverse(library[*ix].done)));
    let mut out = Vec::new();
    for ix in order {
        let work = &library[ix].work;
        let names = names(work);
        let same = names.iter().find_map(|name| known.get(&(work.kind, name.clone())).copied());
        match same {
            // Two that AniList tells apart are two.
            Some(other) if work.anilist.is_none() => out.push((ix, other)),
            _ => {
                for name in names.into_iter().filter(|name| !name.is_empty()) {
                    known.entry((work.kind, name)).or_insert(ix);
                }
            }
        }
    }
    out
}

pub struct Health {
    silent: Vec<(Work, String)>,
    twins: Vec<(Work, Work)>,
    /// How many have never been looked for in a source.
    unlinked: usize,
}

impl Health {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut health = Self { silent: Vec::new(), twins: Vec::new(), unlinked: 0 };
        health.look(cx);
        health
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        let library = store.library().unwrap_or_default();
        let installed = store.extensions().unwrap_or_default();
        let gone = |saved: &Saved| {
            let link = saved.work.link.as_ref()?;
            let here = link.pkg == LOCAL || installed.iter().any(|extension| extension.package.pkg == link.pkg);
            (!here).then(|| format!("{} is not installed.", link.source_name))
        };
        let silent =
            library.iter().filter_map(|saved| Some((saved.work.clone(), gone(saved).or(saved.trouble.clone())?)));
        self.silent = silent.collect();
        let twins = twins(&library).into_iter();
        self.twins = twins.map(|(from, to)| (library[from].work.clone(), library[to].work.clone())).collect();
        self.unlinked = library.iter().filter(|saved| saved.work.link.is_none()).count();
        cx.notify();
    }

    fn join(&mut self, which: &[(Work, Work)], cx: &mut Context<Self>) {
        for (from, to) in which {
            if let Err(error) = Core::get(cx).store.join(from, to) {
                say(error.to_string(), cx);
            }
        }
        self.look(cx);
        refresh(cx);
    }
}

fn line(id: usize, work: &Work, about: String, act: Stateful<Div>, window: &mut Window, cx: &mut App) -> Div {
    let colors = palette(cx);
    let cover = ArtKey::cover(work, Fit::Thumb);
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(div().id(("cover", id)).flex_none().w(px(42.)).h(px(60.)).child(picture(
            cover.as_ref(),
            SMALL,
            colors.raised,
            window,
            cx,
        )))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(work.title.clone()))
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(colors.muted)
                        .child(about),
                ),
        )
        .child(act)
}

impl Render for Health {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let text = |text: String| div().text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(text);
        let mut rows: Vec<AnyElement> = Vec::new();
        if !self.twins.is_empty() {
            let all = self.twins.clone();
            let join = chip("join-all", "Join them all", false, cx)
                .on_click(cx.listener(move |health, _, _, cx| health.join(&all, cx)));
            let row = div().flex().items_center().gap(px(12.)).child(heading("Here twice", cx)).child(div().flex_1());
            rows.push(row.child(join).into_any_element());
            let about = "Joining keeps one, with what you read or watched of both.";
            rows.push(text(about.into()).into_any_element());
        }
        for (ix, pair) in self.twins.clone().into_iter().enumerate() {
            let from = pair.0.link.as_ref().map_or("a source", |link| link.source_name.as_str());
            let about = format!("From {from}, and as {}", pair.1.title);
            let own = pair.clone();
            let join = chip(("join", ix), "Join", false, cx)
                .on_click(cx.listener(move |health, _, _, cx| health.join(std::slice::from_ref(&own), cx)));
            rows.push(line(ix, &pair.0, about, join, window, cx).into_any_element());
        }
        if !self.silent.is_empty() {
            rows.push(heading("No answer", cx).into_any_element());
            let about = "When Komado last looked for new ones. Open a title to choose another source for it.";
            rows.push(text(about.into()).into_any_element());
        }
        for (ix, (work, why)) in self.silent.clone().into_iter().enumerate() {
            let target = work.clone();
            let open = chip(("open", ix), "Open", false, cx).on_click(move |_, window, cx| {
                overlay::close(window, cx);
                go(Route::Title { work: target.clone(), resume: false }, window, cx);
            });
            rows.push(line(1000 + ix, &work, why, open, window, cx).into_any_element());
        }
        if rows.is_empty() {
            rows.push(
                text("Every title that was looked at answered, and none is here twice.".into()).into_any_element(),
            );
        }
        if self.unlinked > 0 {
            let some = if self.unlinked == 1 { "1 title has".into() } else { format!("{} titles have", self.unlinked) };
            rows.push(text(format!("{some} no source yet. One is looked for when you open it.")).into_any_element());
        }
        let close = icon_button("close", "x", "Close", cx).on_click(|_, window, cx| overlay::close(window, cx));
        let title = heading("Look after the library", cx).flex_1().min_w_0();
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .max_h(window.viewport_size().height * 0.86)
            .pb(window.insets().effective().bottom)
            .child(
                div().flex().flex_none().items_center().pl(px(20.)).pr(px(12.)).pt(px(12.)).child(title).child(close),
            )
            .child(
                div()
                    .id("health")
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .gap(px(14.))
                    .px(px(20.))
                    .pt(px(10.))
                    .pb(px(24.))
                    .children(rows),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{fold, twins};
    use crate::model::{Kind, Work};
    use crate::store::Saved;

    #[test]
    fn finds_what_is_there_twice() {
        let saved = |title: &str, alias: &str, anilist: Option<i64>, kind| Saved {
            work: Work {
                title: title.into(),
                aliases: vec![alias.into()],
                anilist,
                kind,
                ..Work::unknown(format!("{title}{anilist:?}"), 0)
            },
            opened: 0,
            found: 0,
            total: 0,
            done: 0,
            kept: 0,
            trouble: None,
            categories: Vec::new(),
        };
        let library = [
            saved("yotsuba to", "", None, Kind::Manga),
            saved("Yotsuba&!", "Yotsuba to!", Some(1), Kind::Manga),
            saved("Yotsuba&!", "", Some(2), Kind::Manga),
            saved("Yotsuba to!", "", None, Kind::Anime),
            saved("?", "", None, Kind::Anime),
        ];
        assert_eq!(twins(&library), [(0, 1)]);
        assert_eq!(fold("Re:Zero − 4"), "rezero4");
    }
}
