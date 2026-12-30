use super::*;

impl Player {
    pub(super) fn keep_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn settle(&mut self) {
        self.stuck = 0;
        self.other_task = Task::ready(());
    }

    pub(super) fn keep_place(&mut self) {
        if !self.opening && self.error.is_none() {
            self.start = self.place();
        }
    }

    pub(super) fn share(&mut self, party: &Party, cx: &mut Context<Self>) {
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
}
