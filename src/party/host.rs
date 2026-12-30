use super::*;

impl Party {
    pub(super) fn tell_guests(&self, state: &State, what: impl Fn(&Guest) -> Down) {
        for guest in state.guests.values() {
            guest.down.send(what(guest)).ok();
        }
    }

    pub(super) fn tell_scene(&self, state: &State) {
        self.tell_guests(state, |guest| Down::Scene { scene: state.scene, heard: guest.heard });
    }

    pub(super) fn apply(&self, who: u8, act: Act) {
        if !act.is_sane() {
            return;
        }
        let mut state = self.state.lock().unwrap();
        if state.show.is_none() || state.between {
            return;
        }
        let now = self.now(&state);
        if matches!(act, Act::Next | Act::Previous) {
            state.wishes.push(act);
        }
        state.scene.act(act, now);
        state.held_since = now;
        self.settle(&mut state, now);
        self.tell_scene(&state);
        let others = !state.guests.is_empty();
        drop(state);
        self.changed();
        if others {
            self.announce(who, act.told());
        }
    }

    pub(super) fn announce(&self, who: u8, what: &str) {
        let text = format!("{} {what}", name(who));
        let state = self.state.lock().unwrap();
        for (id, guest) in &state.guests {
            if *id != who {
                guest.down.send(Down::Told(text.clone())).ok();
            }
        }
        drop(state);
        if who != HOST {
            self.say(text);
        }
    }

    pub(super) fn settle(&self, state: &mut State, now: f64) -> bool {
        if state.show.is_none() || state.between || !state.scene.playing {
            return false;
        }
        let (place, held, waited) = (state.scene.place, state.scene.held, now - state.held_since);
        let watching: Vec<u8> = state.members.iter().filter(|member| member.watching).map(|member| member.id).collect();
        let host = (HOST, state.ready, state.ready_since, &mut state.counts);
        let guests = state.guests.iter_mut().map(|(id, guest)| (*id, guest.ready, guest.since, &mut guest.counts));
        let mut late = Vec::new();
        for (id, ready, since, counts) in std::iter::once(host).chain(guests) {
            let (here, ready) = (watching.contains(&id), ready == (place, true));
            *counts |= here && ready && now - since > STEADY;
            if held && !ready && waited > if here { WAITS } else { ARRIVES } {
                *counts = false;
            }
            if *counts && !ready && (held || now - since > STALLED) {
                late.push(id);
            }
        }
        let turns = if held { late.is_empty() } else { !late.is_empty() && now >= state.scene.since + LEAD };
        if turns && held {
            log::info!("going on at {:.1}, {waited:.1} s later", state.scene.at);
            state.scene.go_on(now);
        } else if turns {
            log::info!("waiting for {late:?} at {:.1}", state.scene.position(now));
            state.scene.hold(now);
            state.held_since = now;
        }
        let mut named = false;
        for member in &mut state.members {
            let is_late = state.scene.held && late.contains(&member.id);
            named |= std::mem::replace(&mut member.late, is_late) != is_late;
        }
        if named {
            self.tell_guests(state, |_| Down::Members(state.members.clone()));
        }
        turns || named
    }

    pub(super) fn member_is(&self, id: u8, muted: bool, watching: bool) {
        let mut state = self.state.lock().unwrap();
        if let Some(member) = state.members.iter_mut().find(|member| member.id == id) {
            (member.muted, member.watching) = (muted, watching);
        }
        let now = self.own_now();
        let State { guests, counts, ready_since, .. } = &mut *state;
        let (counts, since) = match guests.get_mut(&id) {
            Some(guest) => (&mut guest.counts, &mut guest.since),
            None => (counts, ready_since),
        };
        *counts &= watching;
        if !*counts {
            *since = now;
        }
        self.tell_guests(&state, |_| Down::Members(state.members.clone()));
        drop(state);
        self.changed();
    }

    pub(super) async fn host(self: Arc<Self>, endpoint: Endpoint, token: [u8; 32]) {
        self.state.lock().unwrap().stage = Stage::On;
        self.changed();
        let mut guests = JoinSet::new();
        let mut look = tokio::time::interval(LOOK);
        while !self.over.load(Relaxed) {
            tokio::select! {
                incoming = endpoint.accept() => {
                    let Some(incoming) = incoming else { break };
                    while guests.try_join_next().is_some() {}
                    if guests.len() >= 32 {
                        incoming.refuse();
                        continue;
                    }
                    let party = self.clone();
                    guests.spawn(async move {
                        if let Err(error) = party.welcome(incoming, token).await {
                            log::info!("someone did not get in: {error:#}");
                        }
                    });
                }
                _ = look.tick() => {
                    let mut state = self.state.lock().unwrap();
                    let now = self.now(&state);
                    if self.settle(&mut state, now) {
                        self.tell_scene(&state);
                        drop(state);
                        self.changed();
                    }
                }
            }
        }
        self.close();
        timeout(Duration::from_secs(3), endpoint.close()).await.ok();
    }

    async fn welcome(self: &Arc<Self>, incoming: Incoming, token: [u8; 32]) -> Result<()> {
        let line = timeout(PATIENCE, incoming).await??;
        let (mut send, mut recv) = timeout(PATIENCE, line.accept_bi()).await??;
        let Up::Hello { token: theirs, was } = timeout(PATIENCE, wire::read(&mut recv)).await?? else {
            bail!("They did not say hello.");
        };
        if theirs != token {
            line.close(VarInt::from_u32(REFUSED), b"wrong code");
            bail!("They did not know the code.");
        }
        let (down, said) = unbounded_channel();
        let who = line.remote_id();
        let (id, is_back) = {
            let mut state = self.state.lock().unwrap();
            let back = state.guests.iter().find(|(_, guest)| guest.who == who).map(|(id, _)| *id);
            state.members.retain(|member| Some(member.id) != back);
            let taken = |id: u8| state.members.iter().any(|member| member.id == id);
            let id = back.or(was).filter(|id| !taken(*id) && usize::from(*id) < MOST);
            let id = id.or_else(|| (1..MOST as u8).find(|id| !taken(*id)));
            if let Some(id) = id {
                let far = is_far(&line);
                state.members.push(Member { id, muted: false, watching: false, far, late: false });
                state.members.sort_by_key(|member| member.id);
                let ready = (0, false);
                let guest = Guest { who, down: down.clone(), heard: 0, ready, since: 0., counts: false };
                state.guests.insert(id, guest);
                for message in
                    [Down::Welcome(id), Down::Show(state.show.clone()), Down::Scene { scene: state.scene, heard: 0 }]
                {
                    down.send(message).ok();
                }
                if state.book.is_some() {
                    down.send(Down::Book(state.book.clone())).ok();
                    down.send(Down::Turn(state.turn)).ok();
                    self.tell_places(&state);
                }
                self.tell_guests(&state, |_| Down::Members(state.members.clone()));
            }
            (id, back.is_some())
        };
        let Some(id) = id else {
            wire::write(&mut send, &Down::No("This party is full.".into())).await?;
            send.finish()?;
            timeout(PATIENCE, line.closed()).await.ok();
            return Ok(());
        };
        {
            let mut lines = self.lines.write().unwrap();
            for (_, old) in lines.extract_if(.., |(other, _)| *other == id) {
                old.close(VarInt::from_u32(0), b"back on another line");
            }
            lines.push((id, line.clone()));
        }
        self.talk();
        if is_back {
            self.changed();
        } else {
            self.announce(id, "is here");
        }
        let telling = tokio::spawn(tell_all(send, said));
        let hears = async {
            loop {
                match wire::read(&mut recv).await? {
                    Up::Hello { .. } => bail!("They said hello twice."),
                    Up::Ping(asked) => drop(down.send(Down::Pong { asked, now: self.own_now() })),
                    Up::Did { number, act } => {
                        if let Some(guest) = self.state.lock().unwrap().guests.get_mut(&id) {
                            guest.heard = number;
                        }
                        self.apply(id, act);
                    }
                    Up::Ready { place, ready } => {
                        let now = self.own_now();
                        if let Some(guest) = self.state.lock().unwrap().guests.get_mut(&id) {
                            (guest.ready, guest.since) = ((place, ready), now);
                        }
                    }
                    Up::Am { muted, watching } => {
                        self.member_is(id, muted, watching);
                    }
                    Up::Say(line) => self.pass_on(id, line),
                    Up::At { book, at, leads } => self.turned(id, book, at, leads),
                    Up::Beside { book, forward } => self.beside(id, book, forward),
                }
            }
        };
        let speaks = async {
            loop {
                let packet = line.read_datagram().await?;
                self.mixer.hear(id, &packet);
                let packet = Bytes::from([&[id], &packet[..]].concat());
                for (other, line) in self.lines.read().unwrap().iter() {
                    if *other != id {
                        line.send_datagram(packet.clone()).ok();
                    }
                }
            }
        };
        let asks = async {
            loop {
                let (send, recv) = line.accept_bi().await?;
                let library = self.library.clone();
                tokio::spawn(async move {
                    if let Err(error) = library.serve(send, recv).await {
                        log::debug!("a part was not sent: {error:#}");
                    }
                });
            }
        };
        let far = async {
            loop {
                sleep(Duration::from_secs(1)).await;
                let far = is_far(&line);
                let mut state = self.state.lock().unwrap();
                let member = state.members.iter_mut().find(|member| member.id == id);
                if let Some(member) = member.filter(|member| member.far != far) {
                    member.far = far;
                    self.tell_guests(&state, |_| Down::Members(state.members.clone()));
                    drop(state);
                    self.changed();
                }
            }
        };
        let ended: Result<()> = tokio::select! {
            ended = hears => ended,
            ended = speaks => ended,
            ended = asks => ended,
            () = far => Ok(()),
        };
        telling.abort();
        self.lines.write().unwrap().retain(|(_, other)| other.stable_id() != line.stable_id());
        line.close(VarInt::from_u32(OVER), b"over");
        let members: Vec<u8> = {
            let mut state = self.state.lock().unwrap();
            if state.guests.get(&id).is_none_or(|guest| !guest.down.same_channel(&down)) {
                return ended;
            }
            state.guests.remove(&id);
            state.members.retain(|member| member.id != id);
            state.places.remove(&id);
            self.tell_places(&state);
            self.tell_guests(&state, |_| Down::Members(state.members.clone()));
            state.members.iter().map(|member| member.id).collect()
        };
        self.mixer.listen_to(&members);
        if members.len() == 1 {
            self.sound.lock().unwrap().take();
        }
        self.announce(id, "left");
        self.changed();
        ended
    }
}
