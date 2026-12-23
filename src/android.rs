//! What only Android needs: the way in, and its own video player (Media3, in `android/`).

use crate::core::Core;
use crate::downloads;
use crate::extensions::from_fastest;
use crate::model::{Entry, Progress, Work, neighbour};
use crate::subtitles::Style;
use crate::theme::{self, Base, Palette, VERMILION};
use crate::ui::tint;
use crate::video::{self, Chapter, Stream, Video, choice, is_finished, keep_choice, near_end, preferred, step};
use anyhow::{Context as _, Result, anyhow};
use futures::{StreamExt, channel::mpsc, executor::block_on, future::Either};
use gpui::Application;
use gpui_mobile::android::jni as mobile;
use gpui_mobile::packages::path_provider;
use gpui_mobile::{StatusBarContentStyle, SystemChromeStyle};
use jni::objects::JValue;
use serde_json::json;
use std::pin::Pin;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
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
        .with_assets(crate::assets::Assets)
        .run(move |cx| crate::start(core, cx));
    // The activity is gone. GPUI keeps its platform for the life of the process, so the app would not
    // open again in this one.
    // SAFETY: nothing runs after it, and SQLite has committed every write.
    unsafe { _exit(0) }
}

unsafe extern "C" {
    fn _exit(status: std::ffi::c_int) -> !;
}

enum Event {
    At {
        position: f64,
        duration: f64,
    },
    Failed(String),
    Next,
    Previous,
    /// Another server, or another of its videos.
    Server(usize),
    Video(usize),
    /// Openings and endings of an entry, found while it plays.
    Parts(String, Vec<Chapter>),
    /// How this title is played from now on.
    Choice(String, String),
    Closed,
}

/// Where the player on screen sends its events.
static PLAYING: AtomicBool = AtomicBool::new(false);
static PLAYER_EVENTS: Mutex<Option<mpsc::UnboundedSender<Event>>> = Mutex::new(None);

/// Opens the player over the app, and follows it until it closes.
pub fn play(core: Core, work: Work, entries: Arc<Vec<Entry>>, ix: usize) {
    let (tx, rx) = mpsc::unbounded();
    *PLAYER_EVENTS.lock().unwrap() = Some(tx);
    PLAYING.store(true, Ordering::Relaxed);
    // Not GPUI's threads: those sleep while another activity is in front.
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
        });
        if let Err(error) = tell(PLAYER, "open", &about.to_string()) {
            return log::error!("the player did not open: {error}");
        }
        block_on(follow(core, work, entries, ix, rx));
    });
}

fn accent(core: &Core, work: &Work) -> String {
    let seed = theme::chosen(&core.store).1.or(tint(work)).unwrap_or(VERMILION);
    let color = gpui::Rgba::from(Palette::new(seed, Base::Dark).accent);
    let byte = |v: f32| (v * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(color.r), byte(color.g), byte(color.b))
}

/// An episode that can play, and what else there is of it.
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
        let progress = core.store.progress(&work.key).unwrap_or_default();
        let start = progress.get(&entry.key()).filter(|p| !p.done).map_or(0., |p| p.position);
        let about = json!({
            "label": entry.label(work.kind),
            "start": start,
            "previous": neighbour(&entries, ix, false).is_some(),
            "next": neighbour(&entries, ix, true).is_some(),
        });
        tell(PLAYER, "prepare", &about.to_string()).ok();
        find_parts(&core, &work, entry);

        let mut opened: Option<Opened> = None;
        let kept = downloads::video(&core, &work, entry);
        if let Some(video) = &kept {
            tell(PLAYER, "play", &json!(video).to_string()).ok();
        }
        let mut opening: Option<Opening> = match kept {
            Some(_) => None,
            None => Some(Box::pin(open(core.clone(), work.clone(), entry.clone()))),
        };
        let (mut done, mut prepared) = (false, false);
        // Until another episode is asked for.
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
                        tell(PLAYER, "play", &json!(found.video).to_string()).ok();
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
                Some(Event::At { position, duration }) if duration > 0. && position >= 1. => {
                    let progress = Progress {
                        entry: entry.key(),
                        label: entry.label(work.kind),
                        position,
                        total: duration,
                        done: is_finished(&core, position, duration),
                    };
                    done = progress.done;
                    if !prepared
                        && near_end(position, duration)
                        && let Some(next) = neighbour(&entries, ix, true)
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
                // Sources often list several copies of an episode, not all of them alive.
                Some(Event::Failed(error)) => match opened.take() {
                    Some(now) if now.at + 1 < now.videos.len() => {
                        opening = Some(Box::pin(pick(now.stream, now.server, now.videos, now.at + 1)));
                    }
                    now => {
                        opened = now;
                        tell(PLAYER, "fail", &error).ok();
                    }
                },
                Some(Event::Server(server)) => {
                    if let Some(now) = &opened {
                        tell(PLAYER, "wait", "").ok();
                        opening = Some(Box::pin(change(now.stream.clone(), server)));
                    }
                }
                Some(Event::Video(at)) => {
                    if let Some(now) = &opened {
                        tell(PLAYER, "wait", "").ok();
                        opening = Some(Box::pin(pick(now.stream.clone(), now.server, now.videos.clone(), at)));
                    }
                }
                Some(Event::Parts(key, parts)) if key == entry.key() => {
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
                    if let Some(other) = neighbour(&entries, ix, matches!(direction, Event::Next)) {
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
        ix = other;
    }
}

/// Looks up the opening and the ending beside the video, which does not wait for them.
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

async fn pick(stream: Stream, server: usize, videos: Vec<Video>, at: usize) -> Result<Opened> {
    let video = videos.get(at).context("The source has no video for this episode.")?;
    let video = stream.resolve(video).await?;
    Ok(Opened { stream, server, videos, at, video })
}

/// Shows a notification of the system's own.
pub fn notify(title: &str, body: &str) {
    if let Err(error) = tell(PHONE, "notify", &json!({ "title": title, "body": body }).to_string()) {
        log::warn!("a notification was not shown: {error}");
    }
}

/// Keeps the screen on, or lets it turn off again.
pub fn stay_awake(on: bool) {
    if let Err(error) = tell(PHONE, "awake", if on { "1" } else { "" }) {
        log::warn!("the screen may turn off: {error}");
    }
}

/// Dark signs in the system's bars over a light app, and the other way around.
pub fn system_bars(light: bool) {
    let signs = if light { StatusBarContentStyle::Dark } else { StatusBarContentStyle::Light };
    let style = SystemChromeStyle { status_bar_style: signs, ..Default::default() };
    gpui_mobile::set_system_chrome_with_navigation_bar_style(&style, signs);
}

/// Puts a copy of a picture where the gallery finds it.
pub fn save_picture(path: &std::path::Path, name: &str) -> Result<()> {
    tell(PHONE, "save", &json!({ "path": path, "name": name }).to_string())
}

/// Shows a site until its check is passed.
pub fn pass(check: &crate::host::Check) -> Result<()> {
    tell(PHONE, "check", &json!({ "url": check.url, "agent": check.agent }).to_string())
}

/// Moves a file to where downloads go.
pub fn save_file(path: &std::path::Path, name: &str) -> Result<()> {
    tell(PHONE, "keep", &json!({ "path": path, "name": name }).to_string())
}

/// Keeps the app awake for a download, with a notification of what it is. None once all are done.
pub fn downloading(now: Option<(&str, String)>) {
    let text = now.map(|(title, label)| json!({ "title": title, "body": label }).to_string());
    if let Err(error) = tell(PHONE, "downloading", &text.unwrap_or_default()) {
        log::warn!("the system was not told of a download: {error}");
    }
}

/// Whether what goes over the connection in use is paid for or counted. Not when nobody knows.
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

/// Whether the player is over the app, or was a moment ago.
pub fn is_playing() -> bool {
    PLAYING.load(Ordering::Relaxed)
}

/// Calls `tell` of one of the app's own classes.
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

/// `PlayerActivity.event`.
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
        "at" => Event::At { position, duration },
        "failed" => Event::Failed(text.to_string()),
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
