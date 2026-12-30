use crate::core::Core;
use crate::library::model::{Entry, Work};
use crate::look::art::{self, ArtKey, Fit};
use crate::pages::player::Player;
use crate::read::aloud;
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{App, Global, WeakEntity};
use souvlaki::{
    MediaControlEvent as Event, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};
use std::time::{Duration, Instant};

const STEP: f64 = 10.;
const DRIFT: f64 = 2.;

#[derive(Clone, PartialEq)]
pub struct Playing {
    title: String,
    part: String,
    cover: Option<String>,
    pub length: Option<Duration>,
}

pub struct Now {
    pub what: Playing,
    pub paused: bool,
    pub at: f64,
}

pub enum Press {
    Toggle,
    Pause(bool),
    Beside(bool),
    By(f64),
    To(f64),
    Stop,
}

struct Shown {
    what: Playing,
    paused: bool,
    at: f64,
    since: Instant,
}

#[derive(Default)]
struct System {
    controls: Option<MediaControls>,
    presses: Option<UnboundedSender<Press>>,
    shown: Option<Shown>,
    refused: bool,
    player: Option<WeakEntity<Player>>,
}

impl Global for System {}

impl Playing {
    pub fn new(core: &Core, work: &Work, entry: &Entry, length: f64) -> Self {
        Self {
            title: work.title.clone(),
            part: entry.label(work.kind),
            cover: cover(core, work),
            length: (length > 0.).then(|| Duration::from_secs_f64(length)),
        }
    }
}

fn cover(core: &Core, work: &Work) -> Option<String> {
    if cfg!(windows) {
        return work.cover.clone().filter(|cover| cover.starts_with("https:"));
    }
    let file = [Fit::Cover, Fit::Thumb]
        .into_iter()
        .filter_map(|fit| Some(art::file(core, &ArtKey::cover(work, fit)?)))
        .find(|file| file.exists())?;
    url::Url::from_file_path(file).ok().map(String::from)
}

pub fn follow(player: WeakEntity<Player>, cx: &mut App) {
    cx.default_global::<System>().player = Some(player);
}

pub fn player(cx: &App) -> Option<gpui::Entity<Player>> {
    cx.try_global::<System>()?.player.as_ref()?.upgrade()
}

pub fn tell(cx: &mut App) {
    if cx.default_global::<System>().refused {
        return;
    }
    let now = player(cx).and_then(|player| player.read(cx).now(cx)).or_else(|| {
        let now = aloud::now()?;
        let what = Playing::new(&Core::get(cx), &now.work, &now.entries[now.ix], 0.);
        Some(Now { what, paused: now.paused, at: 0. })
    });
    let Err(error) = show(now, cx) else { return };
    log::info!("the system shows nothing of what plays: {error}");
    let system = cx.default_global::<System>();
    system.refused = true;
    system.controls = None;
}

fn show(now: Option<Now>, cx: &mut App) -> Result<(), souvlaki::Error> {
    let Some(now) = now else {
        let system = cx.default_global::<System>();
        system.shown = None;
        return match system.controls.take() {
            Some(mut controls) => controls.set_playback(MediaPlayback::Stopped),
            None => Ok(()),
        };
    };
    if cx.default_global::<System>().controls.is_none() {
        let controls = attach(cx)?;
        cx.default_global::<System>().controls = Some(controls);
    }
    let system = cx.default_global::<System>();
    let Some(controls) = &mut system.controls else { return Ok(()) };
    let known = system.shown.as_ref().filter(|shown| shown.what == now.what);
    if known.is_none() {
        controls.set_metadata(MediaMetadata {
            title: Some(&now.what.part),
            artist: Some(&now.what.title),
            album: Some("Komado"),
            cover_url: now.what.cover.as_deref(),
            duration: now.what.length,
        })?;
    }
    let goes_on = known.is_some_and(|shown| {
        let passed = if shown.paused { 0. } else { shown.since.elapsed().as_secs_f64() };
        shown.paused == now.paused && (shown.at + passed - now.at).abs() < DRIFT && passed < 5.
    });
    if goes_on {
        return Ok(());
    }
    let progress = now.what.length.map(|_| MediaPosition(Duration::from_secs_f64(now.at.max(0.))));
    controls.set_playback(if now.paused {
        MediaPlayback::Paused { progress }
    } else {
        MediaPlayback::Playing { progress }
    })?;
    system.shown = Some(Shown { what: now.what, paused: now.paused, at: now.at, since: Instant::now() });
    Ok(())
}

fn attach(cx: &mut App) -> Result<MediaControls, souvlaki::Error> {
    #[cfg(windows)]
    let hwnd = crate::app::native(cx);
    #[cfg(not(windows))]
    let hwnd = None;
    let mut controls = MediaControls::new(PlatformConfig { display_name: "Komado", dbus_name: "komado", hwnd })?;
    let presses = presses(cx);
    controls.attach(move |event| {
        if let Some(press) = read(event) {
            presses.unbounded_send(press).ok();
        }
    })?;
    Ok(controls)
}

fn presses(cx: &mut App) -> UnboundedSender<Press> {
    if let Some(presses) = &cx.default_global::<System>().presses {
        return presses.clone();
    }
    let (tell, mut told) = unbounded();
    cx.default_global::<System>().presses = Some(tell.clone());
    cx.spawn(async move |cx| {
        while let Some(press) = told.next().await {
            cx.update(|cx| {
                act(press, cx);
                self::tell(cx);
            });
        }
    })
    .detach();
    tell
}

fn read(event: Event) -> Option<Press> {
    let way = |to: SeekDirection, by: f64| Press::By(if to == SeekDirection::Forward { by } else { -by });
    Some(match event {
        Event::Toggle => Press::Toggle,
        Event::Play => Press::Pause(false),
        Event::Pause => Press::Pause(true),
        Event::Next => Press::Beside(true),
        Event::Previous => Press::Beside(false),
        Event::Stop => Press::Stop,
        Event::Seek(to) => way(to, STEP),
        Event::SeekBy(to, by) => way(to, by.as_secs_f64()),
        Event::SetPosition(MediaPosition(to)) => Press::To(to.as_secs_f64()),
        _ => return None,
    })
}

fn act(press: Press, cx: &mut App) {
    if let Some(player) = player(cx) {
        return player.update(cx, |player, cx| player.press(press, cx));
    }
    match press {
        Press::Toggle => aloud::toggle(),
        Press::Pause(on) => aloud::pause(on),
        Press::Beside(forward) => aloud::skip(forward),
        Press::By(seconds) => aloud::skip(seconds > 0.),
        Press::Stop => aloud::stop(),
        Press::To(_) => {}
    }
}
