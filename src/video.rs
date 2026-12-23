//! From an episode to something a player can open.

use crate::anilist;
use crate::core::Core;
use crate::downloads;
use crate::extensions::{Installed, from_fastest};
use crate::model::{Entry, Work};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// A server an episode is on.
#[derive(Clone, Debug, Deserialize)]
pub struct Hoster {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Known already for some sources, asked for with the others.
    pub videos: Option<Vec<Video>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Video {
    pub id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub preferred: bool,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub subtitles: Vec<Side>,
    #[serde(default)]
    pub audio: Vec<Side>,
    #[serde(default)]
    pub timestamps: Vec<Chapter>,
}

/// A subtitle or audio track in a file of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Side {
    pub url: String,
    #[serde(default)]
    pub lang: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub start: f64,
    pub end: f64,
    #[serde(default, rename = "type")]
    pub kind: String,
}

impl Chapter {
    /// What the button that jumps over this part says.
    pub fn skip_label(&self) -> Option<&'static str> {
        match self.kind.as_str() {
            "Opening" | "MixedOp" => Some("Skip opening"),
            "Ending" => Some("Skip ending"),
            "Recap" => Some("Skip recap"),
            _ => None,
        }
    }
}

/// The servers and videos of one episode.
#[derive(Clone)]
pub struct Stream {
    pub core: Core,
    extension: Installed,
    source: String,
    pub hosters: Vec<Hoster>,
}

impl Stream {
    pub async fn open(core: Core, work: &Work, entry: &Entry) -> Result<Self> {
        let link = work.link.clone().context("This series has no source.")?;
        let extension = core.store.extension(&link.pkg)?;
        let params = json!({ "url": entry.url, "name": entry.name });
        let mut hosters: Vec<Hoster> = core.host.source(&extension, &link.source, "hosters", params).await?;
        ensure!(!hosters.is_empty(), "The source has no video for this episode.");
        let (voice, words) = (Voice::wanted(&core), Words::wanted(&core));
        hosters.sort_by_key(|hoster| (!voice.fits(&hoster.name), words.rank(&hoster.name)));
        Ok(Self { core, extension, source: link.source, hosters })
    }

    pub async fn videos(&self, hoster: &Hoster) -> Result<Vec<Video>> {
        if let Some(videos) = hoster.videos.clone().filter(|videos| !videos.is_empty()) {
            return Ok(videos);
        }
        self.core.host.source(&self.extension, &self.source, "hosterVideos", json!({ "hoster": hoster.id })).await
    }

    /// The first server with videos, and what it has.
    pub async fn first(&self) -> Result<(usize, Vec<Video>)> {
        let mut failure = None;
        for (ix, hoster) in self.hosters.iter().enumerate() {
            match self.videos(hoster).await {
                Ok(videos) if !videos.is_empty() => return Ok((ix, videos)),
                Ok(_) => {}
                Err(error) => failure = Some(error),
            }
        }
        Err(failure.unwrap_or_else(|| anyhow::anyhow!("The source has no video for this episode.")))
    }

    /// The video with its final address.
    pub async fn resolve(&self, video: &Video) -> Result<Video> {
        let mut ready: Video =
            self.core.host.source(&self.extension, &self.source, "resolveVideo", json!({ "video": video.id })).await?;
        ensure!(is_web(&ready.url), "The source gave an address Komado will not open.");
        ready.subtitles.retain(|side| is_web(&side.url));
        ready.audio.retain(|side| is_web(&side.url));
        Ok(ready)
    }
}

/// A stream, the server to start with, and the videos it has.
pub type Found = (Stream, usize, Vec<Video>);

/// The videos of an episode, from whichever of the title's sources has them.
pub async fn find(core: &Core, work: &Work, entry: &Entry) -> Result<Found> {
    if let Some(found) = core.videos.take(work, entry) {
        return Ok(found);
    }
    let ask = async |work: &Work, entry: &Entry| {
        let stream = Stream::open(core.clone(), work, entry).await?;
        let (server, videos) = stream.first().await?;
        Ok((stream, server, videos))
    };
    from_fastest(core, work, entry, ask).await
}

/// Whether so little is left that the next episode should be got ready.
pub fn near_end(position: f64, duration: f64) -> bool {
    duration > 0. && duration - position < 120.
}

/// Finds an episode's videos before it is opened, unless it is on the device.
pub async fn prepare(core: Core, work: Work, entry: Entry) {
    if downloads::video(&core, &work, &entry).is_some() {
        return;
    }
    match find(&core, &work, &entry).await {
        Ok(found) => core.videos.keep(&work, &entry, found),
        Err(error) => log::info!("getting {} ready: {error}", entry.label(work.kind)),
    }
}

/// mpv opens local files and devices too, which a source has no business naming.
fn is_web(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// Settings: words with commas between them.
pub const PREFER: &str = "player.prefer";
pub const AVOID: &str = "player.avoid";

/// The one to start with, by what the settings ask for.
pub fn preferred(core: &Core, videos: &[Video]) -> usize {
    let quality = core.store.setting("player.quality").and_then(|text| text.parse().ok());
    choose(videos, quality, Voice::wanted(core), &Words::wanted(core))
}

/// How a title is played: the way chosen for it, or else for the one before.
pub fn choice(core: &Core, work: &Work, name: &str) -> Option<String> {
    let own = core.store.setting(&format!("player.{name}:{}", work.key));
    // A delay is about the files of one title.
    own.or_else(|| core.store.setting(&format!("player.{name}")).filter(|_| name != "delay"))
}

pub fn keep_choice(core: &Core, work: &Work, name: &str, value: &str) {
    for key in [format!("player.{name}:{}", work.key), format!("player.{name}")] {
        if let Err(error) = core.store.set_setting(&key, value) {
            log::error!("saving {key}: {error}");
        }
    }
}

/// The track named like the one chosen before: by its whole name, or in the same language.
pub fn like(names: &[String], wanted: &str) -> Option<usize> {
    // "en", "eng", "en-US" and "English (US)" begin alike. So do most others.
    let language = |name: &str| name.chars().take(2).collect::<String>().to_lowercase();
    let same = names.iter().position(|name| name.eq_ignore_ascii_case(wanted));
    same.or_else(|| names.iter().position(|name| language(name) == language(wanted)))
}

/// Which language an episode is wanted in, as far as names give it away.
#[derive(Clone, Copy, PartialEq)]
enum Voice {
    Any,
    Original,
    Dubbed,
}

impl Voice {
    fn wanted(core: &Core) -> Self {
        match core.store.setting("player.voice").as_deref() {
            Some("sub") => Self::Original,
            Some("dub") => Self::Dubbed,
            _ => Self::Any,
        }
    }

    fn fits(self, name: &str) -> bool {
        let dubbed = name.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|word| word.starts_with("dub"));
        self == Self::Any || dubbed == (self == Self::Dubbed)
    }
}

/// Words in the names of servers and videos that someone looks for, and those to stay away from.
#[derive(Default)]
struct Words {
    prefer: Vec<String>,
    avoid: Vec<String>,
}

impl Words {
    fn wanted(core: &Core) -> Self {
        let words = |name| Self::split(&core.store.setting(name).unwrap_or_default());
        Self { prefer: words(PREFER), avoid: words(AVOID) }
    }

    fn split(text: &str) -> Vec<String> {
        text.split(',').map(|word| word.trim().to_lowercase()).filter(|word| !word.is_empty()).collect()
    }

    /// The lower, the better.
    fn rank(&self, name: &str) -> usize {
        let name = name.to_lowercase();
        if self.avoid.iter().any(|word| name.contains(word)) {
            return usize::MAX;
        }
        self.prefer.iter().position(|word| name.contains(word)).unwrap_or(self.prefer.len())
    }
}

/// "1080p" and "Server - 720p (sub)" say how many lines the picture has.
fn lines(title: &str) -> Option<u32> {
    let words = title.split(|c: char| !c.is_ascii_alphanumeric());
    words.filter_map(|word| word.strip_suffix(['p', 'P'])?.parse().ok()).max()
}

/// The best picture up to `quality` lines, or the smallest above it. Without one, the source's choice.
fn choose(videos: &[Video], quality: Option<u32>, voice: Voice, words: &Words) -> usize {
    let mut all: Vec<usize> = (0..videos.len()).filter(|ix| voice.fits(&videos[*ix].title)).collect();
    if all.is_empty() {
        all = (0..videos.len()).collect();
    }
    let rank = |ix: &usize| words.rank(&videos[*ix].title);
    if let Some(best) = all.iter().map(rank).min() {
        all.retain(|ix| rank(ix) == best);
    }
    if let Some(quality) = quality {
        let lines = |ix: &usize| lines(&videos[*ix].title);
        // The first of several alike: sources put the ones that work best there.
        let below = all.iter().rev().filter(|ix| lines(ix).is_some_and(|n| n <= quality)).max_by_key(|ix| lines(ix));
        let above = all.iter().filter(|ix| lines(ix).is_some()).min_by_key(|ix| lines(ix));
        if let Some(ix) = below.or(above) {
            return *ix;
        }
    }
    all.iter().copied().find(|ix| videos[*ix].preferred).or(all.first().copied()).unwrap_or(0)
}

/// The opening, the ending and the recap of an episode, from AniSkip. Blocks.
pub fn parts(core: &Core, work: &Work, entry: &Entry) -> Vec<Chapter> {
    if entry.number < 1. || core.store.setting("player.skip").as_deref() == Some("off") {
        return Vec::new();
    }
    let found = anilist::mal_id(core, work).and_then(|id| {
        let Some(id) = id else { return Ok(Vec::new()) };
        let key = format!("skips:{id}:{}", entry.number);
        if let Some((parts, age)) = core.store.cached::<Vec<Chapter>>(&key)
            && age < 7 * 86_400
        {
            return Ok(parts);
        }
        let parts = ask_aniskip(core, id, entry.number)?;
        core.store.cache(&key, &parts)?;
        Ok(parts)
    });
    found.inspect_err(|error| log::info!("no openings for {}: {error}", work.title)).unwrap_or_default()
}

fn ask_aniskip(core: &Core, id: i64, episode: f64) -> Result<Vec<Chapter>> {
    let kinds = ["op", "ed", "mixed-op", "mixed-ed", "recap"].map(|kind| format!("types={kind}")).join("&");
    let url = format!("https://api.aniskip.com/v2/skip-times/{id}/{episode}?{kinds}&episodeLength=0");
    let answer = match core.http.get(url).call() {
        Ok(mut found) => found.body_mut().read_json::<Value>()?,
        // Nobody has marked this one yet.
        Err(ureq::Error::StatusCode(404)) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    Ok(read_aniskip(&answer))
}

fn read_aniskip(answer: &Value) -> Vec<Chapter> {
    let results = answer["results"].as_array().into_iter().flatten();
    let mut parts: Vec<Chapter> = Vec::new();
    for row in results {
        let kind = match row["skipType"].as_str() {
            Some("op" | "mixed-op") => "Opening",
            Some("ed" | "mixed-ed") => "Ending",
            Some("recap") => "Recap",
            _ => continue,
        };
        let (start, end) = (row["interval"]["startTime"].as_f64(), row["interval"]["endTime"].as_f64());
        // People mark the same part more than once.
        if let (Some(start), Some(end)) = (start, end)
            && end > start
            && parts.iter().all(|part| part.kind != kind)
        {
            parts.push(Chapter { start, end, kind: kind.into() });
        }
    }
    parts
}

/// Close enough to the end that what is left is credits.
pub fn is_finished(core: &Core, position: f64, duration: f64) -> bool {
    let percent = core.store.setting("player.finished").and_then(|text| text.parse().ok()).unwrap_or(90.);
    duration > 0. && position / duration >= percent / 100.
}

/// How many seconds one press jumps.
pub fn step(core: &Core) -> f64 {
    let usual = if cfg!(target_os = "android") { 10. } else { 5. };
    core.store.setting("player.step").and_then(|text| text.parse().ok()).unwrap_or(usual)
}

pub fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.) as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_played() {
        assert!(is_web("https://example.org/a.m3u8") && is_web("http://127.0.0.1:4000/x"));
        for bad in ["file:///etc/passwd", "/etc/passwd", "av://v4l2:/dev/video0", "edl://x", ""] {
            assert!(!is_web(bad), "{bad}");
        }
    }

    #[test]
    fn clocks() {
        assert_eq!(clock(65.9), "1:05");
        assert_eq!(clock(3725.), "1:02:05");
        assert_eq!(clock(-3.), "0:00");
    }

    #[test]
    fn reads_the_hosts_videos() {
        let video: Video = serde_json::from_value(json!({
            "id": "4", "url": "https://example.org/v", "title": "1080p", "preferred": true, "initialized": true,
            "headers": { "Referer": "https://example.org" }, "subtitles": [{ "url": "https://example.org/s", "lang": "en" }],
            "timestamps": [{ "start": 5.0, "end": 90.0, "name": "OP", "type": "Opening" }]
        }))
        .unwrap();
        assert_eq!(video.timestamps[0].skip_label(), Some("Skip opening"));
        let named = |title: &str| Video { preferred: false, title: title.into(), ..video.clone() };
        let any = &Words::default();
        assert_eq!(choose(&[named("a"), video.clone()], None, Voice::Any, any), 1);
        let all = [named("A 1080p dub"), named("A 720p"), named("B 720p"), named("A 480p (Dub)")];
        assert_eq!(choose(&all, Some(720), Voice::Any, any), 1);
        assert_eq!(choose(&all, Some(1080), Voice::Original, any), 1);
        assert_eq!(choose(&all, Some(720), Voice::Dubbed, any), 3);
        assert_eq!(choose(&all, Some(360), Voice::Any, any), 3);
        assert_eq!(choose(&all, None, Voice::Dubbed, any), 0);
        let words = |prefer, avoid| Words { prefer: Words::split(prefer), avoid: Words::split(avoid) };
        let named = [named("Fast 1080p HEVC"), named("Slow 1080p"), named("Fast 720p")];
        assert_eq!(choose(&named, Some(1080), Voice::Any, &words("", "hevc")), 1);
        assert_eq!(choose(&named, Some(1080), Voice::Any, &words("fast, slow", "HEVC")), 2);
        assert_eq!(choose(&named, Some(1080), Voice::Any, &words("", "fast, slow")), 0, "one of them has to play");
    }

    #[test]
    fn finds_the_track_chosen_before() {
        let names = ["Deutsch", "English (Signs)", "English"].map(String::from);
        assert_eq!(like(&names, "english"), Some(2));
        assert_eq!(like(&names, "eng"), Some(1));
        assert_eq!(like(&names, "Français"), None);
    }

    #[test]
    fn reads_openings() {
        let answer = json!({ "found": true, "results": [
            { "interval": { "startTime": 60.5, "endTime": 150.5 }, "skipType": "op" },
            { "interval": { "startTime": 61.0, "endTime": 151.0 }, "skipType": "op" },
            { "interval": { "startTime": 9.0, "endTime": 3.0 }, "skipType": "ed" },
        ]});
        assert_eq!(read_aniskip(&answer), [Chapter { start: 60.5, end: 150.5, kind: "Opening".into() }]);
    }
}
