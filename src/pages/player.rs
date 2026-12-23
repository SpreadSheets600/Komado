//! The desktop video player: mpv's picture under Komado's own controls.

use crate::app::{Back, Route, back, swap};
use crate::core::Core;
use crate::downloads;
use crate::extensions::from_any;
use crate::model::{Entry, Progress, Work, neighbour};
use crate::mpv::{Mpv, State, Track};
use crate::theme::palette;
use crate::ui::*;
use crate::video::{Stream, Video, clock, is_finished, preferred};
use anyhow::Result;
use futures::StreamExt;
use gpui::{prelude::*, *};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const SAVE_EVERY: Duration = Duration::from_secs(5);
const SPEEDS: [f64; 6] = [0.75, 1., 1.25, 1.5, 1.75, 2.];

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
    controls: bool,
    panel: bool,
    hiding: Task<()>,
    open_task: Task<()>,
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
        let awake = cx.prevent_idle_sleep("Playing video");
        let awake = cx.spawn(async move |_, _| {
            match awake.await {
                // Held until the player closes and drops this task.
                Ok(_guard) => futures::future::pending::<()>().await,
                Err(error) => log::warn!("the screen may turn off: {error}"),
            }
        });
        let closed = cx.on_release(|player, cx| {
            player.save(cx);
            if is_finished(player.state.position, player.state.duration) {
                downloads::finished(Core::get(cx), player.work.clone(), player.entries.clone(), player.ix);
            }
        });
        let key = entries[ix].key();
        let progress = core.store.progress(&work.key).unwrap_or_default();
        let mut player = Self {
            focus: cx.focus_handle(),
            start: progress.get(&key).filter(|p| !p.done).map_or(0., |p| p.position),
            volume: core.store.setting("volume").and_then(|v| v.parse().ok()).unwrap_or(1.),
            work,
            entries,
            ix,
            stream: None,
            hoster: 0,
            videos: Vec::new(),
            video: 0,
            playing: None,
            opening: mpv.is_some(),
            mpv,
            state: State::default(),
            frame: None,
            prepared: 0,
            error,
            muted: false,
            speed: 1.,
            controls: true,
            panel: false,
            hiding: Task::ready(()),
            open_task: Task::ready(()),
            saved: Instant::now(),
            _updates: updates,
            _awake: awake,
            _closed: closed,
        };
        if player.mpv.is_some() {
            player.open(cx);
            player.show_controls(cx);
        }
        player
    }

    fn entry(&self) -> &Entry {
        &self.entries[self.ix]
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        let (core, work, entry) = (Core::get(cx), self.work.clone(), self.entry().clone());
        if let Some(video) = downloads::video(&core, &work, &entry) {
            self.opening = true;
            self.error = None;
            return self.load(video);
        }
        self.fetch(cx, async move {
            let ask = async |work: &Work, entry: &Entry| {
                let stream = Stream::open(core.clone(), work, entry).await?;
                let (hoster, videos) = stream.first().await?;
                anyhow::Ok((stream, hoster, videos))
            };
            from_any(&core, &work, &entry, ask).await
        });
    }

    fn change_hoster(&mut self, hoster: usize, cx: &mut Context<Self>) {
        let Some(stream) = self.stream.clone() else { return };
        self.start = self.state.position;
        self.fetch(cx, async move {
            let videos = stream.videos(&stream.hosters[hoster]).await?;
            Ok((stream, hoster, videos))
        });
    }

    fn fetch(
        &mut self,
        cx: &mut Context<Self>,
        videos: impl Future<Output = Result<(Stream, usize, Vec<Video>)>> + 'static,
    ) {
        self.opening = true;
        self.error = None;
        cx.notify();
        self.open_task = cx.spawn(async move |this, cx| {
            let found = videos.await;
            this.update(cx, |player, cx| match found {
                Ok((stream, hoster, videos)) => {
                    let first = preferred(&videos);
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
                Ok(video) => player.load(video),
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

    fn load(&mut self, video: Video) {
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
        mpv.set("pause", "no");
        mpv.open(&video.url);
        self.playing = Some(video);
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
        if self.saved.elapsed() > SAVE_EVERY {
            self.save(cx);
        }
        if self.state.ended && !was_ended && !self.opening {
            self.save(cx);
            self.open_beside(true, window, cx);
        }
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

    fn open_beside(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = neighbour(&self.entries, self.ix, forward) {
            swap(Route::Entry { work: self.work.clone(), entries: self.entries.clone(), ix }, window, cx);
        }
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
            "n" => self.open_beside(true, window, cx),
            "p" => self.open_beside(false, window, cx),
            _ => return,
        }
        cx.stop_propagation();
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
        icon_button(id, name, label, cx).on_click(cx.listener(move |player, event: &ClickEvent, window, cx| {
            on_click(player, window, cx);
            if !event.is_keyboard() {
                window.focus(&player.focus, cx);
            }
        }))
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
            .gap(px(10.))
            .child(icon_button("back", "arrow-left", "Back", cx).on_click(|_, window, cx| back(window, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::BOLD)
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
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .pt(px(70.))
            .pb(px(16.))
            .px(px(if narrow { 12. } else { 30. }))
            .bg(linear_gradient(
                0.,
                linear_color_stop(black().opacity(0.85), 0.),
                linear_color_stop(black().opacity(0.), 1.),
            ))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(track)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        self.control("pause", pause, pause_label, cx, |player, _, cx| player.toggle_pause(cx))
                            .bg(colors.text.opacity(0.14)),
                    )
                    .when(beside(false), |el| {
                        el.child(self.control("previous", "skip-back", "Previous episode", cx, |player, window, cx| {
                            player.open_beside(false, window, cx)
                        }))
                    })
                    .when(beside(true), |el| {
                        el.child(self.control("next", "skip-forward", "Next episode", cx, |player, window, cx| {
                            player.open_beside(true, window, cx)
                        }))
                    })
                    .child(self.control("mute", speaker, "Mute", cx, |player, _, cx| player.toggle_mute(cx)))
                    .when(!narrow, |el| el.child(volume.w(px(96.)).mx(px(8.))))
                    .child(
                        div()
                            .px(px(10.))
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.text)
                            .child(format!("{} / {}", clock(at), clock(total))),
                    )
                    .child(div().flex_1())
                    .child(self.control("options", "settings", "Quality, subtitles and speed", cx, |player, _, cx| {
                        player.panel = !player.panel;
                        player.show_controls(cx);
                    }))
                    .child(self.control("fullscreen", "maximize", "Full screen", cx, |_, window, _| {
                        window.toggle_fullscreen()
                    })),
            )
    }

    fn options(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let group = |title: &'static str, chips: Vec<Stateful<Div>>| {
            (chips.len() > 1).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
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
            chip(("speed", ix), format!("{speed}×"), *speed == self.speed, cx).on_click(cx.listener(
                move |player, _, _, cx| {
                    player.speed = *speed;
                    player.set("speed", &speed.to_string());
                    cx.notify();
                },
            ))
        });
        let subtitles = self.tracks("sub", "sid", true, cx);
        let audio = self.tracks("audio", "aid", false, cx);
        div()
            .id("options")
            .absolute()
            .right(px(if compact(window) { 12. } else { 30. }))
            .bottom(px(124.))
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
            .gap(px(22.))
            .children(group("Server", hosters.collect()))
            .children(group("Quality", videos.collect()))
            .children(group("Subtitles", subtitles))
            .children(group("Audio", audio))
            .children(group("Speed", speeds.collect()))
    }

    fn tracks(&self, kind: &'static str, property: &'static str, off: bool, cx: &Context<Self>) -> Vec<Stateful<Div>> {
        let tracks: Vec<&Track> = self.state.tracks.iter().filter(|track| track.kind == kind).collect();
        let none = (off && !tracks.is_empty()).then(|| {
            chip((kind, 0usize), "Off", tracks.iter().all(|track| !track.selected), cx)
                .on_click(cx.listener(move |player, _, _, _| player.set(property, "no")))
        });
        let choices = tracks.iter().map(|track| {
            let id = track.id;
            chip((kind, id as usize), track.name(), track.selected, cx)
                .on_click(cx.listener(move |player, _, _, _| player.set(property, &id.to_string())))
        });
        none.into_iter().chain(choices).collect()
    }

    fn skip(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let at = self.state.position;
        let part = self.playing.as_ref()?.timestamps.iter().find(|part| part.start <= at && at < part.end - 1.)?;
        let end = part.end;
        Some(
            button("skip", part.skip_label()?, Some("skip-forward"), Tone::Primary, cx)
                .on_click(cx.listener(move |player, _, _, cx| player.seek(end, cx))),
        )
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
            Some(
                centre
                    .p(px(24.))
                    .child(notice("triangle-alert", "This episode did not open", error, cx).children(again)),
            )
        } else if self.opening || self.state.waiting {
            Some(centre.child(loading("player-loading", cx)))
        } else {
            None
        };
        let controls = self.controls || self.error.is_some() || self.opening;
        let skip = self.skip(cx);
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
            .on_mouse_move(cx.listener(|player, _, _, cx| player.show_controls(cx)))
            .relative()
            .size_full()
            .bg(black())
            .child(
                div()
                    .id("picture")
                    .size_full()
                    .children(self.frame.clone().map(|frame| img(frame).size_full().object_fit(ObjectFit::Contain)))
                    .on_click(cx.listener(|player, event: &ClickEvent, window, cx| {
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
            .when(controls, |el| {
                let (top, bottom) = (self.top(window, cx), self.bottom(window, cx));
                // They hide the player from the pointer, which has to keep them up itself.
                let stay =
                    |bar: Div| bar.occlude().on_mouse_move(cx.listener(|player, _, _, cx| player.show_controls(cx)));
                el.child(stay(top)).when(self.playing.is_some(), |el| el.child(stay(bottom)))
            })
            .children(
                skip.map(|button| {
                    button.occlude().absolute().right(px(30.)).bottom(px(if controls { 132. } else { 40. }))
                }),
            )
            .when(self.panel && controls, |el| el.child(self.options(window, cx)))
    }
}
