//! The window: navigation, and the colour the page on screen gives everything.

use crate::core::Core;
use crate::input::command;
use crate::model::{Entry, Kind, Work};
#[cfg(not(target_os = "android"))]
use crate::pages::player::Player;
use crate::pages::{
    browse::Browse, extensions::Extensions, home::Home, library::Library, reader::Reader, settings::Settings,
    title::TitlePage,
};
use crate::theme::{MINCHO, SANS, Theme, VERMILION, palette};
use crate::ui::{compact, icon, pressable, scrim};
use gpui::{prelude::*, *};
use std::{sync::Arc, time::Duration};

actions!(komado, [Back, Search, NextControl, PreviousControl]);

const CONTEXT: &str = "Komado";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        // Android's back button arrives as escape.
        KeyBinding::new("escape", Back, Some(CONTEXT)),
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousControl, Some(CONTEXT)),
        KeyBinding::new("/", Search, Some("Komado && !TextField")),
        KeyBinding::new(command!("f"), Search, Some(CONTEXT)),
    ]);
}

#[derive(Clone)]
pub enum Route {
    Tab(Tab),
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
    Browse,
    Library,
    Extensions,
    Settings,
}

const TABS: [(Tab, &str, &str); 5] = [
    (Tab::Home, "Home", "house"),
    (Tab::Browse, "Browse", "search"),
    (Tab::Library, "Library", "library"),
    (Tab::Extensions, "Extensions", "blocks"),
    (Tab::Settings, "Settings", "settings"),
];

struct Nav(WeakEntity<Root>);

impl Global for Nav {}

fn with_root(window: &Window, cx: &mut App, f: impl FnOnce(&mut Root, &mut Window, &mut Context<Root>) + 'static) {
    // Deferred: the page asking may be in the middle of its own update.
    window.defer(cx, move |window, cx| {
        if let Some(root) = cx.global::<Nav>().0.upgrade() {
            root.update(cx, |root, cx| f(root, window, cx));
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
    Title(Entity<TitlePage>),
    Reader(Entity<Reader>),
    #[cfg(not(target_os = "android"))]
    Player(Entity<Player>),
}

pub struct Root {
    focus: FocusHandle,
    tab: Tab,
    home: Entity<Home>,
    browse: Entity<Browse>,
    library: Entity<Library>,
    extensions: Entity<Extensions>,
    settings: Entity<Settings>,
    stack: Vec<Page>,
    /// Counts page changes, so each one plays its transition.
    visit: usize,
    seed: Hsla,
    _subscriptions: [Subscription; 2],
}

impl Root {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(Nav(cx.weak_entity()));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let focus_lost = cx.on_focus_lost(window, |root, window, cx| root.take_focus(window, cx));
        // Coming back to the window: progress may have moved in Android's own player.
        let returned = cx.observe_window_activation(window, |root, window, cx| {
            if window.is_window_active() {
                root.refresh(cx);
            }
        });
        let root = Self {
            focus,
            tab: Tab::Home,
            home: cx.new(Home::new),
            browse: cx.new(|cx| Browse::new(window, cx)),
            library: cx.new(Library::new),
            extensions: cx.new(|cx| Extensions::new(window, cx)),
            settings: cx.new(Settings::new),
            stack: Vec::new(),
            visit: 0,
            seed: VERMILION,
            _subscriptions: [focus_lost, returned],
        };
        if let Ok(screen) = std::env::var("KOMADO_OPEN") {
            match first_screen(&screen, cx) {
                Some(route) => go(route, window, cx),
                None => log::warn!("KOMADO_OPEN names no screen: {screen}"),
            }
        }
        root
    }

    fn go(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        match route {
            Route::Tab(tab) => {
                self.stack.clear();
                self.tab = tab;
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
        self.arrive(window, cx);
        true
    }

    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visit += 1;
        self.refresh(cx);
        self.take_focus(window, cx);
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.stack.last() {
            Some(Page::Title(page)) => page.update(cx, |page, cx| page.refresh(cx)),
            Some(_) => {}
            None => match self.tab {
                Tab::Home => self.home.update(cx, |page, cx| page.refresh(cx)),
                Tab::Browse => self.browse.update(cx, |page, cx| page.refresh(cx)),
                Tab::Library => self.library.update(cx, |page, cx| page.refresh(cx)),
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

    /// The colour the page on screen wants, if it has one.
    fn page_seed(&self, cx: &App) -> Option<Hsla> {
        match self.stack.last() {
            Some(Page::Title(page)) => page.read(cx).seed(),
            Some(_) => None,
            None if self.tab == Tab::Home => self.home.read(cx).seed(),
            None => None,
        }
    }

    fn page(&self) -> (AnyElement, bool) {
        match self.stack.last() {
            Some(Page::Title(page)) => (page.clone().into_any_element(), false),
            Some(Page::Reader(page)) => (page.clone().into_any_element(), true),
            #[cfg(not(target_os = "android"))]
            Some(Page::Player(page)) => (page.clone().into_any_element(), true),
            None => {
                let page = match self.tab {
                    Tab::Home => self.home.clone().into_any_element(),
                    Tab::Browse => self.browse.clone().into_any_element(),
                    Tab::Library => self.library.clone().into_any_element(),
                    Tab::Extensions => self.extensions.clone().into_any_element(),
                    Tab::Settings => self.settings.clone().into_any_element(),
                };
                (page, false)
            }
        }
    }

    fn tab_button(&self, (tab, label, name): (Tab, &'static str, &'static str), cx: &App) -> Stateful<Div> {
        let colors = palette(cx);
        let on = self.tab == tab;
        let color = if on { colors.accent } else { colors.text.opacity(0.72) };
        pressable(div().id(label), label, cx)
            .aria_selected(on)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .w(px(72.))
            .h(px(58.))
            .rounded(px(6.))
            .hover(|s| s.bg(colors.text.opacity(0.07)))
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .child(icon(name, 21., color))
            .child(label)
            .on_click(move |_, window, cx| go(Route::Tab(tab), window, cx))
    }

    fn rail(&self, window: &Window, cx: &App) -> impl IntoElement {
        let colors = palette(cx);
        let safe = window.insets().safe_area;
        div()
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            // Pages scroll underneath, and a press here is not for them.
            .block_mouse_except_scroll()
            .w(px(88.) + safe.left)
            .pl(safe.left)
            .flex()
            .flex_col()
            .items_center()
            .py(px(22.))
            .child(scrim(90., colors.bg, 0.8))
            .child(
                div()
                    .font_family(MINCHO)
                    .font_weight(FontWeight::BLACK)
                    .text_size(px(34.))
                    .line_height(px(40.))
                    .text_color(colors.accent)
                    .child("窓"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .justify_center()
                    .gap(px(6.))
                    .children(TABS[..4].iter().map(|tab| self.tab_button(*tab, cx))),
            )
            .child(self.tab_button(TABS[4], cx))
    }

    fn bottom_bar(&self, window: &Window, cx: &App) -> impl IntoElement {
        let colors = palette(cx);
        let safe = window.insets().safe_area;
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .block_mouse_except_scroll()
            .pt(px(26.))
            .pb(safe.bottom + px(6.))
            .px(px(8.))
            .bg(linear_gradient(0., linear_color_stop(colors.bg, 0.6), linear_color_stop(colors.bg.opacity(0.), 1.)))
            .flex()
            .justify_between()
            .children(TABS.map(|tab| self.tab_button(tab, cx).flex_1().min_w_0()))
    }
}

fn first_screen(name: &str, cx: &App) -> Option<Route> {
    Some(Route::Tab(match name {
        "home" => Tab::Home,
        "browse" => Tab::Browse,
        "library" => Tab::Library,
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

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(seed) = self.page_seed(cx) {
            self.seed = seed;
        }
        let still = cx.reduce_motion();
        if cx.global_mut::<Theme>().step(self.seed, still) {
            window.request_animation_frame();
        }
        let colors = palette(cx);
        let (page, immersive) = self.page();
        let narrow = compact(window);
        // A field being typed in is worth more than the bar.
        let typing = window.insets().ime.bottom > px(0.);
        div()
            .id("komado")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|root, _: &Back, window, cx| {
                if !root.pop(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|root, _: &Search, window, cx| {
                root.go(Route::Tab(Tab::Browse), window, cx);
                root.browse.update(cx, |page, cx| page.focus_search(window, cx));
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
            .child(div().relative().size_full().child(page).with_animation(
                ("visit", self.visit),
                Animation::new(Duration::from_millis(260)).with_easing(ease_out_quint()),
                |el, t| el.opacity(t).top(px(10. * (1. - t))),
            ))
            .when(!immersive && !narrow, |el| el.child(self.rail(window, cx)))
            .when(!immersive && narrow && !typing, |el| el.child(self.bottom_bar(window, cx)))
    }
}
