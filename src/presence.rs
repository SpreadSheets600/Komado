use crate::aloud;
use crate::app;
use crate::core::Core;
use crate::model::{Entry, Kind, Work};
use crate::playing;
use crate::store;
use anyhow::{Context as _, Result, bail, ensure};
use gpui::{App, Global};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

const APP: &str = "1586227995738112113";
pub const ON: &str = "discord";
pub const TITLE: &str = "discord.title";
pub const PART: &str = "discord.part";
pub const COVER: &str = "discord.cover";
pub const TIME: &str = "discord.time";
const COVERS: &str = "https://s4.anilist.co/";
const PLAYING: u8 = 0;
const WATCHING: u8 = 3;
const NAME: u8 = 0;
const DETAILS: u8 = 2;
const DRIFT: i64 = 3000;
const PACE: Duration = Duration::from_secs(4);
const AGAIN: Duration = Duration::from_secs(15);

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const PING: u32 = 3;
const PONG: u32 = 4;
const LONGEST: u32 = 1 << 16;

#[derive(Clone)]
struct Shown {
    activity: Value,
    span: Option<(i64, i64)>,
}

#[derive(Default)]
struct Presence {
    shown: Option<Shown>,
    discord: Option<Sender<Option<Shown>>>,
}

impl Global for Presence {}

impl Shown {
    fn new(work: &Work, entry: &Entry, span: Option<(i64, i64)>, shows: impl Fn(&str) -> bool) -> Self {
        let named = shows(TITLE);
        let title = fit(if named { work.title.as_str() } else { work.kind.shelf() });
        let (doing, headline) = if work.kind == Kind::Anime { (WATCHING, DETAILS) } else { (PLAYING, NAME) };
        let mut activity = json!({
            "type": doing,
            "status_display_type": headline,
            "details": title,
        });
        if shows(PART) && (named || entry.number >= 0.) {
            activity["state"] = fit(&entry.label(work.kind)).into();
        }
        if let Some(cover) = work.cover.as_ref().filter(|cover| named && shows(COVER) && cover.starts_with(COVERS)) {
            activity["assets"] = json!({ "large_image": cover, "large_text": title });
        }
        Self { activity, span: span.filter(|_| shows(TIME)) }
    }

    fn goes_on(&self, before: &Self) -> bool {
        let in_step = match (self.span, before.span) {
            (Some((_, end)), Some((_, before))) => (end - before).abs() < DRIFT,
            (None, None) => true,
            _ => false,
        };
        in_step && self.activity == before.activity
    }

    fn command(&self) -> Value {
        let mut activity = self.activity.clone();
        if let Some((start, end)) = self.span {
            activity["timestamps"] = json!({ "start": start, "end": end });
        }
        json!({
            "cmd": "SET_ACTIVITY",
            "nonce": store::now().to_string(),
            "args": { "pid": std::process::id(), "activity": activity },
        })
    }
}

fn fit(text: &str) -> String {
    format!("{text:\u{200b}<2.128}")
}

pub fn tell(cx: &mut App) {
    let core = Core::get(cx);
    let now = if core.flag(ON) && !core.flag("incognito") { opened(&core, cx) } else { None };
    let presence = cx.default_global::<Presence>();
    let goes_on = match (&now, &presence.shown) {
        (Some(now), Some(before)) => now.goes_on(before),
        (None, None) => true,
        _ => false,
    };
    if goes_on {
        return;
    }
    presence.shown = now.clone();
    let discord = presence.discord.get_or_insert_with(|| {
        let (tell, told) = channel();
        std::thread::spawn(move || follow(&told));
        tell
    });
    discord.send(now).ok();
}

fn opened(core: &Core, cx: &App) -> Option<Shown> {
    let shows = |what: &str| core.store.setting(what).as_deref() != Some("0");
    if let Some(player) = playing::player(cx) {
        let player = player.read(cx);
        let now = player.now(cx)?;
        let span = now.what.length.filter(|_| !now.paused).map(|length| {
            let start = store::now() * 1000 - (now.at * 1000.) as i64;
            (start, start + length.as_millis() as i64)
        });
        return Some(Shown::new(&player.work, player.entry(), span, shows));
    }
    if let Some((work, entry)) = app::reading(cx) {
        return Some(Shown::new(&work, &entry, None, shows));
    }
    let now = aloud::now().filter(|now| !now.paused)?;
    Some(Shown::new(&now.work, &now.entries[now.ix], None, shows))
}

fn follow(told: &Receiver<Option<Shown>>) {
    let mut wanted = None;
    let mut pipe = None;
    loop {
        match told.recv_timeout(AGAIN) {
            Ok(next) => wanted = told.try_iter().last().unwrap_or(next),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let Some(shown) = &wanted else {
            pipe = None;
            continue;
        };
        if let Err(error) = show(&mut pipe, shown) {
            log::debug!("Discord shows nothing: {error:#}");
            pipe = None;
        }
        std::thread::sleep(PACE);
    }
}

fn show(pipe: &mut Option<Pipe>, shown: &Shown) -> Result<()> {
    let pipe = match pipe {
        Some(pipe) => pipe,
        None => {
            let mut new = connect().context("it is not open")?;
            ask(&mut new, HANDSHAKE, &json!({ "v": 1, "client_id": APP }))?;
            pipe.insert(new)
        }
    };
    ask(pipe, FRAME, &shown.command())
}

#[cfg(unix)]
type Pipe = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Pipe = std::fs::File;

#[cfg(unix)]
fn connect() -> Option<Pipe> {
    let named = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].into_iter().find_map(std::env::var_os);
    let base = std::path::PathBuf::from(named.unwrap_or("/tmp".into()));
    for folder in ["", "app/com.discordapp.Discord", "snap.discord"] {
        for number in 0..10 {
            let place = base.join(folder).join(format!("discord-ipc-{number}"));
            if let Ok(pipe) = Pipe::connect(place) {
                return Some(pipe);
            }
        }
    }
    None
}

#[cfg(windows)]
fn connect() -> Option<Pipe> {
    let mut options = Pipe::options();
    options.read(true).write(true);
    (0..10).find_map(|number| options.open(format!(r"\\.\pipe\discord-ipc-{number}")).ok())
}

fn send(pipe: &mut impl Write, code: u32, body: &[u8]) -> Result<()> {
    let length = body.len() as u32;
    let frame = [code.to_le_bytes().as_slice(), &length.to_le_bytes(), body].concat();
    Ok(pipe.write_all(&frame)?)
}

fn ask(pipe: &mut (impl Read + Write), code: u32, body: &Value) -> Result<()> {
    send(pipe, code, body.to_string().as_bytes())?;
    loop {
        let (mut code, mut length) = ([0; 4], [0; 4]);
        pipe.read_exact(&mut code)?;
        pipe.read_exact(&mut length)?;
        let (code, length) = (u32::from_le_bytes(code), u32::from_le_bytes(length));
        ensure!(length <= LONGEST, "an answer of {length} bytes");
        let mut body = vec![0; length as usize];
        pipe.read_exact(&mut body)?;
        if code == PING {
            send(pipe, PONG, &body)?;
            continue;
        }
        let answer: Value = serde_json::from_slice(&body)?;
        if code != FRAME || answer["evt"] == "ERROR" {
            bail!("{answer}");
        }
        return Ok(());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn discord_is_answered_and_its_refusals_are_heard() {
        let (mut komado, mut discord) = Pipe::pair().unwrap();
        let hello = json!({ "v": 1 });
        send(&mut discord, PING, b"1").unwrap();
        send(&mut discord, FRAME, br#"{"evt":"READY"}"#).unwrap();
        ask(&mut komado, HANDSHAKE, &hello).unwrap();
        send(&mut discord, FRAME, br#"{"evt":"ERROR"}"#).unwrap();
        assert!(ask(&mut komado, FRAME, &hello).is_err());
        send(&mut discord, 2, br#"{"code":4000}"#).unwrap();
        assert!(ask(&mut komado, FRAME, &hello).is_err());
        discord.write_all(&[1, 0, 0, 0, 255, 255, 255, 255]).unwrap();
        assert!(ask(&mut komado, FRAME, &hello).is_err());

        drop(komado);
        let mut heard = Vec::new();
        discord.read_to_end(&mut heard).unwrap();
        let asked = [[0, 0, 0, 0, 7, 0, 0, 0].as_slice(), br#"{"v":1}"#].concat();
        let answered = [4, 0, 0, 0, 1, 0, 0, 0, b'1'];
        assert!(heard.starts_with(&[asked.as_slice(), &answered].concat()));
    }

    #[test]
    fn a_hidden_title_is_nowhere_in_what_discord_gets() {
        let mut work = Work::unknown("al:1".into(), 1);
        work.title = "Mushishi".into();
        work.cover = Some(format!("{COVERS}mushishi.jpg"));
        let mut entry = Entry::numbered(2.);
        entry.name = "Mushishi special".into();
        let command = |entry: &Entry, hidden: &str| {
            Shown::new(&work, entry, Some((1, 2)), |what| what != hidden).command()["args"]["activity"].clone()
        };

        let all = command(&entry, "");
        assert_eq!((&all["details"], &all["state"]), (&json!("Mushishi"), &json!("Episode 2")));
        assert!(all["assets"]["large_image"].is_string() && all["timestamps"]["end"] == 2);
        assert!(command(&entry, PART)["state"].is_null());
        assert!(command(&entry, COVER)["assets"].is_null());
        assert!(command(&entry, TIME)["timestamps"].is_null());
        assert_eq!(command(&entry, TITLE)["state"], "Episode 2");
        entry.number = -1.;
        assert_eq!(command(&entry, "")["state"], "Mushishi special");
        assert!(!command(&entry, TITLE).to_string().to_lowercase().contains("mushishi"));
    }

    #[test]
    fn titles_have_the_length_discord_takes() {
        assert_eq!(fit("K"), "K\u{200b}");
        assert_eq!(fit("Mushishi"), "Mushishi");
        assert_eq!(fit(&"あ".repeat(200)).chars().count(), 128);
    }
}
