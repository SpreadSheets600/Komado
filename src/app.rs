//! The window: navigation, and the colour the page on screen gives everything.

use crate::anilist::Listing;
use crate::core::Core;
use crate::input::command;
use crate::lock::{self, Lock};
use crate::model::{Entry, Kind, Work};
use crate::opening;
use crate::overlay::Overlay;
#[cfg(not(target_os = "android"))]
use crate::pages::player::Player;
use crate::pages::{
    self, activity::Activity, browse::Browse, calendar::Calendar, downloads::Downloads, extensions::Extensions,
    home::Home, library::Library, novel::Novel, reader::Reader, settings::Settings, title::TitlePage, welcome::Welcome,
};
use crate::pixel::{LARGE, STEP, block, framed, stepped};
use crate::theme::{DISPLAY, Palette, SANS, Theme, VERMILION, palette};
use crate::trackers::Service;
use crate::ui::{FOLDED, SIDEBAR, SNAPPY, TITLEBAR, compact, has_titlebar, icon, icon_button, pressable, scrim};
use crate::waves::{Look, Motion, Waves};
use gpui::{prelude::*, *};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

actions!(komado, [Back, Search, NextControl, PreviousControl, ShowKeys, FoldSidebar, Surprise]);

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
        KeyBinding::new(command!("r"), Surprise, Some(CONTEXT)),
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
        /// Instead of the one reached before.
        page: Option<usize>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Manga,
    Novels,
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
const TABS: [Place; 5] = [
    (Tab::Home, "Home", "house"),
    (Tab::Manga, "Manga", "book-open"),
    (Tab::Novels, "Novels", "file-text"),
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

/// The sidebar while it is hidden. The pointer brings it at the edge of the window.
#[derive(Clone, Copy, PartialEq)]
enum Peek {
    Away,
    Out,
    /// On its way back.
    Leaving,
}

struct Nav {
    root: WeakEntity<Root>,
    #[cfg(not(target_os = "android"))]
    window: AnyWindowHandle,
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

/// Nobody is there: memory is given back, unless a video goes on without them.
pub fn rest(cx: &mut App) {
    #[cfg(not(target_os = "android"))]
    if let Some(root) = cx.global::<Nav>().root.upgrade() {
        let root = root.read(cx);
        if root.small.is_some() || matches!(root.stack.last(), Some(Page::Player(_))) {
            return;
        }
    }
    crate::art::rest(cx);
}

/// The right number was given.
pub fn unlock(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| {
        root.lock = None;
        root.arrive(window, cx);
    });
}

/// What a title is called has changed: its page asks for everything again.
pub fn renew(cx: &mut App) {
    cx.defer(|cx| {
        let Some(root) = cx.global::<Nav>().root.upgrade() else { return };
        root.update(cx, |root, cx| match root.stack.last() {
            Some(Page::Title(page)) => page.update(cx, |page, cx| page.renew(cx)),
            _ => root.refresh(cx),
        });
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

/// A video in a window of its own.
#[cfg(not(target_os = "android"))]
struct Small(Entity<Player>);

#[cfg(not(target_os = "android"))]
impl Render for Small {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        div().size_full().bg(black()).text_color(colors.text).font_family(SANS).child(self.0.clone())
    }
}

/// Moves the video on screen to a small window over all others, and the app back to the page before.
#[cfg(not(target_os = "android"))]
pub fn pop_out(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| {
        let Some(Page::Player(player)) = root.stack.last() else { return };
        let player = player.clone();
        const SIZE: Size<Pixels> = size(px(480.), px(270.));
        let corner = window.display(cx).map_or(point(px(0.), px(0.)), |display| {
            display.bounds().bottom_right() - point(SIZE.width + px(28.), SIZE.height + px(76.))
        });
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(corner, SIZE))),
            titlebar: None,
            kind: WindowKind::PopUp,
            // Video goes on while another window has the keyboard.
            inactive_frame_interval: None,
            app_id: Some("komado".into()),
            ..Default::default()
        };
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        player.update(cx, |player, _| player.small = true);
        let small = cx.open_window(options, move |window, cx| {
            window.focus(&player.read(cx).focus.clone(), cx);
            cx.new(|_| Small(player))
        });
        root.pop(window, cx);
        cx.spawn(async move |root, cx| match small.await {
            Ok(small) => drop(root.update(cx, |root, _| root.small = Some(small.into()))),
            Err(error) => log::error!("opening a small window: {error}"),
        })
        .detach();
    });
}

/// Brings that video back. `small` is its window.
#[cfg(not(target_os = "android"))]
pub fn pop_in(player: Entity<Player>, small: &mut Window, cx: &mut App) {
    small.remove_window();
    cx.defer(move |cx| {
        let nav = cx.global::<Nav>();
        let (main, root) = (nav.window, nav.root.clone());
        player.update(cx, |player, _| player.small = false);
        let shown = main.update(cx, |_, window, cx| {
            window.activate_window();
            root.update(cx, |root, cx| {
                root.small = None;
                root.stack.push(Page::Player(player));
                root.arrive(window, cx);
            })
        });
        if let Err(error) = shown.and_then(|shown| shown) {
            log::warn!("the app's window is gone: {error}");
        }
    });
}

enum Page {
    Welcome(Entity<Welcome>),
    Title(Entity<TitlePage>),
    Reader(Entity<Reader>),
    Novel(Entity<Novel>),
    #[cfg(not(target_os = "android"))]
    Player(Entity<Player>),
}

pub struct Root {
    focus: FocusHandle,
    tab: Tab,
    home: Entity<Home>,
    manga: Entity<Home>,
    novels: Entity<Home>,
    anime: Entity<Home>,
    browse: Entity<Browse>,
    library: Entity<Library>,
    calendar: Entity<Calendar>,
    activity: Entity<Activity>,
    downloads: Entity<Downloads>,
    extensions: Entity<Extensions>,
    settings: Entity<Settings>,
    overlay: Entity<Overlay>,
    waves: Entity<Waves>,
    /// Takes the cat off again. None once it is gone.
    opening: Option<Task<()>>,
    /// The colours the page was last drawn in.
    painted: Option<Palette>,
    stack: Vec<Page>,
    /// Counts page changes, so each one plays its transition.
    visit: usize,
    /// Which way the page on screen came in, in pixels.
    from: Point<Pixels>,
    folded: bool,
    peek: Peek,
    /// Takes the sidebar off once it is out of sight.
    leaving: Task<()>,
    /// Over everything until the right number is given.
    lock: Option<Entity<Lock>>,
    /// When the window was left for another.
    left: Option<Instant>,
    /// The small window a video was moved to.
    #[cfg(not(target_os = "android"))]
    small: Option<AnyWindowHandle>,
    seed: Hsla,
    _subscriptions: [Subscription; 2],
}

impl Root {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let overlay = cx.new(Overlay::new);
        cx.set_global(Nav {
            root: cx.weak_entity(),
            #[cfg(not(target_os = "android"))]
            window: window.window_handle(),
            overlay: overlay.clone(),
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let focus_lost = cx.on_focus_lost(window, |root, window, cx| root.take_focus(window, cx));
        // Coming back to the window: progress may have moved in Android's own player.
        let returned = cx.observe_window_activation(window, |root, window, cx| {
            root.waves.update(cx, |waves, cx| waves.set_active(window.is_window_active(), cx));
            if !window.is_window_active() {
                #[cfg(target_os = "android")]
                if crate::android::is_playing() {
                    return;
                }
                root.left = Some(Instant::now());
                return;
            }
            let away = root.left.take().map(|left| left.elapsed()).unwrap_or_default();
            if root.lock.is_none() && !away.is_zero() && lock::after(&Core::get(cx).store, away) {
                root.lock = Some(cx.new(|cx| Lock::new(window, cx)));
            }
            root.refresh(cx);
        });
        let locked = lock::is_set(&Core::get(cx).store).then(|| cx.new(|cx| Lock::new(window, cx)));
        let mut root = Self {
            focus,
            tab: Tab::Home,
            home: cx.new(|_| Home::new(None)),
            manga: cx.new(|_| Home::new(Some(Kind::Manga))),
            novels: cx.new(|_| Home::new(Some(Kind::Novel))),
            anime: cx.new(|_| Home::new(Some(Kind::Anime))),
            browse: cx.new(|cx| Browse::new(window, cx)),
            library: cx.new(Library::new),
            calendar: cx.new(|_| Calendar::new()),
            activity: cx.new(|_| Activity::new()),
            downloads: cx.new(|_| Downloads::new()),
            extensions: cx.new(|cx| Extensions::new(window, cx)),
            settings: cx.new(Settings::new),
            overlay,
            waves: cx.new(|_| Waves::new()),
            opening: None,
            painted: None,
            stack: Vec::new(),
            visit: 0,
            from: point(px(0.), px(0.)),
            folded: Core::get(cx).flag("look.folded"),
            peek: Peek::Away,
            leaving: Task::ready(()),
            lock: locked,
            left: None,
            #[cfg(not(target_os = "android"))]
            small: None,
            seed: VERMILION,
            _subscriptions: [focus_lost, returned],
        };
        FOLDED.store(root.folded, Ordering::Relaxed);
        root.refresh(cx);
        let asked = std::env::var("KOMADO_OPEN");
        let opens = asked.is_err() && Core::get(cx).store.setting("look.opening").as_deref() != Some("0");
        if (opens || asked.as_deref() == Ok("opening")) && !cx.reduce_motion() {
            root.opening = Some(cx.spawn(async move |root, cx| {
                cx.background_executor().timer(opening::TIME).await;
                root.update(cx, Self::opened).ok();
            }));
        }
        match asked.as_deref() {
            Ok("opening") => {}
            Ok("welcome") => root.welcome(cx),
            Ok(screen) => match first_screen(screen, cx) {
                Some(route) => {
                    go(route, window, cx);
                    root.open_part(screen, window, cx);
                }
                None => log::warn!("KOMADO_OPEN names no screen: {screen}"),
            },
            Err(_) if pages::welcome::is_new(&Core::get(cx)) => root.welcome(cx),
            Err(_) => {
                let start = Core::get(cx).store.setting("look.start").unwrap_or_default();
                if let Some(Route::Tab(tab)) = first_screen(&start, cx) {
                    root.tab = tab;
                    root.refresh(cx);
                }
            }
        }
        root
    }

    /// `settings:watching`, or one of the dialogs.
    fn open_part(&mut self, screen: &str, window: &mut Window, cx: &mut Context<Self>) {
        if screen == "surprise" {
            return pages::surprise::open(window, cx);
        }
        match screen.strip_prefix("settings:") {
            Some("subtitles") => pages::subtitles::edit(window, cx),
            Some("connect") => pages::connect::open(Service::AniList, window, cx),
            Some(part) => self.settings.update(cx, |page, cx| page.show_named(part, window, cx)),
            None => {}
        }
    }

    /// The cat has been seen, or someone is in a hurry.
    fn opened(&mut self, cx: &mut Context<Self>) {
        if self.opening.take().is_some() {
            cx.notify();
        }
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
            Route::Entry { work, entries, ix, page } => match work.kind {
                Kind::Manga => self.stack.push(Page::Reader(cx.new(|cx| Reader::new(work, entries, ix, page, cx)))),
                Kind::Novel => self.stack.push(Page::Novel(cx.new(|cx| Novel::new(work, entries, ix, cx)))),
                #[cfg(not(target_os = "android"))]
                Kind::Anime => {
                    // One video at a time.
                    if let Some(small) = self.small.take() {
                        small.update(cx, |_, window, _| window.remove_window()).ok();
                    }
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
        self.peek = Peek::Away;
        FOLDED.store(self.folded, Ordering::Relaxed);
        if let Err(error) = Core::get(cx).store.set_setting("look.folded", if self.folded { "1" } else { "0" }) {
            log::error!("remembering the sidebar: {error}");
        }
        cx.refresh_windows();
    }

    fn peek(&mut self, out: bool, cx: &mut Context<Self>) {
        self.peek = if out { Peek::Out } else { Peek::Leaving };
        self.leaving = if out {
            Task::ready(())
        } else {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                this.update(cx, |root, cx| {
                    root.peek = Peek::Away;
                    cx.notify();
                })
                .ok();
            })
        };
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.stack.last() {
            Some(Page::Title(page)) => page.update(cx, |page, cx| page.refresh(cx)),
            Some(_) => {}
            None => match self.tab {
                Tab::Home | Tab::Manga | Tab::Novels | Tab::Anime => {
                    self.front().update(cx, |page, cx| page.refresh(cx))
                }
                Tab::Browse => self.browse.update(cx, |page, cx| page.refresh(cx)),
                Tab::Library => self.library.update(cx, |page, cx| page.refresh(cx)),
                Tab::Calendar => self.calendar.update(cx, |page, cx| page.refresh(cx)),
                Tab::Activity => self.activity.update(cx, |page, cx| page.refresh(cx)),
                Tab::Downloads => self.downloads.update(cx, |page, cx| page.refresh(cx)),
                Tab::Extensions => self.extensions.update(cx, |page, cx| page.refresh(cx)),
                Tab::Settings => self.settings.update(cx, |_, cx| cx.notify()),
            },
        }
    }

    fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(lock) = self.lock.clone() {
            return lock.update(cx, |lock, cx| lock.focus(window, cx));
        }
        let focus = match self.stack.last() {
            Some(Page::Reader(page)) => page.read(cx).focus.clone(),
            Some(Page::Novel(page)) => page.read(cx).focus.clone(),
            #[cfg(not(target_os = "android"))]
            Some(Page::Player(page)) => page.read(cx).focus.clone(),
            _ => self.focus.clone(),
        };
        window.focus(&focus, cx);
    }

    /// What is behind the page, unless that is something to read or watch.
    fn waves(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.lock.is_none() && !matches!(self.stack.last(), None | Some(Page::Welcome(_) | Page::Title(_))) {
            self.waves.update(cx, |waves, cx| waves.set(None, cx));
            return None;
        }
        let motion = cx.global::<Theme>().waves;
        let look = motion.map(|motion| Look {
            colors: palette(cx),
            wide: if compact(window) { 560. } else { 1120. },
            motion: if cx.reduce_motion() { Motion::Still } else { motion },
        });
        self.waves.update(cx, |waves, cx| waves.set(look, cx));
        Some(div().absolute().inset_0().child(self.waves.clone()))
    }

    /// The page of shelves for this tab.
    fn front(&self) -> Entity<Home> {
        match self.tab {
            Tab::Manga => self.manga.clone(),
            Tab::Novels => self.novels.clone(),
            Tab::Anime => self.anime.clone(),
            _ => self.home.clone(),
        }
    }

    /// The colour the page on screen wants, if it has one.
    fn page_seed(&self, cx: &App) -> Option<Hsla> {
        match self.stack.last() {
            Some(Page::Title(page)) => page.read(cx).seed(),
            Some(_) => None,
            None if matches!(self.tab, Tab::Home | Tab::Manga | Tab::Novels | Tab::Anime) => {
                self.front().read(cx).seed()
            }
            None => None,
        }
    }

    /// The page on screen, and whether it has the window for itself. One to `keep` is only drawn again
    /// when it has changed itself, however much moves around it.
    fn page(&self, keep: bool) -> (AnyElement, bool) {
        fn shown<P: Render>(page: &Entity<P>, keep: bool) -> AnyElement {
            let page = page.clone();
            if keep {
                page.cached(StyleRefinement::default().size_full()).into_any_element()
            } else {
                page.into_any_element()
            }
        }
        match self.stack.last() {
            Some(Page::Welcome(page)) => (shown(page, keep), true),
            Some(Page::Title(page)) => (shown(page, keep), false),
            Some(Page::Reader(page)) => (page.clone().into_any_element(), true),
            Some(Page::Novel(page)) => (page.clone().into_any_element(), true),
            #[cfg(not(target_os = "android"))]
            Some(Page::Player(page)) => (page.clone().into_any_element(), true),
            None => {
                let page = match self.tab {
                    Tab::Home | Tab::Manga | Tab::Novels | Tab::Anime => shown(&self.front(), keep),
                    Tab::Browse => shown(&self.browse, keep),
                    Tab::Library => shown(&self.library, keep),
                    Tab::Calendar => shown(&self.calendar, keep),
                    Tab::Activity => shown(&self.activity, keep),
                    Tab::Downloads => shown(&self.downloads, keep),
                    Tab::Extensions => shown(&self.extensions, keep),
                    Tab::Settings => shown(&self.settings, keep),
                };
                (page, false)
            }
        }
    }

    fn place(&self, (tab, label, name): Place, cx: &App) -> Stateful<Div> {
        Self::row(label, name, self.tab == tab, cx).on_click(move |_, window, cx| go(Route::Tab(tab), window, cx))
    }

    /// A line of the sidebar.
    fn row(label: &'static str, name: &'static str, on: bool, cx: &App) -> Stateful<Div> {
        let colors = palette(cx);
        let over = if on { transparent_black() } else { colors.text.opacity(0.06) };
        stepped(pressable(div().id(label), label, cx), transparent_black(), over)
            .aria_selected(on)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(42.))
            .px(px(10.))
            .text_size(px(14.))
            .whitespace_nowrap()
            .font_weight(if on { FontWeight::BOLD } else { FontWeight::MEDIUM })
            .text_color(if on { colors.text } else { colors.muted })
            .hover(|s| s.text_color(colors.text))
            .active(|s| s.opacity(0.7))
            .child(icon(name, 24., if on { colors.accent } else { colors.muted }))
            .child(label)
    }

    fn sidebar(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let safe = window.insets().safe_area;
        let search = stepped(pressable(div().id("search"), "Search", cx), colors.raised, colors.text.opacity(0.06))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(42.))
            .px(px(10.))
            .text_size(px(14.))
            .text_color(colors.muted)
            .child(icon("search", 24., colors.muted))
            .child(div().flex_1().child("Search"))
            .child(
                div()
                    .px(px(8.))
                    .bg(colors.line)
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .whitespace_nowrap()
                    .child(if cfg!(target_os = "macos") { "⌘F" } else { "Ctrl F" }),
            )
            .on_click(|_, window, cx| search(window, cx));
        let label = if self.folded { "Keep the sidebar" } else { "Hide the sidebar" };
        let toggle = icon_button("fold", "panel-left", label, cx)
            .size(px(38.))
            .flex_none()
            .on_click(cx.listener(|root, _, _, cx| root.fold(cx)));
        // The mark behind the place one is on slides to the next.
        let groups: [&[Place]; 3] = [&TABS, &KEEPING, &RUNNING];
        let mut top = 0.;
        let mut at = None;
        for (ix, group) in groups.iter().enumerate() {
            for place in *group {
                if place.0 == self.tab {
                    at = Some(top);
                }
                top += PLACE;
            }
            // After the first comes a title at random.
            top += GROUP + if ix == 0 { PLACE } else { 0. };
        }
        let mark = at.map(|at| {
            let ground = block(colors.accent.opacity(0.16), STEP);
            div().absolute().left_0().right_0().h(px(42.)).child(ground).with_spring(
                "mark",
                SpringAnimation::new(SNAPPY).to(at),
                |el, at| el.top(px(at)),
            )
        });
        let places = div().relative().flex().flex_col().gap(px(GROUP)).children(mark).children(
            groups.into_iter().enumerate().map(|(ix, group)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(PLACE - 42.))
                    // The space after the last place of a group is part of the group.
                    .pb(px(PLACE - 42.))
                    .children(group.iter().map(|place| self.place(*place, cx)))
                    .when(ix == 0, |el| {
                        el.child(
                            Self::row("Surprise me", "dice", false, cx)
                                .on_click(|_, window, cx| pages::surprise::open(window, cx)),
                        )
                    })
            }),
        );
        let name =
            div().flex().flex_1().items_center().h_full().child(icon("komado", 24., colors.accent).ml(px(9.))).child(
                div()
                    .flex_1()
                    .pl(px(12.))
                    .font_family(DISPLAY)
                    .text_size(px(30.))
                    .line_height(px(30.))
                    .whitespace_nowrap()
                    .text_color(colors.text)
                    .child("Komado"),
            );
        let name = if has_titlebar(window) { handle(name) } else { name };
        // The button is beside what moves the window, not in it. Were it to block the pointer instead, the
        // sidebar would think the pointer has left it, and go.
        let name = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(62.))
            // Over the icons of the places below.
            .pl(px(5.))
            .child(toggle)
            .child(name);
        div()
            .id("sidebar")
            .flex_none()
            .w(SIDEBAR)
            .h_full()
            .pt(safe.top + px(4.))
            .px(px(12.))
            .pb(px(16.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .bg(colors.surface)
            .border_r_1()
            .border_color(colors.line)
            .child(name)
            .child(search)
            .child(div().flex_none().h(px(18.)))
            .child(places)
    }

    /// The edge of the window while the sidebar is hidden, which slides it over the page.
    fn edge(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let out = self.peek == Peek::Out;
        let sidebar = (self.peek != Peek::Away).then(|| {
            let shadow = BoxShadow::new(px(8.), px(0.), colors.shadow).blur_radius(px(32.));
            let sidebar = self.sidebar(window, cx).shadow(vec![shadow]);
            div().absolute().top_0().h_full().child(sidebar).with_spring(
                "peek",
                SpringAnimation::new(SNAPPY).to(if out { 1f32 } else { 0. }).from(0.),
                |el, t| el.left((SIDEBAR + px(40.)) * (t.min(1.) - 1.)),
            )
        });
        // What says that something is there.
        let grip = div().absolute().left(px(3.)).top(relative(0.5)).mt(px(-13.)).flex().flex_col().gap(px(4.));
        let grip = grip.children((0..3).map(|_| div().size(px(4.)).bg(colors.text.opacity(0.3))));
        div()
            .id("edge")
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(if out { SIDEBAR + px(28.) } else { px(20.) })
            .child(grip)
            // Not the sidebar itself: the pointer would leave the edge for it.
            .occlude()
            .children(sidebar)
            // A finger has no way to be over it.
            .when(self.peek == Peek::Away, |el| el.on_click(cx.listener(|root, _, _, cx| root.fold(cx))))
            .on_hover(cx.listener(|root, over, _, cx| root.peek(*over, cx)))
    }

    /// The window's own buttons, and a strip to move it by.
    fn titlebar(&self, immersive: bool, narrow: bool, window: &Window, cx: &App) -> impl IntoElement {
        let colors = palette(cx);
        let beside = if immersive || narrow || self.folded { px(0.) } else { SIDEBAR };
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
                .child(icon(name, 24., colors.text))
                // Windows presses its own.
                .when(cfg!(not(target_os = "windows")), |el| el.on_click(move |_, window, _| act(window)))
        };
        let hides = immersive && !matches!(self.stack.last(), Some(Page::Welcome(_)));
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
            .when(hides, |el| el.opacity(0.).hover(|s| s.opacity(1.)))
            .child(scrim(180., colors.bg, 0.8))
            .child(handle(div().relative().flex_1().h_full()))
            .child(control("Minimise", "minus", WindowControlArea::Min, |window| window.minimize_window()))
            .child(control(grow, "square", WindowControlArea::Max, |window| window.zoom_window()))
            .child(control("Close", "x", WindowControlArea::Close, |window| window.remove_window()))
    }

    /// The floating bar of a phone. The tab one is on is wider, and says its name.
    fn bar(&self, window: &Window, cx: &App) -> impl IntoElement {
        const HEIGHT: Pixels = px(62.);
        const NAMED: Pixels = px(108.);
        const SEARCH: Tab = Tab::Browse;
        let colors = palette(cx);
        let safe = window.insets().safe_area;
        // What is left of the narrowest phones for the other tabs, and no more than fingers need.
        let room = window.viewport_size().width - safe.left - safe.right - NAMED - HEIGHT - px(48.);
        let bare = (room / (TABS.len() - 1) as f32).clamp(px(35.), px(58.));
        let float = |el: Div| {
            el.relative()
                .h(HEIGHT)
                .shadow(vec![BoxShadow::new(px(0.), px(8.), colors.shadow).blur_radius(px(28.))])
                .child(framed(colors.surface, colors.line, LARGE))
        };
        let tabs = TABS.iter().enumerate().map(|(ix, place)| {
            let (tab, label, name) = *place;
            let on = self.tab == tab;
            let ground = if on { colors.accent } else { transparent_black() };
            stepped(pressable(div().id(label), label, cx), ground, transparent_black())
                .aria_selected(on)
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .h_full()
                .active(|s| s.opacity(0.8))
                .text_size(px(14.))
                .font_weight(FontWeight::BOLD)
                .text_color(colors.on_accent)
                .child(icon(name, 24., if on { colors.on_accent } else { colors.muted }))
                .when(on, |el| el.child(label))
                .on_click(move |_, window, cx| go(Route::Tab(tab), window, cx))
                .with_spring(("tab", ix), SpringAnimation::new(SNAPPY).to(if on { 1f32 } else { 0. }), move |el, t| {
                    let t = t.clamp(0., 1.);
                    el.w(bare + (NAMED - bare) * t)
                })
        });
        let searching = self.tab == SEARCH;
        let search = pressable(div().id("search"), "Search", cx);
        let search = stepped(search, if searching { colors.accent } else { transparent_black() }, transparent_black());
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            // Pages scroll underneath, and a press here is not for them.
            .block_mouse_except_scroll()
            .pt(px(32.))
            .pb(safe.bottom.max(px(6.)) + px(8.))
            .child(scrim(0., colors.bg, 0.94))
            .child(
                div()
                    .relative()
                    .flex()
                    .justify_center()
                    .gap(px(8.))
                    // What it stands on first: elements are drawn in this order.
                    .child(float(div().flex().p(px(4.))).children(tabs))
                    .child(
                        float(div().w(HEIGHT).p(px(4.))).child(
                            search
                                .aria_selected(searching)
                                .flex()
                                .items_center()
                                .justify_center()
                                .size_full()
                                .active(|s| s.opacity(0.8))
                                .child(icon("search", 24., if searching { colors.on_accent } else { colors.text }))
                                .on_click(|_, window, cx| go(Route::Tab(SEARCH), window, cx)),
                        ),
                    ),
            )
    }
}

/// Makes an element move the window.
pub fn handle(el: Div) -> Div {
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
        "home" | "surprise" => Tab::Home,
        "manga" => Tab::Manga,
        "novels" => Tab::Novels,
        "anime" => Tab::Anime,
        "browse" => Tab::Browse,
        "library" => Tab::Library,
        "calendar" => Tab::Calendar,
        "activity" => Tab::Activity,
        "downloads" => Tab::Downloads,
        "extensions" => Tab::Extensions,
        screen if screen == "settings" || screen.starts_with("settings:") => Tab::Settings,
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
        let waves = self.waves(window, cx);
        let opening = self.opening.is_some().then(|| {
            div()
                .id("opening")
                .absolute()
                .inset_0()
                .occlude()
                .child(opening::opening(colors))
                .on_mouse_down(MouseButton::Left, cx.listener(|root, _, _, cx| root.opened(cx)))
        });
        if let Some(lock) = self.lock.clone() {
            let bar = has_titlebar(window).then(|| self.titlebar(false, true, window, cx));
            // Without the app's keys: none of them may lead past it.
            return div()
                .id("locked")
                .size_full()
                .bg(colors.bg)
                .text_color(colors.text)
                .text_size(px(15.))
                .font_family(SANS)
                .children(waves)
                .child(div().relative().size_full().child(lock))
                .children(opening)
                .children(bar);
        }
        let (page, immersive) = self.page(self.painted == Some(colors));
        self.painted = Some(colors);
        let narrow = compact(window);
        let from = self.from;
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
                let choosing = match root.stack.last() {
                    Some(Page::Title(page)) => page.update(cx, |page, cx| page.stop_choosing(cx)),
                    None if root.tab == Tab::Library => root.library.update(cx, |page, cx| page.stop_choosing(cx)),
                    _ => false,
                };
                if choosing {
                    return;
                }
                if !root.pop(window, cx) {
                    cx.propagate();
                }
            }))
            .capture_key_down(cx.listener(|root, _, _, cx| root.opened(cx)))
            .on_action(|_: &Search, window, cx| search(window, cx))
            .on_action(cx.listener(|root, _: &FoldSidebar, _, cx| root.fold(cx)))
            .on_action(cx.listener(|root, _: &Surprise, window, cx| {
                // Not over something being read or watched.
                if matches!(root.stack.last(), None | Some(Page::Title(_))) {
                    pages::surprise::open(window, cx);
                }
            }))
            .on_action(cx.listener(|root, _: &ShowKeys, window, cx| {
                root.go(Route::Tab(Tab::Settings), window, cx);
                root.settings.update(cx, |page, cx| page.show_named("about", window, cx));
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
            .when(!immersive && !narrow && !self.folded, |el| el.child(self.sidebar(window, cx)))
            .child(div().relative().flex_1().min_w_0().h_full().overflow_hidden().children(waves).child(
                div().relative().size_full().child(page).with_animation(
                    ("visit", self.visit),
                    Animation::new(Duration::from_millis(340)).with_easing(ease_out_quint()),
                    move |el, t| el.opacity(t).left(from.x * (1. - t)).top(from.y * (1. - t)),
                ),
            ))
            .when(!immersive && narrow && !typing, |el| el.child(self.bar(window, cx)))
            .when(has_titlebar(window), |el| el.child(self.titlebar(immersive, narrow, window, cx)))
            .when(!immersive && !narrow && self.folded, |el| el.child(self.edge(window, cx)))
            .child(self.overlay.clone())
            .children(opening)
    }
}
