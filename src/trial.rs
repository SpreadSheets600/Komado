//! Trying a source out: whether it has a title, and whether everything behind the title answers.

use crate::art::{ArtKey, Fit, load};
use crate::core::Core;
use crate::extensions::{Installed, Item, Items, Source, about, entries, similarity};
use crate::model::{Entry, Kind, Work};
use crate::pages::reader::fetch_pages;
use crate::video::{Stream, preferred};
use anyhow::{Context as _, Result, ensure};
use serde_json::json;
use std::time::{Duration, Instant};

/// What a step found or why it failed, and how long it took.
pub type Outcome = (Result<String, String>, Duration);

pub fn steps(kind: Kind) -> [&'static str; 4] {
    match kind {
        Kind::Anime => ["Search", "Details", "Episodes", "Video"],
        Kind::Manga => ["Search", "Details", "Chapters", "Pages"],
    }
}

/// Goes through the steps in order and tells how each went. It ends early when the rest have nothing to go on.
pub async fn run(core: &Core, extension: &Installed, source: &Source, wanted: &Work, mut tell: impl FnMut(Outcome)) {
    let mut since = Instant::now();
    let mut told = |found: Result<String>| {
        tell((found.map_err(|error| error.to_string()), since.elapsed()));
        since = Instant::now();
    };
    let work = match search(core, extension, source, wanted).await {
        Ok((work, text)) => {
            told(Ok(text));
            work
        }
        Err(error) => return told(Err(error)),
    };
    told(details(core, &work).await);
    let first = match list(core, &work).await {
        Ok((first, text)) => {
            told(Ok(text));
            first
        }
        Err(error) => return told(Err(error)),
    };
    told(match work.kind {
        Kind::Anime => video(core, &work, &first).await,
        Kind::Manga => pages(core, &work, &first).await,
    });
}

async fn search(core: &Core, extension: &Installed, source: &Source, wanted: &Work) -> Result<(Work, String)> {
    let mut seen = 0;
    let mut closest: Option<(f32, Item)> = None;
    for name in std::iter::once(&wanted.title).chain(&wanted.aliases).take(3) {
        let params = json!({ "query": name, "page": 1 });
        let found: Items = core.host.source(extension, &source.id, "search", params).await?;
        seen += found.items.len();
        for item in found.items {
            let score = closeness(name, &item.title);
            if closest.as_ref().is_none_or(|(top, _)| score > *top) {
                closest = Some((score, item));
            }
        }
        if closest.as_ref().is_some_and(|(score, _)| *score >= 0.9) {
            break;
        }
    }
    let (score, item) = closest.context("Nothing found by that name.")?;
    ensure!(score >= 0.6, "Not there. The closest of {seen} results is {}.", item.title);
    let results = if seen == 1 { "the only result".to_owned() } else { format!("one of {seen} results") };
    Ok((extension.work(source, &item), format!("{}, {results}", item.title)))
}

/// Part of a name is enough to find a title by, but the whole name is better.
fn closeness(typed: &str, title: &str) -> f32 {
    let within = title.to_lowercase().contains(&typed.to_lowercase());
    similarity(typed, title).max(if within { 0.9 } else { 0. })
}

async fn details(core: &Core, work: &Work) -> Result<String> {
    let about = about(core, work.link.as_ref().context("This title has no source.")?).await?;
    let mut has = Vec::new();
    let work = Work { cover: about.cover.or(work.cover.clone()), ..work.clone() };
    if let Some(cover) = ArtKey::cover(&work, Fit::Thumb) {
        load(core.clone(), cover).await.context("The cover did not load.")?;
        has.push("cover".to_owned());
    }
    if about.description.is_some_and(|text| !text.trim().is_empty()) {
        has.push("description".into());
    }
    if !about.genres.is_empty() {
        has.push(format!("{} genres", about.genres.len()));
    }
    ensure!(!has.is_empty(), "The source says nothing about it.");
    Ok(format!("Has {}", has.join(", ")))
}

/// The first episode or chapter: the newest ones are sometimes for members only.
async fn list(core: &Core, work: &Work) -> Result<(Entry, String)> {
    let found = entries(core, work.kind, work.link.as_ref().context("This title has no source.")?).await?;
    let unit = work.kind.unit().to_lowercase();
    let count = found.len();
    let first = found.into_iter().next_back().with_context(|| format!("There is no {unit} yet."))?;
    Ok((first, format!("{count} {unit}{}", if count == 1 { "" } else { "s" })))
}

async fn pages(core: &Core, work: &Work, entry: &Entry) -> Result<String> {
    let pages = fetch_pages(core, work, entry).await?;
    let first = ArtKey { origin: pages[0].clone(), fit: Fit::Page };
    let page = load(core.clone(), first).await.context("The first page did not load.")?;
    Ok(format!("{} pages, the first is {} × {}", pages.len(), page.width, page.height))
}

async fn video(core: &Core, work: &Work, entry: &Entry) -> Result<String> {
    let stream = Stream::open(core.clone(), work, entry).await?;
    let (_, videos) = stream.first().await?;
    let video = stream.resolve(&videos[preferred(core, &videos)]).await?;
    let (own, name) = (core.clone(), video.title.clone());
    blocking::unblock(move || {
        let ask = own.http.get(&video.url);
        // The answer is enough: what follows is the whole episode.
        video.headers.iter().fold(ask, |ask, (name, value)| ask.header(name, value)).call().map(drop)
    })
    .await
    .context("The address of the video does not answer.")?;
    let servers = stream.hosters.len();
    Ok(format!("{name}, from {servers} server{}", if servers == 1 { "" } else { "s" }))
}

#[cfg(test)]
mod tests {
    use super::closeness;

    #[test]
    fn part_of_a_name_finds_it() {
        assert!(closeness("frieren", "Sousou no Frieren") >= 0.6);
        assert!(closeness("Frieren", "Frieren") > closeness("Frieren", "Frieren: Beyond Journey's End"));
        assert!(closeness("frieren", "One Piece") < 0.6);
    }
}
