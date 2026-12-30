use crate::core::Core;
use crate::library::model::{Link, Work};
use crate::look::pixel::steps;
use crate::look::ui::SLANT;
use anyhow::{Context as _, Result};
use futures::channel::oneshot::{Sender, channel};
use gpui::{App, Asset, Global, Hsla, RenderImage, Rgba, SharedString, Window};
use image::{
    DynamicImage, Frame, ImageFormat, ImageReader, RgbaImage, codecs::jpeg::JpegEncoder, imageops::FilterType,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use smallvec::smallvec;
use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque},
    future::Future,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_DOWNLOAD: u64 = 48 << 20;
const ARTWORK: usize = 48 << 20;
const PAGES: usize = if cfg!(target_os = "android") { 80 << 20 } else { 96 << 20 };
pub const SPACE: &str = "1024";
const SLICE: u32 = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    Thumb,
    Cover,
    Wide,
    Still,
    Haze,
    Panel,
    Page,
    Trimmed,
    Dark,
    TrimmedDark,
}

impl Fit {
    fn is_page(self) -> bool {
        matches!(self, Fit::Page | Fit::Trimmed | Fit::Dark | Fit::TrimmedDark)
    }
}

#[derive(Clone)]
pub enum Origin {
    Url(SharedString),
    Source { pkg: SharedString, source: SharedString, page: serde_json::Value, cover: bool },
    File(Arc<Path>),
}

#[derive(Clone)]
pub struct ArtKey {
    pub origin: Origin,
    pub fit: Fit,
}

impl ArtKey {
    pub fn url(url: impl Into<SharedString>, fit: Fit) -> Self {
        Self { origin: Origin::Url(url.into()), fit }
    }

    pub fn of_source(link: &Link, cover: &str, fit: Fit) -> Self {
        let origin = Origin::Source {
            pkg: link.pkg.clone().into(),
            source: link.source.clone().into(),
            page: json!({ "index": 0, "url": "", "imageUrl": cover }),
            cover: true,
        };
        Self { origin, fit }
    }

    pub fn cover(work: &Work, fit: Fit) -> Option<Self> {
        let mut cover = work.cover.clone()?;
        if cover.starts_with("file:") {
            let path = url::Url::parse(&cover).ok()?.to_file_path().ok()?;
            return Some(Self { origin: Origin::File(path.into()), fit });
        }
        if !matches!(fit, Fit::Cover | Fit::Wide | Fit::Still) {
            cover = lighter(&cover).unwrap_or(cover);
        }
        Some(match work.origin() {
            Some(link) if work.anilist.is_none() => Self::of_source(link, &cover, fit),
            _ => Self::url(cover, fit),
        })
    }

    fn first(&self) -> Option<Self> {
        match &self.origin {
            Origin::Url(url) if self.fit == Fit::Cover => Some(Self::url(lighter(url)?, Fit::Thumb)),
            _ => None,
        }
    }

    pub fn id(&self) -> Cow<'_, str> {
        match &self.origin {
            Origin::Url(url) => Cow::Borrowed(url),
            Origin::Source { source, page, .. } => format!("{source}|{page}").into(),
            Origin::File(path) => path.to_string_lossy(),
        }
    }
}

fn lighter(cover: &str) -> Option<String> {
    let own = cover.starts_with("https://s4.anilist.co/") && cover.contains("/cover/large/");
    own.then(|| cover.replace("/cover/large/", "/cover/medium/"))
}

impl Hash for ArtKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id().hash(state);
        self.fit.hash(state);
    }
}

pub struct Art {
    pub slices: Vec<Arc<RenderImage>>,
    pub width: u32,
    pub height: u32,
    pub accent: Hsla,
}

impl Art {
    fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

pub type Loaded = Result<Arc<Art>, SharedString>;

enum Loader {}

impl Asset for Loader {
    type Source = ArtKey;
    type Output = Loaded;

    fn load(key: ArtKey, cx: &mut App) -> impl Future<Output = Loaded> + Send + 'static {
        let core = Core::get(cx);
        let ahead = cx.default_global::<Shown>().ahead;
        async move { load(core, key, ahead).await.map(Arc::new).map_err(|error| error.to_string().into()) }
    }
}

pub fn file(core: &Core, key: &ArtKey) -> PathBuf {
    if let Origin::File(path) = &key.origin {
        return path.to_path_buf();
    }
    place(core, key)
}

fn place(core: &Core, key: &ArtKey) -> PathBuf {
    let name: String = Sha256::digest(key.id().as_bytes()).iter().take(16).map(|byte| format!("{byte:02x}")).collect();
    core.art.join(name)
}

struct Line {
    busy: usize,
    now: Vec<Sender<Turn>>,
    ahead: VecDeque<Sender<Turn>>,
}

static LINE: Mutex<Line> = Mutex::new(Line { busy: 0, now: Vec::new(), ahead: VecDeque::new() });

struct Turn;

impl Turn {
    async fn wait(ahead: bool) -> Self {
        let most = std::thread::available_parallelism().map_or(2, |cores| cores.get().saturating_sub(1).max(2));
        let (call, called) = channel();
        {
            let mut line = LINE.lock().unwrap();
            if line.busy < most {
                line.busy += 1;
                return Self;
            }
            if ahead { line.ahead.push_back(call) } else { line.now.push(call) }
        }
        called.await.expect("the line is never dropped")
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let next = {
            let mut line = LINE.lock().unwrap();
            let next = line.now.pop().or_else(|| line.ahead.pop_front());
            line.busy -= next.is_none() as usize;
            next
        };
        if let Some(next) = next {
            next.send(Self).ok();
        }
    }
}

pub async fn load(core: Core, key: ArtKey, ahead: bool) -> Result<Art> {
    let (path, place) = (file(&core, &key), place(&core, &key));
    fetch(&core, &key).await?;
    let _turn = Turn::wait(ahead).await;
    blocking::unblock(move || {
        decode(&path, &place, key.fit).inspect_err(|_| {
            if !matches!(key.origin, Origin::File(_)) {
                std::fs::remove_file(&path).ok();
            }
        })
    })
    .await
}

pub async fn fetch(core: &Core, key: &ArtKey) -> Result<()> {
    let path = file(core, key);
    if !path.exists() {
        match &key.origin {
            Origin::Url(url) => {
                let (core, url, path) = (core.clone(), url.clone(), path.clone());
                blocking::unblock(move || -> Result<()> {
                    let part = path.with_extension(format!("{:?}.part", std::thread::current().id()));
                    std::fs::write(&part, core.get(&url, MAX_DOWNLOAD)?)?;
                    Ok(std::fs::rename(part, path)?)
                })
                .await?;
            }
            Origin::Source { pkg, source, page, cover } => {
                let extension = core.store.extension(pkg)?;
                static DOWNLOADS: AtomicU64 = AtomicU64::new(0);
                let part = path.with_extension(format!("{}.part", DOWNLOADS.fetch_add(1, Ordering::Relaxed)));
                let params = json!({ "page": page, "target": part, "cover": cover });
                let ask = || core.host.source::<serde_json::Value>(&extension, source, "fetchImage", params.clone());
                if let Err(error) = ask().await {
                    if core.host.check_in(&error.to_string()).is_some() {
                        return Err(error);
                    }
                    ask().await?;
                }
                std::fs::rename(part, &path)?;
            }
            Origin::File(_) => {}
        }
    }
    Ok(())
}

fn read(path: &Path) -> Result<DynamicImage> {
    ImageReader::open(path)?.with_guessed_format()?.decode().context("This image could not be read.")
}

fn decode(path: &Path, place: &Path, fit: Fit) -> Result<Art> {
    let image = if fit.is_page() { fitted(read(path)?, fit) } else { artwork(path, place, fit)? };
    let accent = accent(&image);
    Ok(render(image.into_rgba8(), accent))
}

fn artwork(path: &Path, place: &Path, fit: Fit) -> Result<DynamicImage> {
    let made = place.with_extension(format!("{fit:?}3").to_lowercase());
    if let Ok(image) = read(&made) {
        return Ok(image);
    }
    let image = fitted(read(path)?, fit);
    if let Err(error) = keep(&image, &made) {
        log::warn!("keeping {}: {error}", made.display());
    }
    Ok(image)
}

fn keep(image: &DynamicImage, path: &Path) -> Result<()> {
    let mut file = std::io::Cursor::new(Vec::new());
    if image.color().has_alpha() {
        image.write_to(&mut file, ImageFormat::Png)?;
    } else {
        image.write_with_encoder(JpegEncoder::new_with_quality(&mut file, 90))?;
    }
    let part = path.with_extension(format!("{:?}.part", std::thread::current().id()));
    std::fs::write(&part, file.into_inner())?;
    Ok(std::fs::rename(part, path)?)
}

fn fitted(image: DynamicImage, fit: Fit) -> DynamicImage {
    match fit {
        Fit::Thumb => shrink(image, 360),
        Fit::Cover => shrink(image, 480),
        Fit::Wide => smooth(shrink(image, 1920)),
        Fit::Still => image.resize_to_fill(640, 360, FilterType::Triangle),
        Fit::Haze => shrink(image, 48).resize_exact(480, 270, FilterType::CatmullRom).fast_blur(14.),
        Fit::Panel => panel(&image),
        Fit::Page => shrink(image, 2000),
        Fit::Trimmed => trim(shrink(image, 2000)),
        Fit::Dark | Fit::TrimmedDark => {
            let image = shrink(image, 2000);
            let mut image = if fit == Fit::TrimmedDark { trim(image) } else { image };
            image.invert();
            image
        }
    }
}

fn smooth(image: DynamicImage) -> DynamicImage {
    if image.height() > 450 {
        return image;
    }
    let width = image.width().min(image.height() * 16 / 5);
    let image = image.crop_imm((image.width() - width) / 2, 0, width, image.height());
    image.resize_exact(width * 3 / 2, image.height() * 3 / 2, FilterType::CatmullRom).fast_blur(0.9)
}

fn panel(image: &DynamicImage) -> DynamicImage {
    const SIZE: (u32, u32) = (258, 372);
    const STEP: f32 = 12.;
    let across = SIZE.1 as f32 * SLANT;
    let steps = steps(across, STEP) as u32;
    let mut cut = image.resize_to_fill(SIZE.0, SIZE.1, FilterType::Triangle).into_rgba8();
    for (x, y, pixel) in cut.enumerate_pixels_mut() {
        let left = across * (1. - (y * steps / SIZE.1) as f32 / (steps - 1) as f32);
        if (x as f32) < left || x as f32 >= left + SIZE.0 as f32 - across {
            pixel.0[3] = 0;
        }
    }
    cut.into()
}

fn trim(image: DynamicImage) -> DynamicImage {
    let grey = image.to_luma8();
    let (width, height) = grey.dimensions();
    let paper = grey.get_pixel(0, 0).0[0];
    let plain = |x: u32, y: u32| grey.get_pixel(x, y).0[0].abs_diff(paper) < 24;
    let empty_row = |y: u32| (0..width).filter(|x| !plain(*x, y)).count() as u32 <= width / 200;
    let empty_column = |x: u32| (0..height).filter(|y| !plain(x, *y)).count() as u32 <= height / 200;
    let count = |size: u32, empty: &dyn Fn(u32) -> bool| (0..size / 3).take_while(|at| empty(*at)).count() as u32;
    let left = count(width, &empty_column);
    let right = count(width, &|x| empty_column(width - 1 - x));
    let top = count(height, &empty_row);
    let bottom = count(height, &|y| empty_row(height - 1 - y));
    image.crop_imm(left, top, width - left - right, height - top - bottom)
}

fn shrink(image: DynamicImage, width: u32) -> DynamicImage {
    if image.width() <= width {
        return image;
    }
    let height = (image.height() as u64 * width as u64 / image.width() as u64).max(1) as u32;
    image.resize_exact(width, height, FilterType::Triangle)
}

fn render(mut image: RgbaImage, accent: Hsla) -> Art {
    let (width, height) = image.dimensions();
    for pixel in image.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let texture = |image| Arc::new(RenderImage::new(smallvec![Frame::new(image)]));
    let slices = if height <= SLICE * 2 {
        vec![texture(image)]
    } else {
        let rows = (0..height).step_by(SLICE as usize);
        rows.map(|y| texture(image::imageops::crop_imm(&image, 0, y, width, SLICE.min(height - y)).to_image()))
            .collect()
    };
    Art { slices, width, height, accent }
}

fn accent(image: &DynamicImage) -> Hsla {
    let small = image.thumbnail(48, 48).into_rgb8();
    let mut bins = [(0f32, 0f32, 0f32, 0f32); 24];
    for pixel in small.pixels() {
        let [r, g, b] = pixel.0.map(|v| v as f32 / 255.);
        let color = Hsla::from(Rgba { r, g, b, a: 1. });
        let weight = color.s * (1. - (2. * color.l - 1.).abs());
        if weight < 0.08 {
            continue;
        }
        let bin = &mut bins[(color.h * 24.) as usize % 24];
        bin.0 += weight;
        bin.1 += color.h * weight;
        bin.2 += color.s * weight;
        bin.3 += color.l * weight;
    }
    match bins.iter().max_by(|a, b| a.0.total_cmp(&b.0)) {
        Some((weight, h, s, l)) if *weight > 4. => gpui::hsla(h / weight, s / weight, l / weight, 1.),
        _ => gpui::hsla(0., 0., 0.8, 1.),
    }
}

struct Seen {
    asked: Instant,
    came: Option<Instant>,
    drawn: Instant,
    bytes: usize,
}

impl Seen {
    fn new() -> Self {
        let now = Instant::now();
        Self { asked: now, came: None, drawn: now, bytes: 0 }
    }
}

#[derive(Default)]
struct Shown {
    art: HashMap<ArtKey, Seen>,
    going: bool,
    ahead: bool,
}

impl Global for Shown {}

impl PartialEq for ArtKey {
    fn eq(&self, other: &Self) -> bool {
        self.fit == other.fit && self.id() == other.id()
    }
}

impl Eq for ArtKey {}

pub fn art(key: &ArtKey, window: &mut Window, cx: &mut App) -> Option<Loaded> {
    let loaded = window.use_asset::<Loader>(key, cx);
    let seen = cx.default_global::<Shown>().art.entry(key.clone()).or_insert_with(Seen::new);
    if let Some(Ok(art)) = &loaded {
        seen.drawn = Instant::now();
        seen.came.get_or_insert(seen.drawn);
        if std::mem::replace(&mut seen.bytes, art.bytes()) == 0 {
            let budget = if key.fit.is_page() { PAGES } else { ARTWORK };
            if weigh(cx).iter().map(|(_, bytes, _)| bytes).sum::<usize>() > budget {
                let_go(budget * 3 / 4, cx);
            }
        }
    }
    loaded
}

pub fn soonest(key: &ArtKey, window: &mut Window, cx: &mut App) -> (Option<Loaded>, bool) {
    let there = |key: &ArtKey, cx: &App| cx.try_global::<Shown>()?.art.get(key)?.came;
    let first = key.first().filter(|_| there(key, cx).is_none());
    let loaded = match &first {
        Some(first) => {
            let light = art(first, window, cx);
            light.and_then(|light| art(key, window, cx).filter(Result::is_ok).or(Some(light)))
        }
        None => art(key, window, cx),
    };
    let shown = &cx.global::<Shown>().art;
    let came = shown.get(&key.first().unwrap_or_else(|| key.clone())).and_then(|seen| Some((seen.asked, seen.came?)));
    let new = came.is_some_and(|(asked, came)| {
        came - asked > Duration::from_millis(150) && came.elapsed() < Duration::from_millis(400)
    });
    (loaded, new)
}

pub fn preload(key: &ArtKey, cx: &mut App) {
    cx.default_global::<Shown>().ahead = true;
    cx.fetch_asset::<Loader>(key);
    let shown = cx.default_global::<Shown>();
    shown.ahead = false;
    shown.art.entry(key.clone()).or_insert_with(Seen::new).drawn = Instant::now();
}

pub fn retry(key: &ArtKey, cx: &mut App) {
    cx.remove_asset::<Loader>(key);
}

fn weigh(cx: &mut App) -> Vec<(Instant, usize, ArtKey)> {
    let shown = cx.default_global::<Shown>().art.iter();
    let mut all: Vec<_> = shown.map(|(key, seen)| (seen.drawn, seen.bytes, key.clone())).collect();
    for (_, bytes, key) in &mut all {
        if *bytes == 0
            && let Some(Ok(art)) = cx.fetch_asset::<Loader>(key)
        {
            *bytes = art.bytes();
        }
    }
    all
}

fn let_go(budget: usize, cx: &mut App) {
    if std::mem::replace(&mut cx.default_global::<Shown>().going, true) {
        return;
    }
    let from = Instant::now();
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        cx.update(|cx| {
            cx.global_mut::<Shown>().going = false;
            let mut all = weigh(cx);
            all.sort_by_key(|(at, ..)| *at);
            let reading = all.iter().any(|(at, _, key)| *at >= from && key.fit.is_page());
            let budget = if reading { PAGES * 3 / 4 } else { budget };
            let mut total: usize = all.iter().map(|(_, bytes, _)| bytes).sum();
            for (at, bytes, key) in all {
                if total <= budget || at >= from {
                    break;
                }
                total -= bytes;
                forget(&key, cx);
            }
            if budget == 0 {
                give_back();
            }
        });
    })
    .detach();
}

fn forget(key: &ArtKey, cx: &mut App) {
    cx.global_mut::<Shown>().art.remove(key);
    if let Some(Ok(art)) = cx.fetch_asset::<Loader>(key) {
        for slice in &art.slices {
            cx.drop_image(slice.clone(), None);
        }
    }
    cx.remove_asset::<Loader>(key);
}

pub fn rest(cx: &mut App) {
    let_go(0, cx);
}

fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn K32EmptyWorkingSet(process: isize) -> i32;
        }
        unsafe { K32EmptyWorkingSet(GetCurrentProcess()) };
    }
}

pub fn keep_within(core: &Core) {
    let space = core.store.setting("art.space").unwrap_or(SPACE.into()).parse().unwrap_or(1024);
    let art = core.art.clone();
    blocking::unblock(move || trim_disk(&art, space)).detach();
}

fn trim_disk(dir: &Path, space: u64) {
    let Ok(files) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = files
        .flatten()
        .filter_map(|file| {
            let metadata = file.metadata().ok()?;
            Some((metadata.modified().ok()?, metadata.len(), file.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
    files.sort();
    for (_, size, path) in files {
        if total <= space << 20 {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}
