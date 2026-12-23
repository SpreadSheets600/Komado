//! The library as a file: Komado's own backups, and those of Mihon, Aniyomi and apps like them.

use crate::core::Core;
use crate::extensions::{self, Package};
use crate::model::{Entry, Kind, Link, Progress, Work, number_in};
use crate::store::now;
use crate::trackers;
use anyhow::{Context as _, Result, bail, ensure};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeOwned, Error as _},
};
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::Path,
};

/// More than any library, and less than what would fill the memory of a phone.
const MOST: u64 = 256 << 20;

/// Settings that belong to one device, or that nobody else should read.
const OWN: [&str; 11] = [
    "account.",
    "anilist.",
    "client.",
    "sync.",
    "downloads.folder",
    "updates.at",
    "local.",
    "lock.",
    "trouble:",
    "copies.",
    // Numbers of lists, which another device gives out differently.
    "lists.",
];

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Backup {
    pub komado: u32,
    pub at: i64,
    #[serde(deserialize_with = "known")]
    pub works: Vec<Kept>,
    #[serde(default)]
    pub lists: Vec<String>,
    /// Addresses of extension repositories.
    #[serde(default)]
    pub repos: Vec<String>,
    #[serde(default, deserialize_with = "known")]
    pub extensions: Vec<Package>,
    #[serde(default)]
    pub settings: HashMap<String, String>,
}

/// Leaves out what is of a kind there is no more: what was kept before may have novels.
pub fn known<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Vec<T>, D::Error> {
    let rows = Vec::<serde_json::Value>::deserialize(from)?;
    let novel = |row: &serde_json::Value| row["kind"] == "NOVEL" || row["work"]["kind"] == "NOVEL";
    rows.into_iter()
        .filter(|row| !novel(row))
        .map(|row| serde_json::from_value(row).map_err(D::Error::custom))
        .collect()
}

/// A title, and everything remembered about it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub work: Work,
    /// When it was added to the library, if it is in it.
    pub saved_at: Option<i64>,
    /// When it was last added, removed or put in a list.
    pub changed_at: i64,
    #[serde(default)]
    pub lists: Vec<String>,
    #[serde(default)]
    pub progress: Vec<Row>,
    #[serde(default)]
    pub links: Vec<Link>,
    /// Which title of another site it is: the site, the number there and its name.
    #[serde(default)]
    pub tracks: Vec<(String, String, String)>,
    /// The chapters or episodes as last seen. Only other apps' backups bring them.
    #[serde(skip)]
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub entry: String,
    pub label: String,
    pub position: f64,
    pub total: f64,
    pub done: bool,
    /// When it was opened, 0 when it is not in history.
    pub at: i64,
    pub changed_at: i64,
}

impl Row {
    fn new(progress: Progress, at: i64) -> Self {
        let Progress { entry, label, position, total, done } = progress;
        Self { entry, label, position, total, done, at, changed_at: at.max(1) }
    }
}

pub fn pack(backup: &Backup) -> Result<Vec<u8>> {
    let mut out = GzEncoder::new(Vec::new(), Compression::default());
    out.write_all(&serde_json::to_vec(backup)?)?;
    Ok(out.finish()?)
}

fn plain(file: &[u8]) -> Result<Vec<u8>> {
    let mut plain = Vec::new();
    if file.starts_with(&[0x1f, 0x8b]) {
        GzDecoder::new(file).take(MOST).read_to_end(&mut plain).context("This file is damaged.")?;
    } else {
        plain.extend_from_slice(file);
    }
    Ok(plain)
}

/// Reads a backup, whichever app it is from.
pub fn unpack(file: &[u8]) -> Result<Backup> {
    let plain = plain(file)?;
    if plain.first() != Some(&b'{') {
        return tachibk(&plain).context("This is not a backup Komado can read.");
    }
    let backup: Backup = serde_json::from_slice(&plain).context("This is not a backup Komado can read.")?;
    ensure!(backup.komado == 1, "This backup is from a newer Komado. Update this one first.");
    Ok(backup)
}

/// Everything there is to keep, for a file.
pub fn everything(core: &Core) -> Result<Backup> {
    let mut settings = core.store.settings()?;
    settings.retain(|key, _| !OWN.iter().any(|own| key.starts_with(own)));
    Ok(Backup {
        komado: 1,
        at: now(),
        works: core.store.kept()?,
        lists: core.store.categories()?.into_iter().map(|(_, name)| name).collect(),
        repos: core.store.repos()?.into_iter().map(|repo| repo.url).collect(),
        extensions: core.store.extensions()?.into_iter().map(|extension| extension.package).collect(),
        settings,
    })
}

/// How many days are kept.
const DAYS: usize = 3;

/// The copies the app made by itself, newest first.
pub fn copies(core: &Core) -> Vec<std::path::PathBuf> {
    let files = std::fs::read_dir(core.data.join("copies")).into_iter().flatten().flatten();
    let mut files: Vec<_> =
        files.map(|file| file.path()).filter(|path| path.extension() == Some("gz".as_ref())).collect();
    files.sort();
    files.reverse();
    files
}

/// Keeps a copy of everything once a day, for when something goes wrong. Blocks.
pub fn copy_today(core: &Core) -> Result<()> {
    let day = (now() + core.store.clock_offset()) / 86_400;
    let (year, month, date) = crate::anilist::civil(day * 86_400);
    let folder = core.data.join("copies");
    let path = folder.join(format!("{year}-{month:02}-{date:02}.json.gz"));
    // An empty library is what one of them is for, not worth one itself.
    if path.exists() || core.store.library()?.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(&folder)?;
    let part = path.with_extension("part");
    std::fs::write(&part, pack(&everything(core)?)?)?;
    std::fs::rename(part, path)?;
    for old in copies(core).iter().skip(DAYS) {
        std::fs::remove_file(old)?;
    }
    Ok(())
}

/// Brings a file in, and says what came. Extensions are for `reinstall`. What is newer here stays,
/// unless `back` asks for how it was then. Blocks.
pub fn bring_in(core: &Core, path: &Path, back: bool) -> Result<(usize, Backup)> {
    let mut file = Vec::new();
    std::fs::File::open(path)?.take(MOST).read_to_end(&mut file)?;
    let file = plain(&file)?;
    if let Some((kind, list)) = trackers::mal_export(&String::from_utf8_lossy(&file)) {
        return Ok((trackers::shelve_mal(core, kind, &list)?, Backup::default()));
    }
    let mut backup = unpack(&file)?;
    if back {
        for kept in &mut backup.works {
            kept.changed_at = now();
            kept.progress.iter_mut().for_each(|row| row.changed_at = now());
        }
    }
    for list in &backup.lists {
        core.store.add_category(list)?;
    }
    for (key, value) in &backup.settings {
        if !OWN.iter().any(|own| key.starts_with(own)) {
            core.store.set_setting(key, value)?;
        }
    }
    core.store.merge(&backup.works)?;
    let titles = backup.works.iter().filter(|kept| kept.saved_at.is_some()).count();
    Ok((titles, backup))
}

/// Adds the repositories and extensions of a backup that are missing. Says how many could not be.
pub async fn reinstall(core: &Core, backup: &Backup) -> usize {
    let mut failed = 0;
    let known: Vec<String> = core.store.repos().unwrap_or_default().into_iter().map(|repo| repo.url).collect();
    for url in backup.repos.iter().filter(|url| !known.contains(url)) {
        let (own, url) = (core.clone(), url.clone());
        let added = blocking::unblock(move || own.store.save_repo(&extensions::fetch_repo(&own, &url)?)).await;
        if let Err(error) = added {
            log::warn!("a repository of a backup: {error}");
            failed += 1;
        }
    }
    // Only what a repository here offers, not whatever address a file names.
    let offered: Vec<Package> = core.store.repos().unwrap_or_default().into_iter().flat_map(|r| r.packages).collect();
    let installed = core.store.extensions().unwrap_or_default();
    for package in &backup.extensions {
        let own = package.pkg == extensions::OWN;
        if own || installed.iter().any(|extension| extension.package.pkg == package.pkg) {
            continue;
        }
        let Some(package) = offered.iter().find(|offer| offer.pkg == package.pkg) else {
            failed += 1;
            continue;
        };
        if let Err(error) = extensions::install(core.clone(), package.clone()).await {
            log::warn!("installing {} of a backup: {error}", package.name);
            failed += 1;
        }
    }
    failed
}

// Protobuf, as much of it as Mihon's backups use

#[derive(Clone, Copy)]
enum Value<'a> {
    Number(u64),
    Float(f32),
    Bytes(&'a [u8]),
}

impl<'a> Value<'a> {
    fn int(self) -> i64 {
        if let Value::Number(number) = self { number as i64 } else { 0 }
    }

    fn number(self) -> f64 {
        match self {
            Value::Number(number) => number as f64,
            Value::Float(number) => number.into(),
            Value::Bytes(_) => 0.,
        }
    }

    fn bytes(self) -> &'a [u8] {
        if let Value::Bytes(bytes) = self { bytes } else { &[] }
    }

    fn text(self) -> String {
        String::from_utf8_lossy(self.bytes()).into_owned()
    }

    /// Repeated numbers, which come one by one or all in one.
    fn ints(self) -> Result<Vec<i64>> {
        let Value::Bytes(mut rest) = self else { return Ok(vec![self.int()]) };
        let mut out = Vec::new();
        while !rest.is_empty() {
            out.push(varint(&mut rest)? as i64);
        }
        Ok(out)
    }
}

fn varint(from: &mut &[u8]) -> Result<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (byte, rest) = from.split_first().context("The file ends too soon.")?;
        *from = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    bail!("A number is too long.")
}

fn take<'a>(from: &mut &'a [u8], count: usize) -> Result<&'a [u8]> {
    let (taken, rest) = from.split_at_checked(count).context("The file ends too soon.")?;
    *from = rest;
    Ok(taken)
}

/// The fields of a message with their numbers.
fn fields(mut from: &[u8]) -> Result<Vec<(u64, Value<'_>)>> {
    let mut out = Vec::new();
    while !from.is_empty() {
        let tag = varint(&mut from)?;
        let value = match tag & 7 {
            0 => Value::Number(varint(&mut from)?),
            1 => Value::Number(u64::from_le_bytes(take(&mut from, 8)?.try_into()?)),
            2 => {
                let size = varint(&mut from)?;
                Value::Bytes(take(&mut from, size.try_into()?)?)
            }
            5 => Value::Float(f32::from_le_bytes(take(&mut from, 4)?.try_into()?)),
            _ => bail!("An unknown kind of field."),
        };
        out.push((tag >> 3, value));
    }
    Ok(out)
}

/// The backup of Mihon, or of Aniyomi, which adds shows to it.
fn tachibk(file: &[u8]) -> Result<Backup> {
    let all = fields(file)?;
    ensure!(all.iter().any(|(field, _)| matches!(field, 1 | 3 | 501)), "There is no title in it.");
    let mut sources = HashMap::new();
    let mut lists = [HashMap::new(), HashMap::new()];
    let mut out = Backup { komado: 1, at: now(), ..Backup::default() };
    for (field, value) in &all {
        match field {
            101 | 103 | 503 => {
                let about = fields(value.bytes())?;
                let id = about.iter().find(|(field, _)| *field == 2).map_or(0, |(_, id)| id.int());
                let name = about.iter().find(|(field, _)| *field == 1).map(|(_, name)| name.text());
                sources.insert(id, name.unwrap_or_default());
            }
            2 | 4 | 502 => {
                let (mut name, mut order) = (String::new(), 0);
                for (field, value) in fields(value.bytes())? {
                    match field {
                        1 => name = value.text(),
                        2 => order = value.int(),
                        _ => {}
                    }
                }
                if !name.is_empty() && !out.lists.contains(&name) {
                    out.lists.push(name.clone());
                }
                lists[usize::from(*field != 2)].insert(order, name);
            }
            106..=108 => {
                let about = fields(value.bytes())?;
                let url = about.iter().find(|(field, _)| *field == 1).map(|(_, url)| url.text()).unwrap_or_default();
                if url.starts_with("https://") {
                    out.repos.push(url);
                }
            }
            _ => {}
        }
    }
    for (field, value) in &all {
        let kind = match field {
            1 => Kind::Manga,
            3 | 501 => Kind::Anime,
            _ => continue,
        };
        if let Some(kept) = tachiyomi_title(value.bytes(), kind, &sources, &lists[usize::from(kind == Kind::Anime)])? {
            out.works.push(kept);
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Unit {
    url: String,
    name: String,
    scanlator: String,
    done: bool,
    position: f64,
    total: f64,
    number: f64,
    uploaded: i64,
    order: i64,
}

fn unit(bytes: &[u8]) -> Result<Unit> {
    let mut unit = Unit { number: -1., ..Unit::default() };
    for (field, value) in fields(bytes)? {
        match field {
            1 => unit.url = value.text(),
            2 => unit.name = value.text(),
            3 => unit.scanlator = value.text(),
            4 => unit.done = value.int() != 0,
            6 => unit.position = value.number(),
            8 => unit.uploaded = value.int(),
            9 => unit.number = value.number(),
            10 => unit.order = value.int(),
            16 => unit.total = value.number(),
            _ => {}
        }
    }
    Ok(unit)
}

/// None for what was only opened, and for those of TachiyomiSY that are made of others.
fn tachiyomi_title(
    bytes: &[u8],
    kind: Kind,
    sources: &HashMap<i64, String>,
    lists: &HashMap<i64, String>,
) -> Result<Option<Kept>> {
    const MERGED: i64 = 6969;
    let (mut source, mut url, mut title, mut cover) = (0, String::new(), String::new(), None);
    let (mut author, mut blurb, mut genres) = (None, None, Vec::new());
    let (mut added, mut favourite, mut anilist) = (0, true, None);
    let (mut units, mut own_lists, mut opened, mut tracks) = (Vec::new(), Vec::new(), HashMap::new(), Vec::new());
    for (field, value) in fields(bytes)? {
        match field {
            1 => source = value.int(),
            2 => url = value.text(),
            3 => title = value.text(),
            5 => author = Some(value.text()),
            6 => blurb = Some(value.text()),
            7 => genres.push(value.text()),
            9 => cover = Some(value.text()).filter(|cover| cover.starts_with("http")),
            13 => added = value.int() / 1000,
            16 => units.push(unit(value.bytes())?),
            17 => own_lists.extend(value.ints()?.iter().filter_map(|order| lists.get(order).cloned())),
            18 => {
                let (mut service, mut id) = (0, 0);
                for (field, value) in fields(value.bytes())? {
                    match field {
                        1 => service = value.int(),
                        3 | 100 => id = id.max(value.int()),
                        _ => {}
                    }
                }
                let name = match service {
                    1 => "MyAnimeList",
                    2 => "AniList",
                    3 => "Kitsu",
                    4 => "Shikimori",
                    5 => "Bangumi",
                    7 => "MangaUpdates",
                    _ => continue,
                };
                if id > 0 {
                    if service == 2 {
                        anilist = Some(id);
                    }
                    tracks.push((name.to_owned(), id.to_string(), title.clone()));
                }
            }
            100 => favourite = value.int() != 0,
            104 => {
                let (mut link, mut at) = (String::new(), 0);
                for (field, value) in fields(value.bytes())? {
                    match field {
                        1 => link = value.text(),
                        2 => at = value.int() / 1000,
                        _ => {}
                    }
                }
                opened.insert(link, at);
            }
            _ => {}
        }
    }
    if !favourite || source == MERGED || title.is_empty() || url.is_empty() {
        return Ok(None);
    }
    let link = Link {
        // Filled in once an extension with this source is there.
        pkg: String::new(),
        source: source.to_string(),
        source_name: sources.get(&source).filter(|name| !name.is_empty()).cloned().unwrap_or("Unknown".into()),
        url: url.clone(),
        title: title.clone(),
        seasons: false,
    };
    units.sort_by_key(|unit| unit.order);
    let mut progress: Vec<Row> = Vec::new();
    let mut entries = Vec::new();
    for unit in units {
        let number = if unit.number >= 0. { unit.number } else { number_in(&unit.name, &title).unwrap_or(-1.) };
        let entry = Entry {
            url: unit.url.clone(),
            name: unit.name,
            number,
            uploaded: unit.uploaded,
            scanlator: Some(unit.scanlator).filter(|name| !name.is_empty()),
            preview: None,
        };
        if unit.done || unit.position > 0. {
            // Aniyomi counts milliseconds, Mihon pages from 0.
            let (position, total) =
                if kind == Kind::Anime { (unit.position / 1e3, unit.total / 1e3) } else { (unit.position + 1., 0.) };
            let position = if unit.done { 0. } else { position };
            let at = opened.get(&unit.url).copied().unwrap_or(0);
            let own = Progress { entry: entry.key(), label: entry.label(kind), position, total, done: unit.done };
            match progress.iter_mut().find(|row| row.entry == own.entry) {
                // Another upload of the same one.
                Some(row) => {
                    row.done |= own.done;
                    row.at = row.at.max(at);
                    row.changed_at = row.at.max(1);
                }
                None => progress.push(Row::new(own, at)),
            }
        }
        entries.push(entry);
    }
    let work = Work {
        key: anilist.map_or_else(|| format!("src:{source}:{url}"), |id| format!("al:{id}")),
        kind,
        title,
        aliases: Vec::new(),
        native: None,
        cover,
        banner: None,
        color: None,
        blurb: blurb.filter(|text| !text.is_empty()),
        credit: author.filter(|text| !text.is_empty()),
        facts: vec![link.source_name.clone()],
        genres: genres.into_iter().take(12).collect(),
        anilist,
        link: Some(link.clone()),
        origin: None,
    };
    let added = if added > 0 { added } else { now() };
    Ok(Some(Kept {
        work,
        saved_at: Some(added),
        changed_at: added,
        lists: own_lists,
        progress,
        links: vec![link],
        tracks,
        entries,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(mut value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        while value > 0x7f {
            out.push(value as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
        out
    }

    fn int(field: u64, value: u64) -> Vec<u8> {
        [number(field << 3), number(value)].concat()
    }

    fn message(field: u64, parts: &[Vec<u8>]) -> Vec<u8> {
        let body = parts.concat();
        [number(field << 3 | 2), number(body.len() as u64), body].concat()
    }

    fn text(field: u64, text: &str) -> Vec<u8> {
        message(field, &[text.into()])
    }

    fn float(field: u64, value: f32) -> Vec<u8> {
        [number(field << 3 | 5), value.to_le_bytes().to_vec()].concat()
    }

    #[test]
    fn reads_the_backups_of_other_apps() {
        let chapter = |url: &str, number: f32, parts: &[Vec<u8>]| {
            message(16, &[vec![text(1, url), text(2, "Name"), float(9, number)], parts.to_vec()].concat())
        };
        let kept = message(
            1,
            &[
                int(1, -5i64 as u64),
                text(2, "/one"),
                text(3, "One"),
                text(9, "https://a.test/1.jpg"),
                int(13, 1_700_000_000_000),
                chapter("/one/2", 2., &[int(6, 4), int(10, 0)]),
                chapter("/one/1", 1., &[int(4, 1), int(10, 1)]),
                int(17, 3),
                message(18, &[int(1, 7), int(100, 99)]),
                message(104, &[text(1, "/one/1"), int(2, 1_700_000_100_000)]),
            ],
        );
        let only_opened = message(1, &[int(1, 9), text(2, "/x"), text(3, "X"), int(100, 0)]);
        let show = message(
            3,
            &[
                int(1, 8),
                text(2, "/show"),
                text(3, "Show"),
                message(16, &[text(1, "/e"), text(2, "Episode 4"), int(6, 90_000), int(16, 1_400_000)]),
                message(18, &[int(1, 2), int(100, 21)]),
            ],
        );
        let file = [
            kept,
            only_opened,
            show,
            message(2, &[text(1, "Weekend"), int(2, 3)]),
            message(101, &[text(1, "Some Source"), int(2, -5i64 as u64)]),
            message(106, &[text(1, "https://repo.test/index.json")]),
        ]
        .concat();
        let mut zipped = GzEncoder::new(Vec::new(), Compression::fast());
        zipped.write_all(&file).unwrap();
        let backup = unpack(&zipped.finish().unwrap()).unwrap();

        assert_eq!(backup.works.len(), 2);
        let one = &backup.works[0];
        assert_eq!(one.work.key, "src:-5:/one");
        assert_eq!(one.links[0].source_name, "Some Source");
        assert_eq!((one.saved_at, one.lists.as_slice()), (Some(1_700_000_000), ["Weekend".to_owned()].as_slice()));
        assert_eq!(one.entries.iter().map(Entry::key).collect::<Vec<_>>(), ["n2", "n1"]);
        assert_eq!((one.progress[0].position, one.progress[0].done), (5., false));
        assert_eq!((one.progress[1].at, one.progress[1].done), (1_700_000_100, true));
        assert_eq!(one.tracks[0].0, "MangaUpdates");
        let show = &backup.works[1];
        assert_eq!((show.work.key.as_str(), show.work.anilist), ("al:21", Some(21)));
        assert_eq!((show.progress[0].entry.as_str(), show.progress[0].position), ("n4", 90.));
        assert_eq!(backup.repos, ["https://repo.test/index.json"]);
    }

    #[test]
    fn novels_of_older_backups_are_left_out() {
        let row = |kind: &str| serde_json::json!({ "work": { "key": kind, "kind": kind, "title": "T" }, "saved_at": 1, "changed_at": 1 });
        let file = serde_json::json!({ "komado": 1, "at": 0, "works": [row("NOVEL"), row("MANGA")] });
        let found = unpack(file.to_string().as_bytes()).unwrap();
        assert_eq!(found.works.iter().map(|kept| kept.work.key.as_str()).collect::<Vec<_>>(), ["MANGA"]);
        let broken = serde_json::json!({ "komado": 1, "at": 0, "works": [row("MUSIC")] });
        assert!(unpack(broken.to_string().as_bytes()).is_err());
    }

    #[test]
    fn damaged_files_are_refused() {
        assert!(unpack(b"").is_err());
        assert!(unpack(b"{}").is_err());
        assert!(unpack(b"PK\x03\x04 a zip").is_err());
        assert!(unpack(&[0x0a, 0xff, 0xff, 0xff, 0xff, 0x0f, 1]).is_err());
        assert!(unpack(b"{\"komado\":2,\"at\":0,\"works\":[]}").is_err());
    }

    #[test]
    fn its_own_come_back_whole() {
        let work = serde_json::from_value(serde_json::json!({ "key": "a", "kind": "MANGA", "title": "A" })).unwrap();
        let kept = Kept {
            work,
            saved_at: Some(5),
            changed_at: 6,
            lists: vec!["L".into()],
            progress: vec![Row::new(Progress { entry: "n1".into(), done: true, ..Progress::default() }, 9)],
            links: Vec::new(),
            tracks: vec![("Kitsu".into(), "7".into(), "A".into())],
            entries: Vec::new(),
        };
        let backup = Backup { komado: 1, works: vec![kept.clone()], ..Backup::default() };
        assert_eq!(unpack(&pack(&backup).unwrap()).unwrap().works, [kept]);
    }
}
