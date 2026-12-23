//! A title nobody asked for, for when none comes to mind.

use crate::anilist::{self, GENRES, roll};
use crate::anilist_sync;
use crate::app::{Route, go, refresh};
use crate::art::{ArtKey, Fit, preload};
use crate::core::Core;
use crate::mascot::Pose;
use crate::model::{Kind, Work};
use crate::overlay::{self, say};
use crate::pixel;
use crate::theme::{DISPLAY, palette, palette_of};
use crate::ui::*;
use gpui::{prelude::*, *};
use std::collections::HashMap;
use std::time::Duration;

type Genre = Option<&'static str>;

pub fn open(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let mut surprise = Surprise {
            kind: None,
            genre: None,
            pools: HashMap::new(),
            work: None,
            rolls: 0,
            saved: false,
            error: None,
            asking: Task::ready(()),
        };
        surprise.another(window, cx);
        surprise
    });
    overlay::dialog(view, window, cx);
}

struct Surprise {
    /// None is any.
    kind: Option<Kind>,
    genre: Genre,
    /// What AniList gave and has not been shown. One question is good for many titles.
    pools: HashMap<(Kind, Genre), Vec<Work>>,
    work: Option<Work>,
    /// Counts the titles, so each one plays its entrance.
    rolls: usize,
    saved: bool,
    error: Option<String>,
    asking: Task<()>,
}

impl Surprise {
    fn another(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let kind = self.kind.unwrap_or_else(|| Kind::ALL[roll(Kind::ALL.len())]);
        let from = (kind, self.genre);
        // One asked for before is not wanted any more.
        self.asking = Task::ready(());
        if self.show(from, window, cx) {
            return;
        }
        let core = Core::get(cx);
        self.asking = cx.spawn_in(window, async move |this, cx| {
            let found = blocking::unblock(move || anilist::lucky(&core, from.0, from.1)).await;
            this.update_in(cx, |surprise, window, cx| match found {
                Ok(found) => {
                    surprise.pools.insert(from, found);
                    surprise.show(from, window, cx);
                }
                Err(error) => {
                    (surprise.work, surprise.error) = (None, Some(error.to_string()));
                    cx.notify();
                }
            })
            .ok();
        });
        cx.notify();
    }

    /// Shows the next out of a pool. False when it is empty.
    fn show(&mut self, from: (Kind, Genre), window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(pool) = self.pools.get_mut(&from) else { return false };
        let Some(work) = pool.pop() else { return false };
        if let Some(next) = pool.last() {
            for key in [backdrop_key(next, window), ArtKey::cover(next, Fit::Thumb)].into_iter().flatten() {
                preload(&key, cx);
            }
        }
        self.saved = Core::get(cx).store.in_library(&work.key).unwrap_or_default();
        self.work = Some(work);
        self.rolls += 1;
        cx.notify();
        true
    }

    fn toggle_saved(&mut self, cx: &mut Context<Self>) {
        let Some(work) = &self.work else { return };
        if let Err(error) = Core::get(cx).store.set_in_library(work, !self.saved) {
            return say(format!("That was not saved. {error}"), cx);
        }
        self.saved = !self.saved;
        anilist_sync::shortly();
        refresh(cx);
        cx.notify();
    }

    fn title(&self, work: &Work, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let own = palette_of(tint(work), cx);
        let ground = palette(cx).surface;
        let narrow = compact(window);
        let side = px(if narrow { 16. } else { 24. });
        let width = px(if narrow { 104. } else { 136. });
        let cover = ArtKey::cover(work, Fit::Thumb);
        let genres = work.genres.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        let words = div()
            .flex_1()
            .min_w_0()
            .pb(px(6.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .font_family(DISPLAY)
                    .text_size(px(if narrow { 30. } else { 44. }))
                    .line_height(relative(0.95))
                    .line_clamp(3)
                    .text_ellipsis()
                    .child(work.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .text_color(own.muted)
                    .child(icon(work.kind.icon(), 24., own.accent))
                    .child(div().min_w_0().truncate().child(work.facts.join(" · "))),
            )
            .when(!genres.is_empty(), |el| {
                el.child(div().text_size(px(13.)).truncate().text_color(own.muted).child(genres))
            });
        div()
            .relative()
            .flex_none()
            .h(px(if narrow { 220. } else { 290. }))
            // Inside the frame of the dialog.
            .m(px(1.))
            .overflow_hidden()
            .child(div().absolute().inset_0().child(backdrop(work, window, cx)).opacity(0.75))
            .child(scrim(0., ground, 0.9))
            .child(div().absolute().left_0().right_0().bottom_0().h(px(72.)).child(pixel::dissolve(ground, 8.)))
            .child(
                div()
                    .absolute()
                    .left(side)
                    .right(side)
                    .bottom_0()
                    .flex()
                    .items_end()
                    .gap(px(18.))
                    .child(div().relative().flex_none().w(width).h(width * 1.5).child(picture(
                        cover.as_ref(),
                        RADIUS,
                        own.raised,
                        window,
                        cx,
                    )))
                    .child(words),
            )
            .child(div().absolute().inset_0().with_animation(
                ("roll", self.rolls),
                Animation::new(Duration::from_millis(420)),
                move |el, t| if t < 1. { el.child(pixel::veil(ground, t)) } else { el },
            ))
    }

    /// Which kinds and genres it may be.
    fn wishes(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let kinds: Vec<_> =
            std::iter::once((None, "Any")).chain(Kind::ALL.map(|kind| (Some(kind), kind.shelf()))).collect();
        let kinds = segmented(
            "kind",
            &kinds,
            self.kind,
            cx,
            cx.listener(|surprise, kind, window, cx| {
                surprise.kind = *kind;
                surprise.another(window, cx);
            }),
        );
        let genres = std::iter::once(None).chain(GENRES.into_iter().map(Some)).enumerate().map(|(ix, genre)| {
            chip(("genre", ix), genre.unwrap_or("Any genre"), self.genre == genre, cx).on_click(cx.listener(
                move |surprise, _, window, cx| {
                    surprise.genre = genre;
                    surprise.another(window, cx);
                },
            ))
        });
        let genres = div().id("genres").flex().gap(px(8.)).children(genres);
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(div().flex().child(kinds))
            // Three rows of them would leave a phone no room for the title.
            .child(if narrow { sideways(genres) } else { genres.flex_wrap() })
    }
}

impl Render for Surprise {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let narrow = compact(window);
        let side = px(if narrow { 16. } else { 24. });
        let work = self.work.clone();
        let top = match (&work, &self.error) {
            (Some(work), _) => {
                // As high for every title, or the buttons would move away from under the pointer.
                let blurb = div()
                    .flex_none()
                    .h(px(110.))
                    .px(side)
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .line_clamp(5)
                    .text_ellipsis()
                    .text_color(colors.muted)
                    .child(work.blurb.clone().unwrap_or_default().replace('\n', " "));
                div().flex().flex_col().gap(px(16.)).child(self.title(work, window, cx)).child(blurb)
            }
            (None, Some(error)) => notice(Pose::Worry, "Nothing came up", error.clone(), cx),
            (None, None) => loading("surprise", cx).py(px(60.)),
        };
        let another = button("another", "Another", Some("dice"), Tone::Primary, cx)
            .on_click(cx.listener(|surprise, _, window, cx| surprise.another(window, cx)));
        let acts = work.map(|work| {
            let (label, name) =
                if self.saved { ("In library", "bookmark-check") } else { ("Add to library", "bookmark") };
            let save = filled_icon_button("save", name, label, colors.raised, cx)
                .on_click(cx.listener(|surprise, _, _, cx| surprise.toggle_saved(cx)));
            let open = button("open", "Open", None, Tone::Quiet, cx).on_click(move |_, window, cx| {
                overlay::close(window, cx);
                go(Route::Title { work: work.clone(), resume: false }, window, cx);
            });
            div().flex().flex_1().gap(px(12.)).child(open).child(div().flex_1()).child(save)
        });
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .max_h(window.viewport_size().height * 0.92)
            .pb(window.insets().effective().bottom)
            .child(
                div()
                    .id("surprise")
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .min_h_0()
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .child(top)
                    .child(self.wishes(narrow, cx).px(side)),
            )
            .child(div().flex_none().flex().gap(px(12.)).px(side).pt(px(16.)).pb(px(20.)).child(another).children(acts))
            .child(
                filled_icon_button("close", "x", "Close", colors.surface.opacity(0.75), cx)
                    .absolute()
                    .top(px(10.))
                    .right(px(10.))
                    .on_click(|_, window, cx| overlay::close(window, cx)),
            )
    }
}
