use crate::core::Core;
use crate::library::downloads;
use crate::library::model::{Entry, Kind, Work};
use crate::look::art::{ArtKey, Fit, load};
use crate::pages::{novel::fetch_text, reader::fetch_pages};
use crate::sources::extensions::{Guest, Installed, Item, Items, Package, Source, about, entries, fetch, similarity};
use crate::watch::video::{Stream, preferred};
use anyhow::{Context as _, Result, ensure};
use futures::future::{Either, select};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    cmp::Reverse,
    path::PathBuf,
    pin::pin,
    time::{Duration, Instant},
};

pub type Outcome = (Result<String, String>, Duration);

pub fn steps(kind: Kind) -> [&'static str; 4] {
    match kind {
        Kind::Anime => ["Search", "Details", "Episodes", "Video"],
        Kind::Manga => ["Search", "Details", "Chapters", "Pages"],
        Kind::Novel => ["Search", "Details", "Chapters", "Text"],
    }
}

pub async fn run(core: &Core, extension: &Installed, source: &Source, wanted: &Work, mut tell: impl FnMut(Outcome)) {
    let mut since = Instant::now();
    let mut told = |found: Result<String>| {
        tell((found.map_err(|error| format!("{error:#}")), since.elapsed()));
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
        Kind::Novel => text(core, &work, &first).await,
    });
}

pub const PATIENCE: Duration = Duration::from_secs(90);

const KNOWN: [(Kind, [&[&str]; 3]); 3] = [
    (Kind::Anime, [&["One Piece"], &["Attack on Titan", "Shingeki no Kyojin"], &["Demon Slayer", "Kimetsu no Yaiba"]]),
    (Kind::Manga, [&["One Piece"], &["Solo Leveling", "Na Honjaman Level Up"], &["Chainsaw Man"]]),
    (
        Kind::Novel,
        [
            &["Shadow Slave"],
            &["Lord of the Mysteries", "Lord of Mysteries"],
            &["Omniscient Reader's Viewpoint", "Omniscient Reader"],
        ],
    ),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Verdict {
    Works,
    Check,
    Partly,
    #[default]
    Fails,
}

impl Verdict {
    pub const ALL: [Self; 4] = [Self::Works, Self::Check, Self::Partly, Self::Fails];

    pub fn name(self) -> &'static str {
        match self {
            Self::Works => "Works",
            Self::Check => "Wants a check",
            Self::Partly => "Works in part",
            Self::Fails => "Does not work",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Report {
    pub verdict: Verdict,
    pub known: usize,
    pub seconds: f32,
    pub site: Option<String>,
    pub note: String,
}

impl Report {
    pub fn rank(&self) -> (Verdict, Reverse<usize>, u32) {
        (self.verdict, Reverse(self.known), (self.seconds * 1000.) as u32)
    }

    pub fn text(&self) -> String {
        match self.verdict {
            Verdict::Works => {
                let known = format!("has {} of {} well-known titles", self.known, KNOWN[0].1.len());
                format!("Works, {known}, opens one in {:.1} s", self.seconds)
            }
            verdict => format!("{}. {}", verdict.name(), self.note),
        }
    }
}

pub async fn visit(core: &Core, package: &Package, dir: PathBuf, patience: impl Future<Output = ()>) -> Report {
    let mut report = Report::default();
    let end = {
        let tour = async {
            let path = fetch(core, package, dir).await?;
            let guest = Guest::invite(core, package, path).await?;
            tour(core, &guest.extension, &mut report).await
        };
        match select(pin!(tour), pin!(patience)).await {
            Either::Left((end, _)) => end,
            Either::Right(_) => Err(anyhow::anyhow!("It took longer than {} seconds.", PATIENCE.as_secs())),
        }
    };
    let Err(error) = end else { return Report { verdict: Verdict::Works, ..report } };
    report.note = format!("{error:#}");
    report.verdict = match core.host.check_in(&report.note) {
        Some(_) => Verdict::Check,
        None if report.known > 0 => Verdict::Partly,
        None => Verdict::Fails,
    };
    report
}

async fn tour(core: &Core, extension: &Installed, report: &mut Report) -> Result<()> {
    let kind = extension.package.kind;
    let spoken = extension.speaking(&core.language());
    let source = spoken.first().context("It has nothing in your language.")?;
    report.site = source.base_url.clone();
    let popular = core.host.source::<Items>(extension, &source.id, "popular", json!({ "page": 1 })).await;
    let mut picked = None;
    for names in KNOWN.iter().filter(|(of, _)| *of == kind).flat_map(|(_, titles)| titles) {
        let aliases = names[1..].iter().map(|name| (*name).to_owned()).collect();
        let wanted = Work { title: names[0].into(), aliases, kind, ..Work::unknown(String::new(), 0) };
        match search(core, extension, source, &wanted).await {
            Ok((work, _)) => {
                report.known += 1;
                picked.get_or_insert(work);
            }
            Err(_) if popular.is_err() => break,
            Err(_) => {}
        }
    }
    let work = match picked {
        Some(work) => work,
        None => extension.work(source, popular?.items.first().context("It lists nothing.")?),
    };
    let since = Instant::now();
    let steps = steps(kind);
    let (first, _) = list(core, &work).await.context(steps[2])?;
    match kind {
        Kind::Anime => video(core, &work, &first).await,
        Kind::Manga => pages(core, &work, &first).await,
        Kind::Novel => text(core, &work, &first).await,
    }
    .context(steps[3])?;
    report.seconds = since.elapsed().as_secs_f32();
    Ok(())
}

pub fn table<'a>(rows: impl Iterator<Item = (&'a Package, &'a Report)>) -> String {
    let cell = |text: &str| {
        let guard = if text.starts_with(['=', '+', '-', '@']) { "'" } else { "" };
        format!("\"{guard}{}\"", text.replace('"', "\"\""))
    };
    let mut out = String::from("Result,Name,Language,Well-known titles,Seconds to open,Site,Trouble,Package\n");
    for (package, report) in rows {
        let (known, seconds) = (report.known.to_string(), format!("{:.1}", report.seconds));
        let site = report.site.as_deref().unwrap_or_default();
        let cells = [report.verdict.name(), &package.name, &package.lang, &known, &seconds, site, &report.note];
        let line: Vec<_> = cells.into_iter().chain([package.pkg.as_str()]).map(cell).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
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

fn closeness(typed: &str, title: &str) -> f32 {
    let within = title.to_lowercase().contains(&typed.to_lowercase());
    similarity(typed, title).max(if within { 0.9 } else { 0. })
}

async fn details(core: &Core, work: &Work) -> Result<String> {
    let about = about(core, work.link.as_ref().context("This title has no source.")?).await?;
    let mut has = Vec::new();
    let work = Work { cover: about.cover.or(work.cover.clone()), ..work.clone() };
    if let Some(cover) = ArtKey::cover(&work, Fit::Thumb) {
        load(core.clone(), cover, false).await.context("The cover did not load")?;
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
    let page = load(core.clone(), first, false).await.context("The first page did not load")?;
    Ok(format!("{} pages, the first is {} × {}", pages.len(), page.width, page.height))
}

async fn text(core: &Core, work: &Work, entry: &Entry) -> Result<String> {
    let blocks = fetch_text(core, work, entry).await?;
    let words: usize = blocks.iter().flat_map(|block| &block.runs).map(|run| run.text.split_whitespace().count()).sum();
    Ok(format!("{words} words in {} paragraphs", blocks.len()))
}

async fn video(core: &Core, work: &Work, entry: &Entry) -> Result<String> {
    let stream = Stream::open(core.clone(), work, entry).await?;
    let (_, videos) = stream.first().await?;
    let first = preferred(core, &videos);
    let mut failure = None;
    for ix in std::iter::once(first).chain((0..videos.len()).filter(|ix| *ix != first)) {
        let title = &videos[ix].title;
        let answered = async {
            let (core, video) = (core.clone(), stream.resolve(&videos[ix]).await?);
            blocking::unblock(move || downloads::answers(&core, &video)).await
        };
        match answered.await {
            Ok(()) if ix == first => return Ok(format!("{title} plays, one of {}", videos.len())),
            Ok(()) => return Ok(format!("{title} plays, {} does not", videos[first].title)),
            Err(error) => _ = failure.get_or_insert(error),
        }
    }
    Err(failure.context("The source has no video for this episode.")?.context("None of its videos answers"))
}
