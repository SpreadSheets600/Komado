use crate::anilist::{self, Discover, LISTINGS, Listing, listings};
use crate::anilist_sync;
use crate::app::{Route, Tab, go};
use crate::art::{ArtKey, Fit, preload};
use crate::core::Core;
use crate::model::{Kind, Progress, Work};
use crate::pages::library::work_menu;
use crate::store::now;
use crate::theme::{DISPLAY, palette, palette_of};
use crate::ui::*;
use gpui::{prelude::*, *};
use std::collections::HashSet;
use std::time::{Duration, Instant};

const CACHE: &str = "discover-3";
/// Trending lists move slowly.
const HERO_TIME: Duration = Duration::from_secs(9);

/// The listings shown on Home, which has every kind.
const MIXED: [&str; 6] = ["shows", "comics", "novels", "season", "best-shows", "best-comics"];

#[derive(Clone, Copy)]
enum Section {
    Hero,
    Continue,
    Airing,
    Listing(&'static Listing),
    End,
}

/// A page of shelves under one large title at a time: Home, Comics, Novels and Shows.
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
                works(listing.id, listing.title, Some(more), &handle, self.discover.list(listing), window, cx)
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
        // Comics and novels share a place in the bar, and are chosen between here.
        let names = match self.kind {
            Some(Kind::Manga | Kind::Novel) => {
                vec![(Kind::Manga.shelf(), Tab::Comics), (Kind::Novel.shelf(), Tab::Novels)]
            }
            Some(Kind::Anime) => vec![(Kind::Anime.shelf(), Tab::Shows)],
            None => vec![("Komado", Tab::Home)],
        };
        let own = self.kind.map(|kind| kind.shelf());
        let names = names.into_iter().map(|(name, tab)| {
            let on = own.is_none_or(|own| own == name);
            pressable(div().id(name), name, cx)
                .aria_selected(on)
                .py(px(8.))
                .text_color(colors.text.opacity(if on { 1. } else { 0.65 }))
                .child(name)
                .on_click(move |_, window, cx| go(Route::Tab(tab), window, cx))
        });
        div()
            .absolute()
            .top(safe_top(window) + px(10.))
            .left(left)
            .right(right)
            .flex()
            .items_center()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .gap(px(14.))
                    .font_family(DISPLAY)
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(21.))
                    .children(names),
            )
            .child(div().flex().mr(px(-8.)).rounded_full().bg(colors.bg.opacity(0.55)).children(
                places.into_iter().map(|(label, name, tab)| {
                    icon_button(label, name, label, cx)
                        .w(px(42.))
                        .on_click(move |_, window, cx| go(Route::Tab(tab), window, cx))
                }),
            ))
    }

    fn hero(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let narrow = compact(window);
        let (left, right) = gutters(window);
        let view = window.viewport_size().height;
        let height =
            if narrow { (view * 0.72).clamp(px(460.), px(660.)) } else { (view * 0.62).clamp(px(440.), px(640.)) };
        let frame = div().relative().w_full().h(height);
        let shortcuts = narrow.then(|| self.shortcuts(window, cx));

        let Some((rank, work)) = self.heroes.get(self.hero).cloned() else {
            let error = self.error.clone();
            let body = div().absolute().left(left).right(right).bottom(px(40.));
            return frame
                .child(match error {
                    Some(error) => body.child(notice("triangle-alert", "Nothing to show yet", error, cx)).child(
                        div().flex().child(
                            button("retry", "Try again", Some("refresh-cw"), Tone::Quiet, cx)
                                .on_click(cx.listener(|home, _, _, cx| home.load(cx))),
                        ),
                    ),
                    None => body.child(loading("home-loading", cx)),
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
            |el, t| el.opacity(t),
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
                anilist_sync::soon();
                cx.notify();
            }))
        };
        let dots = div().flex().flex_none().ml(px(-4.)).children((0..self.heroes.len()).map(|ix| {
            let on = ix == self.hero;
            pressable(div().id(("dot", ix)), format!("Show {}", self.heroes[ix].1.title), cx)
                .flex()
                .items_center()
                .h(px(24.))
                .px(px(2.))
                .child(
                    div().h(px(7.)).rounded_full().bg(colors.text.opacity(if on { 0.95 } else { 0.35 })).with_spring(
                        ("dot-width", ix),
                        SpringAnimation::new(SpringConfig::new(300., 32., 1.)).to(if on { 22f32 } else { 7. }),
                        |el, width| el.w(px(width.max(1.))),
                    ),
                )
                .on_click(cx.listener(move |home, _, _, cx| {
                    home.turn(ix, cx);
                    home.rotate(cx);
                }))
        }));
        let genres = work.genres.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        let facts: Vec<_> = work.facts.iter().cloned().chain((!genres.is_empty()).then_some(genres)).collect();

        let about = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .max_w(px(660.))
            .gap(px(12.))
            .child(kicker(&format!("#{rank} trending"), cx))
            .child(
                pressable(div().id("hero-open"), format!("Open {}", work.title), cx)
                    // In line with the text around it, border and all.
                    .ml(px(-2.))
                    .rounded(RADIUS)
                    .child(series_title(&work.title, if narrow { [40., 32., 26.] } else { [52., 42., 32.] }, cx))
                    .on_click(open(false)),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .text_color(colors.text.opacity(0.75))
                    .child(facts.join("  ·  ")),
            )
            .when(!narrow, |el| {
                el.children(work.blurb.as_ref().map(|blurb| {
                    div()
                        .max_w(px(560.))
                        .text_size(px(15.))
                        .line_height(px(23.))
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(colors.text.opacity(0.75))
                        .child(blurb.replace('\n', " "))
                }))
            })
            .child(div().flex().flex_wrap().gap(px(10.)).pt(px(4.)).child(start).child(save));
        frame
            .id("hero")
            .on_scroll(cx.listener(Self::pushed))
            .child(div().absolute().inset_0().children(under))
            .child(over)
            .child(scrim(0., colors.bg, 1.).top(relative(0.3)))
            .child(scrim(0., colors.bg, 0.7).top(relative(0.55)))
            .when(narrow, |el| el.child(scrim(180., colors.bg, 0.6).bottom(relative(0.75))))
            .when(!narrow, |el| el.child(scrim(90., colors.bg, 0.86).right(relative(0.3))))
            .child(
                div()
                    .absolute()
                    .left(left)
                    .right(right)
                    .bottom(px(8.))
                    .flex()
                    .map(|el| if narrow { el.flex_col().gap(px(12.)) } else { el.items_end().justify_between() })
                    .child(about)
                    .child(dots),
            )
            .children(shortcuts)
            .into_any_element()
    }

    fn continue_row(&self, handle: &ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.recent.is_empty() {
            return div().into_any_element();
        }
        let width = if compact(window) { px(248.) } else { px(300.) };
        let recent = self.recent.clone();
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
        let width = card_width(window);
        let more =
            outlined("calendar", "Calendar", cx).on_click(|_, window, cx| go(Route::Tab(Tab::Calendar), window, cx));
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
    let width = card_width(window);
    let items = works.iter().enumerate().map(|(ix, work)| work_card(ix, work, width, window, cx)).collect();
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
    width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (target, held) = (work.clone(), work.clone());
    card(id, work, None, width, window, cx)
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
    let banner = work.banner.as_ref().map(|url| ArtKey::url(url.clone(), Fit::Wide));
    let art = banner.or_else(|| ArtKey::cover(work, Fit::Wide));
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
        .active(|s| s.opacity(0.8))
        .hover(move |s| s.shadow(vec![ring(own.accent)]))
        .child(picture(art.as_ref(), PANEL, own.raised, window, cx))
        .child(scrim(0., own.bg, 0.96).rounded(PANEL))
        .child(
            div()
                .absolute()
                .left(px(14.))
                .right(px(14.))
                .bottom(px(13.))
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
                .child(div().pt(px(5.)).child(bar(progress.fraction(), &own))),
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
