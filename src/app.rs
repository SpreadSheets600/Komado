//! The window: navigation, and the colour the page on screen gives everything.

use crate::anilist::Listing;
use crate::core::Core;
use crate::input::command;
use crate::model::{Entry, Kind, Work};
use crate::overlay::Overlay;
#[cfg(not(target_os = "android"))]
use crate::pages::player::Player;
use crate::pages::{
    self, activity::Activity, browse::Browse, calendar::Calendar, downloads::Downloads, extensions::Extensions,
    home::Home, library::Library, reader::Reader, settings::Settings, title::TitlePage, welcome::Welcome,
};
use crate::theme::{DISPLAY, SANS, Theme, VERMILION, palette};
use crate::ui::{
    Dots, FOLDED, RAIL, SIDEBAR, SNAPPY, TITLEBAR, compact, halftone, has_titlebar, icon, icon_button, pressable, scrim,
};
use gpui::{prelude::*, *};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

actions!(komado, [Back, Search, NextControl, PreviousControl, ShowKeys, FoldSidebar]);

const CONTEXT: &str = "Komado";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        // Android's back button arrives as escape.
        KeyBinding::new("escape", Back, Some(CONTEXT)),
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousControl, Some(CONTEXT)),
        KeyBinding::new("/", Search, Some("Komado && !TextField")),
        KeyBinding::new("?", ShowKeys, Some("Komado && !TextField")),
        KeyBinding::new(command!("f"), Search, Some(CONTEXT)),
        KeyBinding::new(command!("b"), FoldSidebar, Some(CONTEXT)),
    ]);
}

#[derive(Clone)]
pub enum Route {
    Tab(Tab),
    /// A whole listing, from the start of it on a shelf.
    Listing(&'static Listing),
    /// A title's page. `resume` opens the next episode or chapter as soon as it is known.
    Title {
        work: Work,
        resume: bool,
    },
    /// An episode or a chapter, among the others of its title.
    Entry {
        work: Work,
        entries: Arc<Vec<Entry>>,
        ix: usize,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Manga,
    Anime,
    Library,
    /// When episodes air.
    Calendar,
    /// New episodes and chapters, and what was opened when.
    Activity,
    Downloads,
    /// Search, and everything a source or a listing has.
    Browse,
    Extensions,
    Settings,
}

type Place = (Tab, &'static str, &'static str);

/// Where the bar on phones goes.
const TABS: [Place; 4] = [
    (Tab::Home, "Home", "house"),
    (Tab::Manga, "Manga", "book-open"),
    (Tab::Anime, "Anime", "tv"),
    (Tab::Library, "Library", "library"),
];
/// Where the sidebar goes besides, in two groups.
const KEEPING: [Place; 3] = [
    (Tab::Calendar, "Calendar", "calendar"),
    (Tab::Activity, "Activity", "history"),
    (Tab::Downloads, "Downloads", "download"),
];
const RUNNING: [Place; 2] = [(Tab::Extensions, "Extensions", "puzzle"), (Tab::Settings, "Settings", "settings")];
/// Between two places in the sidebar, and between its groups.
const PLACE: f32 = 45.;
const GROUP: f32 = 22.;

/// The name of a page without artwork, in the large letters behind it.
fn behind(tab: Tab) -> Option<&'static str> {
    Some(match tab {
        Tab::Home | Tab::Manga | Tab::Anime => return None,
        Tab::Library => "本棚",
        Tab::Calendar => "放送表",
        Tab::Activity => "履歴",
        Tab::Downloads => "保存",
        Tab::Browse => "探す",
        Tab::Extensions => "拡張",
        Tab::Settings => "設定",
    })
}

struct Nav {
    root: WeakEntity<Root>,
    overlay: Entity<Overlay>,
}

impl Global for Nav {}

fn with_root(window: &Window, cx: &mut App, f: impl FnOnce(&mut Root, &mut Window, &mut Context<Root>) + 'static) {
    // Deferred: the page asking may be in the middle of its own update.
    window.defer(cx, move |window, cx| {
        if let Some(root) = cx.global::<Nav>().root.upgrade() {
            root.update(cx, |root, cx| f(root, window, cx));
        }
    });
}

pub fn with_overlay(
    window: &Window,
    cx: &mut App,
    f: impl FnOnce(&mut Overlay, &mut Window, &mut Context<Overlay>) + 'static,
) {
    window.defer(cx, move |window, cx| {
        let overlay = cx.global::<Nav>().overlay.clone();
        overlay.update(cx, |overlay, cx| f(overlay, window, cx));
    });
}

/// For work in the background, which has no window at hand.
pub fn with_overlay_later(cx: &mut App, f: impl FnOnce(&mut Overlay, &mut Context<Overlay>) + 'static) {
    cx.defer(move |cx| {
        let overlay = cx.global::<Nav>().overlay.clone();
        overlay.update(cx, f);
    });
}

/// Gives the keyboard back to the page, once nothing is over it.
pub fn refocus(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| root.take_focus(window, cx));
}

/// Something stored has changed: the page on screen reads it again.
pub fn refresh(cx: &mut App) {
    cx.defer(|cx| {
        if let Some(root) = cx.global::<Nav>().root.upgrade() {
            root.update(cx, |root, cx| root.refresh(cx));
        }
    });
}

pub fn go(route: Route, window: &Window, cx: &mut App) {
    with_root(window, cx, move |root, window, cx| root.go(route, window, cx));
}

pub fn back(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| {
        root.pop(window, cx);
    });
}

/// Replaces the entry on screen, for "next episode" and "next chapter".
pub fn swap(route: Route, window: &Window, cx: &mut App) {
    with_root(window, cx, move |root, window, cx| {
        root.stack.pop();
        root.go(route, window, cx);
    });
}

enum Page {
    Welcome(Entity<Welcome>),
    Title(Entity<TitlePage>),
    Reader(Entity<Reader>),
    #[cfg(not(target_os = "android"))]
    Player(Entity<Player>),
}

pub struct Root {
    focus: FocusHandle,
    tab: Tab,
    home: Entity<Home>,
    manga: Entity<Home>,
    anime: Entity<Home>,
    browse: Entity<Browse>,
    library: Entity<Library>,
    calendar: Entity<Calendar>,
    activity: Entity<Activity>,
    downloads: Entity<Downloads>,
    extensions: Entity<Extensions>,
    settings: Entity<Settings>,
    overlay: Entity<Overlay>,
    stack: Vec<Page>,
    /// Counts page changes, so each one plays its transition.
    visit: usize,
    /// Which way the page on screen came in, in pixels.
    from: Point<Pixels>,
    folded: bool,
    seed: Hsla,
    _subscriptions: [Subscription; 2],
}

impl Root {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let overlay = cx.new(Overlay::new);
        cx.set_global(Nav { root: cx.weak_entity(), overlay: overlay.clone() });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let focus_lost = cx.on_focus_lost(window, |root, window, cx| root.take_focus(window, cx));
        // Coming back to the window: progress may have moved in Android's own player.
        let returned = cx.observe_window_activation(window, |root, window, cx| {
            if window.is_window_active() {
                root.refresh(cx);
            }
        });
        let mut root = Self {
            focus,
            tab: Tab::Home,
            home: cx.new(|_| Home::new(None)),
            manga: cx.new(|_| Home::new(Some(Kind::Manga))),
            anime: cx.new(|_| Home::new(Some(Kind::Anime))),
            browse: cx.new(|cx| Browse::new(window, cx)),
            library: cx.new(Library::new),
            calendar: cx.new(|_| Calendar::new()),
            activity: cx.new(|_| Activity::new()),
            downloads: cx.new(|_| Downloads::new()),
            extensions: cx.new(|cx| Extensions::new(window, cx)),
            settings: cx.new(Settings::new),
            overlay,
            stack: Vec::new(),
            visit: 0,
            from: point(px(0.), px(0.)),
            folded: Core::get(cx).flag("look.folded"),
            seed: VERMILION,
            _subscriptions: [focus_lost, returned],
        };
        FOLDED.store(root.folded, Ordering::Relaxed);
        root.refresh(cx);
        match std::env::var("KOMADO_OPEN").as_deref() {
            Ok("welcome") => root.welcome(cx),
            Ok(screen) => match first_screen(screen, cx) {
                Some(route) => go(route, window, cx),
                None => log::warn!("KOMADO_OPEN names no screen: {screen}"),
            },
            Err(_) if pages::welcome::is_new(&Core::get(cx)) => root.welcome(cx),
            Err(_) => {}
        }
        root
    }

    /// The first screen of someone new, over Home.
    fn welcome(&mut self, cx: &mut Context<Self>) {
        let home = self.home.clone();
        self.stack.push(Page::Welcome(cx.new(|cx| Welcome::new(home, cx))));
    }

    fn go(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.from = match route {
            Route::Tab(_) | Route::Listing(_) => point(px(0.), px(22.)),
            Route::Title { .. } | Route::Entry { .. } => point(px(36.), px(0.)),
        };
        match route {
            Route::Tab(tab) => {
                self.stack.clear();
                self.tab = tab;
            }
            Route::Listing(listing) => {
                self.stack.clear();
                self.tab = Tab::Browse;
                self.browse.update(cx, |page, cx| page.show_listing(listing, window, cx));
            }
            Route::Title { work, resume } => {
                self.stack.push(Page::Title(cx.new(|cx| TitlePage::new(work, resume, window, cx))));
            }
            Route::Entry { work, entries, ix } => match work.kind {
                Kind::Manga => self.stack.push(Page::Reader(cx.new(|cx| Reader::new(work, entries, ix, window, cx)))),
                #[cfg(not(target_os = "android"))]
                Kind::Anime => {
                    let player = cx.new(|cx| Player::new(work, entries, ix, window, cx));
                    self.stack.push(Page::Player(player));
                }
                #[cfg(target_os = "android")]
                Kind::Anime => return crate::android::play(Core::get(cx), work, entries, ix),
            },
        }
        self.arrive(window, cx);
    }

    /// Goes back one page, or to Home. False when already there.
    fn pop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.stack.pop().is_none() {
            if self.tab == Tab::Home {
                return false;
            }
            self.tab = Tab::Home;
        }
        self.from = point(px(-36.), px(0.));
        self.arrive(window, cx);
        true
    }

    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visit += 1;
        self.refresh(cx);
        self.take_focus(window, cx);
        cx.notify();
    }

    fn fold(&mut self, cx: &mut Context<Self>) {
        self.folded = !self.folded;
        FOLDED.store(self.folded, Ordering::Relaxed);
        if let Err(error) = Core::get(cx).store.set_setting("look.folded", if self.folded { "1" } else { "0" }) {
            log::error!("remembering the sidebar: {error}");
        }
        cx.refresh_windows();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.stack.last() {
            Some(Page::Title(page)) => page.update(cx, |page, cx| page.refresh(cx)),
            Some(_) => {}
            None => match self.tab {
                Tab::Home | Tab::Manga | Tab::Anime => self.front().update(cx, |page, cx| page.refresh(cx)),
                Tab::Browse => self.browse.update(cx, |page, cx| page.refresh(cx)),
                Tab::Library => self.library.update(cx, |page, cx| page.refresh(cx)),
                Tab::Calendar => self.calendar.update(cx, |page, cx| page.refresh(cx)),
                Tab::Activity => self.activity.update(cx, |page, cx| page.refresh(cx)),
                Tab::Downloads => self.downloads.update(cx, |page, cx| page.refresh(cx)),
                Tab::Extensions => self.extensions.update(cx, |page, cx| page.refresh(cx)),
                Tab::Settings => {}
            },
        }
    }

    fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match self.stack.last() {
            Some(Page::Reader(page)) => page.read(cx).focus.clone(),
            #[cfg(not(target_os = "android"))]
            Some(Page::Player(page)) => page.read(cx).focus.clone(),
            _ => self.focus.clone(),
        };
        window.focus(&focus, cx);
    }

    /// The page of shelves for this tab.
    fn front(&self) -> Entity<Home> {
        match self.tab {
            Tab::Manga => self.manga.clone(),
            Tab::Anime => self.anime.clone(),
            _ => self.home.clone(),
        }
    }

    /// The colour the page on screen wants, if it has one.
    fn page_seed(&self, cx: &App) -> Option<Hsla> {
        match self.stack.last() {
            Some(Page::Title(page)) => page.read(cx).seed(),
            Some(_) => None,
            None if matches!(self.tab, Tab::Home | Tab::Manga | Tab::Anime) => self.front().read(cx).seed(),
            None => None,
        }
    }

    fn page(&self) -> (AnyElement, bool) {
        match self.stack.last() {
            Some(Page::Welcome(page)) => (page.clone().into_any_element(), true),
            Some(Page::Title(page)) => (page.clone().into_any_element(), false),
            Some(Page::Reader(page)) => (page.clone().into_any_element(), true),
            #[cfg(not(target_os = "android"))]
            Some(Page::Player(page)) => (page.clone().into_any_element(), true),
            None => {
                let page = match self.tab {
                    Tab::Home | Tab::Manga | Tab::Anime => self.front().into_any_element(),
                    Tab::Browse => self.browse.clone().into_any_element(),
                    Tab::Library => self.library.clone().into_any_element(),
                    Tab::Calendar => self.calendar.clone().into_any_element(),
                    Tab::Activity => self.activity.clone().into_any_element(),
                    Tab::Downloads => self.downloads.clone().into_any_element(),
                    Tab::Extensions => self.extensions.clone().into_any_element(),
                    Tab::Settings => self.settings.clone().into_any_element(),
                };
                (page, false)
            }
        }
    }

    fn place(&self, (tab, label, name): Place, cx: &App) -> Stateful<Div> {
        let colors = palette(cx);
        let on = self.tab == tab;
        pressable(div().id(label), label, cx)
            .aria_selected(on)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(13.))
            .h(px(42.))
            .px(px(10.))
            .overflow_hidden()
            .rounded(px(12.))
            .text_size(px(14.))
            .whitespace_nowrap()
            .font_weight(if on { FontWeight::BOLD } else { FontWeight::MEDIUM })
            .text_color(if on { colors.text } else { colors.muted })
            .when(!on, |el| el.hover(|s| s.bg(colors.text.opacity(0.05)).text_color(colors.text)))
            .active(|s| s.opacity(0.7))
            .child(icon(name, 18., if on { colors.accent } else { colors.muted }))
            .child(label)
            .when(self.folded, |el| el.tooltip(move |_, cx| cx.new(|_| Tip(label)).into()))
            .on_click(move |_, window, cx| go(Route::Tab(tab), window, cx))
    }

    fn sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let safe = window.insets().safe_area;
        let folded = self.folded;
        let search = pressable(div().id("search"), "Search", cx)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(42.))
            .px(px(10.))
            .overflow_hidden()
            .rounded(px(12.))
            .bg(colors.raised)
            .hover(|s| s.bg(colors.line))
            .text_size(px(14.))
            .text_color(colors.muted)
            .child(icon("search", 18., colors.muted))
            .child(div().flex_1().child("Search"))
            .child(
                div()
                    .px(px(7.))
                    .rounded(px(6.))
                    .bg(colors.line)
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .whitespace_nowrap()
                    .child(if cfg!(target_os = "macos") { "⌘F" } else { "Ctrl F" }),
            )
            .on_click(|_, window, cx| search(window, cx));
        let toggle = |label: &'static str| {
            icon_button("fold", "panel-left", label, cx)
                .size(px(38.))
                .occlude()
                .on_click(cx.listener(|root, _, _, cx| root.fold(cx)))
        };
        // The mark behind the place one is on slides to the next.
        let groups: [&[Place]; 3] = [&TABS, &KEEPING, &RUNNING];
        let mut top = 0.;
        let mut at = None;
        for group in groups {
            for place in group {
                if place.0 == self.tab {
                    at = Some(top);
                }
                top += PLACE;
            }
            top += GROUP;
        }
        let mark = at.map(|at| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .h(px(42.))
                .rounded(px(12.))
                .bg(colors.accent.opacity(0.13))
                .child(div().absolute().left_0().top(px(12.)).w(px(3.)).h(px(18.)).rounded_full().bg(colors.accent))
                .with_spring("mark", SpringAnimation::new(SNAPPY).to(at), |el, at| el.top(px(at)))
        });
        let places = div().relative().flex().flex_col().gap(px(GROUP)).children(mark).children(groups.map(|group| {
            div()
                .flex()
                .flex_col()
                .gap(px(PLACE - 42.))
                // The space after the last place of a group is part of the group.
                .pb(px(PLACE - 42.))
                .children(group.iter().map(|place| self.place(*place, cx)))
        }));
        let name = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(62.))
            .pl(px(8.))
            .overflow_hidden()
            .child(icon("komado", 26., colors.accent))
            .child(
                div()
                    .flex_1()
                    .pl(px(11.))
                    .font_family(DISPLAY)
                    .text_size(px(18.))
                    .whitespace_nowrap()
                    .text_color(colors.text)
                    .child("Komado"),
            )
            .when(!folded, |el| el.child(toggle("Fold the sidebar")));
        let name = if has_titlebar(window) { handle(name) } else { name };
        div()
            .id("sidebar")
            .flex_none()
            .h_full()
            .pt(safe.top + px(4.))
            .px(px(12.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .overflow_x_hidden()
            .overflow_y_scroll()
            .bg(colors.surface)
            .border_r_1()
            .border_color(colors.line)
            .child(name)
            .when(folded, |el| el.child(div().pb(px(6.)).pl(px(2.)).child(toggle("Unfold the sidebar"))))
            .child(search)
            .child(div().flex_none().h(px(18.)))
            .child(places)
            .with_spring("folding", SpringAnimation::new(SNAPPY).to(if folded { 0f32 } else { 1. }), |el, t| {
                el.w(RAIL + (SIDEBAR - RAIL) * t.clamp(0., 1.))
            })
    }

    /// The window's own buttons, and a strip to move it by.
    fn titlebar(&self, immersive: bool, narrow: bool, window: &Window, cx: &App) -> impl IntoElement {
        let colors = palette(cx);
        let beside = match (immersive || narrow, self.folded) {
            (true, _) => px(0.),
            (_, true) => RAIL,
            (_, false) => SIDEBAR,
        };
        let control = |label: &'static str, name: &'static str, area: WindowControlArea, act: fn(&mut Window)| {
            let closes = matches!(area, WindowControlArea::Close);
            div()
                .id(label)
                .role(Role::Button)
                .aria_label(label)
                .flex()
                .items_center()
                .justify_center()
                .w(px(46.))
                .h_full()
                .occlude()
                .window_control_area(area)
                .hover(move |s| s.bg(if closes { VERMILION } else { colors.text.opacity(0.12) }))
                .child(icon(name, 15., colors.text))
                // Windows presses its own.
                .when(cfg!(not(target_os = "windows")), |el| el.on_click(move |_, window, _| act(window)))
        };
        let grow = if window.is_maximized() { "Restore" } else { "Maximise" };
        div()
            .id("titlebar")
            .absolute()
            .top_0()
            .left(beside)
            .right_0()
            .h(TITLEBAR)
            .flex()
            // Over a page or a video they wait for the pointer.
            .when(immersive, |el| el.opacity(0.).hover(|s| s.opacity(1.)))
            .child(scrim(180., colors.bg, 0.8))
            .child(handle(div().relative().flex_1().h_full()))
            .child(control("Minimise", "minus", WindowControlArea::Min, |window| window.minimize_window()))
            .child(control(grow, "square", WindowControlArea::Max, |window| window.zoom_window()))
            .child(control("Close", "x", WindowControlArea::Close, |window| window.remove_window()))
    }

    /// The floating bar of a phone. The tab one is on is wider, and says its name.
    fn bar(&self, window: &Window, cx: &App) -> impl IntoElement {
        const HEIGHT: Pixels = px(62.);
        const NAMED: Pixels = px(116.);
        const SEARCH: Tab = Tab::Browse;
        let colors = palette(cx);
        let safe = window.insets().safe_area;
        // What is left of the narrowest phones for the other tabs, and no more than fingers need.
        let room = window.viewport_size().width - safe.left - safe.right - NAMED - HEIGHT - px(48.);
        let bare = (room / (TABS.len() - 1) as f32).clamp(px(40.), px(58.));
        let float = |el: Div| {
            el.h(HEIGHT)
                .rounded_full()
                .bg(colors.surface)
                .border_1()
                .border_color(colors.line)
                .shadow(vec![BoxShadow::new(px(0.), px(8.), colors.shadow).blur_radius(px(28.))])
        };
        let tabs = TABS.iter().enumerate().map(|(ix, place)| {
            let (tab, label, name) = *place;
            let on = self.tab == tab;
            let accent = colors.accent;
            pressable(div().id(label), label, cx)
                .aria_selected(on)
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .h_full()
                .overflow_hidden()
                .rounded_full()
                .active(|s| s.opacity(0.8))
                .text_size(px(14.))
                .font_weight(FontWeight::BOLD)
                .text_color(colors.on_accent)
                .child(icon(name, 21., if on { colors.on_accent } else { colors.muted }))
                .when(on, |el| el.child(label))
                .on_click(move |_, window, cx| go(Route::Tab(tab), window, cx))
                .with_spring(("tab", ix), SpringAnimation::new(SNAPPY).to(if on { 1f32 } else { 0. }), move |el, t| {
                    let t = t.clamp(0., 1.);
                    el.w(bare + (NAMED - bare) * t).bg(accent.opacity(t))
                })
        });
        let searching = self.tab == SEARCH;
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            // Pages scroll underneath, and a press here is not for them.
            .block_mouse_except_scroll()
            .pt(px(34.))
            .pb(safe.bottom.max(px(6.)) + px(8.))
            .child(scrim(0., colors.bg, 0.94))
            .child(
                div()
                    .relative()
                    .flex()
                    .justify_center()
                    .gap(px(9.))
                    .child(float(div().flex().p(px(5.)).children(tabs)))
                    .child(
                        float(div().relative().w(HEIGHT).p(px(5.))).child(
                            pressable(div().id("search"), "Search", cx)
                                .aria_selected(searching)
                                .flex()
                                .items_center()
                                .justify_center()
                                .size_full()
                                .rounded_full()
                                .active(|s| s.opacity(0.8))
                                .when(searching, |el| el.bg(colors.accent))
                                .child(icon("search", 22., if searching { colors.on_accent } else { colors.text }))
                                .on_click(|_, window, cx| go(Route::Tab(SEARCH), window, cx)),
                        ),
                    ),
            )
    }
}

/// What is behind a page that has no artwork of its own.
fn wallpaper(word: &'static str, narrow: bool, cx: &App) -> Div {
    let colors = palette(cx);
    let glow = linear_gradient(
        180.,
        linear_color_stop(colors.accent.opacity(0.1), 0.),
        linear_color_stop(colors.accent.opacity(0.), 1.),
    );
    let (size, dots) = if narrow { (92., (220., 170.)) } else { (190., (520., 330.)) };
    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .child(div().absolute().top_0().left_0().right_0().h(px(340.)).bg(glow))
        .child(div().absolute().top_0().right_0().w(px(dots.0)).h(px(dots.1)).child(halftone(
            colors.accent.opacity(0.32),
            if narrow { 10. } else { 13. },
            Dots::Corner,
        )))
        .child(
            div()
                .absolute()
                .top(px(size * 0.16))
                .right(px(size * 0.1))
                .font_family(DISPLAY)
                .text_size(px(size))
                .line_height(relative(1.))
                .whitespace_nowrap()
                // Solid, or the dots behind make it hard to read.
                .text_color(colors.bg.blend(colors.accent.opacity(0.13)))
                .child(word),
        )
}

/// Makes an element move the window.
fn handle(el: Div) -> Div {
    let el = el.window_control_area(WindowControlArea::Drag);
    if cfg!(target_os = "windows") {
        return el;
    }
    el.on_mouse_down(MouseButton::Left, |event, window, _| match event.click_count {
        2 => window.titlebar_double_click(),
        _ => window.start_window_move(),
    })
}

/// Opens the search page, ready to type.
fn search(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| {
        root.go(Route::Tab(Tab::Browse), window, cx);
        root.browse.update(cx, |page, cx| page.focus_search(window, cx));
    });
}

fn first_screen(name: &str, cx: &App) -> Option<Route> {
    Some(Route::Tab(match name {
        "home" => Tab::Home,
        "manga" => Tab::Manga,
        "anime" => Tab::Anime,
        "browse" => Tab::Browse,
        "library" => Tab::Library,
        "calendar" => Tab::Calendar,
        "activity" => Tab::Activity,
        "downloads" => Tab::Downloads,
        "extensions" => Tab::Extensions,
        "settings" => Tab::Settings,
        _ => {
            // A title with progress goes straight to where it was left.
            if let Some(key) = name.strip_prefix("resume:") {
                return Some(Route::Title { work: Core::get(cx).store.work(key).ok()??, resume: true });
            }
            let id: i64 = name.strip_prefix("title:")?.parse().ok()?;
            let key = format!("al:{id}");
            let saved = Core::get(cx).store.work(&key).ok().flatten();
            let work = saved.unwrap_or_else(|| Work::unknown(key, id));
            return Some(Route::Title { work, resume: false });
        }
    }))
}

/// The name of something that only shows its icon.
struct Tip(&'static str);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        div()
            .ml(px(10.))
            .px(px(11.))
            .py(px(6.))
            .rounded(px(9.))
            .bg(colors.raised)
            .border_1()
            .border_color(colors.line)
            .font_family(SANS)
            .text_size(px(13.))
            .text_color(colors.text)
            .child(self.0)
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(seed) = self.page_seed(cx) {
            self.seed = seed;
        }
        let still = cx.reduce_motion();
        // The controls of a video are over its picture.
        #[cfg(not(target_os = "android"))]
        let dark = matches!(self.stack.last(), Some(Page::Player(_)));
        #[cfg(target_os = "android")]
        let dark = false;
        if cx.global_mut::<Theme>().step(self.seed, dark, still) {
            window.request_animation_frame();
        }
        #[cfg(target_os = "android")]
        crate::android::system_bars(crate::theme::is_light(cx));
        let colors = palette(cx);
        let (page, immersive) = self.page();
        let narrow = compact(window);
        let from = self.from;
        let wallpaper =
            self.stack.is_empty().then(|| behind(self.tab)).flatten().map(|word| wallpaper(word, narrow, cx));
        // A field being typed in is worth more than the bar.
        let typing = window.insets().ime.bottom > px(0.);
        div()
            .id("komado")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|root, _: &Back, window, cx| {
                if root.overlay.update(cx, |overlay, cx| overlay.close(window, cx)) {
                    return;
                }
                if !root.pop(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(|_: &Search, window, cx| search(window, cx))
            .on_action(cx.listener(|root, _: &FoldSidebar, _, cx| root.fold(cx)))
            .on_action(cx.listener(|root, _: &ShowKeys, window, cx| {
                root.go(Route::Tab(Tab::Settings), window, cx);
                root.settings.update(cx, |page, cx| page.show_keys(cx));
            }))
            .on_action(cx.listener(|_, _: &NextControl, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &PreviousControl, window, cx| window.focus_prev(cx)))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(colors.bg)
            .text_color(colors.text)
            .text_size(px(15.))
            .font_family(SANS)
            .flex()
            .when(!immersive && !narrow, |el| el.child(self.sidebar(window, cx)))
            .child(div().relative().flex_1().min_w_0().h_full().overflow_hidden().children(wallpaper).child(
                div().relative().size_full().child(page).with_animation(
                    ("visit", self.visit),
                    Animation::new(Duration::from_millis(340)).with_easing(ease_out_quint()),
                    move |el, t| el.opacity(t).left(from.x * (1. - t)).top(from.y * (1. - t)),
                ),
            ))
            .when(!immersive && narrow && !typing, |el| el.child(self.bar(window, cx)))
            .when(has_titlebar(window), |el| el.child(self.titlebar(immersive, narrow, window, cx)))
            .child(self.overlay.clone())
    }
}
