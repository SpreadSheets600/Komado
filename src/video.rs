use crate::anilist;
use crate::core::Core;
use crate::downloads;
use crate::extensions::{Installed, from_fastest};
use crate::model::{Entry, Work, following, neighbour};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Clone, Debug, Deserialize)]
pub struct Hoster {
    pub id: String,
    #[serde(default)]
    pub name: String,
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
    pub fn skip_label(&self) -> Option<&'static str> {
        match self.kind.as_str() {
            "Opening" | "MixedOp" => Some("Skip opening"),
            "Ending" => Some("Skip ending"),
            "Recap" => Some("Skip recap"),
            _ => None,
        }
    }
}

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

    pub async fn resolve(&self, video: &Video) -> Result<Video> {
        let mut ready: Video =
            self.core.host.source(&self.extension, &self.source, "resolveVideo", json!({ "video": video.id })).await?;
        ensure!(is_web(&ready.url), "The source gave an address Komado will not open.");
        ready.subtitles.retain(|side| is_web(&side.url));
        ready.audio.retain(|side| is_web(&side.url));
        Ok(ready)
    }
}

pub type Found = (Stream, usize, Vec<Video>);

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

pub fn skips_filler(core: &Core) -> bool {
    core.flag("player.filler")
}

pub fn beside(core: &Core, entries: &[Entry], ix: usize, forward: bool) -> Option<usize> {
    if forward { following(entries, ix, skips_filler(core)) } else { neighbour(entries, ix, false) }
}

pub fn near_end(position: f64, duration: f64) -> bool {
    duration > 0. && duration - position < 120.
}

pub async fn prepare(core: Core, work: Work, entry: Entry) {
    if downloads::video(&core, &work, &entry).is_some() {
        return;
    }
    match find(&core, &work, &entry).await {
        Ok(found) => core.videos.keep(&work, &entry, found),
        Err(error) => log::info!("getting {} ready: {error}", entry.label(work.kind)),
    }
}

fn is_web(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

pub const PREFER: &str = "player.prefer";
pub const AVOID: &str = "player.avoid";

pub fn preferred(core: &Core, videos: &[Video]) -> usize {
    let quality = core.store.setting("player.quality").and_then(|text| text.parse().ok());
    choose(videos, quality, Voice::wanted(core), &Words::wanted(core))
}

pub fn choice(core: &Core, work: &Work, name: &str) -> Option<String> {
    let own = core.store.setting(&format!("player.{name}:{}", work.key));
    own.or_else(|| core.store.setting(&format!("player.{name}")).filter(|_| name != "delay"))
}

pub fn keep_choice(core: &Core, work: &Work, name: &str, value: &str) {
    for key in [format!("player.{name}:{}", work.key), format!("player.{name}")] {
        if let Err(error) = core.store.set_setting(&key, value) {
            log::error!("saving {key}: {error}");
        }
    }
}

pub fn like(names: &[String], wanted: &str) -> Option<usize> {
    let language = |name: &str| name.chars().take(2).collect::<String>().to_lowercase();
    let same = names.iter().position(|name| name.eq_ignore_ascii_case(wanted));
    same.or_else(|| names.iter().position(|name| language(name) == language(wanted)))
}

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

    fn rank(&self, name: &str) -> usize {
        let name = name.to_lowercase();
        if self.avoid.iter().any(|word| name.contains(word)) {
            return usize::MAX;
        }
        self.prefer.iter().position(|word| name.contains(word)).unwrap_or(self.prefer.len())
    }
}

fn lines(title: &str) -> Option<u32> {
    let words = title.split(|c: char| !c.is_ascii_alphanumeric());
    words.filter_map(|word| word.strip_suffix(['p', 'P'])?.parse().ok()).max()
}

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
        let below = all.iter().rev().filter(|ix| lines(ix).is_some_and(|n| n <= quality)).max_by_key(|ix| lines(ix));
        let above = all.iter().filter(|ix| lines(ix).is_some()).min_by_key(|ix| lines(ix));
        if let Some(ix) = below.or(above) {
            return *ix;
        }
    }
    all.iter().copied().find(|ix| videos[*ix].preferred).or(all.first().copied()).unwrap_or(0)
}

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
        if let (Some(start), Some(end)) = (start, end)
            && end > start
            && parts.iter().all(|part| part.kind != kind)
        {
            parts.push(Chapter { start, end, kind: kind.into() });
        }
    }
    parts
}

pub fn is_finished(core: &Core, position: f64, duration: f64) -> bool {
    let percent = core.store.setting("player.finished").and_then(|text| text.parse().ok()).unwrap_or(90.);
    duration > 0. && position / duration >= percent / 100.
}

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
}
