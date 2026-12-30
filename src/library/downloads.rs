use crate::core::Core;
use crate::library::local::{self, LOCAL};
use crate::library::model::{Block, Entry, Kind, Link, Work, following};
use crate::pages::novel::fetch_text;
use crate::sources::extensions::from_any;
use crate::sources::host::USER_AGENT;
use crate::watch::video::{self, Side, Stream, Video, preferred};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use futures::{StreamExt, executor::block_on, stream};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use url::Url;

const AT_ONCE: usize = 4;
const CHUNK: u64 = 8 << 20;
const TRIES: usize = 3;
const PART_LASTS: Duration = Duration::from_secs(600);
const WHOLE_LASTS: Duration = Duration::from_secs(3 * 3600);

pub type File<'a> = (&'a str, u64, &'a str);

fn is_whole(folder: &Path, (name, size, _): &File) -> bool {
    fs::metadata(folder.join(name)).is_ok_and(|file| file.len() == *size)
}

pub fn are_here(folder: &Path, files: &[File]) -> bool {
    files.iter().all(|file| is_whole(folder, file))
}

pub fn fetch_files(core: &Core, folder: &Path, from: &str, files: &[File], told: impl Fn(f32)) -> Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _held = ONE_AT_A_TIME.lock().unwrap();
    fs::create_dir_all(folder)?;
    let whole: u64 = files.iter().map(|(_, size, _)| size).sum();
    let mut done = 0;
    for file in files {
        let (name, size, hash) = *file;
        if is_whole(folder, file) {
            done += size;
            continue;
        }
        let part = folder.join(format!("{name}.part"));
        let request = core.http.get(format!("{from}/{name}")).config();
        let mut answer = request
            .timeout_global(Some(Duration::from_secs(3600)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build()
            .call()
            .context("It could not be downloaded. Check your connection.")?;
        let mut from = answer.body_mut().as_reader().take(size + 1);
        let (mut to, mut sum) = (fs::File::create(&part)?, Sha256::new());
        let mut piece = vec![0; 256 << 10];
        loop {
            let read = from.read(&mut piece).context("The download stopped. Try again.")?;
            if read == 0 {
                break;
            }
            to.write_all(&piece[..read])?;
            sum.update(&piece[..read]);
            done += read as u64;
            told(done as f32 / whole as f32);
        }
        to.sync_all()?;
        let sum: String = sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        ensure!(sum == hash, "It arrived damaged. Try again.");
        fs::rename(part, folder.join(name))?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    Done,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Download {
    pub work: Work,
    pub entry: Entry,
    pub link: Link,
    pub state: State,
    pub error: Option<String>,
    pub done: u64,
    pub total: u64,
    pub bytes: u64,
    pub folder: String,
}

impl Download {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 { 0. } else { self.done as f32 / self.total as f32 }
    }
}

#[derive(Default)]
pub struct Queue {
    running: AtomicBool,
    version: AtomicU64,
    progress: AtomicU64,
    news: Mutex<Vec<String>>,
}

impl Queue {
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }

    pub fn progress(&self) -> u64 {
        self.progress.load(Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn take_news(&self) -> Vec<String> {
        std::mem::take(&mut self.news.lock().unwrap())
    }

    pub fn say(&self, text: String) {
        self.news.lock().unwrap().push(text);
        self.changed();
    }

    pub fn changed(&self) {
        self.version.fetch_add(1, Ordering::Relaxed);
    }
}

fn paused(core: &Core) -> bool {
    core.flag("downloads.paused") || waits_for_wifi(core)
}

pub fn waits_for_wifi(core: &Core) -> bool {
    #[cfg(target_os = "android")]
    let paid = core.flag("downloads.wifi") && crate::system::android::is_metered();
    #[cfg(not(target_os = "android"))]
    let paid = false;
    let _ = core;
    paid
}

pub fn set_paused(core: &Core, paused: bool) -> Result<()> {
    core.store.set_setting("downloads.paused", if paused { "1" } else { "0" })?;
    core.queue.changed();
    start(core);
    Ok(())
}

pub fn root(core: &Core) -> PathBuf {
    let chosen = core.store.setting("downloads.folder").filter(|folder| !folder.is_empty());
    chosen.map_or_else(|| core.data.join("downloads"), PathBuf::from)
}

pub fn add(core: &Core, work: &Work, entries: &[&Entry]) -> Result<()> {
    let link = work.link.as_ref().context("This title has no source to download from.")?;
    ensure!(link.pkg != LOCAL, "This is on your device already.");
    core.store.save_work(work)?;
    for entry in entries {
        let folder = root(core).join(folder(work, entry));
        core.store.add_download(work, link, entry, &folder.to_string_lossy())?;
    }
    core.queue.changed();
    start(core);
    Ok(())
}

pub fn remove(core: &Core, work: &str, keys: &[String]) -> Result<()> {
    for key in keys {
        if let Some(download) = core.store.download(work, key)? {
            erase(core, &download)?;
        }
    }
    core.queue.changed();
    Ok(())
}

fn erase(core: &Core, download: &Download) -> Result<()> {
    core.store.remove_download(&download.work.key, &download.entry.key())?;
    let folder = Path::new(&download.folder);
    if folder.is_dir() {
        fs::remove_dir_all(folder)?;
    }
    folder.parent().map(fs::remove_dir);
    Ok(())
}

pub fn hide(core: &Core, work: &str, keys: &[String]) -> Result<Vec<Download>> {
    let all = core.store.downloads_of(work)?.into_iter().filter(|download| keys.contains(&download.entry.key()));
    let (here, coming): (Vec<_>, Vec<_>) = all.partition(|download| download.state == State::Done);
    coming.iter().try_for_each(|download| erase(core, download))?;
    for download in &here {
        core.store.hide_download(work, &download.entry.key());
    }
    core.queue.changed();
    Ok(here)
}

pub fn remove_hidden(core: &Core, hidden: &[Download]) -> Result<()> {
    for download in hidden {
        let (work, key) = (&download.work.key, download.entry.key());
        if core.store.is_hidden(work, &key) {
            erase(core, download)?;
            core.store.show_downloads(work, &[key]);
        }
    }
    Ok(())
}

pub fn retry(core: &Core, work: &str, key: &str) -> Result<()> {
    core.store.set_download(work, key, State::Waiting, None)?;
    core.queue.changed();
    start(core);
    Ok(())
}

pub fn finished(core: Core, work: Work, entries: Arc<Vec<Entry>>, ix: usize) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        if let Err(error) = move_on(&core, &work, &entries, ix) {
            log::warn!("after {}: {error:#}", entries[ix].label(work.kind));
        }
    });
}

fn move_on(core: &Core, work: &Work, entries: &[Entry], ix: usize) -> Result<()> {
    if core.flag("downloads.clear") {
        remove(core, &work.key, &[entries[ix].key()])?;
    }
    let ahead = core.store.setting("downloads.ahead").and_then(|text| text.parse().ok()).unwrap_or(0);
    let skips = work.kind == Kind::Anime && video::skips_filler(core);
    let mut at = ix;
    let mut next = Vec::new();
    while next.len() < ahead {
        let Some(after) = following(entries, at, skips) else { break };
        next.push(&entries[after]);
        at = after;
    }
    if next.is_empty() { Ok(()) } else { add(core, work, &next) }
}

pub fn pages(core: &Core, work: &Work, entry: &Entry) -> Option<Vec<PathBuf>> {
    let folder = ready(core, work, entry)?;
    let mut pages: Vec<_> = fs::read_dir(folder).ok()?.flatten().map(|file| file.path()).collect();
    pages.retain(|path| is_page(path));
    pages.sort();
    (!pages.is_empty()).then_some(pages)
}

fn is_page(path: &Path) -> bool {
    let hidden = path.file_name().is_none_or(|name| name.to_string_lossy().starts_with('.'));
    !hidden && image::ImageFormat::from_path(path).is_ok()
}

pub fn text(core: &Core, work: &Work, entry: &Entry) -> Option<Vec<Block>> {
    let folder = ready(core, work, entry)?;
    let mut blocks: Vec<Block> = serde_json::from_slice(&fs::read(folder.join(TEXT)).ok()?).ok()?;
    for name in blocks.iter_mut().filter_map(|block| block.url.as_mut()).filter(|name| !name.starts_with("http")) {
        *name = folder.join(&name).to_string_lossy().into_owned();
    }
    Some(blocks)
}

pub fn video(core: &Core, work: &Work, entry: &Entry) -> Option<Video> {
    if work.link.as_ref().is_some_and(|link| link.pkg == LOCAL) {
        return local::video(entry);
    }
    let folder = ready(core, work, entry)?;
    let mut video: Video = serde_json::from_slice(&fs::read(folder.join(ABOUT)).ok()?).ok()?;
    let address = |name: &str| Url::from_file_path(folder.join(name)).ok().map(String::from);
    video.url = address(&video.url)?;
    for side in video.subtitles.iter_mut().chain(&mut video.audio) {
        side.url = address(&side.url)?;
    }
    Some(video)
}

fn ready(core: &Core, work: &Work, entry: &Entry) -> Option<PathBuf> {
    let download = core.store.download(&work.key, &entry.key()).ok()??;
    let folder = PathBuf::from(download.folder);
    (download.state == State::Done && folder.is_dir()).then_some(folder)
}

fn folder(work: &Work, entry: &Entry) -> String {
    let mark = |text: &str| Sha256::digest(text).iter().take(3).map(|byte| format!("{byte:02x}")).collect::<String>();
    let label = entry.label(work.kind);
    let label = if entry.number >= 0. { label } else { format!("{} {}", file_name(&label), mark(&entry.key())) };
    format!("{} {}/{}", file_name(&work.title), mark(&work.key), file_name(&label))
}

pub fn file_name(text: &str) -> String {
    let safe = |c: char| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c };
    let name: String = text.chars().map(safe).take(80).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() { "Untitled".into() } else { name.to_owned() }
}

pub fn start(core: &Core) {
    if paused(core) || core.queue.running.swap(true, Ordering::Relaxed) {
        return;
    }
    let core = core.clone();
    std::thread::spawn(move || {
        let _host = core.host.hold();
        let mut any = false;
        while !paused(&core)
            && let Some(next) = core.store.next_download().ok().flatten()
        {
            any = true;
            tell_system(&core, Some(&next));
            let (work, key) = (next.work.key.clone(), next.entry.key());
            let result = block_on(fetch(&core, &next));
            let still = core.store.download(&work, &key).ok().flatten().is_some();
            let saved = match result {
                Ok(()) => core.store.set_download(&work, &key, State::Done, None),
                Err(error) if !still || paused(&core) || error.is::<Stopped>() => Ok(()),
                Err(error) => {
                    log::warn!("downloading {} of {}: {error:#}", next.entry.label(next.work.kind), next.work.title);
                    core.store.set_download(&work, &key, State::Failed, Some(&error.to_string()))
                }
            };
            if let Err(error) = saved {
                log::error!("saving a download: {error}");
                break;
            }
            core.queue.changed();
        }
        core.queue.running.store(false, Ordering::Relaxed);
        core.queue.changed();
        tell_system(&core, None);
        if any && !paused(&core) {
            let failed = core.store.downloads().unwrap_or_default().iter().filter(|d| d.state == State::Failed).count();
            let text = match failed {
                0 => "Everything is downloaded.".to_owned(),
                1 => "Downloads are finished, except 1.".to_owned(),
                count => format!("Downloads are finished, except {count}."),
            };
            core.queue.say(text);
            if core.store.next_download().ok().flatten().is_some() {
                start(&core);
            }
        }
    });
}

fn tell_system(core: &Core, now: Option<&Download>) {
    #[cfg(target_os = "android")]
    crate::system::android::downloading(now.map(|d| (d.work.title.as_str(), d.entry.label(d.work.kind))));
    let _ = (core, now);
}

#[derive(Debug)]
pub struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stopped.")
    }
}

impl std::error::Error for Stopped {}

struct Meter<'a> {
    core: &'a Core,
    work: &'a str,
    key: String,
    total: AtomicU64,
    done: AtomicU64,
    bytes: AtomicU64,
    stopped: AtomicBool,
}

impl Meter<'_> {
    fn check(&self) -> Result<()> {
        if self.core.store.download(self.work, &self.key)?.is_none() || paused(self.core) {
            self.stopped.store(true, Ordering::Relaxed);
        }
        if self.stopped.load(Ordering::Relaxed) { Err(Stopped.into()) } else { Ok(()) }
    }

    fn add(&self, pieces: u64, bytes: u64) -> Result<()> {
        let done = self.done.fetch_add(pieces, Ordering::Relaxed) + pieces;
        let bytes = self.bytes.fetch_add(bytes, Ordering::Relaxed) + bytes;
        self.core.store.count_download(self.work, &self.key, done, self.total.load(Ordering::Relaxed), bytes)?;
        self.core.queue.progress.fetch_add(1, Ordering::Relaxed);
        self.check()
    }

    fn restart(&self, total: u64) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(0, Ordering::Relaxed);
        self.bytes.store(0, Ordering::Relaxed);
    }
}

async fn fetch(core: &Core, download: &Download) -> Result<()> {
    let folder = Path::new(&download.folder);
    fs::create_dir_all(folder).with_context(|| format!("Could not write to {}.", folder.display()))?;
    let meter = Meter {
        core,
        work: &download.work.key,
        key: download.entry.key(),
        total: AtomicU64::new(0),
        done: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        stopped: AtomicBool::new(false),
    };
    let work = Work { link: Some(download.link.clone()), ..download.work.clone() };
    match work.kind {
        Kind::Manga => {
            let ask = async |work: &Work, entry: &Entry| {
                meter.check()?;
                keep_only(folder, &work.link.as_ref().map(|link| link.url.clone()).unwrap_or_default())?;
                fetch_pages(core, work, entry, folder, &meter).await
            };
            from_any(core, &work, &download.entry, ask).await
        }
        Kind::Novel => {
            let ask = async |work: &Work, entry: &Entry| save_text(core, work, entry, folder, &meter).await;
            from_any(core, &work, &download.entry, ask).await
        }
        Kind::Anime => {
            let ask = async |work: &Work, entry: &Entry| {
                meter.check()?;
                fetch_video(core, work, entry, folder, &meter).await
            };
            from_any(core, &work, &download.entry, ask).await
        }
    }
}

fn keep_only(folder: &Path, from: &str) -> Result<()> {
    let note = folder.join(FROM);
    if fs::read_to_string(&note).is_ok_and(|text| text == from) {
        return Ok(());
    }
    for file in fs::read_dir(folder)?.flatten() {
        fs::remove_file(file.path())?;
    }
    Ok(fs::write(note, from)?)
}

async fn fetch_pages(core: &Core, work: &Work, entry: &Entry, folder: &Path, meter: &Meter<'_>) -> Result<()> {
    let link = work.link.as_ref().context("This series has no source.")?;
    let extension = core.store.extension(&link.pkg)?;
    let params = json!({ "url": entry.url, "name": entry.name });
    let pages: Vec<Value> = core.host.source(&extension, &link.source, "pages", params).await?;
    ensure!(!pages.is_empty(), "This chapter has no pages.");
    meter.restart(pages.len() as u64);
    let mut there: HashMap<usize, PathBuf> = HashMap::new();
    for file in fs::read_dir(folder)?.flatten() {
        let path = file.path();
        match path.file_stem().and_then(|stem| stem.to_str()?.parse().ok()) {
            _ if path.ends_with(FROM) => {}
            Some(page) if path.extension().is_some_and(|kind| kind != "part") => drop(there.insert(page, path)),
            _ => drop(fs::remove_file(path)),
        }
    }
    let one = async |ix: usize, page: &Value| -> Result<()> {
        let path = match there.get(&(ix + 1)) {
            Some(path) => path.clone(),
            None => save_picture(core, work, page, folder, ix, meter).await?,
        };
        meter.add(1, path.metadata()?.len())
    };
    let mut all = stream::iter(pages.iter().enumerate()).map(|(ix, page)| one(ix, page)).buffer_unordered(AT_ONCE);
    while let Some(saved) = all.next().await {
        saved?;
    }
    drop(all);
    Ok(fs::remove_file(folder.join(FROM))?)
}

async fn save_picture(
    core: &Core,
    work: &Work,
    page: &Value,
    folder: &Path,
    ix: usize,
    meter: &Meter<'_>,
) -> Result<PathBuf> {
    let link = work.link.as_ref().context("This series has no source.")?;
    let extension = core.store.extension(&link.pkg)?;
    let part = folder.join(format!("{:04}.part", ix + 1));
    let mut tries = 0;
    loop {
        meter.check()?;
        let params = json!({ "page": page, "target": part, "cover": false });
        match core.host.source::<Value>(&extension, &link.source, "fetchImage", params).await {
            Ok(_) => break,
            Err(error) if tries + 1 >= TRIES => return Err(error),
            Err(_) => tries += 1,
        }
    }
    let format = image::ImageReader::open(&part)?.with_guessed_format()?.format();
    let kind = format.and_then(|format| format.extensions_str().first().copied());
    let path = part.with_extension(kind.with_context(|| format!("Page {} is not a picture.", ix + 1))?);
    fs::rename(&part, &path)?;
    Ok(path)
}

const TEXT: &str = "text.json";

async fn save_text(core: &Core, work: &Work, entry: &Entry, folder: &Path, meter: &Meter<'_>) -> Result<()> {
    meter.check()?;
    let mut blocks = fetch_text(core, work, entry).await?;
    meter.restart(1 + blocks.iter().filter(|block| block.url.is_some()).count() as u64);
    for (ix, block) in blocks.iter_mut().enumerate() {
        let Some(url) = &block.url else { continue };
        let page = json!({ "index": ix, "url": "", "imageUrl": url });
        match save_picture(core, work, &page, folder, ix, meter).await {
            Ok(path) => {
                meter.add(1, path.metadata()?.len())?;
                block.url = path.file_name().map(|name| name.to_string_lossy().into_owned());
            }
            Err(error) => {
                log::warn!("a picture of {}: {error:#}", entry.label(work.kind));
                meter.add(1, 0)?;
            }
        }
    }
    let text = serde_json::to_vec(&blocks)?;
    fs::write(folder.join(TEXT), &text)?;
    meter.add(1, text.len() as u64)
}

const ABOUT: &str = "video.json";
const FROM: &str = "from.txt";

async fn fetch_video(core: &Core, work: &Work, entry: &Entry, folder: &Path, meter: &Meter<'_>) -> Result<()> {
    let stream = Stream::open(core.clone(), work, entry).await?;
    let (_, videos) = stream.first().await?;
    let first = preferred(core, &videos);
    let order = std::iter::once(first).chain((0..videos.len()).filter(|ix| *ix != first));
    let mut failure = None;
    for ix in order {
        meter.check()?;
        let saved = async {
            let video = stream.resolve(&videos[ix]).await?;
            keep_only(folder, &videos[ix].title)?;
            save_video(core, video, folder, meter)
        };
        match saved.await {
            Ok(()) => return Ok(()),
            Err(error) => {
                meter.check()?;
                log::warn!("downloading {}: {error:#}", videos[ix].title);
                failure.get_or_insert(error);
            }
        }
    }
    Err(failure.unwrap_or_else(|| anyhow!("The source has no video for this episode.")))
}

fn save_video(core: &Core, video: Video, folder: &Path, meter: &Meter) -> Result<()> {
    let web = Web { core, headers: &video.headers };
    let name = web.media(&video.url, folder, "video", meter)?;
    let sides = |sides: &[Side], kind: &str| -> Vec<Side> {
        let save = |(ix, side): (usize, &Side)| {
            let name = format!("{kind}{ix}");
            let saved = if kind == "audio" {
                web.media(&side.url, folder, &name, meter)
            } else {
                web.small(&side.url).and_then(|body| {
                    let name = format!("{name}.{}", extension(&side.url).unwrap_or("vtt".into()));
                    fs::write(folder.join(&name), body)?;
                    Ok(name)
                })
            };
            saved
                .inspect_err(|error| log::warn!("downloading {kind} {}: {error:#}", side.lang))
                .ok()
                .map(|url| Side { url, lang: side.lang.clone() })
        };
        sides.iter().enumerate().filter_map(save).collect()
    };
    let about = Video {
        url: name,
        subtitles: sides(&video.subtitles, "subtitle"),
        audio: sides(&video.audio, "audio"),
        headers: HashMap::new(),
        ..video
    };
    meter.check()?;
    Ok(fs::write(folder.join(ABOUT), serde_json::to_vec(&about)?)?)
}

pub fn extension(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let (_, kind) = url.path().rsplit_once('.')?;
    ((1..5).contains(&kind.len()) && kind.chars().all(|c| c.is_ascii_alphanumeric())).then(|| kind.to_lowercase())
}

pub struct Web<'a> {
    pub core: &'a Core,
    pub headers: &'a HashMap<String, String>,
}

pub fn answers(core: &Core, video: &Video) -> Result<()> {
    Web { core, headers: &video.headers }.ask(&video.url, None).map(drop)
}

impl Web<'_> {
    fn ask(&self, url: &str, range: Option<(u64, u64)>) -> Result<ureq::http::Response<ureq::Body>> {
        let range = range.map(|(from, to)| format!("bytes={from}-{to}"));
        self.request(url, range, Some(PART_LASTS))
    }

    pub fn request(
        &self,
        url: &str,
        range: Option<String>,
        patience: Option<Duration>,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        let waits = patience.is_none().then_some(Duration::from_secs(30));
        let config = self.core.http.get(url).config().timeout_global(patience).timeout_recv_response(waits);
        let mut request = config.build();
        if !self.headers.keys().any(|name| name.eq_ignore_ascii_case("user-agent")) {
            request = request.header("User-Agent", USER_AGENT);
        }
        for (name, value) in self.headers {
            if !["range", "accept-encoding", "host"].contains(&name.to_lowercase().as_str()) {
                request = request.header(name, value);
            }
        }
        if let Some(range) = range {
            request = request.header("Range", range);
        }
        Ok(request.call()?)
    }

    fn small(&self, url: &str) -> Result<Vec<u8>> {
        let mut tries = 0;
        loop {
            let body = self
                .ask(url, None)
                .and_then(|mut found| Ok(found.body_mut().with_config().limit(256 << 20).read_to_vec()?));
            match body {
                Ok(body) => return Ok(body),
                Err(error) if tries + 1 >= TRIES => return Err(error),
                Err(_) => {
                    tries += 1;
                    std::thread::sleep(Duration::from_secs(tries as u64));
                }
            }
        }
    }

    fn media(&self, url: &str, folder: &Path, name: &str, meter: &Meter) -> Result<String> {
        let kind = extension(url);
        if kind.as_deref() == Some("mpd") {
            bail!("This server's kind of video cannot be downloaded.");
        }
        let start = if kind.as_deref() == Some("m3u8") {
            None
        } else {
            let mut found = self.ask(url, Some((0, 15)))?;
            let mut start = Vec::new();
            found.body_mut().as_reader().take(16).read_to_end(&mut start)?;
            (!start.starts_with(b"#EXTM3U")).then_some((start, found.status() == 206))
        };
        let Some((start, in_parts)) = start else {
            return self.playlist(url, folder, name, meter);
        };
        ensure!(!start.starts_with(b"<"), "This server answered with a page instead of a video.");
        let kind = kind.filter(|kind| ["mp4", "mkv", "webm", "m4a", "mp3", "ts"].contains(&kind.as_str()));
        let name = format!("{name}.{}", kind.unwrap_or("mp4".into()));
        self.file(url, &folder.join(&name), if in_parts { PART_LASTS } else { WHOLE_LASTS }, meter)?;
        Ok(name)
    }

    fn file(&self, url: &str, path: &Path, patience: Duration, meter: &Meter) -> Result<()> {
        if path.exists() {
            return Ok(());
        }
        let part = path.with_extension("part");
        let mut out = fs::OpenOptions::new().create(true).append(true).open(&part)?;
        let mut at = out.metadata()?.len();
        meter.restart(0);
        let mut tries = 0;
        loop {
            let chunk = self.request(url, Some(format!("bytes={at}-{}", at + CHUNK - 1)), Some(patience));
            let mut found = match chunk {
                Ok(found) => found,
                Err(error) if matches!(error.downcast_ref(), Some(ureq::Error::StatusCode(416))) && at > 0 => break,
                Err(error) if tries + 1 >= TRIES => return Err(error),
                Err(_) => {
                    tries += 1;
                    std::thread::sleep(Duration::from_secs(tries as u64));
                    continue;
                }
            };
            let whole = found.status() != 206;
            if whole {
                out.set_len(0)?;
                at = 0;
            }
            let header = |name: &str| found.headers().get(name).and_then(|value| value.to_str().ok());
            let size = if whole { header("content-length") } else { header("content-range") };
            let size: u64 = size.and_then(|text| text.rsplit('/').next()?.parse().ok()).unwrap_or(0);
            meter.total.store(size.div_ceil(1 << 20), Ordering::Relaxed);
            let mut body = found.body_mut().with_config().limit(u64::MAX).reader();
            let mut buffer = vec![0; 1 << 20];
            let before = at;
            loop {
                let read = match body.read(&mut buffer) {
                    Ok(read) => read,
                    Err(_) if !whole && tries + 1 < TRIES => {
                        tries += 1;
                        break;
                    }
                    Err(error) => return Err(error.into()),
                };
                if read == 0 {
                    break;
                }
                out.write_all(&buffer[..read])?;
                at += read as u64;
                meter.done.store(at >> 20, Ordering::Relaxed);
                meter.bytes.store(at, Ordering::Relaxed);
                meter.add(0, 0)?;
            }
            if whole || at == before || size > 0 && at >= size {
                ensure!(size == 0 || at >= size, "The server stopped in the middle of the video.");
                break;
            }
        }
        out.sync_all()?;
        drop(out);
        Ok(fs::rename(part, path)?)
    }

    fn playlist(&self, url: &str, folder: &Path, name: &str, meter: &Meter) -> Result<String> {
        let base = Url::parse(url)?;
        let text = String::from_utf8_lossy(&self.small(url)?).into_owned();
        let own = format!("{name}.m3u8");
        if let Some(best) = best_variant(&text) {
            let mut master = String::from("#EXTM3U\n");
            let sound = best.audio.and_then(|group| sound_of(&text, group));
            if let Some((line, uri)) = sound {
                let local = self.playlist(base.join(uri)?.as_str(), folder, &format!("{name}-sound"), meter)?;
                master += &format!("{}\n", line.replace(uri, &local));
            }
            let picture = self.playlist(base.join(best.uri)?.as_str(), folder, &format!("{name}-picture"), meter)?;
            master += &format!("{}\n{picture}\n", without(best.line, &["SUBTITLES", "CLOSED-CAPTIONS"]));
            fs::write(folder.join(&own), master)?;
            return Ok(own);
        }
        ensure!(text.contains("#EXT-X-ENDLIST"), "This is a live broadcast, which cannot be downloaded.");
        let (local, files) = localize(&text, &base, name)?;
        ensure!(!files.is_empty(), "This server has no video for the episode.");
        meter.restart(files.len() as u64);
        let next = AtomicU64::new(0);
        let failure = Mutex::new(None);
        std::thread::scope(|scope| {
            for _ in 0..AT_ONCE {
                scope.spawn(|| {
                    while failure.lock().unwrap().is_none()
                        && let Some((from, to)) = files.get(next.fetch_add(1, Ordering::Relaxed) as usize)
                    {
                        if let Err(error) = self.piece(from, &folder.join(to), meter) {
                            failure.lock().unwrap().get_or_insert(error);
                        }
                    }
                });
            }
        });
        if let Some(error) = failure.into_inner().unwrap() {
            return Err(error);
        }
        fs::write(folder.join(&own), local)?;
        Ok(own)
    }

    fn piece(&self, from: &str, to: &Path, meter: &Meter) -> Result<()> {
        if let Ok(there) = to.metadata() {
            return meter.add(1, there.len());
        }
        meter.check()?;
        let body = self.small(from)?;
        let part = to.with_extension("part");
        fs::write(&part, &body)?;
        fs::rename(part, to)?;
        meter.add(1, body.len() as u64)
    }
}

struct Variant<'a> {
    line: &'a str,
    uri: &'a str,
    audio: Option<&'a str>,
}

pub fn attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = line.split_once(':')?.1;
    while !rest.is_empty() {
        let (key, after) = rest.split_once('=')?;
        let (value, after) = match after.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"')?,
            None => after.split_at(after.find(',').unwrap_or(after.len())),
        };
        if key.trim() == name {
            return Some(value);
        }
        rest = after.trim_start_matches(',');
    }
    None
}

fn without(line: &str, names: &[&str]) -> String {
    let mut line = line.to_owned();
    for name in names {
        if let Some(value) = attribute(&line, name).map(str::to_owned) {
            for written in [format!(",{name}=\"{value}\""), format!(",{name}={value}")] {
                line = line.replace(&written, "");
            }
        }
    }
    line
}

fn best_variant(text: &str) -> Option<Variant<'_>> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let mut best: Option<(u64, Variant)> = None;
    while let Some(line) = lines.next() {
        if !line.starts_with("#EXT-X-STREAM-INF:") {
            continue;
        }
        let uri = lines.by_ref().find(|line| !line.starts_with('#'))?;
        let rate = attribute(line, "BANDWIDTH").and_then(|rate| rate.parse().ok()).unwrap_or(0);
        if best.as_ref().is_none_or(|(top, _)| rate > *top) {
            best = Some((rate, Variant { line, uri, audio: attribute(line, "AUDIO") }));
        }
    }
    best.map(|(_, variant)| variant)
}

fn sound_of<'a>(text: &'a str, group: &str) -> Option<(&'a str, &'a str)> {
    let lines = text.lines().map(str::trim).filter(|line| {
        line.starts_with("#EXT-X-MEDIA:")
            && attribute(line, "TYPE") == Some("AUDIO")
            && attribute(line, "GROUP-ID") == Some(group)
    });
    let mut found: Vec<_> = lines.filter_map(|line| Some((line, attribute(line, "URI")?))).collect();
    found.sort_by_key(|(line, _)| attribute(line, "DEFAULT") != Some("YES"));
    found.first().copied()
}

fn localize(text: &str, base: &Url, name: &str) -> Result<(String, Vec<(String, String)>)> {
    let kind = if text.contains("#EXT-X-MAP") { "m4s" } else { "ts" };
    let mut files: Vec<(String, String)> = Vec::new();
    let mut place = |uri: &str, kind: &str| -> Result<String> {
        let from = base.join(uri)?.to_string();
        if let Some((_, there)) = files.iter().rev().take(64).find(|(known, _)| *known == from) {
            return Ok(there.clone());
        }
        let to = format!("{name}-{:05}.{kind}", files.len());
        files.push((from, to.clone()));
        Ok(to)
    };
    let mut out = String::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let line = if !line.starts_with('#') {
            place(line, kind)?
        } else if line.starts_with("#EXT-X-KEY:") || line.starts_with("#EXT-X-MAP:") {
            match attribute(line, "URI") {
                Some(uri) if line.starts_with("#EXT-X-KEY:") => line.replace(uri, &place(uri, "key")?),
                Some(uri) => line.replace(uri, &place(uri, "mp4")?),
                None => line.to_owned(),
            }
        } else {
            line.to_owned()
        };
        out += &line;
        out.push('\n');
    }
    Ok((out, files))
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes / 1000),
        1_000_000..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_everywhere() {
        assert_eq!(file_name("Re:Zero / \"Memory\" ..."), "Re Zero Memory");
        assert_eq!(file_name("../..\\x"), "x");
        assert_eq!(file_name("???"), "Untitled");
        assert_eq!(file_name(&"あ".repeat(200)).chars().count(), 80);
    }

    #[test]
    fn only_pictures_are_pages() {
        let pages = |name: &str| is_page(&Path::new("chapter").join(name));
        assert!(["0001.jpg", "0002.webp", "0003.png", "0004.gif"].into_iter().all(pages));
        assert!(![".DS_Store", "._0001.jpg", "Thumbs.db", "from.txt", "0001.part"].into_iter().any(pages));
    }
}
