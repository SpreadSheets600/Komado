use crate::anilist::{self, Discover};
use crate::app::{Route, go};
use crate::art::{ArtKey, Fit, preload};
use crate::core::Core;
use crate::model::{Kind, Progress, Work};
use crate::store::now;
use crate::theme::{Palette, palette};
use crate::ui::*;
use gpui::{prelude::*, *};
use std::time::Duration;

const CACHE: &str = "discover";
/// Trending lists move slowly.
const FRESH: i64 = 30 * 60;
const HERO_TIME: Duration = Duration::from_secs(9);

pub struct Home {
    discover: Discover,
    /// The titles the top of the page moves through.
    heroes: Vec<Work>,
    hero: usize,
    /// The hero being faded from.
    previous: usize,
    recent: Vec<(Work, Progress)>,
    error: Option<String>,
    loading: bool,
    list: ListState,
    shelves: [ScrollHandle; 6],
    rotation: Task<()>,
}

impl Home {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut home = Self {
            discover: Discover::default(),
            heroes: Vec::new(),
            hero: 0,
            previous: 0,
            recent: Vec::new(),
            error: None,
            loading: false,
            list: ListState::new(8, ListAlignment::Top, px(500.)),
            shelves: Default::default(),
            rotation: Task::ready(()),
        };
        home.refresh(cx);
        home
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        self.recent = core.store.recent(16).unwrap_or_default();
        if self.loading {
            return;
        }
        let cached = core.store.cached::<Discover>(CACHE);
        let fresh = cached.as_ref().is_some_and(|(_, age)| *age < FRESH);
        if self.heroes.is_empty()
            && let Some((discover, _)) = cached
        {
            self.show(discover, cx);
        }
        if !fresh {
            self.load(cx);
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let core = Core::get(cx);
        cx.spawn(async move |this, cx| {
            let found = blocking::unblock(move || {
                let found = anilist::discover(&core)?;
                core.store.cache(CACHE, &found)?;
                anyhow::Ok(found)
            })
            .await;
            this.update(cx, |home, cx| {
                home.loading = false;
                match found {
                    Ok(found) => home.show(found, cx),
                    Err(error) => home.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show(&mut self, discover: Discover, cx: &mut Context<Self>) {
        let wide = |work: &&Work| work.banner.is_some() && work.cover.is_some();
        let anime = discover.anime.iter().filter(wide).take(5);
        let manga = discover.manga.iter().filter(wide).take(2);
        self.heroes = anime.chain(manga).cloned().collect();
        self.hero = 0;
        self.previous = 0;
        self.discover = discover;
        self.rotate(cx);
    }

    fn rotate(&mut self, cx: &mut Context<Self>) {
        if cx.reduce_motion() || self.heroes.len() < 2 {
            return;
        }
        self.rotation = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(HERO_TIME).await;
                let turned = this.update(cx, |home, cx| {
                    // Only while it is on screen: the colour of the page follows it.
                    if home.list.logical_scroll_top().item_ix == 0 {
                        home.turn((home.hero + 1) % home.heroes.len(), cx);
                    }
                });
                if turned.is_err() {
                    break;
                }
            }
        });
    }

    fn turn(&mut self, to: usize, cx: &mut Context<Self>) {
        self.previous = self.hero;
        self.hero = to;
        cx.notify();
    }

    pub fn seed(&self) -> Option<Hsla> {
        tint(self.heroes.get(self.hero)?)
    }

    fn section(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match ix {
            0 => self.hero(window, cx),
            1 => self.continue_row(window, cx),
            2 => self.airing(window, cx),
            3 => works("trending-anime", "Trending anime", &self.shelves[2], &self.discover.anime, window, cx),
            4 => works("trending-manga", "Trending manga", &self.shelves[3], &self.discover.manga, window, cx),
            5 => works("season", "This season", &self.shelves[4], &self.discover.season, window, cx),
            6 => works("loved", "Best-rated manga", &self.shelves[5], &self.discover.loved, window, cx),
            _ => div().h(safe_bottom(window)).into_any_element(),
        }
    }

    fn hero(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let narrow = compact(window);
        let (left, right) = gutters(window);
        let view = window.viewport_size().height;
        let height =
            if narrow { (view * 0.74).clamp(px(460.), px(660.)) } else { (view * 0.8).clamp(px(460.), px(820.)) };
        let frame = div().relative().w_full().h(height);

        let Some(work) = self.heroes.get(self.hero).cloned() else {
            let error = self.error.clone();
            let body = div().absolute().left(left).right(right).bottom(px(40.));
            return frame
                .child(match error {
                    Some(error) => body.child(notice("triangle-alert", "Nothing to show yet", error, cx)).child(
                        button("retry", "Try again", Some("refresh-cw"), Tone::Quiet, cx)
                            .self_start()
                            .on_click(cx.listener(|home, _, _, cx| home.load(cx))),
                    ),
                    None => body.child(loading("home-loading", cx)),
                })
                .into_any_element();
        };

        // Ready before its turn, or the page goes dark while it loads.
        if let Some(next) = backdrop_key(&self.heroes[(self.hero + 1) % self.heroes.len()], window) {
            preload(&next, cx);
        }
        let under = self.heroes.get(self.previous).cloned().map(|work| backdrop(&work, window, cx));
        let over = div().absolute().inset_0().child(backdrop(&work, window, cx)).with_animation(
            ("hero", self.hero),
            Animation::new(Duration::from_millis(900)).with_easing(ease_in_out),
            |el, t| el.opacity(t),
        );

        let open = {
            let work = work.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                go(Route::Title { work: work.clone(), resume: false }, window, cx)
            }
        };
        let label = match work.kind {
            Kind::Anime => "See episodes",
            Kind::Manga => "See chapters",
        };
        let ticks = div().flex().gap(px(2.)).children((0..self.heroes.len()).map(|ix| {
            let on = ix == self.hero;
            pressable(div().id(("tick", ix)), format!("Show {}", self.heroes[ix].title), cx)
                .flex()
                .items_center()
                .w(px(34.))
                .h(px(28.))
                .child(div().h(px(3.)).w_full().rounded_full().bg(if on {
                    colors.accent
                } else {
                    colors.text.opacity(0.28)
                }))
                .on_click(cx.listener(move |home, _, _, cx| {
                    home.turn(ix, cx);
                    home.rotate(cx);
                }))
        }));

        let (size, room) = if narrow { (21., height * 0.5) } else { (38., height * 0.7) };
        let mut spine = vertical(work.native.as_deref(), size, room, colors.text);
        frame
            .child(div().absolute().inset_0().children(under))
            .child(over)
            .child(scrim(0., colors.bg, 1.).top(relative(0.28)))
            .when(!narrow, |el| el.child(scrim(90., colors.bg, 0.86).right(relative(0.3))))
            .when(spine.is_some(), |el| el.child(scrim(270., colors.bg, 0.66).left(relative(0.72))))
            .child(
                div()
                    .absolute()
                    .left(left)
                    .right(right)
                    .bottom(px(16.))
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap(px(40.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .max_w(px(760.))
                            .gap(px(14.))
                            .child(series_title(&work.title, window, cx))
                            .child(facts(&work, cx))
                            .when(!narrow, |el| {
                                el.children(work.blurb.as_ref().map(|blurb| {
                                    div()
                                        .max_w(px(600.))
                                        .text_size(px(16.))
                                        .line_height(px(26.))
                                        .line_clamp(3)
                                        .text_ellipsis()
                                        .text_color(colors.text.opacity(0.86))
                                        .child(blurb.replace('\n', " "))
                                }))
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(16.))
                                    .pt(px(6.))
                                    .child(
                                        button("hero-open", label, Some(work.kind.icon()), Tone::Primary, cx)
                                            .on_click(open),
                                    )
                                    .child(ticks),
                            ),
                    )
                    .when(!narrow, |el| el.children(spine.take().map(|el| el.pb(px(4.))))),
            )
            .children(spine.map(|title| title.absolute().right(px(18.)).top(safe_top(window) + px(22.))))
            .into_any_element()
    }

    fn continue_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.recent.is_empty() {
            return div().into_any_element();
        }
        let width = if compact(window) { px(232.) } else { px(316.) };
        let recent = self.recent.clone();
        let items = recent
            .iter()
            .enumerate()
            .map(|(ix, (work, progress))| resume_card(ix, work, progress, width, window, cx))
            .collect();
        shelf("continue", "Continue", &self.shelves[0], items, window, cx).into_any_element()
    }

    fn airing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let at = now();
        let next: Vec<_> = self.discover.airing.iter().filter(|airing| airing.at > at - 3 * 3600).cloned().collect();
        if next.is_empty() {
            return div().into_any_element();
        }
        let width = card_width(window);
        let items = next
            .iter()
            .enumerate()
            .map(|(ix, airing)| {
                let when = if airing.at <= at { "out now".into() } else { relative_time(airing.at - at) };
                let work = airing.work.clone();
                card(ix, &work, Some(format!("Ep {} · {when}", airing.episode)), width, window, cx)
                    .on_click(move |_, window, cx| go(Route::Title { work: work.clone(), resume: false }, window, cx))
                    .into_any_element()
            })
            .collect();
        shelf("airing", "Airing today", &self.shelves[1], items, window, cx).into_any_element()
    }
}

/// A shelf of titles that open their pages. Nothing when there are none.
pub fn works(
    id: &'static str,
    title: &'static str,
    handle: &ScrollHandle,
    works: &[Work],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if works.is_empty() {
        return div().into_any_element();
    }
    let width = card_width(window);
    let items = works.iter().enumerate().map(|(ix, work)| work_card(ix, work, width, window, cx)).collect();
    shelf(id, title, handle, items, window, cx).into_any_element()
}

pub fn work_card(
    id: impl Into<ElementId>,
    work: &Work,
    width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let target = work.clone();
    card(id, work, None, width, window, cx)
        .on_click(move |_, window, cx| go(Route::Title { work: target.clone(), resume: false }, window, cx))
        .into_any_element()
}

/// A wide panel for a title that was started, which picks up where it was left.
fn resume_card(
    ix: usize,
    work: &Work,
    progress: &Progress,
    width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let own = tint(work).map_or(palette(cx), Palette::new);
    let banner = work.banner.as_ref().map(|url| ArtKey::url(url.clone(), Fit::Wide));
    let art = banner.or_else(|| ArtKey::cover(work, Fit::Wide));
    let left = match work.kind {
        _ if progress.done => "Next up".to_owned(),
        Kind::Anime => format!("{} min left", ((progress.total - progress.position) / 60.).ceil().max(1.)),
        Kind::Manga => format!("page {} of {}", progress.position, progress.total),
    };
    let target = work.clone();
    pressable(div().id(ix), format!("{} {}", work.kind.verb(), work.title), cx)
        .group("resume")
        .relative()
        .flex_none()
        .w(width)
        .h(width * 0.5625)
        .rounded(RADIUS)
        .bg(own.surface)
        .active(|s| s.opacity(0.8))
        .hover(move |s| s.shadow(vec![ring(own.accent)]))
        .child(picture(art.as_ref(), RADIUS, own.raised, window, cx))
        .child(scrim(0., own.bg, 0.96).rounded(RADIUS))
        .child(
            div()
                .absolute()
                .left(px(14.))
                .right(px(14.))
                .bottom(px(13.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(16.)).font_weight(FontWeight::BOLD).truncate().child(work.title.clone()))
                .child(
                    div()
                        .text_size(px(13.))
                        .truncate()
                        .text_color(own.text.opacity(0.8))
                        .child(format!("{} · {left}", progress.label)),
                )
                .child(div().pt(px(5.)).child(bar(progress.fraction(), &own))),
        )
        .on_click(move |_, window, cx| go(Route::Title { work: target.clone(), resume: true }, window, cx))
        .into_any_element()
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        list(self.list.clone(), cx.processor(Self::section)).size_full()
    }
}
