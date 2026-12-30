mod book;
mod pace;
mod pieces;
mod share;
mod talk;
mod wire;

pub use book::{Book, Contents, Turn, read_text};
pub use pace::{Act, Follower, Order, Scene, Shown};

use crate::core::Core;
use crate::watch::video::{Chapter, Video};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use bytes::Bytes;
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey,
    endpoint::{
        ConnectError, ConnectingError, Connection, ConnectionError, Incoming, QuicTransportConfig, SendStream, VarInt,
        presets,
    },
};
use pace::{Clock, LEAD};
use serde::{Deserialize, Serialize};
use share::Library;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, LazyLock, Mutex, RwLock, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use talk::{Mixer, Sound};
use tokio::{
    net::TcpListener,
    runtime::Runtime,
    sync::mpsc::{UnboundedSender, unbounded_channel},
    task::JoinSet,
    time::{sleep, timeout},
};

const ALPN: &[u8] = b"komado/party/3";
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LENGTH: usize = 8;
const LINK: &str = "komado://party/";
const MOST: usize = 8;
const HOST: u8 = 0;
const SILENCE: Duration = Duration::from_secs(12);
const PATIENCE: Duration = Duration::from_secs(20);
const REACHES: Duration = Duration::from_secs(45);
const LOOK: Duration = Duration::from_millis(40);
const PINGS: Duration = Duration::from_millis(1500);
const WINDOW: u32 = 16 << 20;
const STALLED: f64 = 1.5;
const WAITS: f64 = 15.;
const ARRIVES: f64 = 5.;
const STEADY: f64 = 3.;
const OVER: u32 = 1;
const REFUSED: u32 = 2;
const OTHER_VERSION: u64 = 0x100 + 120;
const LONGEST_LINE: usize = 600;
const LINES: usize = 300;
const NOTED: f64 = 4.;

pub const NAMES: [&str; MOST] = ["Cat", "Fox", "Owl", "Bear", "Frog", "Duck", "Rabbit", "Crab"];

pub fn name(id: u8) -> &'static str {
    NAMES[usize::from(id) % MOST]
}

pub const SIGNS: [&str; 6] = ["heart", "laugh", "cry", "shock", "flame", "clap"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Line {
    Text(String),
    Sign(u8),
}

impl Line {
    fn is_sane(&self) -> bool {
        match self {
            Line::Text(text) => !text.trim().is_empty() && text.chars().count() <= LONGEST_LINE,
            Line::Sign(sign) => usize::from(*sign) < SIGNS.len(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub number: usize,
    pub from: u8,
    pub line: Line,
    pub at: Instant,
}

impl Said {
    pub fn text(&self) -> Option<&str> {
        match &self.line {
            Line::Text(text) => Some(text),
            Line::Sign(_) => None,
        }
    }

    pub fn sign(&self) -> Option<&'static str> {
        match self.line {
            Line::Text(_) => None,
            Line::Sign(sign) => SIGNS.get(usize::from(sign)).copied(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub id: u8,
    pub muted: bool,
    pub watching: bool,
    pub far: bool,
    #[serde(default)]
    pub late: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Show {
    pub number: u64,
    pub title: String,
    pub label: String,
    pub previous: bool,
    pub next: bool,
    pub video: Video,
}

#[derive(Serialize, Deserialize)]
enum Up {
    Hello { token: [u8; 32], was: Option<u8> },
    Ping(f64),
    Did { number: u32, act: Act },
    Ready { place: u64, ready: bool },
    Am { muted: bool, watching: bool },
    Say(Line),
    At { book: u64, at: f32, leads: bool },
    Beside { book: u64, forward: bool },
}

#[derive(Clone, Serialize, Deserialize)]
enum Down {
    Welcome(u8),
    No(String),
    Pong { asked: f64, now: f64 },
    Scene { scene: Scene, heard: u32 },
    Show(Option<Box<Show>>),
    Members(Vec<Member>),
    Told(String),
    Said { from: u8, line: Line },
    Book(Option<Box<Book>>),
    Turn(Turn),
    Places(Vec<(u8, f32)>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Opening,
    On,
    Lost,
}

struct Guest {
    who: EndpointId,
    down: UnboundedSender<Down>,
    heard: u32,
    ready: (u64, bool),
    since: f64,
    counts: bool,
}

struct State {
    stage: Stage,
    me: u8,
    members: Vec<Member>,
    scene: Scene,
    show: Option<Box<Show>>,
    shows: u64,
    between: bool,
    clock: Clock,
    acts: u32,
    unsent: Vec<Up>,
    guests: BTreeMap<u8, Guest>,
    ready: (u64, bool),
    ready_since: f64,
    counts: bool,
    held_since: f64,
    wishes: Vec<Act>,
    news: VecDeque<String>,
    told: usize,
    chat: VecDeque<Said>,
    lines: usize,
    noted: f64,
    book: Option<Box<Book>>,
    turn: Turn,
    places: BTreeMap<u8, f32>,
}

pub struct Party {
    pub code: String,
    pub hosts: bool,
    born: Instant,
    skew: f64,
    state: Mutex<State>,
    version: AtomicUsize,
    muted: AtomicBool,
    watching: AtomicBool,
    mixer: Arc<Mixer>,
    sound: Mutex<Option<Sound>>,
    up: Mutex<Option<UnboundedSender<Up>>>,
    lines: RwLock<Vec<(u8, Connection)>>,
    library: Arc<Library>,
    home: Mutex<String>,
    over: AtomicBool,
}

static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("party")
        .enable_all()
        .build()
        .expect("the system gives threads")
});
static PARTY: Mutex<Option<Arc<Party>>> = Mutex::new(None);
static TROUBLE: Mutex<Option<String>> = Mutex::new(None);
static CHANGES: AtomicUsize = AtomicUsize::new(0);

pub fn get() -> Option<Arc<Party>> {
    PARTY.lock().unwrap().clone()
}

pub fn trouble() -> Option<String> {
    TROUBLE.lock().unwrap().take()
}

pub fn version() -> usize {
    CHANGES.load(Relaxed) + get().map_or(0, |party| party.version.load(Relaxed))
}

pub fn new_code() -> Result<String> {
    let mut bytes = [0; LENGTH];
    getrandom::fill(&mut bytes).map_err(|error| anyhow!("No random numbers: {error}"))?;
    Ok(spaced(bytes.iter().map(|byte| LETTERS[usize::from(byte % 32)] as char)))
}

fn spaced(letters: impl Iterator<Item = char>) -> String {
    let mut code: String = letters.collect();
    code.insert(LENGTH / 2, '-');
    code
}

pub fn read_code(text: &str) -> Option<String> {
    let text = text.rsplit_once("party/").map_or(text, |(_, code)| code);
    let mut letters = Vec::new();
    for c in text.trim().to_uppercase().chars() {
        match c {
            '-' | ' ' => continue,
            'O' => letters.push('0'),
            'I' | 'L' => letters.push('1'),
            c if c.is_ascii() && LETTERS.contains(&(c as u8)) => letters.push(c),
            _ => return None,
        }
    }
    (letters.len() == LENGTH).then(|| spaced(letters.into_iter()))
}

pub fn link(code: &str) -> String {
    format!("{LINK}{code}")
}

pub fn invitation(code: &str) -> String {
    format!("Join me in Komado. The code is {code}\n{}", link(code))
}

fn keys(code: &str) -> Result<(SecretKey, [u8; 32])> {
    let params = Params::new(32 << 10, 3, 1, Some(64)).map_err(|error| anyhow!("{error}"))?;
    let mut bytes = [0; 64];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(code.as_bytes(), b"komado party 1", &mut bytes)
        .map_err(|error| anyhow!("{error}"))?;
    let (key, token) = bytes.split_at(32);
    Ok((SecretKey::from_bytes(key.try_into()?), token.try_into()?))
}

pub fn start(core: &Core, code: Option<String>) -> Result<()> {
    let code = code.map_or_else(new_code, Ok)?;
    let party = Party::new(core, code, true);
    begin(&party);
    let host = party.clone();
    RUNTIME.spawn(async move {
        let opened = async {
            let (key, token) = tokio::task::spawn_blocking({
                let code = host.code.clone();
                move || keys(&code)
            })
            .await??;
            let endpoint = endpoint(key, false).await?;
            timeout(PATIENCE, endpoint.online()).await.context("Komado found no way to the internet.")?;
            Ok((endpoint, token))
        };
        match opened.await {
            Ok((endpoint, token)) => host.host(endpoint, token).await,
            Err(error) => host.end(Some(error)),
        }
    });
    Ok(())
}

pub fn join(core: &Core, code: &str) -> Result<()> {
    let code = read_code(code).context("A code has eight letters and numbers, like 7KQ2-M9XT.")?;
    let party = Party::new(core, code, false);
    begin(&party);
    let guest = party.clone();
    RUNTIME.spawn(async move {
        let visited = async {
            let (key, token) = tokio::task::spawn_blocking({
                let code = guest.code.clone();
                move || keys(&code)
            })
            .await??;
            let endpoint = endpoint(SecretKey::generate(), false).await?;
            guest.visit(&endpoint, key.public().into(), token).await
        };
        let ended = visited.await;
        guest.end(ended.err());
    });
    Ok(())
}

fn begin(party: &Arc<Party>) {
    crate::read::aloud::pause(true);
    let before = PARTY.lock().unwrap().replace(party.clone());
    if let Some(before) = before {
        before.close();
    }
    CHANGES.fetch_add(1 << 20, Relaxed);
}

pub fn leave() {
    if let Some(party) = get() {
        party.end(None);
    }
}

async fn endpoint(key: SecretKey, alone: bool) -> Result<Endpoint> {
    let builder = if alone {
        Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled)
    } else {
        Endpoint::builder(presets::N0)
    };
    let transport = QuicTransportConfig::builder()
        .stream_receive_window(WINDOW.into())
        .receive_window((WINDOW * 2).into())
        .send_window(u64::from(WINDOW))
        .datagram_send_buffer_size(32 << 10)
        .max_idle_timeout(Some(SILENCE.try_into()?))
        .build();
    Ok(builder.secret_key(key).alpns(vec![ALPN.to_vec()]).transport_config(transport).bind().await?)
}

fn is_far(line: &Connection) -> bool {
    !line.paths().iter().any(|path| path.is_selected() && path.is_ip())
}

async fn tell_all<T: Serialize>(mut stream: SendStream, mut said: tokio::sync::mpsc::UnboundedReceiver<T>) {
    stream.set_priority(1).ok();
    while let Some(message) = said.recv().await {
        if wire::write(&mut stream, &message).await.is_err() {
            return;
        }
    }
    stream.finish().ok();
}

impl Party {
    fn new(core: &Core, code: String, hosts: bool) -> Arc<Self> {
        let me = Member { id: HOST, muted: false, watching: false, far: false, late: false };
        Arc::new(Self {
            code,
            hosts,
            born: Instant::now(),
            skew: 0.,
            state: Mutex::new(State {
                stage: Stage::Opening,
                me: HOST,
                members: if hosts { vec![me] } else { Vec::new() },
                scene: Scene::default(),
                show: None,
                shows: 0,
                between: false,
                clock: Clock::default(),
                acts: 0,
                unsent: Vec::new(),
                guests: BTreeMap::new(),
                ready: (0, false),
                ready_since: 0.,
                counts: false,
                held_since: 0.,
                wishes: Vec::new(),
                news: VecDeque::new(),
                told: 0,
                chat: VecDeque::new(),
                lines: 0,
                noted: 0.,
                book: None,
                turn: Turn::default(),
                places: BTreeMap::new(),
            }),
            version: AtomicUsize::new(0),
            muted: AtomicBool::new(false),
            watching: AtomicBool::new(false),
            mixer: Arc::default(),
            sound: Mutex::new(None),
            up: Mutex::new(None),
            lines: RwLock::default(),
            library: Arc::new(Library::new(core.clone())),
            home: Mutex::default(),
            over: AtomicBool::new(false),
        })
    }

    fn own_now(&self) -> f64 {
        self.born.elapsed().as_secs_f64() + self.skew
    }

    fn now(&self, state: &State) -> f64 {
        self.own_now() + if self.hosts { 0. } else { state.clock.ahead() }
    }

    fn changed(&self) {
        self.version.fetch_add(1, Relaxed);
    }

    fn say(&self, text: String) {
        let mut state = self.state.lock().unwrap();
        state.told += 1;
        state.news.push_back(text);
        if state.news.len() > 8 {
            state.news.pop_front();
        }
        drop(state);
        self.changed();
    }

    pub fn news(&self, seen: &mut usize) -> Vec<String> {
        let state = self.state.lock().unwrap();
        let new = (state.told - (*seen).min(state.told)).min(state.news.len());
        *seen = state.told;
        state.news.iter().skip(state.news.len() - new).cloned().collect()
    }

    pub fn write(&self, line: Line) {
        let line = match line {
            Line::Text(text) => Line::Text(text.trim().chars().take(LONGEST_LINE).collect()),
            sign => sign,
        };
        if !line.is_sane() {
            return;
        }
        if self.hosts {
            return self.pass_on(HOST, line);
        }
        self.keep(self.me(), line.clone());
        self.ask(Up::Say(line));
    }

    fn pass_on(&self, from: u8, line: Line) {
        if !line.is_sane() {
            return;
        }
        let state = self.state.lock().unwrap();
        for (id, guest) in &state.guests {
            if *id != from {
                guest.down.send(Down::Said { from, line: line.clone() }).ok();
            }
        }
        drop(state);
        self.keep(from, line);
    }

    fn keep(&self, from: u8, line: Line) {
        let mut state = self.state.lock().unwrap();
        state.lines += 1;
        let number = state.lines;
        state.chat.push_back(Said { number, from, line, at: Instant::now() });
        if state.chat.len() > LINES {
            state.chat.pop_front();
        }
        drop(state);
        self.changed();
    }

    pub fn chat(&self, after: usize) -> Vec<Said> {
        let state = self.state.lock().unwrap();
        state.chat.iter().filter(|said| said.number > after).cloned().collect()
    }

    pub fn lines(&self) -> usize {
        self.state.lock().unwrap().lines
    }

    pub fn stage(&self) -> Stage {
        self.state.lock().unwrap().stage
    }

    pub fn me(&self) -> u8 {
        self.state.lock().unwrap().me
    }

    pub fn members(&self) -> Vec<Member> {
        self.state.lock().unwrap().members.clone()
    }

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

    pub fn speaks(&self, id: u8) -> bool {
        if id == self.me() {
            return self.sound.lock().unwrap().as_ref().is_some_and(|sound| sound.speaks());
        }
        self.mixer.speaks(id)
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Relaxed)
    }

    pub fn mute(&self, muted: bool) {
        self.muted.store(muted, Relaxed);
        if let Some(sound) = self.sound.lock().unwrap().as_ref() {
            sound.mute(muted);
        }
        self.tell_about_me();
    }

    pub fn watch(&self, watching: bool) {
        if self.watching.swap(watching, Relaxed) != watching {
            self.tell_about_me();
        }
    }

    fn tell_about_me(&self) {
        let (muted, watching) = (self.is_muted(), self.watching.load(Relaxed));
        if self.hosts {
            self.member_is(HOST, muted, watching);
        } else {
            self.ask(Up::Am { muted, watching });
        }
        self.changed();
    }

    fn ask(&self, up: Up) {
        let line = self.up.lock().unwrap();
        let unsent = match line.as_ref() {
            Some(line) => line.send(up).err().map(|unsent| unsent.0),
            None => Some(up),
        };
        if let Some(up @ (Up::Did { .. } | Up::Say(_) | Up::Beside { .. })) = unsent {
            self.state.lock().unwrap().unsent.push(up);
        }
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

    fn tell_guests(&self, state: &State, what: impl Fn(&Guest) -> Down) {
        for guest in state.guests.values() {
            guest.down.send(what(guest)).ok();
        }
    }

    fn tell_scene(&self, state: &State) {
        self.tell_guests(state, |guest| Down::Scene { scene: state.scene, heard: guest.heard });
    }

    fn apply(&self, who: u8, act: Act) {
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

    fn announce(&self, who: u8, what: &str) {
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

    fn settle(&self, state: &mut State, now: f64) -> bool {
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

    fn member_is(&self, id: u8, muted: bool, watching: bool) {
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

    fn talk(self: &Arc<Self>) {
        let mut sound = self.sound.lock().unwrap();
        if sound.is_some() || self.over.load(Relaxed) {
            return;
        }
        let party = Arc::downgrade(self);
        let send = move |packet: &[u8]| {
            let Some(party) = Weak::upgrade(&party) else { return };
            let packet = if party.hosts { [&[HOST], packet].concat() } else { packet.to_vec() };
            let packet = Bytes::from(packet);
            for (_, line) in party.lines.read().unwrap().iter() {
                line.send_datagram(packet.clone()).ok();
            }
        };
        let party = Arc::downgrade(self);
        let problem = move |text: String| {
            log::warn!("{text}");
            if let Some(party) = Weak::upgrade(&party) {
                party.say(text);
            }
        };
        match Sound::start(self.mixer.clone(), Arc::new(send), problem) {
            Ok(started) => {
                started.mute(self.is_muted());
                *sound = Some(started);
            }
            Err(error) => log::error!("no voices: {error:#}"),
        }
    }

    #[cfg(target_os = "android")]
    pub fn may_hear_me(&self) {
        if let Some(sound) = self.sound.lock().unwrap().as_ref() {
            sound.again();
        }
    }

    fn close(&self) {
        self.over.store(true, Relaxed);
        self.sound.lock().unwrap().take();
        for (_, line) in self.lines.write().unwrap().drain(..) {
            line.close(VarInt::from_u32(OVER), b"over");
        }
    }

    fn end(self: &Arc<Self>, error: Option<anyhow::Error>) {
        self.close();
        let mut party = PARTY.lock().unwrap();
        if party.as_ref().is_some_and(|party| Arc::ptr_eq(party, self)) {
            *party = None;
            if let Some(error) = error {
                log::info!("the party ended: {error:#}");
                *TROUBLE.lock().unwrap() = Some(error.to_string());
            }
            CHANGES.fetch_add(1 << 20, Relaxed);
        }
    }

    async fn host(self: Arc<Self>, endpoint: Endpoint, token: [u8; 32]) {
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

    async fn visit(self: &Arc<Self>, endpoint: &Endpoint, host: EndpointAddr, token: [u8; 32]) -> Result<()> {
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

    fn take(&self, down: Down) {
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

#[cfg(test)]
mod tests;
