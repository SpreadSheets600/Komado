use super::*;

impl Party {
    pub(super) async fn visit(
        self: &Arc<Self>,
        endpoint: &Endpoint,
        host: EndpointAddr,
        token: [u8; 32],
    ) -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let mut secret = [0; 12];
        getrandom::fill(&mut secret).map_err(|error| anyhow!("No random numbers: {error}"))?;
        let path: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
        let path = format!("/{path}/");
        *self.home.lock().unwrap() = format!("http://{}{path}", listener.local_addr()?);
        let party = Arc::downgrade(self);
        let line = move || party.upgrade()?.lines.read().unwrap().first().map(|(_, line)| line.clone());
        let door = tokio::spawn(share::doorway(listener, path, line));
        let mut was = None;
        let mut until = Instant::now() + REACHES;
        let ended = loop {
            if self.over.load(Relaxed) {
                break Ok(());
            }
            let left = until.saturating_duration_since(Instant::now());
            let calling = async {
                let line = endpoint.connect(host.clone(), ALPN).await.map_err(why_refused)?;
                self.stay(&line, token, &mut was).await
            };
            let on = self.stage() == Stage::On;
            let ended = tokio::select! {
                ended = calling => ended,
                () = self.gives_up(until), if !on => Err(anyhow!("Nobody answered.")),
            };
            self.lines.write().unwrap().clear();
            *self.up.lock().unwrap() = None;
            if self.over.load(Relaxed) {
                break Ok(());
            }
            let error = ended.err().unwrap_or_else(|| anyhow!("The connection ended."));
            if let Some(last) = error.downcast_ref::<Last>() {
                break Err(anyhow!("{}", last.0));
            }
            if self.lose() {
                until = Instant::now() + REACHES;
            } else if left.is_zero() {
                let text = match was {
                    Some(_) => "The connection to the party was lost.",
                    None => "Nobody has a party with this code, or it cannot be reached from here.",
                };
                break Err(anyhow!(text));
            }
            self.changed();
            log::info!("trying again: {error:#}");
            sleep(Duration::from_millis(700)).await;
        };
        door.abort();
        self.close();
        timeout(Duration::from_secs(3), endpoint.close()).await.ok();
        ended
    }

    fn lose(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        let was_on = state.stage == Stage::On;
        if was_on {
            state.stage = Stage::Lost;
        }
        was_on
    }

    async fn gives_up(&self, until: Instant) {
        while Instant::now() < until && !self.over.load(Relaxed) || self.stage() == Stage::On {
            sleep(Duration::from_millis(200)).await;
        }
    }

    async fn stay(self: &Arc<Self>, line: &Connection, token: [u8; 32], was: &mut Option<u8>) -> Result<()> {
        let (mut send, mut recv) = line.open_bi().await?;
        wire::write(&mut send, &Up::Hello { token, was: *was }).await?;
        let first = wire::read(&mut recv).await;
        let me = match first {
            Ok(Down::Welcome(me)) => me,
            Ok(Down::No(why)) => return Err(Last(why).into()),
            Ok(_) => bail!("They did not say hello."),
            Err(error) => return Err(why_ended(line).unwrap_or(error)),
        };
        let (up, said) = unbounded_channel();
        {
            let mut line = self.up.lock().unwrap();
            let mut state = self.state.lock().unwrap();
            state.stage = Stage::On;
            state.me = me;
            state.clock = Clock::default();
            state.ready = (0, false);
            state.acts = 0;
            for mut unsent in std::mem::take(&mut state.unsent) {
                if let Up::Did { number, .. } = &mut unsent {
                    state.acts += 1;
                    *number = state.acts;
                }
                up.send(unsent).ok();
            }
            *line = Some(up.clone());
        }
        *was = Some(me);
        *self.lines.write().unwrap() = vec![(HOST, line.clone())];
        self.talk();
        self.tell_about_me();
        let telling = tokio::spawn(tell_all(send, said));
        let pings = async {
            for turn in 0_u32.. {
                if up.send(Up::Ping(self.own_now())).is_err() {
                    return;
                }
                sleep(if turn < 6 { PINGS / 15 } else { PINGS }).await;
            }
        };
        let hears = async {
            loop {
                let down: Down = wire::read(&mut recv).await?;
                self.take(down);
            }
        };
        let voices = async {
            loop {
                let packet = line.read_datagram().await?;
                if let Some((from, packet)) = packet.split_first() {
                    self.mixer.hear(*from, packet);
                }
            }
        };
        let ended: Result<()> = tokio::select! {
            ended = hears => ended,
            ended = voices => ended,
            () = pings => Ok(()),
        };
        telling.abort();
        match why_ended(line) {
            Some(error) => Err(error),
            None => ended,
        }
    }

    pub(super) fn take(&self, down: Down) {
        let mut state = self.state.lock().unwrap();
        match down {
            Down::Pong { asked, now } => {
                let here = self.own_now();
                state.clock.heard(asked, now, here);
                return;
            }
            Down::Scene { scene, heard } if heard >= state.acts => state.scene = scene,
            Down::Scene { .. } => return,
            Down::Show(show) => state.show = show,
            Down::Book(book) => {
                state.book = book;
                state.places.clear();
            }
            Down::Turn(turn) => state.turn = turn,
            Down::Places(places) => state.places = places.into_iter().filter(|(_, at)| at.is_finite()).collect(),
            Down::Members(members) => {
                let ids: Vec<u8> = members.iter().map(|member| member.id).collect();
                state.members = members;
                self.mixer.listen_to(&ids);
            }
            Down::Told(text) => {
                drop(state);
                return self.say(text);
            }
            Down::Said { from, line } => {
                drop(state);
                if line.is_sane() {
                    self.keep(from, line);
                }
                return;
            }
            Down::Welcome(_) | Down::No(_) => return,
        }
        drop(state);
        self.changed();
    }
}

#[derive(Debug)]
struct Last(String);

impl std::fmt::Display for Last {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Last {}

fn why_refused(error: ConnectError) -> anyhow::Error {
    let ended = match &error {
        ConnectError::Connection { source, .. }
        | ConnectError::Connecting { source: ConnectingError::ConnectionError { source, .. }, .. } => Some(source),
        _ => None,
    };
    match ended {
        Some(ConnectionError::ConnectionClosed(closed)) if u64::from(closed.error_code) == OTHER_VERSION => {
            Last("Your friend has another version of Komado. Both of you need the newest one.".into()).into()
        }
        _ => error.into(),
    }
}

fn why_ended(line: &Connection) -> Option<anyhow::Error> {
    let ConnectionError::ApplicationClosed(closed) = line.close_reason()? else { return None };
    let code = u64::from(closed.error_code);
    let text = if code == u64::from(OVER) { "The party is over." } else { "This code is not right." };
    Some(Last(text.into()).into())
}
