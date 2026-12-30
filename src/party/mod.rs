mod chat;
mod code;
mod guest;
mod host;
mod show;

pub use code::{invitation, link, read_code};
use code::{keys, new_code};

mod book;
mod pace;
mod pieces;
mod share;
mod talk;
mod wire;

use crate::core::Core;
use crate::watch::video::{Chapter, Video};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
pub use book::{Book, Contents, Turn, read_text};
use bytes::Bytes;
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey,
    endpoint::{
        ConnectError, ConnectingError, Connection, ConnectionError, Incoming, QuicTransportConfig, SendStream, VarInt,
        presets,
    },
};
pub use pace::{Act, Follower, Order, Scene, Shown};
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

    pub fn stage(&self) -> Stage {
        self.state.lock().unwrap().stage
    }

    pub fn me(&self) -> u8 {
        self.state.lock().unwrap().me
    }

    pub fn members(&self) -> Vec<Member> {
        self.state.lock().unwrap().members.clone()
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
}

#[cfg(test)]
mod tests;
