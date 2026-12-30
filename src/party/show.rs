use super::*;

impl Party {
    pub fn scene(&self) -> Scene {
        self.state.lock().unwrap().scene
    }

    pub fn show(&self) -> Option<Show> {
        let mut show = *self.state.lock().unwrap().show.clone()?;
        if !self.hosts {
            show.video = share::at_home(&show.video, &self.home.lock().unwrap());
        }
        Some(show)
    }

    pub fn show_number(&self) -> Option<u64> {
        self.state.lock().unwrap().show.as_ref().map(|show| show.number)
    }

    pub fn waits_for(&self) -> Option<String> {
        let state = self.state.lock().unwrap();
        if !state.scene.playing || !state.scene.held {
            return None;
        }
        let late = state.members.iter().filter(|member| member.late);
        let (mine, others): (Vec<_>, Vec<_>) = late.map(|member| member.id).partition(|id| *id == state.me);
        let others: Vec<_> = others.into_iter().map(name).collect();
        Some(match others.split_last() {
            None if mine.is_empty() => "Waiting until everybody has the picture".into(),
            None => "The others wait until you have the picture".into(),
            Some((one, [])) => format!("Waiting until {one} has the picture"),
            Some((last, rest)) => format!("Waiting until {} and {last} have the picture", rest.join(", ")),
        })
    }

    pub fn act(&self, act: Act) {
        if self.hosts {
            return self.apply(HOST, act);
        }
        let mut state = self.state.lock().unwrap();
        let now = self.now(&state);
        state.scene.act(act, now);
        state.acts += 1;
        let number = state.acts;
        drop(state);
        self.ask(Up::Did { number, act });
        self.changed();
    }

    pub fn wishes(&self) -> Vec<Act> {
        std::mem::take(&mut self.state.lock().unwrap().wishes)
    }

    pub fn steer(&self, follower: &mut Follower, shown: &Shown) -> Vec<Order> {
        self.watch(true);
        let mut state = self.state.lock().unwrap();
        if state.stage != Stage::On || state.show.is_none() || !self.hosts && !state.clock.is_set() {
            return Vec::new();
        }
        let now = self.now(&state);
        let (orders, ready) = follower.steer(&state.scene, shown, now);
        if self.own_now() > state.noted + NOTED {
            state.noted = self.own_now();
            let off = shown.position - state.scene.position(now);
            let waits = if state.scene.playing && state.scene.held { ", waiting" } else { "" };
            log::info!("in step: at {:.1}, {off:+.2} s off{waits}", shown.position);
        }
        let ready = (state.scene.place, ready);
        if state.ready != ready {
            state.ready = ready;
            state.ready_since = self.own_now();
            drop(state);
            self.ask(Up::Ready { place: ready.0, ready: ready.1 });
        }
        orders
    }

    pub fn present(&self, title: &str, label: &str, beside: [bool; 2], video: &Video, at: f64) -> Result<u64> {
        ensure!(self.hosts, "Only who started the party chooses what plays.");
        self.library.clear();
        let lent = self.library.lend(video);
        let mut state = self.state.lock().unwrap();
        let video = match lent {
            Ok(video) => video,
            Err(error) => {
                (state.show, state.between) = (None, false);
                self.tell_guests(&state, |_| Down::Show(None));
                drop(state);
                self.changed();
                return Err(error);
            }
        };
        self.drop_book(&mut state);
        state.shows += 1;
        state.between = false;
        let number = state.shows;
        let [previous, next] = beside;
        state.show = Some(Box::new(Show { number, title: title.into(), label: label.into(), previous, next, video }));
        let speed = if state.scene.speed > 0. { state.scene.speed } else { 1. };
        state.scene = Scene { speed, ..Scene::open(state.scene.place + 1, at) };
        state.held_since = self.own_now();
        state.counts = true;
        state.guests.values_mut().for_each(|guest| guest.counts = true);
        self.tell_guests(&state, |_| Down::Show(state.show.clone()));
        self.tell_scene(&state);
        drop(state);
        self.watch(true);
        self.changed();
        Ok(number)
    }

    pub fn parts(&self, number: u64, parts: &[Chapter]) {
        let mut state = self.state.lock().unwrap();
        if let Some(show) = state.show.as_mut().filter(|show| show.number == number && show.video.timestamps.is_empty())
        {
            show.video.timestamps = parts.to_vec();
            self.tell_guests(&state, |_| Down::Show(state.show.clone()));
        }
    }

    pub fn put_off(&self, number: u64) {
        let mut state = self.state.lock().unwrap();
        if state.show.as_ref().is_some_and(|show| show.number == number) {
            let now = self.now(&state);
            state.scene.hold(now);
            state.scene.playing = true;
            state.between = true;
            self.tell_scene(&state);
            drop(state);
            self.changed();
        }
    }

    pub fn put_away(&self, number: u64) {
        let mut state = self.state.lock().unwrap();
        if state.show.as_ref().is_some_and(|show| show.number == number) {
            state.show = None;
            state.between = false;
            self.library.clear();
            self.tell_guests(&state, |_| Down::Show(None));
            drop(state);
            self.changed();
        }
    }
}
