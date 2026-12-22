//! From an episode to something a player can open.

use crate::core::Core;
use crate::extensions::Installed;
use crate::model::{Entry, Work};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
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
    core: Core,
    extension: Installed,
    source: String,
    pub hosters: Vec<Hoster>,
}

impl Stream {
    pub async fn open(core: Core, work: &Work, entry: &Entry) -> Result<Self> {
        let link = work.link.clone().context("This series has no source.")?;
        let extension = core.store.extension(&link.pkg)?;
        let params = json!({ "url": entry.url, "name": entry.name });
        let hosters: Vec<Hoster> = core.host.source(&extension, &link.source, "hosters", params).await?;
        ensure!(!hosters.is_empty(), "The source has no video for this episode.");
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

/// mpv opens local files and devices too, which a source has no business naming.
fn is_web(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

pub fn preferred(videos: &[Video]) -> usize {
    videos.iter().position(|video| video.preferred).unwrap_or(0)
}

/// Close enough to the end that what is left is credits.
pub fn is_finished(position: f64, duration: f64) -> bool {
    duration > 0. && position / duration >= 0.9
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
        assert_eq!(preferred(&[Video { preferred: false, ..video.clone() }, video]), 1);
    }
}
