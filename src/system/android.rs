use crate::core::Core;
use crate::library::downloads;
use crate::library::model::{Entry, Progress, Work};
use crate::look::theme::{self, Base, Palette, VERMILION};
use crate::look::ui::tint;
use crate::pages::chat;
use crate::party::{self, Act, Follower, Line, Order, Party, Shown};
use crate::read::aloud;
use crate::sources::extensions::from_fastest;
use crate::watch::subtitles::Style;
use crate::watch::video::{self, Chapter, Stream, Video, choice, is_finished, keep_choice, near_end, preferred, step};
use anyhow::{Context as _, Result, anyhow};
use futures::{StreamExt, channel::mpsc, executor::block_on, future::Either};
use gpui::Application;
use gpui_mobile::android::jni as mobile;
use gpui_mobile::packages::path_provider;
use gpui_mobile::{StatusBarContentStyle, SystemChromeStyle};
use jni::objects::JValue;
use serde_json::json;
use std::pin::Pin;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const PLAYER: &str = "io.github.spreadsheets600.komado.PlayerActivity";
const PHONE: &str = "io.github.spreadsheets600.komado.Phone";

#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("komado"),
    );
    mobile::install_panic_hook();
    mobile::init_platform(&app);
    let Some(platform) = mobile::shared_platform() else {
        return log::error!("no Android platform to run on");
    };
    let folders = path_provider::support_directory().and_then(|data| Ok((data, path_provider::cache_directory()?)));
    let core = folders.map_err(|error| anyhow!(error)).and_then(|(data, cache)| Core::open(data, cache));
    let core = match core {
        Ok(core) => core,
        Err(error) => return log::error!("could not open storage: {error:#}"),
    };
    Application::with_platform(platform.into_rc())
        .with_assets(crate::look::assets::Assets)
        .run(move |cx| crate::start(core, cx));
    unsafe { _exit(0) }
}

unsafe extern "C" {
    fn _exit(status: std::ffi::c_int) -> !;
}

enum Event {
    At { entry: String, position: f64, duration: f64 },
    Failed(String),
    Stuck,
    Next,
    Previous,
    Server(usize),
    Video(usize),
    Parts(String, Vec<Chapter>),
    Choice(String, String),
    Closed,
}

static PLAYING: AtomicBool = AtomicBool::new(false);
static PLAYER_EVENTS: Mutex<Option<mpsc::UnboundedSender<Event>>> = Mutex::new(None);

static GUEST: AtomicBool = AtomicBool::new(false);
static OPENED: AtomicUsize = AtomicUsize::new(0);
static SHOWN: AtomicU64 = AtomicU64::new(0);
static PULSE: Mutex<Option<(Shown, Instant)>> = Mutex::new(None);
static WATCHED: Mutex<Option<(Work, Entry)>> = Mutex::new(None);

const STEER: Duration = Duration::from_millis(20);
const AWAY: Duration = Duration::from_secs(3);
const MOVES: u8 = 2;

pub fn play(core: Core, work: Work, entries: Arc<Vec<Entry>>, ix: usize) {
    let (tx, rx) = mpsc::unbounded();
    *PLAYER_EVENTS.lock().unwrap() = Some(tx);
    let opened = opens(false);
    std::thread::spawn(move || {
        let number = |name: &str| choice(&core, &work, name).and_then(|text| text.parse::<f64>().ok());
        let about = json!({
            "title": work.title,
            "accent": accent(&core, &work),
            "speed": number("speed").unwrap_or(1.),
            "subtitleDelay": number("delay").unwrap_or(0.),
            "style": Style::read(&core).told(&core),
            "step": step(&core),
            "subtitles": choice(&core, &work, "sub").unwrap_or_default(),
            "audio": choice(&core, &work, "audio").unwrap_or_default(),
            "language": core.language(),
            "waits": core.store.setting("player.next").as_deref() != Some("now"),
            "goesOn": core.store.setting("player.next").as_deref() != Some("0"),
            "skips": core.store.setting("player.skip").unwrap_or("button".into()),
            "party": is_hosting(),
        });
        if let Err(error) = tell(PLAYER, "open", &about.to_string()) {
            return log::error!("the player did not open: {error}");
        }
        if is_hosting() {
            std::thread::spawn(move || keep_step(opened));
        }
        block_on(follow(core, work, entries, ix, rx));
        if let Some(party) = party::get().filter(|party| party.hosts) {
            party.put_away(SHOWN.load(Ordering::Relaxed));
        }
    });
}

fn is_hosting() -> bool {
    party::get().is_some_and(|party| party.hosts)
}

fn opens(guest: bool) -> usize {
    PLAYING.store(true, Ordering::Relaxed);
    GUEST.store(guest, Ordering::Relaxed);
    SHOWN.store(0, Ordering::Relaxed);
    *PULSE.lock().unwrap() = None;
    OPENED.fetch_add(1, Ordering::Relaxed) + 1
}

pub fn watch(core: Core) {
    if PLAYING.load(Ordering::Relaxed) && GUEST.load(Ordering::Relaxed) {
        return;
    }
    *PLAYER_EVENTS.lock().unwrap() = None;
    let opened = opens(true);
    std::thread::spawn(move || {
        let color =
            gpui::Rgba::from(Palette::new(theme::chosen(&core.store).1.unwrap_or(VERMILION), Base::Dark).accent);
        let mut style = json!(Style::read(&core).told(&core));
        if let Some(style) = style.as_object_mut() {
            style.remove("groups");
        }
        let about = json!({
            "accent": hex(color),
            "style": style,
            "step": step(&core),
            "language": core.language(),
            "party": true,
            "guest": true,
        });
        if let Err(error) = tell(PLAYER, "open", &about.to_string()) {
            PLAYING.store(false, Ordering::Relaxed);
            return log::error!("the player did not open: {error}");
        }
        keep_step(opened);
        if let Some(party) = party::get() {
            party.watch(false);
        }
    });
}

fn keep_step(opened: usize) {
    let guest = GUEST.load(Ordering::Relaxed);
    let (mut follower, mut number, mut scene) = (Follower::default(), 0, None);
    let (mut seen, mut told) = (0, 0);
    if let Some(party) = party::get() {
        party.news(&mut seen);
    }
    while OPENED.load(Ordering::Relaxed) == opened && PLAYING.load(Ordering::Relaxed) {
        std::thread::sleep(STEER);
        let party = party::get();
        let show = party.as_ref().and_then(|party| party.show());
        let Some(party) = party.filter(|_| !guest || show.is_some()) else {
            tell(PLAYER, if guest { "finish" } else { "alone" }, "").ok();
            return;
        };
        for text in party.news(&mut seen) {
            tell(PLAYER, "hint", &text).ok();
        }
        for said in party.chat(told) {
            told = said.number;
            let about = json!({
                "who": if said.from == party.me() { "You" } else { party::name(said.from) },
                "mine": said.from == party.me(),
                "text": said.text(),
                "sign": said.sign(),
                "new": said.at.elapsed() < Duration::from_secs(5),
            });
            tell(PLAYER, "said", &about.to_string()).ok();
        }
        chat::read(&party);
        if !guest {
            for wish in party.wishes() {
                let event = if wish == Act::Next { Event::Next } else { Event::Previous };
                if let Some(events) = PLAYER_EVENTS.lock().unwrap().as_ref() {
                    events.unbounded_send(event).ok();
                }
            }
        }
        let current = if guest { show.as_ref().map_or(0, |show| show.number) } else { SHOWN.load(Ordering::Relaxed) };
        if current != number {
            number = current;
            follower = Follower::default();
            *PULSE.lock().unwrap() = None;
            if let Some(show) = show.filter(|_| guest) {
                let start = party.scene().at;
                let about = json!({
                    "title": show.title,
                    "label": show.label,
                    "start": start,
                    "previous": show.previous,
                    "next": show.next,
                });
                tell(PLAYER, "prepare", &about.to_string()).ok();
                tell(PLAYER, "play", &json!(show.video).to_string()).ok();
            }
        }
        let now = party.scene();
        let look = (now.playing, now.playing && now.held, now.speed, party.is_muted(), party.members().len());
        if scene != Some(look) {
            scene = Some(look);
            let (playing, held, speed, muted, members) = look;
            let about = json!({
                "playing": playing, "held": held, "speed": speed, "muted": muted, "members": members,
            });
            tell(PLAYER, "scene", &about.to_string()).ok();
        }
        if number == 0 {
            continue;
        }
        let Some((mut shown, at)) = *PULSE.lock().unwrap() else {
            continue;
        };
        if at.elapsed() > Duration::from_secs(1) {
            party.watch(false);
            continue;
        }
        if !shown.paused && !shown.busy {
            shown.position += at.elapsed().as_secs_f64() * follower.speed();
        }
        let orders = party.steer(&mut follower, &shown);
        if orders.is_empty() {
            continue;
        }
        let mut steps = serde_json::Map::new();
        for order in orders {
            let (name, value) = match order {
                Order::Play => ("play", json!(true)),
                Order::Pause => ("play", json!(false)),
                Order::Seek(to) => ("seek", json!(to)),
                Order::Speed(speed) => ("speed", json!(speed)),
            };
            steps.insert(name.into(), value);
        }
        tell(PLAYER, "steer", &serde_json::Value::Object(steps).to_string()).ok();
    }
}

fn begin(core: &Core, work: &Work, entries: &[Entry], ix: usize, video: &Video, start: f64) {
    if let Some(party) = party::get().filter(|party| party.hosts) {
        let beside = [false, true].map(|forward| video::beside(core, entries, ix, forward).is_some());
        let start = PULSE.lock().unwrap().map_or(start, |(shown, _)| shown.position.max(start));
        match party.present(&work.title, &entries[ix].label(work.kind), beside, video, start) {
            Ok(number) => SHOWN.store(number, Ordering::Relaxed),
            Err(error) => log::warn!("the others cannot see this: {error:#}"),
        }
    }
    tell(PLAYER, "play", &json!(video).to_string()).ok();
}

#[derive(Default)]
pub struct Together {
    told: Option<(bool, usize)>,
    heard: bool,
    looks: u32,
}

impl Together {
    pub fn tell(&mut self, party: Option<&Party>) {
        self.looks += 1;
        if party.is_some() && !self.heard && self.looks % 10 == 1 {
            self.heard = ask(if self.looks == 1 { "record" } else { "may record" }) == "yes";
            if self.heard {
                self.told = None;
                if let Some(party) = party {
                    party.may_hear_me();
                }
            }
        }
        let now = party.map(|party| (party.is_muted(), party.members().len()));
        if self.told != now || party.is_none() {
            self.told = now;
            let text = now.map(|(muted, members)| json!({ "muted": muted, "members": members }).to_string());
            if let Err(error) = tell(PHONE, "party", &text.unwrap_or_default()) {
                log::warn!("the system was not told of the party: {error}");
            }
        }
    }
}

pub fn link() -> Option<String> {
    Some(ask("link")).filter(|link| !link.is_empty())
}

pub fn share(text: &str) -> Result<()> {
    tell(PHONE, "share", text)
}

fn ask(method: &'static str) -> String {
    let answer = mobile::with_env(|env| {
        let phone = mobile::find_app_class(env, PHONE)?;
        let context = mobile::activity(env)?;
        let method = env.new_string(method).map_err(|e| e.to_string())?;
        let answer = env
            .call_static_method(
                &phone,
                jni::jni_str!("ask"),
                jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&context), JValue::Object(&method)],
            )
            .and_then(|answer| answer.l())
            .map_err(|error| {
                env.exception_describe();
                env.exception_clear();
                error.to_string()
            })?;
        Ok(mobile::get_string(env, &answer))
    });
    answer.unwrap_or_else(|error| {
        log::warn!("the phone did not say {method}: {error}");
        String::new()
    })
}

fn accent(core: &Core, work: &Work) -> String {
    let seed = theme::chosen(&core.store).1.or(tint(work)).unwrap_or(VERMILION);
    hex(gpui::Rgba::from(Palette::new(seed, Base::Dark).accent))
}

fn hex(color: gpui::Rgba) -> String {
    let byte = |v: f32| (v * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(color.r), byte(color.g), byte(color.b))
}

#[derive(Clone)]
struct Opened {
    stream: Stream,
    server: usize,
    videos: Vec<Video>,
    at: usize,
    video: Video,
}

type Opening = Pin<Box<dyn Future<Output = Result<Opened>>>>;

async fn follow(
    core: Core,
    work: Work,
    entries: Arc<Vec<Entry>>,
    mut ix: usize,
    mut events: mpsc::UnboundedReceiver<Event>,
) {
    loop {
        let entry = &entries[ix];
        *WATCHED.lock().unwrap() = Some((work.clone(), entry.clone()));
        let progress = core.store.progress(&work.key).unwrap_or_default();
        let start = progress.get(&entry.key()).filter(|p| !p.done).map_or(0., |p| p.position);
        let about = json!({
            "entry": entry.key(),
            "label": entry.label(work.kind),
            "start": start,
            "previous": video::beside(&core, &entries, ix, false).is_some(),
            "next": video::beside(&core, &entries, ix, true).is_some(),
        });
        tell(PLAYER, "prepare", &about.to_string()).ok();
        find_parts(&core, &work, entry);

        let mut opened: Option<Opened> = None;
        let kept = downloads::video(&core, &work, entry);
        if let Some(video) = &kept {
            begin(&core, &work, &entries, ix, video, start);
        }
        let mut opening: Option<Opening> = match kept {
            Some(_) => None,
            None => Some(Box::pin(open(core.clone(), work.clone(), entry.clone()))),
        };
        let (mut done, mut prepared, mut moves) = (false, false, MOVES);
        let other = loop {
            let event = match opening.take() {
                Some(task) => match futures::future::select(task, events.next()).await {
                    Either::Left((Ok(found), _)) => {
                        let choices = json!({
                            "servers": found.stream.hosters.iter().map(|server| &server.name).collect::<Vec<_>>(),
                            "server": found.server,
                            "videos": found.videos.iter().map(|video| &video.title).collect::<Vec<_>>(),
                            "video": found.at,
                        });
                        tell(PLAYER, "choices", &choices.to_string()).ok();
                        begin(&core, &work, &entries, ix, &found.video, start);
                        opened = Some(found);
                        continue;
                    }
                    Either::Left((Err(error), _)) => {
                        tell(PLAYER, "fail", &error.to_string()).ok();
                        continue;
                    }
                    Either::Right((event, task)) => {
                        opening = Some(task);
                        event
                    }
                },
                None => events.next().await,
            };
            match event {
                Some(Event::At { entry: of, position, duration }) if duration > 0. && position >= 1. => {
                    let Some(seen) = entries.iter().find(|entry| entry.key() == of) else { continue };
                    let progress = Progress {
                        entry: of,
                        label: seen.label(work.kind),
                        position,
                        total: duration,
                        done: is_finished(&core, position, duration),
                    };
                    let is_now = progress.entry == entry.key();
                    if is_now {
                        done = progress.done;
                    }
                    if is_now
                        && !prepared
                        && near_end(position, duration)
                        && let Some(next) = video::beside(&core, &entries, ix, true)
                    {
                        prepared = true;
                        let (core, work, next) = (core.clone(), work.clone(), entries[next].clone());
                        std::thread::spawn(move || block_on(video::prepare(core, work, next)));
                    }
                    if let Err(error) = core.store.set_progress(&work, &progress) {
                        log::error!("saving progress: {error}");
                    }
                }
                Some(Event::At { .. }) => {}
                Some(Event::Failed(error)) => match opened.take() {
                    Some(now) if now.at + 1 < now.videos.len() => {
                        opening = Some(Box::pin(pick(now.stream, now.server, now.videos, now.at + 1)));
                    }
                    Some(now) if moves > 0 => {
                        moves -= 1;
                        opened = Some(now.clone());
                        opening = Some(Box::pin(async move { another(now).await.map_err(|_| anyhow!(error)) }));
                    }
                    now => {
                        opened = now;
                        tell(PLAYER, "fail", &error).ok();
                    }
                },
                Some(Event::Stuck) => {
                    if let Some(now) = opened.clone().filter(|_| moves > 0) {
                        moves -= 1;
                        opening = Some(Box::pin(async move {
                            match another(now).await {
                                Ok(found) if is_waiting() => Ok(found),
                                _ => std::future::pending().await,
                            }
                        }));
                    }
                }
                Some(Event::Server(server)) => {
                    if let Some(now) = &opened {
                        tell(PLAYER, "wait", "").ok();
                        moves = 0;
                        opening = Some(Box::pin(change(now.stream.clone(), server)));
                    }
                }
                Some(Event::Video(at)) => {
                    if let Some(now) = &opened {
                        tell(PLAYER, "wait", "").ok();
                        moves = 0;
                        opening = Some(Box::pin(pick(now.stream.clone(), now.server, now.videos.clone(), at)));
                    }
                }
                Some(Event::Parts(key, parts)) if key == entry.key() => {
                    if let Some(party) = party::get().filter(|party| party.hosts) {
                        party.parts(SHOWN.load(Ordering::Relaxed), &parts);
                    }
                    tell(PLAYER, "parts", &json!({ "timestamps": parts }).to_string()).ok();
                }
                Some(Event::Parts(..)) => {}
                Some(Event::Choice(name, value)) if name == "delay" => {
                    core.store.set_setting(&format!("player.delay:{}", work.key), &value).ok();
                }
                Some(Event::Choice(name, value)) if name == "style" => {
                    if let Some(style) = Style::read(&core).picked(&core, &value) {
                        if let Err(error) = style.keep(&core) {
                            log::error!("keeping the look of subtitles: {error}");
                        }
                        tell(PLAYER, "style", &style.told(&core).to_string()).ok();
                    }
                }
                Some(Event::Choice(name, value)) => keep_choice(&core, &work, &name, &value),
                Some(direction @ (Event::Next | Event::Previous)) => {
                    if let Some(other) = video::beside(&core, &entries, ix, matches!(direction, Event::Next)) {
                        break Some(other);
                    }
                }
                Some(Event::Closed) | None => break None,
            }
        };
        if done {
            core.finished(&work, &entries, ix);
        }
        let Some(other) = other else { return };
        if let Some(party) = party::get().filter(|party| party.hosts) {
            party.put_off(SHOWN.swap(0, Ordering::Relaxed));
        }
        *PULSE.lock().unwrap() = None;
        ix = other;
    }
}

fn find_parts(core: &Core, work: &Work, entry: &Entry) {
    let (core, work, entry) = (core.clone(), work.clone(), entry.clone());
    std::thread::spawn(move || {
        let parts = video::parts(&core, &work, &entry);
        if let Some(events) = PLAYER_EVENTS.lock().unwrap().as_ref()
            && !parts.is_empty()
        {
            events.unbounded_send(Event::Parts(entry.key(), parts)).ok();
        }
    });
}

async fn open(core: Core, work: Work, entry: Entry) -> Result<Opened> {
    let ask = async |work: &Work, entry: &Entry| {
        let stream = Stream::open(core.clone(), work, entry).await?;
        let (server, videos) = stream.first().await?;
        let at = preferred(&core, &videos);
        pick(stream, server, videos, at).await
    };
    if let Some((stream, server, videos)) = core.videos.take(&work, &entry) {
        let at = preferred(&core, &videos);
        if let Ok(opened) = pick(stream, server, videos, at).await {
            return Ok(opened);
        }
    }
    from_fastest(&core, &work, &entry, ask).await
}

async fn change(stream: Stream, server: usize) -> Result<Opened> {
    let hoster = stream.hosters.get(server).context("This server is gone.")?;
    let videos = stream.videos(hoster).await?;
    let at = preferred(&stream.core, &videos);
    pick(stream, server, videos, at).await
}

async fn another(now: Opened) -> Result<Opened> {
    let found = now.stream.other(now.server, &now.videos, now.at).await;
    let (server, videos, at) = found.context("There is no other server.")?;
    pick(now.stream, server, videos, at).await
}

fn is_waiting() -> bool {
    PULSE.lock().unwrap().is_some_and(|(shown, _)| shown.busy && !shown.paused)
}

async fn pick(stream: Stream, server: usize, videos: Vec<Video>, at: usize) -> Result<Opened> {
    let video = videos.get(at).context("The source has no video for this episode.")?;
    let video = stream.resolve(video).await?;
    Ok(Opened { stream, server, videos, at, video })
}

pub fn notify(title: &str, body: &str) {
    if let Err(error) = tell(PHONE, "notify", &json!({ "title": title, "body": body }).to_string()) {
        log::warn!("a notification was not shown: {error}");
    }
}

pub fn stay_awake(on: bool) {
    if let Err(error) = tell(PHONE, "awake", if on { "1" } else { "" }) {
        log::warn!("the screen may turn off: {error}");
    }
}

pub fn system_bars(light: bool) {
    let signs = if light { StatusBarContentStyle::Dark } else { StatusBarContentStyle::Light };
    let style = SystemChromeStyle { status_bar_style: signs, ..Default::default() };
    gpui_mobile::set_system_chrome_with_navigation_bar_style(&style, signs);
}

pub fn save_picture(path: &std::path::Path, name: &str) -> Result<()> {
    tell(PHONE, "save", &json!({ "path": path, "name": name }).to_string())
}

pub fn pass(check: &crate::sources::host::Check) -> Result<()> {
    tell(PHONE, "check", &json!({ "url": check.url, "agent": check.agent }).to_string())
}

pub fn sign_in(url: &str) -> Result<()> {
    tell(PHONE, "check", &json!({ "url": url, "until": crate::lists::trackers::RETURN }).to_string())
}

pub fn reading(now: Option<(&str, String, bool)>) {
    let text = now.map(|(title, label, paused)| json!({ "title": title, "body": label, "paused": paused }).to_string());
    if let Err(error) = tell(PHONE, "reading", &text.unwrap_or_default()) {
        log::warn!("the system was not told of the reading: {error}");
    }
}

pub fn save_file(path: &std::path::Path, name: &str) -> Result<()> {
    tell(PHONE, "keep", &json!({ "path": path, "name": name }).to_string())
}

pub fn install(path: &std::path::Path) -> Result<()> {
    tell(PHONE, "install", &path.to_string_lossy())
}

pub fn downloading(now: Option<(&str, String)>) {
    let text = now.map(|(title, label)| json!({ "title": title, "body": label }).to_string());
    if let Err(error) = tell(PHONE, "downloading", &text.unwrap_or_default()) {
        log::warn!("the system was not told of a download: {error}");
    }
}

pub fn is_metered() -> bool {
    let asked = mobile::with_env(|env| {
        let activity = mobile::activity(env)?;
        let name = env.new_string("connectivity").map_err(|e| e.to_string())?;
        let answer = env
            .call_method(
                &activity,
                jni::jni_str!("getSystemService"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&name)],
            )
            .and_then(|service| service.l())
            .and_then(|service| {
                env.call_method(&service, jni::jni_str!("isActiveNetworkMetered"), jni::jni_sig!("()Z"), &[])
            })
            .and_then(|answer| answer.z());
        answer.map_err(|error| {
            env.exception_clear();
            error.to_string()
        })
    });
    asked.unwrap_or_else(|error| {
        log::warn!("asking about the connection: {error}");
        false
    })
}

pub fn is_playing() -> bool {
    PLAYING.load(Ordering::Relaxed)
}

pub fn watching() -> Option<(Work, Entry, Shown)> {
    let (now, at) = (*PULSE.lock().unwrap())?;
    if !is_playing() || GUEST.load(Ordering::Relaxed) || at.elapsed() > AWAY {
        return None;
    }
    let (work, entry) = WATCHED.lock().unwrap().clone()?;
    Some((work, entry, now))
}

pub struct Discord;

impl Drop for Discord {
    fn drop(&mut self) {
        if let Err(error) = tell(PHONE, "discord", "") {
            log::warn!("Discord was not told that nothing is open: {error}");
        }
    }
}

pub fn show(open: &mut Option<Discord>, app: &str, command: &serde_json::Value) -> Result<()> {
    open.get_or_insert(Discord);
    tell(PHONE, "discord", &json!({ "app": app, "frame": command.to_string() }).to_string())
}

fn tell(class: &str, method: &'static str, message: &str) -> Result<()> {
    mobile::with_env(|env| {
        let player = mobile::find_app_class(env, class)?;
        let context = mobile::activity(env)?;
        let message = env.new_string(message).map_err(|e| e.to_string())?;
        let method = env.new_string(method).map_err(|e| e.to_string())?;
        env.call_static_method(
            &player,
            jni::jni_str!("tell"),
            jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V"),
            &[JValue::Object(&context), JValue::Object(&method), JValue::Object(&message)],
        )
        .map_err(|error| {
            env.exception_describe();
            env.exception_clear();
            error.to_string()
        })?;
        Ok(())
    })
    .map_err(|error| anyhow!(error))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_spreadsheets600_komado_ReadingService_event<'a>(
    _env: jni::EnvUnowned<'a>,
    _class: jni::objects::JClass<'a>,
    name: jni::objects::JString<'a>,
) {
    match name.to_string().as_str() {
        "play" => aloud::pause(false),
        "pause" => aloud::pause(true),
        "next" => aloud::skip(true),
        "previous" => aloud::skip(false),
        _ => aloud::stop(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_spreadsheets600_komado_PartyService_event<'a>(
    _env: jni::EnvUnowned<'a>,
    _class: jni::objects::JClass<'a>,
    name: jni::objects::JString<'a>,
) {
    match (name.to_string().as_str(), party::get()) {
        ("mic", Some(party)) => party.mute(!party.is_muted()),
        ("leave", _) => party::leave(),
        _ => {}
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_spreadsheets600_komado_PlayerActivity_event<'a>(
    _env: jni::EnvUnowned<'a>,
    _class: jni::objects::JClass<'a>,
    name: jni::objects::JString<'a>,
    text: jni::objects::JString<'a>,
    position: jni::sys::jdouble,
    duration: jni::sys::jdouble,
) {
    let event = match name.to_string().as_str() {
        "pulse" => {
            let text = text.to_string();
            let (paused, busy) = (text.contains('p'), text.contains('b'));
            *PULSE.lock().unwrap() = Some((Shown { position, duration, paused, busy }, Instant::now()));
            return;
        }
        "mic" => {
            if let Some(party) = party::get() {
                party.mute(!party.is_muted());
            }
            return;
        }
        "say" | "sign" => {
            if let Some(party) = party::get() {
                let sign = name.to_string() == "sign";
                party.write(if sign { Line::Sign(position as u8) } else { Line::Text(text.to_string()) });
            }
            return;
        }
        "did" => {
            let act = match text.to_string().as_str() {
                "play" => Act::Play,
                "pause" => Act::Pause(position),
                "seek" => Act::Seek(position),
                "speed" => Act::Speed(position),
                "next" => Act::Next,
                _ => Act::Previous,
            };
            if let Some(party) = party::get() {
                party.act(act);
            }
            return;
        }
        "at" => Event::At { entry: text.to_string(), position, duration },
        "failed" => Event::Failed(text.to_string()),
        "stuck" => Event::Stuck,
        "server" => Event::Server(position as usize),
        "video" => Event::Video(position as usize),
        "choice" => match text.to_string().split_once('=') {
            Some((name, value)) => Event::Choice(name.into(), value.into()),
            None => return,
        },
        "next" => Event::Next,
        "previous" => Event::Previous,
        _ => {
            PLAYING.store(false, Ordering::Relaxed);
            Event::Closed
        }
    };
    if let Some(events) = PLAYER_EVENTS.lock().unwrap().as_ref() {
        events.unbounded_send(event).ok();
    }
}
