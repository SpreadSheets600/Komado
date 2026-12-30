mod chrome;
#[cfg(not(target_os = "android"))]
mod small;

pub use chrome::handle;
#[cfg(not(target_os = "android"))]
pub use small::{pop_in, pop_out};

use crate::core::Core;
use crate::input::field::command;
use crate::input::steer::{self, Area, Way};
use crate::library::model::{Entry, Kind, Work};
use crate::lists::anilist::Listing;
use crate::lists::trackers::Service;
use crate::look::opening;
use crate::look::overlay::Overlay;
use crate::look::pixel::{LARGE, STEP, block, framed, stepped};
use crate::look::theme::{DISPLAY, Palette, SANS, Theme, VERMILION, palette};
use crate::look::ui::{
    FOLDED, SIDEBAR, SNAPPY, STRIPS, TITLEBAR, compact, has_titlebar, icon, icon_button, pressable, scrim,
};
use crate::look::waves::{Look, Motion, Waves};
#[cfg(not(target_os = "android"))]
use crate::pages::player::Player;
use crate::pages::{
    self, activity::Activity, browse::Browse, calendar::Calendar, downloads::Downloads, extensions::Extensions,
    home::Home, library::Library, novel::Novel, reader::Reader, settings::Settings, title::TitlePage, welcome::Welcome,
};
use crate::party;
use crate::read::aloud;
use crate::sources::setup;
use crate::system::lock::{self, Lock};
use gpui::{prelude::*, *};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

actions!(komado, [Back, Search, NextControl, PreviousControl, ShowKeys, FoldSidebar, Surprise, Undo]);

const CONTEXT: &str = "Komado";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Back, Some(CONTEXT)),
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousControl, Some(CONTEXT)),
        KeyBinding::new("/", Search, Some("Komado && !TextField")),
        KeyBinding::new("?", ShowKeys, Some("Komado && !TextField")),
        KeyBinding::new(command!("f"), Search, Some(CONTEXT)),
        KeyBinding::new(command!("b"), FoldSidebar, Some(CONTEXT)),
        KeyBinding::new(command!("r"), Surprise, Some(CONTEXT)),
        KeyBinding::new(command!("z"), Undo, Some("Komado && !TextField")),
    ]);
}

#[derive(Clone)]
pub enum Route {
    Tab(Tab),
    Listing(&'static Listing),
    Title { work: Work, resume: bool },
    Entry { work: Work, entries: Arc<Vec<Entry>>, ix: usize, page: Option<usize> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Manga,
    Novels,
    Anime,
    Library,
    Calendar,
    Activity,
    Downloads,
    Browse,
    Extensions,
    Settings,
}

type Place = (Tab, &'static str, &'static str);

const TABS: [Place; 5] = [
    (Tab::Home, "Home", "house"),
    (Tab::Manga, "Manga", "book-open"),
    (Tab::Novels, "Novels", "file-text"),
    (Tab::Anime, "Anime", "tv"),
    (Tab::Library, "Library", "library"),
];

const KEEPING: [Place; 3] = [
    (Tab::Calendar, "Calendar", "calendar"),
    (Tab::Activity, "Activity", "history"),
    (Tab::Downloads, "Downloads", "download"),
];

const RUNNING: [Place; 2] = [(Tab::Extensions, "Extensions", "puzzle"), (Tab::Settings, "Settings", "settings")];
const PLACE: f32 = 45.;
const GROUP: f32 = 22.;

#[derive(Clone, Copy, PartialEq)]
enum Peek {
    Away,
    Out,
    Leaving,
}

struct Nav {
    root: WeakEntity<Root>,
    window: AnyWindowHandle,
    overlay: Entity<Overlay>,
}

impl Global for Nav {}

fn with_root(window: &Window, cx: &mut App, f: impl FnOnce(&mut Root, &mut Window, &mut Context<Root>) + 'static) {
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

pub fn with_overlay_later(cx: &mut App, f: impl FnOnce(&mut Overlay, &mut Context<Overlay>) + 'static) {
    cx.defer(move |cx| {
        let overlay = cx.global::<Nav>().overlay.clone();
        overlay.update(cx, f);
    });
}

pub fn refocus(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| root.take_focus(window, cx));
}

pub fn refresh(cx: &mut App) {
    cx.defer(|cx| {
        if let Some(root) = cx.global::<Nav>().root.upgrade() {
            root.update(cx, |root, cx| root.refresh(cx));
        }
    });
}

pub fn downloading(cx: &mut App) {
    let Some(root) = cx.global::<Nav>().root.upgrade() else { return };
    root.update(cx, |root, cx| {
        if matches!(root.stack.last(), Some(Page::Title(_))) || root.stack.is_empty() && root.tab == Tab::Downloads {
            root.refresh(cx);
        }
    });
}

pub fn heard(cx: &mut App) {
    if let Some(root) = cx.global::<Nav>().root.upgrade() {
        root.update(cx, |root, cx| {
            match root.stack.last() {
                Some(Page::Novel(page)) => page.update(cx, |page, cx| page.heard(cx)),
                Some(Page::Reader(page)) => page.update(cx, |page, cx| page.heard(cx)),
                _ => {}
            }
            cx.notify();
        });
    }
}

pub fn reading(cx: &App) -> Option<(Work, Entry)> {
    let root = cx.try_global::<Nav>()?.root.upgrade()?;
    match root.read(cx).stack.last()? {
        Page::Reader(page) => Some((page.read(cx).work.clone(), page.read(cx).entry().clone())),
        Page::Novel(page) => Some((page.read(cx).work.clone(), page.read(cx).entry().clone())),
        _ => None,
    }
}

pub fn read_along(cx: &mut App) {
    let main = cx.global::<Nav>().window;
    let shown = main.update(cx, |_, window, cx| with_root(window, cx, Root::read_along));
    if let Err(error) = shown {
        log::warn!("the app's window is gone: {error}");
    }
}

pub fn stop_reading(cx: &mut App) {
    cx.defer(|cx| {
        let Some(root) = cx.global::<Nav>().root.upgrade() else { return };
        let reads = |page: &Page| matches!(page, Page::Reader(_) | Page::Novel(_));
        if !root.read(cx).stack.iter().any(reads)
            && let Some(party) = party::get()
        {
            party.close_book();
        }
    });
}

pub fn watch(cx: &mut App) {
    #[cfg(target_os = "android")]
    crate::system::android::watch(Core::get(cx));
    #[cfg(not(target_os = "android"))]
    {
        let main = cx.global::<Nav>().window;
        let shown = main.update(cx, |_, window, cx| {
            with_root(window, cx, |root, window, cx| {
                if root.small.is_some() || root.is_watching(cx) {
                    return;
                }
                let player = cx.new(|cx| Player::guest(window, cx));
                root.stack.push(Page::Player(player));
                root.arrive(window, cx);
            });
        });
        if let Err(error) = shown {
            log::warn!("the app's window is gone: {error}");
        }
    }
}

#[cfg(not(target_os = "android"))]
pub fn stop_watching(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| {
        if let Some(small) = root.small.take() {
            small.update(cx, |_, window, _| window.remove_window()).ok();
        } else if root.is_watching(cx) {
            root.pop(window, cx);
        }
    });
}

fn follow_link(link: &str, window: &Window, cx: &mut App) {
    if let Some(found) = setup::find(link) {
        pages::setup::open(found, window, cx);
    } else if let Some(code) = party::read_code(link) {
        pages::together::open(Some(code), window, cx);
    }
}

#[cfg(not(target_os = "android"))]
pub fn follow_links(cx: &mut App) {
    let Some(nav) = cx.try_global::<Nav>() else { return };
    let main = nav.window;
    if nav.root.upgrade().is_none_or(|root| root.read(cx).lock.is_some()) {
        return;
    }
    let Some(link) = crate::system::links::take(&Core::get(cx).data) else { return };
    let shown = main.update(cx, |_, window, cx| {
        window.activate_window();
        follow_link(&link, window, cx);
    });
    if let Err(error) = shown {
        log::warn!("the app's window is gone: {error}");
    }
}

#[cfg(windows)]
pub fn native(cx: &mut App) -> Option<*mut std::ffi::c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let main = cx.global::<Nav>().window;
    main.update(cx, |_, window, _| match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut std::ffi::c_void),
        _ => None,
    })
    .ok()?
}

pub fn rest(cx: &mut App) {
    #[cfg(not(target_os = "android"))]
    if let Some(root) = cx.global::<Nav>().root.upgrade() {
        let root = root.read(cx);
        if root.small.is_some() || matches!(root.stack.last(), Some(Page::Player(_))) {
            return;
        }
    }
    crate::look::art::rest(cx);
}

pub fn unlock(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| {
        root.lock = None;
        root.arrive(window, cx);
    });
}

pub fn renew(cx: &mut App) {
    cx.defer(|cx| {
        let Some(root) = cx.global::<Nav>().root.upgrade() else { return };
        root.update(cx, |root, cx| match root.stack.last() {
            Some(Page::Title(page)) => page.update(cx, |page, cx| page.renew(cx)),
            _ => root.refresh(cx),
        });
    });
}

pub fn is_in_use(cx: &App) -> bool {
    let reads = cx.global::<Nav>().root.upgrade().is_some_and(|root| root.read(cx).shows_an_entry());
    reads || aloud::is_on() || party::get().is_some()
}

pub fn go(route: Route, window: &Window, cx: &mut App) {
    with_root(window, cx, move |root, window, cx| root.go(route, window, cx));
}

pub fn open_settings(part: &'static str, window: &Window, cx: &mut App) {
    with_root(window, cx, move |root, window, cx| {
        root.go(Route::Tab(Tab::Settings), window, cx);
        root.settings.update(cx, |page, cx| page.show_named(part, window, cx));
    });
}

pub fn back(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| {
        root.pop(window, cx);
    });
}

pub fn swap(route: Route, window: &Window, cx: &mut App) {
    with_root(window, cx, move |root, window, cx| {
        root.stack.pop();
        root.go(route, window, cx);
    });
}

pub fn leave_controls(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| {
        if root.shows_an_entry() {
            root.take_focus(window, cx);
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
    opening: Option<Task<()>>,
    painted: Option<Palette>,
    stack: Vec<Page>,
    visit: usize,
    filled: bool,
    from: Point<Pixels>,
    folded: bool,
    peek: Peek,
    leaving: Task<()>,
    lock: Option<Entity<Lock>>,
    left: Option<Instant>,
    #[cfg(not(target_os = "android"))]
    small: Option<AnyWindowHandle>,
    seed: Hsla,
    _subscriptions: [Subscription; 2],
}

impl Root {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let overlay = cx.new(Overlay::new);
        cx.set_global(Nav { root: cx.weak_entity(), window: window.window_handle(), overlay: overlay.clone() });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let focus_lost = cx.on_focus_lost(window, |root, window, cx| root.take_focus(window, cx));
        let returned = cx.observe_window_activation(window, |root, window, cx| {
            root.waves.update(cx, |waves, cx| waves.set_active(window.is_window_active(), cx));
            if !window.is_window_active() {
                #[cfg(target_os = "android")]
                if crate::system::android::is_playing() {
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
            #[cfg(target_os = "android")]
            root.open_party(window, cx);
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
            filled: false,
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
        root.open_party(window, cx);
        root
    }

    #[cfg(not(target_os = "android"))]
    fn is_watching(&self, cx: &App) -> bool {
        matches!(self.stack.last(), Some(Page::Player(player)) if player.read(cx).is_guest())
    }

    fn open_party(&self, window: &Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        if let Some(link) = crate::system::android::link() {
            follow_link(&link, window, cx);
        }
        #[cfg(not(target_os = "android"))]
        if let Ok(asked) = std::env::var("KOMADO_PARTY") {
            match asked.split_once(':') {
                Some(("start", code)) => pages::together::start(party::read_code(code), cx),
                Some(("join", code)) => {
                    if let Err(error) = pages::together::join(code, cx) {
                        log::warn!("{error}");
                    }
                }
                _ if asked == "open" => pages::together::open(None, window, cx),
                _ => log::warn!("KOMADO_PARTY is start:<code>, join:<code> or open"),
            }
        }
    }

    fn open_part(&mut self, screen: &str, window: &mut Window, cx: &mut Context<Self>) {
        if screen == "surprise" {
            return pages::surprise::open(window, cx);
        }
        if screen == "year" {
            return self.activity.update(cx, |page, cx| page.show_year(cx));
        }
        match screen.strip_prefix("settings:") {
            Some("subtitles") => pages::subtitles::edit(window, cx),
            Some("connect") => pages::connect::open(Service::AniList, window, cx),
            Some("update") => {
                self.settings.update(cx, |page, cx| page.show_named("about", window, cx));
                crate::system::release::renew(cx);
            }
            Some(part) => self.settings.update(cx, |page, cx| page.show_named(part, window, cx)),
            None => {}
        }
    }

    fn opened(&mut self, cx: &mut Context<Self>) {
        if self.opening.take().is_some() {
            cx.notify();
        }
    }

    fn welcome(&mut self, cx: &mut Context<Self>) {
        let home = self.home.clone();
        self.stack.push(Page::Welcome(cx.new(|cx| Welcome::new(home, cx))));
    }

    fn go(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(&route, Route::Entry { work, .. } if work.kind == Kind::Anime) {
            aloud::pause(true);
        }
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
                Kind::Novel => self.stack.push(Page::Novel(cx.new(|cx| Novel::new(work, entries, ix, page, cx)))),
                #[cfg(not(target_os = "android"))]
                Kind::Anime => {
                    if let Some(small) = self.small.take() {
                        small.update(cx, |_, window, _| window.remove_window()).ok();
                    }
                    let player = cx.new(|cx| Player::new(work, entries, ix, window, cx));
                    self.stack.push(Page::Player(player));
                }
                #[cfg(target_os = "android")]
                Kind::Anime => return crate::system::android::play(Core::get(cx), work, entries, ix),
            },
        }
        self.arrive(window, cx);
    }

    fn read_along(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let borrowed = |page: &Page, cx: &App| match page {
            Page::Reader(page) => page.read(cx).is_guest(),
            Page::Novel(page) => page.read(cx).is_guest(),
            _ => false,
        };
        let shown = self.stack.last().is_some_and(|page| borrowed(page, cx));
        self.stack.retain(|page| !borrowed(page, cx));
        match party::get().filter(|party| !party.hosts).and_then(|party| party.book()) {
            Some(book) => self.go(pages::company::borrow(&book), window, cx),
            None if shown => self.arrive(window, cx),
            None => {}
        }
    }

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

    fn shows_an_entry(&self) -> bool {
        !matches!(self.stack.last(), None | Some(Page::Welcome(_) | Page::Title(_)))
    }

    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visit += 1;
        let filled = self.shows_an_entry();
        if std::mem::replace(&mut self.filled, filled) && !filled && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.refresh(cx);
        self.take_focus(window, cx);
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.stack.last() {
            Some(Page::Title(page)) => page.update(cx, |page, cx| page.refresh(cx)),
            Some(Page::Novel(page)) => page.update(cx, |page, cx| page.place_marks(cx)),
            Some(Page::Reader(page)) => page.update(cx, |page, cx| page.read_bookmarks(cx)),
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

    fn front(&self) -> Entity<Home> {
        match self.tab {
            Tab::Manga => self.manga.clone(),
            Tab::Novels => self.novels.clone(),
            Tab::Anime => self.anime.clone(),
            _ => self.home.clone(),
        }
    }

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
}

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
        "activity" | "year" => Tab::Activity,
        "downloads" => Tab::Downloads,
        "extensions" => Tab::Extensions,
        screen if screen == "settings" || screen.starts_with("settings:") => Tab::Settings,
        _ => {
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
        let measured = crate::system::measure::frame();
        if let Some(seed) = self.page_seed(cx) {
            self.seed = seed;
        }
        let still = cx.reduce_motion();
        #[cfg(not(target_os = "android"))]
        let dark = matches!(self.stack.last(), Some(Page::Player(_)));
        #[cfg(target_os = "android")]
        let dark = false;
        if cx.global_mut::<Theme>().step(self.seed, dark, still) {
            window.request_animation_frame();
        }
        #[cfg(target_os = "android")]
        crate::system::android::system_bars(crate::look::theme::is_light(cx));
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
        let strips = if immersive {
            Vec::new()
        } else {
            [pages::together::strip(window, cx), pages::listen::strip(window, cx)].into_iter().flatten().collect()
        };
        STRIPS.store(strips.len(), Ordering::Relaxed);
        let strip = (!strips.is_empty()).then(|| {
            let safe = window.insets().safe_area;
            let bottom = if narrow { safe.bottom.max(px(6.)) + px(78.) } else { px(24.) };
            div()
                .absolute()
                .bottom(bottom)
                .right_0()
                .px(px(if narrow { 16. } else { 24. }))
                .when(narrow, |el| el.left_0())
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(steer::area(Area::Fixed))
                .children(strips)
        });
        let from = self.from;
        steer::at(self.tab as usize, self.stack.len());
        let ground = steer::area(if immersive { Area::Fixed } else { Area::Open });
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
            .on_action(cx.listener(|root, _: &Undo, _, cx| root.overlay.update(cx, |overlay, cx| overlay.undo(cx))))
            .on_action(cx.listener(|root, _: &Surprise, window, cx| {
                if matches!(root.stack.last(), None | Some(Page::Title(_))) {
                    pages::surprise::open(window, cx);
                }
            }))
            .on_action(|_: &ShowKeys, window, cx| open_settings("about", window, cx))
            .on_action(|_: &NextControl, window, _| steer::go(Way::Next, window))
            .on_action(|_: &PreviousControl, window, _| steer::go(Way::Previous, window))
            .on_key_down(steer::key)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(colors.bg)
            .text_color(colors.text)
            .text_size(px(15.))
            .font_family(SANS)
            .flex()
            .when(!immersive && !narrow && !self.folded, |el| el.child(self.sidebar(window, cx)))
            .child(div().relative().flex_1().min_w_0().h_full().overflow_hidden().children(waves).child(ground).child(
                div().relative().size_full().child(page).with_animation(
                    ("visit", self.visit),
                    Animation::new(Duration::from_millis(340)).with_easing(ease_out_quint()),
                    move |el, t| el.opacity(t).left(from.x * (1. - t)).top(from.y * (1. - t)),
                ),
            ))
            .when(!immersive && narrow && !typing, |el| el.child(self.bar(window, cx)))
            .when(!typing, |el| el.children(strip))
            .when(has_titlebar(window), |el| el.child(self.titlebar(immersive, narrow, window, cx)))
            .when(!immersive && !narrow && self.folded, |el| el.child(self.edge(window, cx)))
            .child(self.overlay.clone())
            .children(opening)
            .children(measured)
            .child(steer::painted())
    }
}
