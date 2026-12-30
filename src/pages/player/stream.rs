use super::*;

impl Player {
    fn is_stuck(&self) -> bool {
        self.opening || (!self.state.paused && (self.state.waiting || self.state.seeking))
    }

    pub(super) fn keep_flowing(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn forget(&mut self) {
        self.sought = None;
        if let Some(mpv) = &self.mpv {
            mpv.command(&["stop"]);
            mpv.forget();
            self.state = mpv.state();
            self.prepared = self.state.loaded;
        }
    }

    pub(super) fn open(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn find_parts(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn change_hoster(&mut self, hoster: usize, cx: &mut Context<Self>) {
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

    pub(super) fn play(&mut self, ix: usize, cx: &mut Context<Self>) {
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

    pub(super) fn next_video(&mut self, error: String, cx: &mut Context<Self>) {
        if self.video + 1 < self.videos.len() {
            log::warn!("video {} failed: {error}", self.video);
            self.play(self.video + 1, cx);
        } else {
            self.move_on(Some(error), cx);
        }
    }

    pub(super) fn load(&mut self, video: Video, cx: &mut Context<Self>) {
        self.glimpse = None;
        self.playing = Some(video);
        if let Some(party) = &party::get().filter(|party| !self.guest && party.hosts) {
            self.share(party, cx);
        }
        self.begin(cx);
    }

    pub(super) fn begin(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn dress(&self, cx: &App) {
        let Some(mpv) = &self.mpv else { return };
        for (name, value) in cx.global::<Style>().options() {
            mpv.set(name, &value);
        }
        self.lift(cx);
    }

    pub(super) fn lift(&self, cx: &App) {
        self.set("sub-pos", &cx.global::<Style>().place(self.controls && !self.small));
    }

    pub(super) fn pick_tracks(&mut self, cx: &App) {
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
}

pub(super) fn playlist(video: &Video, title: &str) -> String {
    let line = |text: &str| text.replace(['\r', '\n'], " ");
    let headers = video.headers.iter().filter_map(|(name, value)| match name.to_lowercase().as_str() {
        "referer" => Some(format!("#EXTVLCOPT:http-referrer={}\n", line(value))),
        "user-agent" => Some(format!("#EXTVLCOPT:http-user-agent={}\n", line(value))),
        _ => None,
    });
    format!("#EXTM3U\n#EXTINF:-1,{}\n{}{}\n", line(title), headers.collect::<String>(), line(&video.url))
}
