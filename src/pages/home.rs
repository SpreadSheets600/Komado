use crate::anilist::{self, Discover, LISTINGS, Listing, listings};
use crate::anilist_sync;
use crate::app::{Route, Tab, go};
use crate::art::{ArtKey, Fit, fetch, preload};
use crate::core::Core;
use crate::mascot::Pose;
use crate::model::{Kind, Progress, Work};
use crate::pages::{library::work_menu, surprise};
use crate::pixel;
use crate::store::now;
use crate::theme::{DISPLAY, palette, palette_of};
use crate::ui::*;
use crate::waves;
use futures::stream::{self, StreamExt};
use gpui::{prelude::*, *};
use std::collections::HashSet;
use std::time::{Duration, Instant};

const CACHE: &str = "discover-4";
/// How long each title stays at the top.
const HERO_TIME: Duration = Duration::from_secs(9);

/// Listings shown by their place in them.
const TOP: [&str; 3] = ["anime", "manga", "novels"];

/// The listings shown on Home, which has every kind.
const MIXED: [&str; 7] = ["anime", "manga", "novels", "season", "manhwa", "best-anime", "best-manga"];

#[derive(Clone, Copy)]
enum Section {
    Hero,
    Continue,
    Airing,
    Listing(&'static Listing),
    End,
}

/// A page of shelves under one large title at a time: Home, Manga, Novels and Anime.
pub struct Home {
    /// The only kind shown, or all.
    kind: Option<Kind>,
    discover: Discover,
    /// The titles the top of the page moves through, with their place among the trending.
    heroes: Vec<(usize, Work)>,
    hero: usize,
    /// The hero being faded from.
    previous: usize,
    recent: Vec<(Work, Progress)>,
    error: Option<String>,
    loading: bool,
    sections: Vec<(Section, ScrollHandle)>,
    list: ListState,
    rotation: Task<()>,
    /// How far the top was pushed sideways by the scrolling going on, and when last.
    push: (Pixels, Instant),
}

impl Home {
    /// Empty until it is refreshed, which happens each time it comes on screen.
    pub fn new(kind: Option<Kind>) -> Self {
        let shown: Vec<_> = match kind {
            Some(kind) => listings(kind).collect(),
            None => MIXED.iter().filter_map(|id| LISTINGS.iter().find(|listing| listing.id == *id)).collect(),
        };
        let mut sections = vec![Section::Hero, Section::Continue];
        if kind.is_none_or(|kind| kind == Kind::Anime) {
            sections.push(Section::Airing);
        }
        sections.extend(shown.into_iter().map(Section::Listing));
        sections.push(Section::End);
        Self {
            kind,
            discover: Discover::default(),
            heroes: Vec::new(),
            hero: 0,
            previous: 0,
            recent: Vec::new(),
            error: None,
            loading: false,
            list: ListState::new(sections.len(), ListAlignment::Top, px(500.)),
            sections: sections.into_iter().map(|section| (section, ScrollHandle::new())).collect(),
            rotation: Task::ready(()),
            push: (px(0.), Instant::now()),
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        self.recent = core.store.recent(24).unwrap_or_default();
        self.recent.retain(|(work, _)| self.kind.is_none_or(|kind| work.kind == kind));
        cx.notify();
        if self.loading {
            return;
        }
        if self.discover.is_fresh() {
            return;
        }
        // Another of these screens may have asked since.
        if let Some((discover, _)) = core.store.cached::<Discover>(CACHE)
            && (self.heroes.is_empty() || discover.is_fresh())
        {
            self.show(discover, cx);
        }
        if !self.discover.is_fresh() {
            self.load(cx);
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let core = Core::get(cx);
        let known = self.discover.clone();
        cx.spawn(async move |this, cx| {
            let found = blocking::unblock(move || {
                let found = anilist::discover(&core, known)?;
                core.store.cache(CACHE, &found)?;
                anyhow::Ok(found)
            })
            .await;
            this.update(cx, |home, cx| {
                home.loading = false;
                match found {
                    Ok(found) => {
                        home.show(found, cx);
                        home.fetch_covers(cx);
                    }
                    Err(error) => home.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Brings the covers further down before they are scrolled to.
    fn fetch_covers(&self, cx: &App) {
        let core = Core::get(cx);
        let shown = self.sections.iter().filter_map(|(section, _)| match section {
            Section::Listing(listing) => Some(self.discover.list(listing)),
            _ => None,
        });
        let covers: Vec<_> = shown.flatten().filter_map(|work| ArtKey::cover(work, Fit::Thumb)).collect();
        cx.background_spawn(async move {
            let fetched = covers.into_iter().map(|cover| {
                let core = core.clone();
                async move { fetch(&core, &cover).await }
            });
            let mut fetched = stream::iter(fetched).buffer_unordered(10);
            while let Some(done) = fetched.next().await {
                if let Err(error) = done {
                    log::debug!("a cover: {error}");
                }
            }
        })
        .detach();
    }

    fn show(&mut self, discover: Discover, cx: &mut Context<Self>) {
        let ranked = |kind: Kind, count: usize| {
            let trending = listings(kind).next().map_or(&[][..], |listing| discover.list(listing));
            // Many novels have no other picture than their cover.
            let wide =
                |(_, work): &(usize, Work)| work.cover.is_some() && (work.banner.is_some() || work.kind == Kind::Novel);
            (1..).zip(trending.iter().cloned()).filter(wide).take(count).collect::<Vec<_>>()
        };
        self.heroes = match self.kind {
            Some(kind) => ranked(kind, 7),
            None => [ranked(Kind::Anime, 4), ranked(Kind::Manga, 3)].concat(),
        };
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
                    // Only while someone sees it: the colour of the page follows it.
                    if home.list.logical_scroll_top().item_ix == 0 && waves::awake() {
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

    /// Swiping sideways over the top moves through it, one title each time.
    fn pushed(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let by = event.delta.pixel_delta(px(24.));
        let count = self.heroes.len();
        if by.x.abs() <= by.y.abs() || count < 2 {
            return;
        }
        let (before, at) = self.push;
        // What comes right after belongs to the same swipe, which may glide on for a while.
        let before = if at.elapsed() > Duration::from_millis(180) { px(0.) } else { before };
        let now = before + by.x;
        self.push = (now, Instant::now());
        const ENOUGH: Pixels = px(48.);
        if before.abs() < ENOUGH && now.abs() >= ENOUGH {
            let to = if now < px(0.) { self.hero + 1 } else { self.hero + count - 1 };
            self.turn(to % count, cx);
            self.rotate(cx);
        }
    }

    /// Covers for the first screen of someone new.
    pub fn covers(&self) -> Vec<Work> {
        let of = |ix: usize| LISTINGS.iter().filter_map(move |listing| self.discover.list(listing).get(ix));
        let mut seen = HashSet::new();
        (0..8).flat_map(of).filter(|work| seen.insert(&work.key)).cloned().collect()
    }

    pub fn seed(&self) -> Option<Hsla> {
        tint(&self.heroes.get(self.hero)?.1)
    }

    fn section(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (section, handle) = self.sections[ix].clone();
        match section {
            Section::Hero => self.hero(window, cx),
            Section::Continue => self.continue_row(&handle, window, cx),
            Section::Airing => self.airing(&handle, window, cx),
            Section::Listing(listing) => {
                let more = outlined(("all", ix), "See all", cx)
                    .aria_label(format!("See all of {}", listing.title))
                    .on_click(move |_, window, cx| go(Route::Listing(listing), window, cx));
                let found = self.discover.list(listing);
                if TOP.contains(&listing.id) {
                    return top_ten(listing.id, listing.title, Some(more), &handle, found, window, cx);
                }
                works(listing.id, listing.title, Some(more), &handle, found, window, cx)
            }
            Section::End => div().h(safe_bottom(window)).into_any_element(),
        }
    }

    /// The name, and ways off the page that the bar of a phone has no room for.
    fn shortcuts(&self, window: &Window, cx: &App) -> Div {
        let colors = palette(cx);
        let (left, right) = gutters(window);
        let places = [
            ("Activity", "history", Tab::Activity),
            ("Downloads", "download", Tab::Downloads),
            ("Extensions", "puzzle", Tab::Extensions),
            ("Settings", "settings", Tab::Settings),
        ];
        div()
            .absolute()
            .top(safe_top(window) + px(10.))
            .left(left)
            .right(right)
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .font_family(DISPLAY)
                    .text_size(px(32.))
                    .child(self.kind.map_or("Komado", |kind| kind.shelf())),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .mr(px(-8.))
                    .child(pixel::block(colors.bg.opacity(0.55), pixel::STEP))
                    .child(
                        icon_button("surprise", "dice", "Surprise me", cx)
                            .w(px(42.))
                            .on_click(|_, window, cx| surprise::open(window, cx)),
                    )
                    .children(places.into_iter().map(|(label, name, tab)| {
                        icon_button(label, name, label, cx)
                            .w(px(42.))
                            .on_click(move |_, window, cx| go(Route::Tab(tab), window, cx))
                    })),
            )
    }

    fn hero(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let narrow = compact(window);
        let (left, right) = gutters(window);
        let view = window.viewport_size().height;
        let height =
            if narrow { (view * 0.72).clamp(px(460.), px(660.)) } else { (view * 0.78).clamp(px(560.), px(860.)) };
        let frame = div().relative().w_full().h(height).overflow_hidden();
        let shortcuts = narrow.then(|| self.shortcuts(window, cx));

        let Some((rank, work)) = self.heroes.get(self.hero).cloned() else {
            let error = self.error.clone();
            let body = div().absolute().left(left).right(right).bottom(height * 0.2);
            return frame
                .child(match error {
                    Some(error) => body.child(
                        notice(Pose::Worry, "Nothing to show yet", error, cx).child(
                            button("retry", "Try again", Some("refresh-cw"), Tone::Quiet, cx)
                                .on_click(cx.listener(|home, _, _, cx| home.load(cx))),
                        ),
                    ),
                    None => div().size_full().flex().items_center().justify_center().child(loading("home-loading", cx)),
                })
                .children(shortcuts)
                .into_any_element();
        };

        // Ready before its turn, or the page goes dark while it loads.
        if let Some(next) = backdrop_key(&self.heroes[(self.hero + 1) % self.heroes.len()].1, window) {
            preload(&next, cx);
        }
        let under = self.heroes.get(self.previous).cloned().map(|(_, work)| backdrop(&work, window, cx));
        let over = div().absolute().inset_0().child(backdrop(&work, window, cx)).with_animation(
            ("hero", self.hero),
            Animation::new(Duration::from_millis(900)).with_easing(ease_in_out),
            |el, t| {
                // It comes a little closer as it appears.
                let out = relative(-0.06 * (1. - t).powi(2));
                el.opacity(t).left(out).right(out).top(out).bottom(out)
            },
        );

        let open = |resume: bool| {
            let work = work.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                go(Route::Title { work: work.clone(), resume }, window, cx)
            }
        };
        let start =
            button("hero-start", format!("{} now", work.kind.verb()), Some(work.kind.icon()), Tone::Primary, cx)
                .on_click(open(true));
        let saved = Core::get(cx).store.in_library(&work.key).unwrap_or_default();
        let save = {
            let work = work.clone();
            save_button(saved, cx).on_click(cx.listener(move |_, _, _, cx| {
                let core = Core::get(cx);
                // The one already kept knows its source.
                let known = core.store.work(&work.key).ok().flatten();
                if let Err(error) = core.store.set_in_library(known.as_ref().unwrap_or(&work), !saved) {
                    log::error!("saving {}: {error}", work.title);
                }
                anilist_sync::shortly();
                cx.notify();
            }))
        };
        let panels = !narrow;
        let dots = (!panels).then(|| {
            div().flex().flex_none().ml(px(-4.)).children((0..self.heroes.len()).map(|ix| {
                let on = ix == self.hero;
                pressable(div().id(("dot", ix)), format!("Show {}", self.heroes[ix].1.title), cx)
                    .flex()
                    .items_center()
                    .h(px(24.))
                    .px(px(2.))
                    .child(div().h(px(7.)).bg(if on { colors.accent } else { colors.text.opacity(0.3) }).with_spring(
                        ("dot-width", ix),
                        SpringAnimation::new(SpringConfig::new(300., 32., 1.)).to(if on { 22f32 } else { 7. }),
                        |el, width| el.w(px(width.max(1.))),
                    ))
                    .on_click(cx.listener(move |home, _, _, cx| {
                        home.turn(ix, cx);
                        home.rotate(cx);
                    }))
            }))
        });
        let panels = panels.then(|| self.panels(window, cx));
        let genres = work.genres.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        let facts: Vec<_> = work.facts.iter().cloned().chain((!genres.is_empty()).then_some(genres)).collect();

        // Everything comes in anew with each title.
        let turn = self.hero;
        let rising = |ix: usize, el: AnyElement| rise(el, ElementId::from(("hero-line", turn * 8 + ix)), ix * 2);
        let about = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(820.))
            .gap(px(12.))
            // A phone reads down its left side, a window from its middle.
            .when(!narrow, |el| el.items_center().text_center())
            .child(rising(0, label(format!("No. {rank} trending"), cx).into_any_element()))
            .child(rising(
                1,
                pressable(div().id("hero-open"), format!("Open {}", work.title), cx)
                    // In line with the text around it, border and all.
                    .ml(px(-2.))
                    .rounded(RADIUS)
                    .child(series_title(&work.title, if narrow { [54., 42., 32.] } else { [84., 64., 48.] }, cx))
                    .on_click(open(false))
                    .into_any_element(),
            ))
            .child(rising(
                2,
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .text_color(colors.text.opacity(0.75))
                    .child(facts.join("  ·  "))
                    .into_any_element(),
            ))
            .when(!narrow, |el| {
                el.children(work.blurb.as_ref().map(|blurb| {
                    rising(
                        3,
                        div()
                            .max_w(px(620.))
                            .text_size(px(15.))
                            .line_height(px(23.))
                            .line_clamp(2)
                            .text_ellipsis()
                            .text_color(colors.text.opacity(0.75))
                            .child(blurb.replace('\n', " "))
                            .into_any_element(),
                    )
                }))
            })
            .child(rising(
                4,
                div()
                    .flex()
                    .flex_wrap()
                    .when(!narrow, |el| el.justify_center())
                    .gap(px(12.))
                    .pt(px(4.))
                    .child(start)
                    .child(save)
                    .into_any_element(),
            ));
        let hero = frame
            .id("hero")
            .on_scroll(cx.listener(Self::pushed))
            .child(div().absolute().inset_0().children(under))
            .child(over)
            .child(scrim(0., colors.bg, 0.95).top(relative(if narrow { 0.3 } else { 0.2 })))
            .when(narrow, |el| el.child(scrim(180., colors.bg, 0.6).bottom(relative(0.75))))
            // The picture ends in squares.
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(height * 0.24)
                    .child(pixel::dissolve(colors.bg, if narrow { 8. } else { 12. })),
            )
            .child(
                div()
                    .absolute()
                    .left(left)
                    .right(right)
                    .bottom(px(if narrow { 8. } else { 26. }))
                    .flex()
                    .flex_col()
                    .map(|el| if narrow { el.gap(px(12.)) } else { el.items_center().gap(px(20.)) })
                    .child(about)
                    .children(dots)
                    .children(panels),
            )
            .children(shortcuts);
        div().relative().w_full().child(hero).child(settling(height, narrow, &colors)).into_any_element()
    }

    /// The titles to come, side by side like the panels of a page. The one on screen stands out.
    fn panels(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        const HEIGHT: f32 = 124.;
        const WIDTH: f32 = 86.;
        let colors = palette(cx);
        let panels: Vec<_> = (0..self.heroes.len())
            .map(|ix| {
                let work = &self.heroes[ix].1;
                let on = ix == self.hero;
                let cover = ArtKey::cover(work, Fit::Panel);
                let own = palette_of(tint(work), cx);
                let time = on.then(|| {
                    div().h_full().bg(colors.accent).with_animation(
                        ("time", self.hero),
                        // Square by square. Every step draws the page again.
                        Animation::new(HERO_TIME).with_steps(24),
                        |el, t| el.w(relative(t)),
                    )
                });
                pressable(div().id(("panel", ix)), format!("Show {}", work.title), cx)
                    .relative()
                    .flex_none()
                    .border_0()
                    .w(px(WIDTH))
                    .h(px(HEIGHT + 24.))
                    .ml(px(if ix == 0 { 0. } else { 7. - HEIGHT * SLANT }))
                    .child(
                        div()
                            .absolute()
                            .w(px(WIDTH))
                            .h(px(HEIGHT))
                            .child(leaning(own.surface, None))
                            .child(picture(cover.as_ref(), px(0.), transparent_black(), window, cx))
                            .child(leaning(transparent_black(), on.then_some(colors.accent)))
                            .with_spring(
                                ("panel-up", ix),
                                SpringAnimation::new(SNAPPY).to(if on { 1f32 } else { 0. }),
                                |el, t| el.top(px(12. - 12. * t)).opacity((0.55 + 0.45 * t).min(1.)),
                            ),
                    )
                    .hover(|s| s.opacity(0.85))
                    .child(
                        div()
                            .absolute()
                            .bottom(px(3.))
                            .left(px(2.))
                            .w(px(WIDTH - HEIGHT * SLANT - 4.))
                            .h(px(4.))
                            .when(on, |el| el.bg(colors.text.opacity(0.2)))
                            .children(time),
                    )
                    .on_click(cx.listener(move |home, _, _, cx| {
                        home.turn(ix, cx);
                        home.rotate(cx);
                    }))
            })
            .collect();
        div().flex().flex_none().children(panels)
    }

    fn continue_row(&self, handle: &ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.recent.is_empty() {
            return div().into_any_element();
        }
        let recent = self.recent.clone();
        // A few share the row, many go past its end.
        let (left, right) = gutters(window);
        let least = if compact(window) { px(248.) } else { px(300.) };
        let gaps = px(16.) * (recent.len() - 1) as f32;
        let width = ((page_width(window) - left - right - gaps) / recent.len() as f32).clamp(least, px(460.));
        let items = recent
            .iter()
            .enumerate()
            .map(|(ix, (work, progress))| resume_card(ix, work, progress, width, window, cx))
            .collect();
        shelf("continue", "Continue", None, handle, items, window, cx).into_any_element()
    }

    fn airing(&self, handle: &ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let at = now();
        let next: Vec<_> = self.discover.airing.iter().filter(|airing| airing.at > at - 3 * 3600).cloned().collect();
        if next.is_empty() {
            return div().into_any_element();
        }
        let width = card_width(window, cx);
        let more =
            outlined("calendar", "Calendar", cx).on_click(|_, window, cx| go(Route::Tab(Tab::Calendar), window, cx));
        let items = next
            .iter()
            .enumerate()
            .map(|(ix, airing)| {
                let when = if airing.at <= at { "out now".into() } else { relative_time(airing.at - at) };
                let work = airing.work.clone();
                card(ix, &work, Some(format!("Ep {} · {when}", airing.episode)), None, width, window, cx)
                    .on_click(move |_, window, cx| go(Route::Title { work: work.clone(), resume: false }, window, cx))
                    .into_any_element()
            })
            .collect();
        shelf("airing", "Airing today", Some(more), handle, items, window, cx).into_any_element()
    }
}

/// A shelf of titles that open their pages. Nothing when there are none.
pub fn works(
    id: &'static str,
    title: &'static str,
    more: Option<Stateful<Div>>,
    handle: &ScrollHandle,
    works: &[Work],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if works.is_empty() {
        return div().into_any_element();
    }
    let width = card_width(window, cx);
    let items = works.iter().enumerate().map(|(ix, work)| work_card(ix, work, None, width, window, cx)).collect();
    shelf(id, title, more, handle, items, window, cx).into_any_element()
}

/// The first ten of a listing, each with its place behind it.
fn top_ten(
    id: &'static str,
    title: &'static str,
    more: Option<Stateful<Div>>,
    handle: &ScrollHandle,
    works: &[Work],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if works.is_empty() {
        return div().into_any_element();
    }
    let colors = palette(cx);
    let width = card_width(window, cx);
    let size = f32::from(width) * 0.86;
    let items = works
        .iter()
        .take(10)
        .enumerate()
        .map(|(ix, work)| {
            let room = if ix < 9 { size * 0.62 } else { size * 1.16 };
            let own = palette_of(tint(work), cx);
            let place = div()
                .absolute()
                .left_0()
                .top(width * 1.5 - px(size * 0.86))
                .font_family(DISPLAY)
                .text_size(px(size))
                .line_height(relative(1.))
                .text_color(if ix < 3 { own.accent } else { colors.text.opacity(0.45) })
                .child((ix + 1).to_string());
            let card = work_card(ix, work, None, width, window, cx);
            div().relative().flex_none().pl(px(room)).child(place).child(card).into_any_element()
        })
        .collect();
    shelf(id, title, more, handle, items, window, cx).into_any_element()
}

/// Adds a title to the library, or takes it out.
pub fn save_button(saved: bool, cx: &App) -> Stateful<Div> {
    let (label, name) = if saved { ("In library", "bookmark-check") } else { ("Add to library", "bookmark") };
    button("save", label, Some(name), Tone::Quiet, cx)
}

pub fn work_card(
    id: impl Into<ElementId>,
    work: &Work,
    badge: Option<usize>,
    width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (target, held) = (work.clone(), work.clone());
    card(id, work, None, badge, width, window, cx)
        .on_click(move |_, window, cx| go(Route::Title { work: target.clone(), resume: false }, window, cx))
        .on_aux_click(move |event, window, cx| work_menu(held.clone(), event.position(), window, cx))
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
    let own = palette_of(tint(work), cx);
    let banner = work.banner.as_ref().map(|url| ArtKey::url(url.clone(), Fit::Still));
    let art = banner.or_else(|| ArtKey::cover(work, Fit::Still));
    let left = match work.kind {
        _ if progress.done => "Next up".to_owned(),
        kind => progress.place(kind),
    };
    let (target, held) = (work.clone(), work.clone());
    pressable(div().id(ix), format!("{} {}", work.kind.verb(), work.title), cx)
        .group("resume")
        .relative()
        .flex_none()
        .w(width)
        .h(width * 0.5625)
        .rounded(PANEL)
        .bg(own.surface)
        // A border would show as a frame around the picture.
        .border_0()
        .focus_visible(move |s| s.shadow(vec![ring(own.accent)]))
        .active(|s| s.opacity(0.8))
        .hover(move |s| s.shadow(vec![ring(own.accent)]))
        .child(picture(art.as_ref(), PANEL, own.raised, window, cx))
        .children(no_cover(work, 48., cx))
        .child(scrim(0., own.bg, 0.96).rounded(PANEL))
        .child(
            div()
                .absolute()
                .left(px(16.))
                .right(px(16.))
                .bottom(px(16.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).truncate().child(work.title.clone()))
                .child(
                    div()
                        .text_size(px(13.))
                        .truncate()
                        .text_color(own.text.opacity(0.8))
                        .child(format!("{} · {left}", progress.label)),
                )
                .child(div().pt(px(4.)).child(bar(progress.fraction(), &own))),
        )
        .on_click(move |_, window, cx| go(Route::Title { work: target.clone(), resume: true }, window, cx))
        .on_aux_click(move |event, window, cx| work_menu(held.clone(), event.position(), window, cx))
        .into_any_element()
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        list(self.list.clone(), cx.processor(Self::section)).size_full()
    }
}
