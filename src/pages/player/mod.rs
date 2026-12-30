mod company;
mod controls;
mod hands;
mod stream;

use controls::dimmed;
use stream::playlist;

use crate::app::{Back, NextControl, PreviousControl, back, pop_in, pop_out, stop_watching};
use crate::core::Core;
use crate::input::steer::{self, Area};
use crate::library::downloads;
use crate::library::model::{Entry, Progress, Work};
use crate::look::mascot::Pose;
use crate::look::overlay::say;
use crate::look::pixel::{framed, stepped};
use crate::look::theme::{DISPLAY, palette};
use crate::look::ui::*;
use crate::pages::{
    chat::{self, Chat},
    pictures, stay_awake, subtitles, together,
};
use crate::party::{self, Act, Follower, Order, Party, Shown};
use crate::watch::glimpse::Glimpse;
use crate::watch::mpv::{Mpv, State, Track};
use crate::watch::playing::{self, Now, Playing, Press};
use crate::watch::subtitles::{Style, folder};
use crate::watch::video::{
    self, Chapter, Found, Stream, Video, choice, clock, is_finished, keep_choice, near_end, preferred, step,
};
use anyhow::Result;
use futures::StreamExt;
use gpui::{prelude::*, *};
use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

const SAVE_EVERY: Duration = Duration::from_secs(5);
const SPEEDS: [f64; 7] = [0.5, 0.75, 1., 1.25, 1.5, 1.75, 2.];
const CREDITS: f64 = 45.;
const COUNTDOWN: u8 = 5;
const ALONE: u8 = 4;
const UNDO: Duration = Duration::from_secs(8);
const STEER: Duration = Duration::from_millis(15);
const STUCK: u8 = 20;
const MOVES: u8 = 2;
const SEEK: Duration = Duration::from_millis(1500);

enum Next {
    In(u8),
    Asks,
}

pub struct Player {
    pub focus: FocusHandle,
    pub work: Work,
    entries: Arc<Vec<Entry>>,
    ix: usize,
    stream: Option<Stream>,
    hoster: usize,
    videos: Vec<Video>,
    video: usize,
    playing: Option<Video>,
    parts: Vec<Chapter>,
    skipped: Vec<f64>,
    undo: Option<(f64, Instant)>,
    next: Option<Next>,
    counting: Task<()>,
    alone: u8,
    picked: [bool; 2],
    looked: usize,
    held: bool,
    was_held: bool,
    holding: Task<()>,
    pub small: bool,
    mpv: Option<Mpv>,
    state: State,
    frame: Option<Arc<RenderImage>>,
    prepared: u64,
    start: f64,
    error: Option<String>,
    opening: bool,
    volume: f32,
    muted: bool,
    speed: f64,
    subtitle_delay: f64,
    shape: Shape,
    controls: bool,
    panel: bool,
    hiding: Task<()>,
    pointer: Point<Pixels>,
    pointer_hidden: bool,
    open_task: Task<()>,
    other_task: Task<()>,
    stuck: u8,
    flows: bool,
    moves: u8,
    ahead: Option<Task<()>>,
    saved: Instant,
    _updates: Task<()>,
    _awake: Task<()>,
    _closed: Subscription,
    _dressed: Subscription,
    guest: bool,
    beside: [bool; 2],
    shared: Option<u64>,
    tried: bool,
    follower: Follower,
    bar: Rc<Cell<Bounds<Pixels>>>,
    peek: Option<f32>,
    sought: Option<(f64, Instant)>,
    dragged: Option<f64>,
    glimpse: Option<Entity<Glimpse>>,
    chat: Entity<Chat>,
    chatting: bool,
    lively: usize,
    waits: Option<String>,
    _steering: Task<()>,
    _host: Arc<()>,
}

impl Player {
    pub fn guest(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let work = Work::unknown("party".into(), 0);
        let mut player = Self::made(work, Arc::new(vec![Entry::numbered(-1.)]), 0, window, cx);
        player.guest = true;
        player.show_controls(cx);
        player
    }

    pub fn is_guest(&self) -> bool {
        self.guest
    }

    pub fn new(work: Work, entries: Arc<Vec<Entry>>, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut player = Self::made(work, entries, ix, window, cx);
        if player.mpv.is_some() {
            player.open(cx);
            player.find_parts(cx);
            player.show_controls(cx);
        }
        player
    }

    fn made(work: Work, entries: Arc<Vec<Entry>>, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        playing::follow(cx.weak_entity(), cx);
        let core = Core::get(cx);
        let (tx, mut rx) = futures::channel::mpsc::channel::<()>(1);
        let tx = std::sync::Mutex::new(tx);
        let fonts = folder(&core).unwrap_or_else(|error| {
            log::error!("laying out fonts: {error}");
            core.data.clone()
        });
        let mpv = Mpv::start(&fonts, move || {
            tx.lock().unwrap().try_send(()).ok();
        });
        let (mpv, error) = match mpv {
            Ok(mpv) => (Some(mpv), None),
            Err(error) => (None, Some(error.to_string())),
        };
        let updates = cx.spawn_in(window, async move |this, cx| {
            while rx.next().await.is_some() {
                if this.update_in(cx, |player, window, cx| player.tick(window, cx)).is_err() {
                    break;
                }
            }
        });
        let steering = cx.spawn_in(window, async move |this, cx| {
            loop {
                let on = party::get().is_some();
                cx.background_executor().timer(if on { STEER } else { STEER * 20 }).await;
                if this.update_in(cx, |player, window, cx| player.keep_step(window, cx)).is_err() {
                    return;
                }
            }
        });
        let closed = cx.on_release(|player, cx| {
            if let Some(party) = party::get() {
                match player.shared {
                    Some(number) if party.hosts => party.put_away(number),
                    _ if player.guest => party.watch(false),
                    _ => {}
                }
            }
            if player.guest {
                return;
            }
            player.save(cx);
            let core = Core::get(cx);
            if is_finished(&core, player.state.position, player.state.duration) {
                core.finished(&player.work, &player.entries, player.ix);
            }
        });
        let number = |name: &str| choice(&core, &work, name).and_then(|text| text.parse().ok());
        let speed = number("speed").unwrap_or(1.);
        let subtitle_delay = number("delay").unwrap_or(0.);
        Self {
            focus: cx.focus_handle(),
            start: 0.,
            volume: core.store.setting("volume").and_then(|v| v.parse().ok()).unwrap_or(1.),
            work,
            entries,
            ix,
            stream: None,
            hoster: 0,
            videos: Vec::new(),
            video: 0,
            playing: None,
            parts: Vec::new(),
            skipped: Vec::new(),
            undo: None,
            next: None,
            counting: Task::ready(()),
            alone: 0,
            picked: [false; 2],
            looked: 0,
            held: false,
            was_held: false,
            holding: Task::ready(()),
            small: false,
            opening: mpv.is_some(),
            mpv,
            state: State::default(),
            frame: None,
            prepared: 0,
            error,
            muted: false,
            speed,
            subtitle_delay,
            shape: Shape::Whole,
            controls: true,
            panel: false,
            hiding: Task::ready(()),
            pointer: window.mouse_position(),
            pointer_hidden: false,
            open_task: Task::ready(()),
            other_task: Task::ready(()),
            stuck: 0,
            flows: false,
            moves: MOVES,
            ahead: None,
            saved: Instant::now(),
            _updates: updates,
            _awake: stay_awake("Playing video", cx),
            _closed: closed,
            _dressed: cx.observe_global::<Style>(|player, cx| player.dress(cx)),
            guest: false,
            beside: [false; 2],
            shared: None,
            tried: false,
            follower: Follower::default(),
            bar: Rc::default(),
            peek: None,
            sought: None,
            dragged: None,
            glimpse: None,
            chat: cx.new(|cx| Chat::new(window, cx)),
            chatting: false,
            lively: 0,
            waits: None,
            _steering: steering,
            _host: core.host.hold(),
        }
    }

    fn party(&self) -> Option<Arc<Party>> {
        self.shared.and_then(|_| party::get())
    }

    fn hide_pointer(&mut self, window: &Window, cx: &mut Context<Self>) {
        let shown = self.controls || self.opening || self.error.is_some() || self.chatting || self.small;
        if shown || self.pointer_hidden || !window.is_window_active() {
            return;
        }
        self.pointer_hidden = true;
        let keystroke = Keystroke {
            modifiers: Modifiers { function: true, ..Modifiers::default() },
            key: "f24".into(),
            key_char: Some(String::new()),
        };
        let typed = KeyDownEvent { keystroke, is_held: false, prefer_character_input: false };
        window.defer(cx, move |window, cx| {
            window.dispatch_event(PlatformInput::KeyDown(typed), cx);
        });
    }

    fn is_paused(&self) -> bool {
        self.party().map_or(self.state.paused, |party| !party.scene().playing)
    }

    pub fn now(&self, cx: &App) -> Option<Now> {
        self.playing.as_ref()?;
        let what = Playing::new(&Core::get(cx), &self.work, self.entry(), self.state.duration);
        Some(Now { what, paused: self.is_paused(), at: self.state.position })
    }

    pub fn press(&mut self, press: Press, cx: &mut Context<Self>) {
        self.alone = 0;
        match press {
            Press::Toggle => self.toggle_pause(cx),
            Press::Pause(on) if on != self.is_paused() => self.toggle_pause(cx),
            Press::Stop if !self.is_paused() => self.toggle_pause(cx),
            Press::Beside(forward) => self.open_beside(forward, cx),
            Press::By(seconds) => self.seek(self.place() + seconds, cx),
            Press::To(place) => self.seek(place, cx),
            Press::Pause(_) | Press::Stop => {}
        }
    }

    fn beside(&self, forward: bool, cx: &App) -> Option<usize> {
        video::beside(&Core::get(cx), &self.entries, self.ix, forward)
    }

    fn has_beside(&self, forward: bool, cx: &App) -> bool {
        if self.guest { self.beside[forward as usize] } else { self.beside(forward, cx).is_some() }
    }

    fn place(&self) -> f64 {
        self.sought.map_or(self.state.position, |(to, _)| to)
    }

    pub fn entry(&self) -> &Entry {
        &self.entries[self.ix]
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mpv) = &self.mpv else { return };
        let frame = mpv.frame();
        let drawn = frame.as_ref().map(|f| f.id) != self.frame.as_ref().map(|f| f.id);
        if drawn && let Some(old) = std::mem::replace(&mut self.frame, frame) {
            cx.drop_image(old, Some(window));
        }
        let before = std::mem::replace(&mut self.state, mpv.state());
        if drawn || !self.state.looks_like(&before) {
            cx.notify();
        }
        if let Some((to, since)) = self.sought
            && ((self.state.position - to).abs() < 1.5 || (since.elapsed() > SEEK && !self.state.seeking))
        {
            self.sought = None;
        }
        if self.state.loaded > self.prepared {
            self.prepared = self.state.loaded;
            self.opening = false;
            for (command, sides) in
                self.playing.iter().flat_map(|video| [("sub-add", &video.subtitles), ("audio-add", &video.audio)])
            {
                for side in sides {
                    mpv.command(&[command, &side.url, "auto", &side.lang, &side.lang]);
                }
            }
        }
        if let Some(error) = self.state.error.clone()
            && self.playing.is_some()
        {
            self.keep_place();
            self.playing = None;
            self.opening = true;
            return self.next_video(error, cx);
        }
        if !self.guest
            && let Some(part) = self.part().cloned()
            && !self.skipped.contains(&part.start)
            && Core::get(cx).store.setting("player.skip").as_deref() == Some("auto")
        {
            self.skipped.push(part.start);
            self.undo = Some((self.state.position, Instant::now()));
            self.seek(part.end, cx);
        }
        self.pick_tracks(cx);
        if self.guest {
            return;
        }
        if self.ahead.is_none()
            && !self.opening
            && near_end(self.state.position, self.state.duration)
            && let Some(ix) = self.beside(true, cx)
        {
            let next = video::prepare(Core::get(cx), self.work.clone(), self.entries[ix].clone());
            self.ahead = Some(cx.spawn(async move |_, _| next.await));
        }
        if self.saved.elapsed() > SAVE_EVERY {
            self.save(cx);
        }
        if self.state.ended && !before.ended && !self.opening {
            self.save(cx);
            let next = Core::get(cx).store.setting("player.next");
            if next.as_deref() != Some("0") && self.beside(true, cx).is_some() {
                self.go_on(next.as_deref() == Some("now"), cx);
            }
        }
    }

    fn go_on(&mut self, at_once: bool, cx: &mut Context<Self>) {
        self.alone = if self.shared.is_some() { 0 } else { self.alone + 1 };
        if self.alone >= ALONE {
            self.next = Some(Next::Asks);
            return;
        }
        if at_once {
            return self.open_beside(true, cx);
        }
        self.next = Some(Next::In(COUNTDOWN));
        self.counting = cx.spawn(async move |this, cx| {
            for left in (0..COUNTDOWN).rev() {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let counted = this.update(cx, |player, cx| {
                    player.next = Some(Next::In(left));
                    cx.notify();
                });
                if counted.is_err() {
                    return;
                }
            }
            this.update(cx, |player, cx| player.open_beside(true, cx)).ok();
        });
    }

    fn stay(&mut self, cx: &mut Context<Self>) {
        self.next = None;
        self.counting = Task::ready(());
        cx.notify();
    }

    fn save(&mut self, cx: &App) {
        if self.guest {
            return;
        }
        self.saved = Instant::now();
        let (position, total) = (self.place(), self.state.duration);
        if self.opening || total <= 0. || position < 1. {
            return;
        }
        let progress = Progress {
            entry: self.entry().key(),
            label: self.entry().label(self.work.kind),
            position,
            total,
            done: is_finished(&Core::get(cx), position, total),
        };
        if let Err(error) = Core::get(cx).store.set_progress(&self.work, &progress) {
            log::error!("saving progress: {error}");
        }
    }

    fn open_beside(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.guest {
            if let Some(party) = self.party().filter(|_| self.beside[forward as usize]) {
                party.act(if forward { Act::Next } else { Act::Previous });
            }
            return;
        }
        let Some(ix) = self.beside(forward, cx) else { return };
        self.save(cx);
        let core = Core::get(cx);
        if is_finished(&core, self.state.position, self.state.duration) {
            core.finished(&self.work, &self.entries, self.ix);
        }
        self.ix = ix;
        self.stream = None;
        self.hoster = 0;
        self.videos.clear();
        self.video = 0;
        self.playing = None;
        self.parts.clear();
        self.skipped.clear();
        self.undo = None;
        self.next = None;
        self.counting = Task::ready(());
        self.ahead = None;
        self.forget();
        if let (Some(number), Some(party)) = (self.shared.take(), party::get()) {
            party.put_off(number);
        }
        self.open(cx);
        self.find_parts(cx);
        self.show_controls(cx);
    }

    fn set(&self, name: &str, value: &str) {
        if let Some(mpv) = &self.mpv {
            mpv.set(name, value);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Whole,
    Filled,
    Stretched,
}

impl Shape {
    fn next(self) -> Self {
        match self {
            Self::Whole => Self::Filled,
            Self::Filled => Self::Stretched,
            Self::Stretched => Self::Whole,
        }
    }
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let small = self.small;
        let chatting = self.chatting && !small;
        let mut room = window.viewport_size();
        if chatting && compact(window) {
            room.height *= 0.5;
        } else if chatting {
            room.width -= chat::WIDTH;
        }
        let scale = window.scale_factor();
        if let Some(mpv) = &self.mpv {
            mpv.resize(f32::from(room.width * scale) as u32, f32::from(room.height * scale) as u32);
        }
        let centre = div().absolute().inset_0().flex().items_center().justify_center();
        let middle = if let Some(error) = self.error.clone() {
            let again = self.mpv.is_some().then(|| {
                button("again", "Try again", Some("refresh-cw"), Tone::Quiet, cx)
                    .occlude()
                    .on_click(cx.listener(|player, _, _, cx| player.open(cx)))
            });
            let trouble = notice(Pose::Worry, "This episode did not open", error, cx).relative().children(again);
            Some(centre.p(px(24.)).child(dimmed(cx)).child(trouble))
        } else if self.opening || self.state.waiting || self.state.seeking {
            Some(centre.child(dimmed(cx)).child(loading("player-loading", cx).relative()))
        } else if let Some(text) = self.waits.clone().filter(|_| self.party().is_some()) {
            let waits = loading("player-waits", cx).relative();
            Some(centre.flex_col().gap(px(8.)).child(dimmed(cx)).child(waits).child(fact(&text, cx)))
        } else {
            self.after(cx).map(|after| centre.child(after))
        };
        let controls = self.controls || self.error.is_some() || self.opening;
        let skip = self.offer(cx);
        let party = self.party().filter(|_| !small);
        let bubbles = party.as_ref().filter(|_| !chatting).map(|party| {
            let low = px(if controls { 156. } else { 36. });
            let left = px(if compact(window) { 12. } else { 32. });
            let bubbles = chat::bubbles(party, cx);
            div().absolute().left(left).bottom(low).flex().flex_col().items_start().gap(px(8.)).children(bubbles)
        });
        let signs = party.iter().flat_map(|party| chat::signs(party, cx)).collect::<Vec<_>>();
        let beside = chatting.then(|| {
            let colors = palette(cx);
            let narrow = compact(window);
            let close = icon_button("close-chat", "x", "Close the chat", cx)
                .on_click(cx.listener(|player, _, window, cx| player.open_chat(false, window, cx)));
            div()
                .flex()
                .flex_col()
                .flex_none()
                .when(narrow, |el| el.w_full().h(relative(0.5)).pb(window.insets().effective().bottom + px(10.)))
                .when(!narrow, |el| el.w(chat::WIDTH).h_full().pt(safe_top(window)).pb(px(12.)))
                .px(px(14.))
                .bg(colors.surface)
                .text_color(colors.text)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .py(px(8.))
                        .child(heading("Chat", cx))
                        .child(close),
                )
                .child(div().flex_1().min_h_0().child(self.chat.clone()))
        });
        let stage = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .id("picture")
                    .size_full()
                    .children(self.frame.clone().map(|frame| img(frame).size_full().object_fit(ObjectFit::Contain)))
                    .on_mouse_down(MouseButton::Left, cx.listener(|player, _, _, cx| player.hold(cx)))
                    .on_mouse_up(MouseButton::Left, cx.listener(|player, _, _, cx| player.let_go(cx)))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|player, _, _, cx| player.let_go(cx)))
                    .on_scroll(cx.listener(|player, event: &ScrollEvent, _, cx| {
                        let by = event.delta.pixel_delta(px(24.)).y / px(500.);
                        player.set_volume(player.volume + by.clamp(-0.1, 0.1), cx);
                    }))
                    .on_click(cx.listener(|player, event: &ClickEvent, window, cx| {
                        if std::mem::take(&mut player.was_held) {
                            return;
                        }
                        if player.small {
                            return player.toggle_pause(cx);
                        }
                        if event.click_count() == 2 {
                            window.toggle_fullscreen();
                        }
                        if std::mem::take(&mut player.panel) {
                            return cx.notify();
                        }
                        player.toggle_pause(cx);
                    })),
            )
            .children(middle)
            .when(controls && small, |el| {
                let bar = self.small_controls(cx);
                el.child(bar.on_mouse_move(cx.listener(Self::touched)))
            })
            .when(self.held, |el| {
                let fast = fact("2× while you hold", cx);
                el.child(div().absolute().top(px(28.)).left_0().right_0().flex().justify_center().child(fast))
            })
            .when(controls && !small, |el| {
                let (top, bottom) = (self.top(window, cx), self.bottom(window, cx));
                let stay = |bar: Div| bar.occlude().on_mouse_move(cx.listener(Self::touched));
                el.child(stay(top)).when(self.playing.is_some(), |el| el.child(stay(bottom)))
            })
            .children(skip.filter(|_| !small).map(|button| {
                let button = button.on_mouse_move(cx.listener(Self::touched));
                button.occlude().absolute().right(px(30.)).bottom(px(156.))
            }))
            .children(bubbles)
            .children(signs)
            .when(self.panel && controls, |el| el.child(self.options(window, cx)));
        div()
            .id("player")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .capture_action(cx.listener(|player, _: &NextControl, _, cx| player.show_controls(cx)))
            .capture_action(cx.listener(|player, _: &PreviousControl, _, cx| player.show_controls(cx)))
            .capture_key_down(cx.listener(|player, _, window, cx| {
                if player.controls && !player.focus.is_focused(window) {
                    player.show_controls(cx);
                }
            }))
            .on_action(cx.listener(|player, _: &Back, window, cx| {
                if player.chatting && !player.small {
                    player.open_chat(false, window, cx);
                } else if window.is_fullscreen() {
                    window.toggle_fullscreen();
                } else {
                    cx.propagate();
                }
            }))
            .on_mouse_move(cx.listener(Self::touched))
            .relative()
            .size_full()
            .bg(black())
            .flex()
            .when(chatting && compact(window), |el| el.flex_col())
            .child(stage)
            .children(beside)
    }
}
