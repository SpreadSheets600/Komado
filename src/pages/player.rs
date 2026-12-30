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

fn playlist(video: &Video, title: &str) -> String {
    let line = |text: &str| text.replace(['\r', '\n'], " ");
    let headers = video.headers.iter().filter_map(|(name, value)| match name.to_lowercase().as_str() {
        "referer" => Some(format!("#EXTVLCOPT:http-referrer={}\n", line(value))),
        "user-agent" => Some(format!("#EXTVLCOPT:http-user-agent={}\n", line(value))),
        _ => None,
    });
    format!("#EXTM3U\n#EXTINF:-1,{}\n{}{}\n", line(title), headers.collect::<String>(), line(&video.url))
}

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

    fn keep_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_pointer(window, cx);
        let Some(party) = party::get() else {
            if self.guest {
                return stop_watching(window, cx);
            }
            (self.tried, self.chatting) = (false, false);
            if self.shared.take().is_some() {
                self.follower = Follower::default();
                if self.flows {
                    self.set("pause", "no");
                }
                self.set("speed", &self.speed.to_string());
                cx.notify();
            }
            return self.keep_flowing(cx);
        };
        self.stuck = 0;
        self.flows = party.scene().playing;
        let lively = chat::lively(&party);
        if std::mem::replace(&mut self.lively, lively) != lively {
            cx.notify();
        }
        let waits = party.waits_for();
        if self.waits != waits {
            self.waits = waits;
            cx.notify();
        }
        if self.guest {
            let Some(show) = party.show() else {
                return stop_watching(window, cx);
            };
            if self.shared != Some(show.number) {
                self.shared = Some(show.number);
                self.follower = Follower::default();
                self.work.title = show.title;
                self.entries = Arc::new(vec![Entry { name: show.label, ..Entry::numbered(-1.) }]);
                self.beside = [show.previous, show.next];
                self.start = party.scene().at;
                self.opening = true;
                self.error = None;
                self.skipped.clear();
                self.forget();
                self.load(show.video, cx);
                cx.notify();
            } else if let Some(playing) = self.playing.as_mut().filter(|playing| playing.timestamps.is_empty()) {
                playing.timestamps = show.video.timestamps;
            }
        } else if party.hosts {
            for wish in party.wishes() {
                self.alone = 0;
                self.open_beside(wish == Act::Next, cx);
            }
            if self.shared.is_none() && !self.tried && !self.opening && self.playing.is_some() {
                self.start = self.state.position;
                self.share(&party, cx);
            }
        }
        if self.shared.is_none() {
            return;
        }
        let State { duration, paused, waiting, seeking, .. } = self.state;
        let shown = Shown {
            position: self.state.place(self.follower.speed()),
            duration,
            paused,
            busy: self.opening || waiting || seeking || self.error.is_some(),
        };
        for order in party.steer(&mut self.follower, &shown) {
            match order {
                Order::Play => self.set("pause", "no"),
                Order::Pause => self.set("pause", "yes"),
                Order::Speed(speed) => self.set("speed", &speed.to_string()),
                Order::Seek(to) if self.follower.starts_over(to, self.state.position) => {
                    self.forget();
                    self.opening = true;
                    self.start = 0.;
                    self.begin(cx);
                }
                Order::Seek(to) => {
                    self.set("hr-seek-demuxer-offset", &self.follower.early(to).to_string());
                    if let Some(mpv) = &self.mpv {
                        mpv.command(&["seek", &format!("{to:.3}"), "absolute+exact"]);
                    }
                }
            }
        }
    }

    fn is_stuck(&self) -> bool {
        self.opening || (!self.state.paused && (self.state.waiting || self.state.seeking))
    }

    fn keep_flowing(&mut self, cx: &mut Context<Self>) {
        self.stuck = if self.is_stuck() { self.stuck.saturating_add(1) } else { 0 };
        if self.stuck == STUCK {
            self.move_on(None, cx);
        }
    }

    fn move_on(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        let Some(stream) = self.stream.clone().filter(|_| self.moves > 0) else {
            if let Some(error) = error {
                self.fail(error, cx);
            }
            return;
        };
        self.moves -= 1;
        self.stuck = STUCK;
        let (hoster, videos, video) = (self.hoster, self.videos.clone(), self.video);
        self.other_task = cx.spawn(async move |this, cx| {
            let other = stream.other(hoster, &videos, video).await;
            this.update(cx, |player, cx| match (other, error) {
                (Some((hoster, videos, video)), error) if error.is_some() || player.is_stuck() => {
                    log::info!("server {hoster} instead of {}", player.hoster);
                    player.keep_place();
                    player.hoster = hoster;
                    player.videos = videos;
                    player.play(video, cx);
                }
                (None, Some(error)) => player.fail(error, cx),
                _ => {}
            })
            .ok();
        });
    }

    fn settle(&mut self) {
        self.stuck = 0;
        self.other_task = Task::ready(());
    }

    fn keep_place(&mut self) {
        if !self.opening && self.error.is_none() {
            self.start = self.place();
        }
    }

    fn share(&mut self, party: &Party, cx: &mut Context<Self>) {
        self.tried = true;
        let Some(video) = &self.playing else { return };
        let core = Core::get(cx);
        let beside = [false, true].map(|forward| video::beside(&core, &self.entries, self.ix, forward).is_some());
        let label = self.entry().label(self.work.kind);
        match party.present(&self.work.title, &label, beside, video, self.start) {
            Ok(number) => {
                self.shared = Some(number);
                self.follower = Follower::default();
                party.parts(number, &self.parts);
            }
            Err(error) => say(format!("The others cannot see this. {error}"), cx),
        }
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

    fn forget(&mut self) {
        self.sought = None;
        if let Some(mpv) = &self.mpv {
            mpv.command(&["stop"]);
            mpv.forget();
            self.state = mpv.state();
            self.prepared = self.state.loaded;
        }
    }

    pub fn entry(&self) -> &Entry {
        &self.entries[self.ix]
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        if self.guest {
            self.shared = None;
            return;
        }
        let (core, work, entry) = (Core::get(cx), self.work.clone(), self.entry().clone());
        let progress = core.store.progress(&work.key).unwrap_or_default();
        self.start = progress.get(&entry.key()).filter(|p| !p.done).map_or(0., |p| p.position);
        self.moves = MOVES;
        if let Some(video) = downloads::video(&core, &work, &entry) {
            self.open_task = Task::ready(());
            self.opening = true;
            self.error = None;
            return self.load(video, cx);
        }
        self.fetch(cx, async move { video::find(&core, &work, &entry).await });
    }

    fn find_parts(&mut self, cx: &mut Context<Self>) {
        let ix = self.ix;
        let (core, work, entry) = (Core::get(cx), self.work.clone(), self.entry().clone());
        cx.spawn(async move |this, cx| {
            let parts = blocking::unblock(move || video::parts(&core, &work, &entry)).await;
            this.update(cx, |player, _| {
                if player.ix == ix {
                    player.parts = parts;
                    if let (Some(number), Some(party)) = (player.shared, player.party()) {
                        party.parts(number, &player.parts);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn change_hoster(&mut self, hoster: usize, cx: &mut Context<Self>) {
        let Some(stream) = self.stream.clone() else { return };
        self.keep_place();
        self.moves = 0;
        self.fetch(cx, async move {
            let videos = stream.videos(&stream.hosters[hoster]).await?;
            Ok((stream, hoster, videos))
        });
    }

    fn fetch(&mut self, cx: &mut Context<Self>, videos: impl Future<Output = Result<Found>> + 'static) {
        self.settle();
        self.opening = true;
        self.error = None;
        cx.notify();
        self.open_task = cx.spawn(async move |this, cx| {
            let found = videos.await;
            this.update(cx, |player, cx| match found {
                Ok((stream, hoster, videos)) => {
                    let first = preferred(&stream.core, &videos);
                    player.stream = Some(stream);
                    player.hoster = hoster;
                    player.videos = videos;
                    player.play(first, cx);
                }
                Err(error) => player.fail(error.to_string(), cx),
            })
            .ok();
        });
    }

    fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        self.opening = false;
        self.error = Some(error);
        self.forget();
        cx.notify();
    }

    fn play(&mut self, ix: usize, cx: &mut Context<Self>) {
        let (Some(stream), Some(video)) = (self.stream.clone(), self.videos.get(ix).cloned()) else {
            return self.fail("The source has no video for this episode.".into(), cx);
        };
        self.video = ix;
        self.opening = true;
        self.settle();
        self.error = None;
        cx.notify();
        self.open_task = cx.spawn(async move |this, cx| {
            let found = stream.resolve(&video).await;
            this.update(cx, |player, cx| match found {
                Ok(video) => player.load(video, cx),
                Err(error) => player.next_video(error.to_string(), cx),
            })
            .ok();
        });
    }

    fn next_video(&mut self, error: String, cx: &mut Context<Self>) {
        if self.video + 1 < self.videos.len() {
            log::warn!("video {} failed: {error}", self.video);
            self.play(self.video + 1, cx);
        } else {
            self.move_on(Some(error), cx);
        }
    }

    fn load(&mut self, video: Video, cx: &mut Context<Self>) {
        self.glimpse = None;
        self.playing = Some(video);
        if let Some(party) = &party::get().filter(|party| !self.guest && party.hosts) {
            self.share(party, cx);
        }
        self.begin(cx);
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        let (Some(mpv), Some(video)) = (&self.mpv, &self.playing) else { return };
        let party = party::get().filter(|party| self.guest || party.hosts);
        mpv.send_headers(&video.headers);
        mpv.set("hr-seek-demuxer-offset", "0");
        let start = if self.start < 0.5 { "none".to_owned() } else { format!("{:.1}", self.start) };
        let speed = if party.is_some() { self.follower.speed() } else { self.speed };
        mpv.set("start", &start);
        mpv.set("volume", &format!("{:.0}", self.volume * 100.));
        mpv.set("speed", &speed.to_string());
        self.dress(cx);
        mpv.set("sub-delay", &self.subtitle_delay.to_string());
        mpv.set("hwdec", if store.setting("player.decoder").as_deref() == Some("cpu") { "no" } else { "auto-copy" });
        mpv.set("pause", if party.is_some() { "yes" } else { "no" });
        mpv.open(&video.url);
        self.settle();
        (self.sought, self.dragged) = (None, None);
        self.picked = [false; 2];
        self.looked = 0;
    }

    fn dress(&self, cx: &App) {
        let Some(mpv) = &self.mpv else { return };
        for (name, value) in cx.global::<Style>().options() {
            mpv.set(name, &value);
        }
        self.lift(cx);
    }

    fn lift(&self, cx: &App) {
        self.set("sub-pos", &cx.global::<Style>().place(self.controls && !self.small));
    }

    fn pick_tracks(&mut self, cx: &App) {
        if self.opening || self.looked == self.state.tracks.len() {
            return;
        }
        self.looked = self.state.tracks.len();
        let core = Core::get(cx);
        for (ix, (kind, property)) in [("sub", "sid"), ("audio", "aid")].into_iter().enumerate() {
            let tracks: Vec<&Track> = self.state.tracks.iter().filter(|track| track.kind == kind).collect();
            if self.picked[ix] || tracks.is_empty() {
                continue;
            }
            let names: Vec<_> = tracks.iter().map(|track| track.name()).collect();
            let wanted = match choice(&core, &self.work, kind) {
                Some(name) if name == "off" => {
                    self.set(property, "no");
                    continue;
                }
                Some(name) => video::like(&names, &name),
                None => None,
            };
            let any = kind == "sub" && tracks.iter().all(|track| !track.selected);
            let wanted = wanted.or_else(|| any.then(|| video::like(&names, &core.language()).unwrap_or(0)));
            if let Some(track) = wanted.map(|at| tracks[at]).filter(|track| !track.selected) {
                self.set(property, &track.id.to_string());
            }
        }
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

    fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        match self.party() {
            Some(party) if self.is_paused() => party.act(Act::Play),
            Some(party) => party.act(Act::Pause(self.state.place(self.follower.speed()))),
            None => self.set("pause", if self.state.paused { "no" } else { "yes" }),
        }
        self.save(cx);
        self.show_controls(cx);
    }

    fn seek(&mut self, to: f64, cx: &mut Context<Self>) {
        if self.state.duration <= 0. {
            return;
        }
        let to = to.clamp(0., self.state.duration);
        self.sought = Some((to, Instant::now()));
        self.stay(cx);
        if let Some(party) = self.party() {
            party.act(Act::Seek(to));
        } else if let Some(mpv) = &self.mpv {
            mpv.command(&["seek", &format!("{to:.2}"), "absolute"]);
        }
        self.show_controls(cx);
    }

    fn drop_at(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(to) = self.dragged.take() {
            self.seek(to, cx);
        }
    }

    fn peek(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let bar = self.bar.get();
        let share = ((x - bar.left()) / bar.size.width.max(px(1.))).clamp(0., 1.);
        let at = share as f64 * self.state.duration;
        self.peek = (self.state.duration > 0.).then_some(share);
        if self.glimpse.is_none()
            && !self.guest
            && !self.opening
            && let Some(video) = self.playing.clone()
        {
            let core = Core::get(cx);
            let fonts = folder(&core).unwrap_or_else(|_| core.data.clone());
            self.glimpse = Some(cx.new(|cx| Glimpse::new(video, fonts, at, cx)));
        }
        if let Some(glimpse) = &self.glimpse {
            glimpse.update(cx, |glimpse, _| glimpse.look(at));
        }
        cx.notify();
    }

    fn peeked(&self, cx: &App) -> Option<Div> {
        let share = self.peek?;
        let colors = palette(cx);
        let seen = self.glimpse.as_ref().is_some_and(|glimpse| glimpse.read(cx).shows());
        let (all, wide) = (self.bar.get().size.width, px(if seen { 232. } else { 72. }));
        let left = (all * share - wide / 2.).min(all - wide).max(px(0.));
        let time = div()
            .relative()
            .px(px(10.))
            .py(px(4.))
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(framed(colors.surface, colors.line, 2.))
            .child(div().relative().child(clock(share as f64 * self.state.duration)));
        Some(
            div()
                .absolute()
                .bottom(px(40.))
                .left(left)
                .w(wide)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .children(self.glimpse.clone())
                .child(time),
        )
    }

    fn set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.volume = volume.clamp(0., 1.);
        self.set("volume", &format!("{:.0}", self.volume * 100.));
        if self.muted {
            self.toggle_mute(cx);
        }
        Core::get(cx).store.set_setting("volume", &format!("{:.2}", self.volume)).ok();
        self.show_controls(cx);
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.muted = !self.muted;
        self.set("mute", if self.muted { "yes" } else { "no" });
        self.show_controls(cx);
    }

    fn set_delay(&mut self, seconds: f64, cx: &mut Context<Self>) {
        self.subtitle_delay = (seconds * 10.).round() / 10.;
        self.set("sub-delay", &self.subtitle_delay.to_string());
        let core = Core::get(cx);
        core.store.set_setting(&format!("player.delay:{}", self.work.key), &self.subtitle_delay.to_string()).ok();
        self.show_controls(cx);
    }

    fn set_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        if let Some(party) = self.party() {
            party.act(Act::Speed(speed));
            return self.show_controls(cx);
        }
        self.speed = speed;
        self.set("speed", &speed.to_string());
        keep_choice(&Core::get(cx), &self.work, "speed", &speed.to_string());
        self.show_controls(cx);
    }

    fn speed_now(&self) -> f64 {
        self.party().map_or(self.speed, |party| party.scene().speed)
    }

    fn change_speed(&mut self, up: bool, cx: &mut Context<Self>) {
        let mut speeds = SPEEDS.into_iter();
        let now = self.speed_now();
        let next = if up { speeds.find(|speed| *speed > now) } else { speeds.rev().find(|speed| *speed < now) };
        if let Some(speed) = next {
            self.set_speed(speed, cx);
            say(format!("{speed}×"), cx);
        }
    }

    fn hold(&mut self, cx: &mut Context<Self>) {
        self.was_held = false;
        if self.state.paused || self.opening || self.shared.is_some() {
            return;
        }
        self.holding = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(450)).await;
            this.update(cx, |player, cx| {
                (player.held, player.was_held) = (true, true);
                player.set("speed", &(player.speed * 2.).to_string());
                cx.notify();
            })
            .ok();
        });
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.holding = Task::ready(());
        if std::mem::take(&mut self.held) {
            self.set("speed", &self.speed.to_string());
            cx.notify();
        }
    }

    fn save_picture(&mut self, cx: &mut Context<Self>) {
        let Some(mpv) = &self.mpv else { return };
        let name = format!("{} {} {}", self.work.title, self.entry().label(self.work.kind), clock(self.state.position));
        let name: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        match pictures() {
            Ok(folder) => {
                let saved = mpv.save_picture(&folder.join(format!("{name}.png")).to_string_lossy());
                cx.spawn(async move |_, cx| {
                    let told = match saved.await {
                        Ok(Ok(())) => format!("Saved to {}.", folder.display()),
                        Ok(Err(error)) => format!("The picture was not saved. {error}"),
                        Err(_) => return,
                    };
                    cx.update(|cx| say(told, cx));
                })
                .detach();
            }
            Err(error) => say(format!("The picture was not saved. {error}"), cx),
        }
    }

    fn set_shape(&mut self, shape: Shape, cx: &mut Context<Self>) {
        self.shape = shape;
        self.set("panscan", if shape == Shape::Filled { "1" } else { "0" });
        self.set("keepaspect", if shape == Shape::Stretched { "no" } else { "yes" });
        cx.notify();
    }

    fn touched(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.pointer, event.position) != event.position {
            (self.alone, self.pointer_hidden) = (0, false);
            self.show_controls(cx);
        }
    }

    fn show_controls(&mut self, cx: &mut Context<Self>) {
        self.controls = true;
        self.lift(cx);
        cx.notify();
        self.hiding = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(2800)).await;
                let stay = this.update(cx, |player, cx| {
                    player.controls =
                        player.is_paused() || player.panel || player.frame.is_none() || player.dragged.is_some();
                    if !player.controls {
                        player.peek = None;
                        player.lift(cx);
                        cx.notify();
                    }
                    player.controls
                });
                if !stay.unwrap_or(false) {
                    return;
                }
            }
        });
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        self.alone = 0;
        let at = self.place();
        match event.keystroke.key.as_str() {
            "space" | "k" | "enter" => self.toggle_pause(cx),
            "left" => self.seek(at - step(&Core::get(cx)), cx),
            "right" => self.seek(at + step(&Core::get(cx)), cx),
            "j" | "pageup" => self.seek(at - 10., cx),
            "l" | "pagedown" => self.seek(at + 10., cx),
            "up" => self.set_volume(self.volume + 0.05, cx),
            "down" => self.set_volume(self.volume - 0.05, cx),
            "m" => self.toggle_mute(cx),
            "f" => window.toggle_fullscreen(),
            "z" => self.set_delay(self.subtitle_delay - 0.1, cx),
            "x" => self.set_delay(self.subtitle_delay + 0.1, cx),
            "n" => self.open_beside(true, cx),
            "p" => self.open_beside(false, cx),
            "[" => self.change_speed(false, cx),
            "]" => self.change_speed(true, cx),
            "s" => self.save_picture(cx),
            "i" => self.change_window(window, cx),
            "v" if self.shared.is_some() => together::toggle_mic(cx),
            "c" if self.shared.is_some() => self.open_chat(true, window, cx),
            "," | "." if self.state.paused && self.shared.is_none() => {
                let step = if event.keystroke.key == "," { "frame-back-step" } else { "frame-step" };
                self.mpv.iter().for_each(|mpv| mpv.command(&[step]));
            }
            key => match key.parse::<u8>() {
                Ok(tenth) if tenth < 10 => self.seek(self.state.duration * tenth as f64 / 10., cx),
                _ => return,
            },
        }
        cx.stop_propagation();
    }

    fn open_chat(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.chatting = open;
        if open {
            self.chat.update(cx, |chat, cx| chat.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn change_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = false;
        if self.small { pop_in(cx.entity(), window, cx) } else { pop_out(window, cx) }
    }

    fn control(
        &self,
        id: &'static str,
        name: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        icon_button(id, name, label, cx).on_click(Self::then_keys(cx, on_click))
    }

    fn then_keys(
        cx: &Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |player, event: &ClickEvent, window, cx| {
            on_click(player, window, cx);
            if !event.is_keyboard() {
                window.focus(&player.focus, cx);
            }
        })
    }

    fn once(
        cx: &Context<Self>,
        on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |player, event: &ClickEvent, window, cx| {
            if event.click_count() < 2 {
                on_click(player, cx);
            }
            if !event.is_keyboard() {
                window.focus(&player.focus, cx);
            }
        })
    }

    fn top(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .pt(safe_top(window) + px(14.))
            .pb(px(44.))
            .px(px(if compact(window) { 10. } else { 28. }))
            .bg(linear_gradient(
                180.,
                linear_color_stop(black().opacity(0.75), 0.),
                linear_color_stop(black().opacity(0.), 1.),
            ))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(icon_button("back", "arrow-left", "Back", cx).on_click(|_, window, cx| back(window, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .font_family(DISPLAY)
                            .text_size(px(28.))
                            .line_height(px(28.))
                            .truncate()
                            .child(self.work.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .truncate()
                            .text_color(colors.text.opacity(0.75))
                            .child(self.entry().label(self.work.kind)),
                    ),
            )
            .child(div().flex_1())
            .when(self.shared.is_some(), |el| {
                let ground = if self.chatting { colors.accent.opacity(0.3) } else { transparent_black() };
                el.child(
                    filled_icon_button("chat", "message", "Write to the others", ground, cx)
                        .on_click(cx.listener(|player, _, window, cx| player.open_chat(!player.chatting, window, cx))),
                )
            })
            .child(together::corner(cx))
    }

    fn bottom(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let (at, total) = (self.dragged.unwrap_or(self.place()), self.state.duration);
        let player = cx.weak_entity();
        let fraction = if total > 0. { (at / total) as f32 } else { 0. };
        let beat = (10. / self.state.duration.max(100.)) as f32;
        let track = slider_from("seek", "Position", fraction, beat, false, cx, move |to, _, cx| {
            player
                .update(cx, |player, cx| {
                    let to = to as f64 * player.state.duration;
                    if player.dragged.is_none() {
                        return player.seek(to, cx);
                    }
                    player.dragged = Some(to);
                    player.show_controls(cx);
                })
                .ok();
        });
        let bar = self.bar.clone();
        let track = div()
            .id("over-seek")
            .relative()
            .flex_1()
            .child(canvas(move |bounds, _, _| bar.set(bounds), |_, _, _, _| {}).absolute().size_full())
            .child(track)
            .children(self.peeked(cx))
            .capture_any_mouse_down(cx.listener(|player, event: &MouseDownEvent, _, _| {
                if event.button == MouseButton::Left {
                    player.dragged = Some(player.place());
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::drop_at))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::drop_at))
            .on_mouse_move(cx.listener(|player, event: &MouseMoveEvent, _, cx| player.peek(event.position.x, cx)))
            .on_hover(cx.listener(|player, over, _, cx| {
                if !over {
                    player.peek = None;
                    cx.notify();
                }
            }));
        let player = cx.weak_entity();
        let volume = slider("volume", "Volume", if self.muted { 0. } else { self.volume }, cx, move |to, _, cx| {
            player.update(cx, |player, cx| player.set_volume(to, cx)).ok();
        });
        let (pause, pause_label) = if self.is_paused() { ("play", "Play") } else { ("pause", "Pause") };
        let speaker = if self.muted || self.volume == 0. { "volume-x" } else { "volume-2" };
        let beside = [false, true].map(|forward| self.has_beside(forward, cx));
        let time = |text: String| {
            div().flex_none().min_w(px(44.)).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(text)
        };
        let over = colors.text.opacity(0.15);
        let play = stepped(pressable(div().id("pause"), pause_label, cx), colors.accent, over)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(56.))
            .active(|s| s.opacity(0.7))
            .child(icon(pause, 24., colors.on_accent))
            .on_click(Self::then_keys(cx, |player, _, cx| player.toggle_pause(cx)));
        let previous = self
            .control("previous", "skip-back", "Previous episode", cx, |player, _, cx| player.open_beside(false, cx));
        let next =
            self.control("next", "skip-forward", "Next episode", cx, |player, _, cx| player.open_beside(true, cx));
        let or_gap = |there: bool, button: Stateful<Div>| {
            if there { button.into_any_element() } else { div().size(px(44.)).into_any_element() }
        };
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .pt(px(80.))
            .pb(px(16.))
            .px(px(if narrow { 12. } else { 32. }))
            .bg(linear_gradient(
                0.,
                linear_color_stop(black().opacity(0.88), 0.),
                linear_color_stop(black().opacity(0.), 1.),
            ))
            .text_color(colors.text)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(time(clock(at)))
                    .child(track)
                    .child(time(clock(total)).text_right().text_color(colors.muted)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .child(self.control("mute", speaker, "Mute", cx, |player, _, cx| player.toggle_mute(cx)))
                            .when(!narrow, |el| el.child(volume.w(px(96.)).mx(px(8.)))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(if narrow { 0. } else { 12. }))
                            .when(!narrow, |el| el.child(or_gap(beside[0], previous)))
                            .child(self.control("sooner", "rewind", "Back 10 seconds", cx, |player, _, cx| {
                                player.seek(player.place() - 10., cx)
                            }))
                            .child(play)
                            .child(self.control("later", "fast-forward", "Forward 10 seconds", cx, |player, _, cx| {
                                player.seek(player.place() + 10., cx)
                            }))
                            .when(!narrow, |el| el.child(or_gap(beside[1], next))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_end()
                            .when(!narrow, |el| {
                                el.child(self.control("shape", "expand", "Size of the picture", cx, |player, _, cx| {
                                    player.set_shape(player.shape.next(), cx)
                                }))
                                .child(self.control(
                                    "pop-out",
                                    "picture-in-picture",
                                    "Small window over the others",
                                    cx,
                                    |player, window, cx| player.change_window(window, cx),
                                ))
                            })
                            .child(self.control(
                                "options",
                                "settings",
                                "Quality, subtitles and speed",
                                cx,
                                |player, _, cx| {
                                    player.panel = !player.panel;
                                    player.show_controls(cx);
                                },
                            ))
                            .child(self.control("fullscreen", "maximize", "Full screen", cx, |_, window, _| {
                                window.toggle_fullscreen()
                            })),
                    ),
            )
    }

    fn options(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let group = |title: &'static str, chips: Vec<Stateful<Div>>| {
            (chips.len() > 1).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(div().text_size(px(14.)).text_color(colors.muted).child(title))
                    .child(div().flex().flex_wrap().gap(px(8.)).children(chips))
            })
        };
        let named = |name: &str, ix: usize| {
            if name.trim().is_empty() { format!("Option {}", ix + 1) } else { name.to_owned() }
        };
        let hosters = self.stream.iter().flat_map(|stream| &stream.hosters).enumerate();
        let hosters = hosters.map(|(ix, hoster)| {
            chip(("hoster", ix), named(&hoster.name, ix), ix == self.hoster, cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| player.change_hoster(ix, cx)))
        });
        let videos = self.videos.iter().enumerate().map(|(ix, video)| {
            chip(("video", ix), named(&video.title, ix), ix == self.video, cx).on_click(Self::then_keys(
                cx,
                move |player, _, cx| {
                    player.keep_place();
                    player.moves = 0;
                    player.play(ix, cx);
                },
            ))
        });
        let speeds = SPEEDS.iter().enumerate().map(|(ix, speed)| {
            chip(("speed", ix), format!("{speed}×"), *speed == self.speed_now(), cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| player.set_speed(*speed, cx)))
        });
        let subtitles = self.tracks("sub", "sid", true, cx);
        let written = !subtitles.is_empty();
        let look = button("subtitle-look", "Style of subtitles", Some("subtitles"), Tone::Quiet, cx)
            .on_click(|_, window, cx| subtitles::edit(window, cx));
        let delay = self.subtitle_delay;
        let delays = [("Sooner", -0.5), ("In time", -delay), ("Later", 0.5)].into_iter().enumerate();
        let delays = delays.filter(|_| written).map(|(ix, (label, by))| {
            let label = if ix == 1 && delay != 0. { format!("{delay:+} s") } else { label.to_owned() };
            chip(("subtitle-delay", ix), label, ix == 1, cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| player.set_delay(player.subtitle_delay + by, cx)))
        });
        let shapes = [(Shape::Whole, "Whole"), (Shape::Filled, "Fill"), (Shape::Stretched, "Stretch")];
        let shapes = shapes.into_iter().enumerate().map(|(ix, (shape, label))| {
            chip(("shape", ix), label, shape == self.shape, cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| player.set_shape(shape, cx)))
        });
        let audio = self.tracks("audio", "aid", false, cx);
        div()
            .id("options")
            .absolute()
            .right(px(if compact(window) { 12. } else { 30. }))
            .bottom(px(148.))
            .w(px(360.))
            .max_w(relative(0.92))
            .max_h(relative(0.66))
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .occlude()
            .child(steer::area(Area::Open))
            .p(px(20.))
            .rounded(PANEL)
            .bg(colors.surface)
            .border_1()
            .border_color(colors.line)
            .flex()
            .flex_col()
            .gap(px(24.))
            .children(group("Server", hosters.collect()))
            .children(group("Quality", videos.collect()))
            .children(group("Subtitles", subtitles))
            .children(group("Subtitle timing", delays.collect()))
            .when(written, |el| el.child(look))
            .children(group("Audio", audio))
            .children(group("Speed", speeds.collect()))
            .children(group("Picture", shapes.collect()))
            .when(self.playing.is_some() && !self.guest, |el| {
                el.child(
                    button("elsewhere", "Open in another player", Some("external-link"), Tone::Quiet, cx)
                        .on_click(Self::then_keys(cx, |player, _, cx| player.open_elsewhere(cx))),
                )
            })
    }

    fn open_elsewhere(&mut self, cx: &mut Context<Self>) {
        let Some(video) = &self.playing else { return };
        let here = PathBuf::from(&video.url);
        let path = if here.is_file() {
            here
        } else {
            let title = format!("{} · {}", self.work.title, self.entry().label(self.work.kind));
            let path = Core::get(cx).data.join("playing.m3u");
            if let Err(error) = std::fs::write(&path, playlist(video, &title)) {
                return say(error.to_string(), cx);
            }
            path
        };
        self.set("pause", "yes");
        cx.open_with_system(&path);
    }

    fn tracks(&self, kind: &'static str, property: &'static str, off: bool, cx: &Context<Self>) -> Vec<Stateful<Div>> {
        let tracks: Vec<&Track> = self.state.tracks.iter().filter(|track| track.kind == kind).collect();
        let none = (off && !tracks.is_empty()).then(|| {
            chip((kind, 0usize), "Off", tracks.iter().all(|track| !track.selected), cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| player.pick(kind, property, "no", "off", cx)))
        });
        let choices = tracks.iter().map(|track| {
            let (id, name) = (track.id, track.name());
            chip((kind, id as usize), name.clone(), track.selected, cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| {
                    player.pick(kind, property, &id.to_string(), &name, cx)
                }))
        });
        none.into_iter().chain(choices).collect()
    }

    fn pick(&mut self, kind: &str, property: &str, id: &str, name: &str, cx: &mut Context<Self>) {
        self.set(property, id);
        self.picked[(kind == "audio") as usize] = true;
        keep_choice(&Core::get(cx), &self.work, kind, name);
        self.show_controls(cx);
    }

    fn part(&self) -> Option<&Chapter> {
        let (at, duration) = (self.place(), self.state.duration);
        let own = &self.playing.as_ref()?.timestamps;
        let parts = if own.is_empty() { &self.parts } else { own };
        parts.iter().find(|part| part.is_at(at, duration))
    }

    fn offer(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if self.next.is_some() {
            return None;
        }
        if let Some((from, _)) = self.undo.filter(|(_, at)| at.elapsed() < UNDO) {
            let undo = button("undo", "Undo the skip", Some("rotate-ccw"), Tone::Quiet, cx);
            return Some(undo.on_click(Self::once(cx, move |player, cx| {
                player.undo = None;
                player.seek(from, cx);
            })));
        }
        let part = self.part().filter(|_| Core::get(cx).store.setting("player.skip").as_deref() != Some("off"));
        if let Some((label, end)) = part.and_then(|part| Some((part.skip_label()?, part.end))) {
            let skip = button("skip", label, Some("skip-forward"), Tone::Primary, cx);
            return Some(skip.on_click(Self::once(cx, move |player, cx| player.seek(end, cx))));
        }
        let duration = self.state.duration;
        let near = duration > 300. && duration - self.place() < CREDITS;
        (near && !self.opening && self.has_beside(true, cx)).then(|| {
            button("skip-on", "Next episode", Some("skip-forward"), Tone::Primary, cx)
                .on_click(Self::once(cx, |player, cx| player.open_beside(true, cx)))
        })
    }

    fn after(&self, cx: &mut Context<Self>) -> Option<Div> {
        let next = &self.entries[self.beside(true, cx)?];
        let label = next.label(self.work.kind);
        let (title, about) = match self.next.as_ref()? {
            Next::In(left) => {
                let aside = next.aside().map(|aside| format!("{aside}. ")).unwrap_or_default();
                (label, format!("{aside}Starts in {left}"))
            }
            Next::Asks => ("Still watching?".into(), format!("Next is {}.", label.to_lowercase())),
        };
        let colors = palette(cx);
        Some(
            panel(cx)
                .occlude()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .p(px(24.))
                .child(heading(title, cx))
                .child(div().text_size(px(14.)).text_color(colors.muted).child(about))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .pt(px(12.))
                        .child(
                            button("stay", "Stay here", None, Tone::Quiet, cx)
                                .on_click(Self::then_keys(cx, |player, _, cx| player.stay(cx))),
                        )
                        .child(button("play-next", "Play it", Some("play"), Tone::Primary, cx).on_click(
                            Self::then_keys(cx, |player, _, cx| {
                                player.alone = 0;
                                player.open_beside(true, cx);
                            }),
                        )),
                ),
        )
    }

    fn small_controls(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (pause, label) = if self.is_paused() { ("play", "Play") } else { ("pause", "Pause") };
        let fraction = if self.state.duration > 0. { self.place() / self.state.duration } else { 0. };
        div()
            .absolute()
            .inset_0()
            .bg(black().opacity(0.45))
            .child(crate::app::handle(div().absolute().top_0().left_0().right_0().h(px(48.))))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .flex()
                    .child(self.control(
                        "pop-in",
                        "picture-in-picture",
                        "Back into Komado",
                        cx,
                        |player, window, cx| player.change_window(window, cx),
                    ))
                    .child(self.control("close", "x", "Close", cx, |_, window, _| window.remove_window())),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .top(px(48.))
                    .pb(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .child(self.control("sooner", "rewind", "Back 10 seconds", cx, |player, _, cx| {
                        player.seek(player.place() - 10., cx)
                    }))
                    .child(self.control("pause", pause, label, cx, |player, _, cx| player.toggle_pause(cx)))
                    .child(self.control("later", "fast-forward", "Forward 10 seconds", cx, |player, _, cx| {
                        player.seek(player.place() + 10., cx)
                    })),
            )
            .child(div().absolute().left_0().bottom_0().h(px(4.)).w(relative(fraction as f32)).bg(colors.accent))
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

fn dimmed(cx: &App) -> impl IntoElement {
    let color = palette(cx).bg;
    let slowly = Animation::new(Duration::from_millis(260));
    div().absolute().inset_0().with_animation("dimmed", slowly, move |el, t| el.bg(color.opacity(0.72 * t)))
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
