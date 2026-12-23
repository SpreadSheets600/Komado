//! The desktop video player: mpv's picture under Komado's own controls.

use crate::app::{Back, back, pop_in, pop_out};
use crate::core::Core;
use crate::downloads;
use crate::mascot::Pose;
use crate::model::{Entry, Progress, Work, neighbour};
use crate::mpv::{Mpv, State, Track};
use crate::overlay::say;
use crate::pages::{pictures, stay_awake};
use crate::pixel::stepped;
use crate::theme::{DISPLAY, palette};
use crate::ui::*;
use crate::video::{self, Chapter, Found, Stream, Video, choice, clock, is_finished, keep_choice, near_end, preferred};
use anyhow::Result;
use futures::StreamExt;
use gpui::{prelude::*, *};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const SAVE_EVERY: Duration = Duration::from_secs(5);
const SPEEDS: [f64; 7] = [0.5, 0.75, 1., 1.25, 1.5, 1.75, 2.];
/// Near enough the end to offer the next episode.
const CREDITS: f64 = 45.;
/// Seconds until the next episode starts, and how many start by themselves before someone is asked.
const COUNTDOWN: u8 = 5;
const ALONE: u8 = 4;
/// How long a skip can be taken back.
const UNDO: Duration = Duration::from_secs(8);
/// The colours and edges of subtitles, as mpv has them.
const SUBTITLE_COLORS: [(&str, &str); 4] =
    [("", "#FFFFFF"), ("yellow", "#FFE14D"), ("blue", "#9BD8FF"), ("grey", "#C8C8C8")];

/// A list with one video in it, and the headers its site asks for as VLC reads them.
fn playlist(video: &Video, title: &str) -> String {
    let line = |text: &str| text.replace(['\r', '\n'], " ");
    let headers = video.headers.iter().filter_map(|(name, value)| match name.to_lowercase().as_str() {
        "referer" => Some(format!("#EXTVLCOPT:http-referrer={}\n", line(value))),
        "user-agent" => Some(format!("#EXTVLCOPT:http-user-agent={}\n", line(value))),
        _ => None,
    });
    format!("#EXTM3U\n#EXTINF:-1,{}\n{}{}\n", line(title), headers.collect::<String>(), line(&video.url))
}

/// The end of an episode.
enum Next {
    In(u8),
    /// Several went by without a touch.
    Asks,
}

pub struct Player {
    pub focus: FocusHandle,
    work: Work,
    entries: Arc<Vec<Entry>>,
    ix: usize,
    stream: Option<Stream>,
    hoster: usize,
    videos: Vec<Video>,
    video: usize,
    playing: Option<Video>,
    /// The opening and the ending, when the source does not say.
    parts: Vec<Chapter>,
    /// Where the parts begin that were jumped over without asking.
    skipped: Vec<f64>,
    /// Where the last of them was left, and when.
    undo: Option<(f64, Instant)>,
    next: Option<Next>,
    counting: Task<()>,
    /// Episodes that started by themselves since someone last did something.
    alone: u8,
    /// A track was picked for this episode, or this many were looked through for the usual one.
    picked: [bool; 2],
    looked: usize,
    /// The picture is held down, which plays it at twice the speed.
    held: bool,
    /// The press that did it is no click.
    was_held: bool,
    holding: Task<()>,
    /// In a small window of its own.
    pub small: bool,
    mpv: Option<Mpv>,
    state: State,
    frame: Option<Arc<RenderImage>>,
    /// Files whose extra tracks were added.
    prepared: u64,
    start: f64,
    error: Option<String>,
    opening: bool,
    volume: f32,
    muted: bool,
    speed: f64,
    /// Of subtitles: their size, and how much later they come.
    subtitle_size: f64,
    subtitle_delay: f64,
    shape: Shape,
    controls: bool,
    panel: bool,
    hiding: Task<()>,
    open_task: Task<()>,
    /// Getting the next episode ready.
    ahead: Option<Task<()>>,
    saved: Instant,
    _updates: Task<()>,
    _awake: Task<()>,
    _closed: Subscription,
}

impl Player {
    pub fn new(work: Work, entries: Arc<Vec<Entry>>, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let core = Core::get(cx);
        // One waiting note is enough: whoever reads it takes the newest frame and state.
        let (tx, mut rx) = futures::channel::mpsc::channel::<()>(1);
        let tx = std::sync::Mutex::new(tx);
        let mpv = Mpv::start(move || {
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
        let closed = cx.on_release(|player, cx| {
            player.save(cx);
            if is_finished(player.state.position, player.state.duration) {
                Core::get(cx).finished(&player.work, &player.entries, player.ix);
            }
        });
        let number = |name: &str| choice(&core, &work, name).and_then(|text| text.parse().ok());
        let (speed, subtitle_size) = (number("speed").unwrap_or(1.), number("subtitle-size").unwrap_or(1.));
        let subtitle_delay = number("delay").unwrap_or(0.);
        let mut player = Self {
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
            subtitle_size,
            subtitle_delay,
            shape: Shape::Whole,
            controls: true,
            panel: false,
            hiding: Task::ready(()),
            open_task: Task::ready(()),
            ahead: None,
            saved: Instant::now(),
            _updates: updates,
            _awake: stay_awake("Playing video", cx),
            _closed: closed,
        };
        if player.mpv.is_some() {
            player.open(cx);
            player.find_parts(cx);
            player.show_controls(cx);
        }
        player
    }

    fn entry(&self) -> &Entry {
        &self.entries[self.ix]
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        let (core, work, entry) = (Core::get(cx), self.work.clone(), self.entry().clone());
        let progress = core.store.progress(&work.key).unwrap_or_default();
        self.start = progress.get(&entry.key()).filter(|p| !p.done).map_or(0., |p| p.position);
        if let Some(video) = downloads::video(&core, &work, &entry) {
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
                }
            })
            .ok();
        })
        .detach();
    }

    fn change_hoster(&mut self, hoster: usize, cx: &mut Context<Self>) {
        let Some(stream) = self.stream.clone() else { return };
        self.start = self.state.position;
        self.fetch(cx, async move {
            let videos = stream.videos(&stream.hosters[hoster]).await?;
            Ok((stream, hoster, videos))
        });
    }

    fn fetch(&mut self, cx: &mut Context<Self>, videos: impl Future<Output = Result<Found>> + 'static) {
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
        cx.notify();
    }

    fn play(&mut self, ix: usize, cx: &mut Context<Self>) {
        let (Some(stream), Some(video)) = (self.stream.clone(), self.videos.get(ix).cloned()) else {
            return self.fail("The source has no video for this episode.".into(), cx);
        };
        self.video = ix;
        self.opening = true;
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

    /// Sources often list several copies of an episode, not all of them alive.
    fn next_video(&mut self, error: String, cx: &mut Context<Self>) {
        if self.video + 1 < self.videos.len() {
            log::warn!("video {} failed: {error}", self.video);
            self.play(self.video + 1, cx);
        } else {
            self.fail(error, cx);
        }
    }

    fn load(&mut self, video: Video, cx: &App) {
        let store = &Core::get(cx).store;
        let Some(mpv) = &self.mpv else { return };
        mpv.command(&["change-list", "http-header-fields", "clr", ""]);
        for (name, value) in &video.headers {
            // A line break would add a header of its own.
            if !name.contains(['\r', '\n']) && !value.contains(['\r', '\n']) {
                mpv.command(&["change-list", "http-header-fields", "append", &format!("{name}: {value}")]);
            }
        }
        mpv.set("start", &format!("{:.1}", self.start));
        mpv.set("volume", &format!("{:.0}", self.volume * 100.));
        mpv.set("speed", &self.speed.to_string());
        mpv.set("sub-scale", &self.subtitle_size.to_string());
        mpv.set("sub-delay", &self.subtitle_delay.to_string());
        let color = store.setting("player.subtitle-color").unwrap_or_default();
        let color = SUBTITLE_COLORS.iter().find(|(name, _)| *name == color).unwrap_or(&SUBTITLE_COLORS[0]).1;
        mpv.set("sub-color", color);
        let edge = store.setting("player.subtitle-edge").unwrap_or_default();
        mpv.set("sub-border-size", if edge == "thick" { "4.5" } else { "2.6" });
        mpv.set("sub-back-color", if edge == "box" { "#B0000000" } else { "#00000000" });
        mpv.set("sub-border-style", if edge == "box" { "background-box" } else { "outline-and-shadow" });
        mpv.set("hwdec", if store.setting("player.decoder").as_deref() == Some("cpu") { "no" } else { "auto-copy" });
        mpv.set("pause", "no");
        mpv.open(&video.url);
        self.playing = Some(video);
        self.picked = [false; 2];
        self.looked = 0;
    }

    /// Picks the subtitles and the sound chosen for this title before, once they are listed.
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
            // Written words are there to be seen. In files of their own, mpv leaves them off.
            let any = kind == "sub" && tracks.iter().all(|track| !track.selected);
            let wanted = wanted.or_else(|| any.then(|| video::like(&names, &core.language()).unwrap_or(0)));
            if let Some(track) = wanted.map(|at| tracks[at]).filter(|track| !track.selected) {
                self.set(property, &track.id.to_string());
            }
        }
    }

    /// Something changed in mpv: a frame, the time, an error.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mpv) = &self.mpv else { return };
        let frame = mpv.frame();
        if frame.as_ref().map(|f| f.id) != self.frame.as_ref().map(|f| f.id)
            && let Some(old) = std::mem::replace(&mut self.frame, frame)
        {
            // Every frame is a texture of its own.
            cx.drop_image(old, Some(window));
        }
        let was_ended = self.state.ended;
        self.state = mpv.state();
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
        if self.opening
            && let Some(error) = self.state.error.clone()
            && self.playing.is_some()
        {
            self.playing = None;
            return self.next_video(error, cx);
        }
        if let Some(part) = self.part().cloned()
            && !self.skipped.contains(&part.start)
            && Core::get(cx).store.setting("player.skip").as_deref() == Some("auto")
        {
            self.skipped.push(part.start);
            self.undo = Some((self.state.position, Instant::now()));
            self.seek(part.end, cx);
        }
        self.pick_tracks(cx);
        if self.ahead.is_none()
            && !self.opening
            && near_end(self.state.position, self.state.duration)
            && let Some(ix) = neighbour(&self.entries, self.ix, true)
        {
            let next = video::prepare(Core::get(cx), self.work.clone(), self.entries[ix].clone());
            self.ahead = Some(cx.spawn(async move |_, _| next.await));
        }
        if self.saved.elapsed() > SAVE_EVERY {
            self.save(cx);
        }
        if self.state.ended && !was_ended && !self.opening {
            self.save(cx);
            let next = Core::get(cx).store.setting("player.next");
            if next.as_deref() != Some("0") && neighbour(&self.entries, self.ix, true).is_some() {
                self.go_on(next.as_deref() == Some("now"), cx);
            }
        }
        cx.notify();
    }

    /// The next episode is about to start, unless nobody seems to be there.
    fn go_on(&mut self, at_once: bool, cx: &mut Context<Self>) {
        self.alone += 1;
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
        self.saved = Instant::now();
        let (position, total) = (self.state.position, self.state.duration);
        if self.opening || total <= 0. || position < 1. {
            return;
        }
        let progress = Progress {
            entry: self.entry().key(),
            label: self.entry().label(self.work.kind),
            position,
            total,
            done: is_finished(position, total),
        };
        if let Err(error) = Core::get(cx).store.set_progress(&self.work, &progress) {
            log::error!("saving progress: {error}");
        }
    }

    /// Goes on with another episode in the same player.
    fn open_beside(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(ix) = neighbour(&self.entries, self.ix, forward) else { return };
        self.save(cx);
        if is_finished(self.state.position, self.state.duration) {
            Core::get(cx).finished(&self.work, &self.entries, self.ix);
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
        self.ahead = None;
        if let Some(mpv) = &self.mpv {
            mpv.command(&["stop"]);
            mpv.forget();
            self.state = mpv.state();
            self.prepared = self.state.loaded;
        }
        self.open(cx);
        self.find_parts(cx);
        self.show_controls(cx);
    }

    // Controls

    fn set(&self, name: &str, value: &str) {
        if let Some(mpv) = &self.mpv {
            mpv.set(name, value);
        }
    }

    fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        self.set("pause", if self.state.paused { "no" } else { "yes" });
        self.save(cx);
        self.show_controls(cx);
    }

    fn seek(&mut self, to: f64, cx: &mut Context<Self>) {
        let to = to.clamp(0., self.state.duration.max(0.));
        self.state.position = to;
        self.stay(cx);
        if let Some(mpv) = &self.mpv {
            mpv.command(&["seek", &format!("{to:.2}"), "absolute"]);
        }
        self.show_controls(cx);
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
        self.speed = speed;
        self.set("speed", &speed.to_string());
        keep_choice(&Core::get(cx), &self.work, "speed", &speed.to_string());
        self.show_controls(cx);
    }

    /// The next speed up or down.
    fn change_speed(&mut self, up: bool, cx: &mut Context<Self>) {
        let mut speeds = SPEEDS.into_iter();
        let now = self.speed;
        let next = if up { speeds.find(|speed| *speed > now) } else { speeds.rev().find(|speed| *speed < now) };
        if let Some(speed) = next {
            self.set_speed(speed, cx);
            say(format!("{speed}×"), cx);
        }
    }

    /// Twice as fast for as long as the picture is held.
    fn hold(&mut self, cx: &mut Context<Self>) {
        self.was_held = false;
        if self.state.paused || self.opening {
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
                mpv.command(&[
                    "screenshot-to-file",
                    &folder.join(format!("{name}.png")).to_string_lossy(),
                    "subtitles",
                ]);
                say(format!("Saved to {}.", folder.display()), cx);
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

    /// Someone is there.
    fn touched(&mut self, cx: &mut Context<Self>) {
        self.alone = 0;
        self.show_controls(cx);
    }

    fn show_controls(&mut self, cx: &mut Context<Self>) {
        self.controls = true;
        cx.notify();
        self.hiding = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2800)).await;
            this.update(cx, |player, cx| {
                // Paused, or choosing something: they stay.
                player.controls = player.state.paused || player.panel || player.frame.is_none();
                cx.notify();
            })
            .ok();
        });
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        self.alone = 0;
        let at = self.state.position;
        match event.keystroke.key.as_str() {
            "space" | "k" => self.toggle_pause(cx),
            "left" => self.seek(at - 5., cx),
            "right" => self.seek(at + 5., cx),
            "j" => self.seek(at - 10., cx),
            "l" => self.seek(at + 10., cx),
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
            "," | "." if self.state.paused => {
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

    /// Between a page of the app and a small window over the others.
    fn change_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = false;
        if self.small { pop_in(cx.entity(), window, cx) } else { pop_out(window, cx) }
    }

    /// A control that hands the keyboard back to the player once pressed.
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

    /// What a click does, and then hands the keyboard back to the player.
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
    }

    fn bottom(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let (at, total) = (self.state.position, self.state.duration);
        let player = cx.weak_entity();
        let fraction = if total > 0. { (at / total) as f32 } else { 0. };
        let track = slider("seek", "Position", fraction, cx, move |to, _, cx| {
            player.update(cx, |player, cx| player.seek(to as f64 * player.state.duration, cx)).ok();
        });
        let player = cx.weak_entity();
        let volume = slider("volume", "Volume", if self.muted { 0. } else { self.volume }, cx, move |to, _, cx| {
            player.update(cx, |player, cx| player.set_volume(to, cx)).ok();
        });
        let (pause, pause_label) = if self.state.paused { ("play", "Play") } else { ("pause", "Pause") };
        let speaker = if self.muted || self.volume == 0. { "volume-x" } else { "volume-2" };
        let beside = |forward| neighbour(&self.entries, self.ix, forward).is_some();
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
        // Kept in its place where there is no such episode, so that nothing moves between them.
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
                    .child(track.flex_1())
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
                            .when(!narrow, |el| el.child(or_gap(beside(false), previous)))
                            .child(self.control("sooner", "rewind", "Back 10 seconds", cx, |player, _, cx| {
                                player.seek(player.state.position - 10., cx)
                            }))
                            .child(play)
                            .child(self.control("later", "fast-forward", "Forward 10 seconds", cx, |player, _, cx| {
                                player.seek(player.state.position + 10., cx)
                            }))
                            .when(!narrow, |el| el.child(or_gap(beside(true), next))),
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
                .on_click(cx.listener(move |player, _, _, cx| player.change_hoster(ix, cx)))
        });
        let videos = self.videos.iter().enumerate().map(|(ix, video)| {
            chip(("video", ix), named(&video.title, ix), ix == self.video, cx).on_click(cx.listener(
                move |player, _, _, cx| {
                    player.start = player.state.position;
                    player.play(ix, cx);
                },
            ))
        });
        let speeds = SPEEDS.iter().enumerate().map(|(ix, speed)| {
            chip(("speed", ix), format!("{speed}×"), *speed == self.speed, cx)
                .on_click(cx.listener(move |player, _, _, cx| player.set_speed(*speed, cx)))
        });
        let subtitles = self.tracks("sub", "sid", true, cx);
        let written = !subtitles.is_empty();
        let sizes = [(0.75, "Small"), (1., "Normal"), (1.3, "Large"), (1.7, "Huge")].into_iter().enumerate();
        let sizes = sizes.filter(|_| written).map(|(ix, (size, label))| {
            chip(("subtitle-size", ix), label, size == self.subtitle_size, cx).on_click(cx.listener(
                move |player, _, _, cx| {
                    player.subtitle_size = size;
                    player.set("sub-scale", &size.to_string());
                    keep_choice(&Core::get(cx), &player.work, "subtitle-size", &size.to_string());
                    cx.notify();
                },
            ))
        });
        let delay = self.subtitle_delay;
        let delays = [("Sooner", -0.5), ("In time", -delay), ("Later", 0.5)].into_iter().enumerate();
        let delays = delays.filter(|_| written).map(|(ix, (label, by))| {
            let label = if ix == 1 && delay != 0. { format!("{delay:+} s") } else { label.to_owned() };
            chip(("subtitle-delay", ix), label, ix == 1, cx)
                .on_click(cx.listener(move |player, _, _, cx| player.set_delay(player.subtitle_delay + by, cx)))
        });
        let shapes = [(Shape::Whole, "Whole"), (Shape::Filled, "Fill"), (Shape::Stretched, "Stretch")];
        let shapes = shapes.into_iter().enumerate().map(|(ix, (shape, label))| {
            chip(("shape", ix), label, shape == self.shape, cx)
                .on_click(cx.listener(move |player, _, _, cx| player.set_shape(shape, cx)))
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
            .occlude()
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
            .children(group("Subtitle size", sizes.collect()))
            .children(group("Subtitle timing", delays.collect()))
            .children(group("Audio", audio))
            .children(group("Speed", speeds.collect()))
            .children(group("Picture", shapes.collect()))
            .when(self.playing.is_some(), |el| {
                el.child(
                    button("elsewhere", "Open in another player", Some("external-link"), Tone::Quiet, cx)
                        .on_click(cx.listener(|player, _, _, cx| player.open_elsewhere(cx))),
                )
            })
    }

    /// Hands what plays to the player the system has for it.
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
                .on_click(cx.listener(move |player, _, _, cx| player.pick(kind, property, "no", "off", cx)))
        });
        let choices = tracks.iter().map(|track| {
            let (id, name) = (track.id, track.name());
            chip((kind, id as usize), name.clone(), track.selected, cx)
                .on_click(cx.listener(move |player, _, _, cx| player.pick(kind, property, &id.to_string(), &name, cx)))
        });
        none.into_iter().chain(choices).collect()
    }

    /// Changes to a track, and to those named like it in what plays after.
    fn pick(&mut self, kind: &str, property: &str, id: &str, name: &str, cx: &mut Context<Self>) {
        self.set(property, id);
        self.picked[(kind == "audio") as usize] = true;
        keep_choice(&Core::get(cx), &self.work, kind, name);
        self.show_controls(cx);
    }

    /// The opening or ending playing now.
    fn part(&self) -> Option<&Chapter> {
        let at = self.state.position;
        let own = &self.playing.as_ref()?.timestamps;
        let parts = if own.is_empty() { &self.parts } else { own };
        parts.iter().find(|part| part.start <= at && at < part.end - 1. && part.skip_label().is_some())
    }

    /// The button over the picture, for a part to jump over or the episode after this one.
    fn offer(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if self.next.is_some() {
            return None;
        }
        if let Some((from, _)) = self.undo.filter(|(_, at)| at.elapsed() < UNDO) {
            let undo = button("undo", "Undo the skip", Some("rotate-ccw"), Tone::Quiet, cx);
            return Some(undo.on_click(cx.listener(move |player, _, _, cx| {
                player.undo = None;
                player.seek(from, cx);
            })));
        }
        let part = self.part().filter(|_| Core::get(cx).store.setting("player.skip").as_deref() != Some("off"));
        if let Some((label, end)) = part.and_then(|part| Some((part.skip_label()?, part.end))) {
            let skip = button("skip", label, Some("skip-forward"), Tone::Primary, cx);
            return Some(skip.on_click(cx.listener(move |player, _, _, cx| player.seek(end, cx))));
        }
        let State { position, duration, .. } = self.state;
        let near = duration > 300. && duration - position < CREDITS;
        (near && !self.opening && neighbour(&self.entries, self.ix, true).is_some()).then(|| {
            button("skip", "Next episode", Some("skip-forward"), Tone::Primary, cx)
                .on_click(cx.listener(|player, _, _, cx| player.open_beside(true, cx)))
        })
    }

    /// What comes after an episode that is over.
    fn after(&self, cx: &mut Context<Self>) -> Option<Div> {
        let next = &self.entries[neighbour(&self.entries, self.ix, true)?];
        let label = next.label(self.work.kind);
        let (title, about) = match self.next.as_ref()? {
            Next::In(left) => (label, format!("Starts in {left}")),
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

    /// The few controls that fit a small window.
    fn small_controls(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (pause, label) = if self.state.paused { ("play", "Play") } else { ("pause", "Pause") };
        let fraction = if self.state.duration > 0. { self.state.position / self.state.duration } else { 0. };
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
                        player.seek(player.state.position - 10., cx)
                    }))
                    .child(self.control("pause", pause, label, cx, |player, _, cx| player.toggle_pause(cx)))
                    .child(self.control("later", "fast-forward", "Forward 10 seconds", cx, |player, _, cx| {
                        player.seek(player.state.position + 10., cx)
                    })),
            )
            .child(div().absolute().left_0().bottom_0().h(px(4.)).w(relative(fraction as f32)).bg(colors.accent))
    }
}

/// How the picture sits in a window of another shape.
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
        let room = window.viewport_size();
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
            Some(centre.p(px(24.)).child(notice(Pose::Worry, "This episode did not open", error, cx).children(again)))
        } else if self.opening || self.state.waiting {
            Some(centre.child(loading("player-loading", cx)))
        } else {
            self.after(cx).map(|after| centre.child(after))
        };
        let controls = self.controls || self.error.is_some() || self.opening;
        let skip = self.offer(cx);
        let small = self.small;
        div()
            .id("player")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|_, _: &Back, window, cx| {
                if window.is_fullscreen() {
                    window.toggle_fullscreen();
                } else {
                    cx.propagate();
                }
            }))
            .on_mouse_move(cx.listener(|player, _, _, cx| player.touched(cx)))
            .relative()
            .size_full()
            .bg(black())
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
                el.child(bar.on_mouse_move(cx.listener(|player, _, _, cx| player.touched(cx))))
            })
            .when(self.held, |el| {
                let fast = fact("2× while you hold", cx);
                el.child(div().absolute().top(px(28.)).left_0().right_0().flex().justify_center().child(fast))
            })
            .when(controls && !small, |el| {
                let (top, bottom) = (self.top(window, cx), self.bottom(window, cx));
                // They hide the player from the pointer, which has to keep them up itself.
                let stay = |bar: Div| bar.occlude().on_mouse_move(cx.listener(|player, _, _, cx| player.touched(cx)));
                el.child(stay(top)).when(self.playing.is_some(), |el| el.child(stay(bottom)))
            })
            .children(
                skip.filter(|_| !small).map(|button| {
                    button.occlude().absolute().right(px(30.)).bottom(px(if controls { 156. } else { 40. }))
                }),
            )
            .when(self.panel && controls, |el| el.child(self.options(window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{Video, playlist};
    use serde_json::json;

    #[test]
    fn a_playlist_has_what_the_site_asks_for() {
        let video = json!({ "id": "1", "url": "https://a.test/1.m3u8", "headers": { "Referer": "https://a.test/\n#x", "X": "1" } });
        let text = playlist(&serde_json::from_value::<Video>(video).unwrap(), "One · Episode 1");
        let lines = ["#EXTM3U", "#EXTINF:-1,One · Episode 1", "#EXTVLCOPT:http-referrer=https://a.test/ #x"];
        assert_eq!(text, format!("{}\nhttps://a.test/1.m3u8\n", lines.join("\n")));
    }
}
