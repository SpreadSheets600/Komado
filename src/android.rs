//! What only Android needs: the way in, and its own video player (Media3, in `android/`).

use crate::core::Core;
use crate::downloads;
use crate::model::{Entry, Progress, Work, neighbour};
use crate::video::{Stream, Video, is_finished, preferred};
use anyhow::{Result, anyhow};
use futures::{StreamExt, channel::mpsc, executor::block_on, future::Either};
use gpui::Application;
use gpui_mobile::android::jni as mobile;
use gpui_mobile::packages::path_provider;
use jni::objects::JValue;
use serde_json::json;
use std::sync::{Arc, Mutex};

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
    At { position: f64, duration: f64 },
    Failed(String),
    Next,
    Previous,
    Closed,
}

/// Where the player on screen sends its events.
static PLAYER_EVENTS: Mutex<Option<mpsc::UnboundedSender<Event>>> = Mutex::new(None);

/// Opens the player over the app, and follows it until it closes.
pub fn play(core: Core, work: Work, entries: Arc<Vec<Entry>>, ix: usize) {
    let (tx, rx) = mpsc::unbounded();
    *PLAYER_EVENTS.lock().unwrap() = Some(tx);
    // Not GPUI's threads: those sleep while another activity is in front.
    std::thread::spawn(move || {
        if let Err(error) = tell(PLAYER, "open", &json!({ "title": work.title }).to_string()) {
            return log::error!("the player did not open: {error}");
        }
        block_on(follow(core, work, entries, ix, rx));
    });
}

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

        let mut stream: Option<(Stream, Vec<Video>, usize)> = None;
        let kept = downloads::video(&core, &work, entry);
        if let Some(video) = &kept {
            tell(PLAYER, "play", &json!(video).to_string()).ok();
        }
        let mut opening = kept.is_none().then(|| Box::pin(open(core.clone(), work.clone(), entry.clone())));
        let mut done = false;
        // Until another episode is asked for.
        let other = loop {
            let event = match opening.take() {
                Some(task) => match futures::future::select(task, events.next()).await {
                    Either::Left((Ok((found, videos, at, video)), _)) => {
                        stream = Some((found, videos, at));
                        tell(PLAYER, "play", &json!(video).to_string()).ok();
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
                        done: is_finished(position, duration),
                    };
                    done = progress.done;
                    if let Err(error) = core.store.set_progress(&work, &progress) {
                        log::error!("saving progress: {error}");
                    }
                }
                Some(Event::At { .. }) => {}
                // Sources often list several copies of an episode, not all of them alive.
                Some(Event::Failed(error)) => match &mut stream {
                    Some((stream, videos, at)) if *at + 1 < videos.len() => {
                        *at += 1;
                        match stream.resolve(&videos[*at]).await {
                            Ok(video) => tell(PLAYER, "play", &json!(video).to_string()).ok(),
                            Err(error) => tell(PLAYER, "fail", &error.to_string()).ok(),
                        };
                    }
                    _ => {
                        tell(PLAYER, "fail", &error).ok();
                    }
                },
                Some(direction @ (Event::Next | Event::Previous)) => {
                    if let Some(other) = neighbour(&entries, ix, matches!(direction, Event::Next)) {
                        break Some(other);
                    }
                }
                Some(Event::Closed) | None => break None,
            }
        };
        if done {
            downloads::finished(core.clone(), work.clone(), entries.clone(), ix);
        }
        let Some(other) = other else { return };
        ix = other;
    }
}

async fn open(core: Core, work: Work, entry: Entry) -> Result<(Stream, Vec<Video>, usize, Video)> {
    let stream = Stream::open(core, &work, &entry).await?;
    let (_, videos) = stream.first().await?;
    let at = preferred(&videos);
    let video = stream.resolve(&videos[at]).await?;
    Ok((stream, videos, at, video))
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

/// Puts a copy of a picture where the gallery finds it.
pub fn save_picture(path: &std::path::Path, name: &str) -> Result<()> {
    tell(PHONE, "save", &json!({ "path": path, "name": name }).to_string())
}

/// Keeps the app awake for a download, with a notification of what it is. None once all are done.
pub fn downloading(now: Option<(&str, String)>) {
    let text = now.map(|(title, label)| json!({ "title": title, "body": label }).to_string());
    if let Err(error) = tell(PHONE, "downloading", &text.unwrap_or_default()) {
        log::warn!("the system was not told of a download: {error}");
    }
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
        "next" => Event::Next,
        "previous" => Event::Previous,
        _ => Event::Closed,
    };
    if let Some(events) = PLAYER_EVENTS.lock().unwrap().as_ref() {
        events.unbounded_send(event).ok();
    }
}
