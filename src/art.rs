//! Covers, banners and pages: fetched once, kept on disk, decoded at the size they are shown, and
//! dropped from memory when there are too many.

use crate::core::Core;
use crate::model::Work;
use crate::pixel::steps;
use crate::ui::SLANT;
use anyhow::{Context as _, Result};
use gpui::{App, Asset, Global, Hsla, RenderImage, Rgba, SharedString, Window};
use image::{
    DynamicImage, Frame, ImageFormat, ImageReader, RgbaImage, codecs::jpeg::JpegEncoder, imageops::FilterType,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use smallvec::smallvec;
use std::{
    borrow::Cow,
    collections::HashMap,
    future::Future,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_DOWNLOAD: u64 = 48 << 20;
/// How much memory artwork may take, and how much the pages being read, which are larger.
const ARTWORK: usize = 48 << 20;
const PAGES: usize = if cfg!(target_os = "android") { 80 << 20 } else { 96 << 20 };
/// How much of the disk pictures may take, in MB, unless someone wants it otherwise.
pub const SPACE: &str = "1024";
/// GPUs refuse textures beyond a size, and strip chapters come as very tall images.
const SLICE: u32 = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    /// Rows, and cards on most screens.
    Thumb,
    /// A cover larger than that.
    Cover,
    /// Full-width artwork.
    Wide,
    /// Artwork the shape of a video, on a card.
    Still,
    /// A small cover blurred into a backdrop.
    Haze,
    /// A cover cut like a panel of a manga, with leaning sides.
    Panel,
    /// A manga page, at its own size.
    Page,
    /// The same without its empty borders.
    Trimmed,
    /// Both of them again, with white in black.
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
    /// Through an extension's own client, for sites that check headers or scramble pages.
    Source {
        pkg: SharedString,
        source: SharedString,
        page: serde_json::Value,
        cover: bool,
    },
    /// A downloaded page.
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

    /// A title's cover. Those from a source are fetched the way that source does it.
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
            Some(link) if work.anilist.is_none() => Self {
                origin: Origin::Source {
                    pkg: link.pkg.clone().into(),
                    source: link.source.clone().into(),
                    page: json!({ "index": 0, "url": "", "imageUrl": cover }),
                    cover: true,
                },
                fit,
            },
            _ => Self::url(cover, fit),
        })
    }

    /// One to show until this one is there, a third of its size.
    fn first(&self) -> Option<Self> {
        match &self.origin {
            Origin::Url(url) if self.fit == Fit::Cover => Some(Self::url(lighter(url)?, Fit::Thumb)),
            _ => None,
        }
    }

    fn id(&self) -> Cow<'_, str> {
        match &self.origin {
            Origin::Url(url) => Cow::Borrowed(url),
            Origin::Source { source, page, .. } => format!("{source}|{page}").into(),
            Origin::File(path) => path.to_string_lossy(),
        }
    }
}

/// The address of the same cover at 230 px across. AniList has each at a few sizes.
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
    /// Top to bottom. One, unless the image is very tall.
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
        async move { load(core, key).await.map(Arc::new).map_err(|error| error.to_string().into()) }
    }
}

/// Where an image is on the disk, once it was loaded.
pub fn file(core: &Core, key: &ArtKey) -> PathBuf {
    if let Origin::File(path) = &key.origin {
        return path.to_path_buf();
    }
    place(core, key)
}

/// Where what is fetched or made of an image is kept.
fn place(core: &Core, key: &ArtKey) -> PathBuf {
    let name: String = Sha256::digest(key.id().as_bytes()).iter().take(16).map(|byte| format!("{byte:02x}")).collect();
    core.art.join(name)
}

pub async fn load(core: Core, key: ArtKey) -> Result<Art> {
    let (path, place) = (file(&core, &key), place(&core, &key));
    fetch(&core, &key).await?;
    blocking::unblock(move || {
        decode(&path, &place, key.fit).inspect_err(|_| {
            // It may have come broken. A download is not ours to delete.
            if !matches!(key.origin, Origin::File(_)) {
                std::fs::remove_file(&path).ok();
            }
        })
    })
    .await
}

/// Brings an image to the disk, if it is not there.
pub async fn fetch(core: &Core, key: &ArtKey) -> Result<()> {
    let path = file(core, key);
    if !path.exists() {
        match &key.origin {
            Origin::Url(url) => {
                let (core, url, path) = (core.clone(), url.clone(), path.clone());
                blocking::unblock(move || -> Result<()> {
                    // Two sizes of one image can download at once.
                    let part = path.with_extension(format!("{:?}.part", std::thread::current().id()));
                    std::fs::write(&part, core.get(&url, MAX_DOWNLOAD)?)?;
                    Ok(std::fs::rename(part, path)?)
                })
                .await?;
            }
            Origin::Source { pkg, source, page, cover } => {
                let extension = core.store.extension(pkg)?;
                // Two sizes of one image can download at once.
                static DOWNLOADS: AtomicU64 = AtomicU64::new(0);
                let part = path.with_extension(format!("{}.part", DOWNLOADS.fetch_add(1, Ordering::Relaxed)));
                let params = json!({ "page": page, "target": part, "cover": cover });
                let ask = || core.host.source::<serde_json::Value>(&extension, source, "fetchImage", params.clone());
                if let Err(error) = ask().await {
                    // The person has to pass a check first. Anything else may work the second time.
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

/// Artwork comes back often and at a few sizes, so what was made of it is kept beside it.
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

/// Banners come 400 pixels tall and are shown at twice that, which makes stairs of every outline.
fn smooth(image: DynamicImage) -> DynamicImage {
    if image.height() > 450 {
        return image;
    }
    // No window shows more of the sides than this.
    let width = image.width().min(image.height() * 16 / 5);
    let image = image.crop_imm((image.width() - width) / 2, 0, width, image.height());
    image.resize_exact(width * 3 / 2, image.height() * 3 / 2, FilterType::CatmullRom).fast_blur(0.9)
}

/// The middle of a picture between two sides that lean in steps, as `pixel::leaning` has them. The rest is clear.
fn panel(image: &DynamicImage) -> DynamicImage {
    const SIZE: (u32, u32) = (258, 372);
    // Shown at a third of this size.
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

/// Cuts borders of one colour off a page. Never more than a third of a side.
fn trim(image: DynamicImage) -> DynamicImage {
    let grey = image.to_luma8();
    let (width, height) = grey.dimensions();
    let paper = grey.get_pixel(0, 0).0[0];
    let plain = |x: u32, y: u32| grey.get_pixel(x, y).0[0].abs_diff(paper) < 24;
    // A few specks are dust from the scanner.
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
    // GPUI wants blue first.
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

/// The hue covering most of the picture, weighted towards colourful pixels.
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

/// An image in memory.
struct Seen {
    asked: Instant,
    came: Option<Instant>,
    /// When it was last drawn.
    drawn: Instant,
    /// 0 until that is known.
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
    /// Some are about to go.
    going: bool,
}

impl Global for Shown {}

impl PartialEq for ArtKey {
    fn eq(&self, other: &Self) -> bool {
        self.fit == other.fit && self.id() == other.id()
    }
}

impl Eq for ArtKey {}

/// The image if it is ready. The current view is drawn again once it is.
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

/// The same, with a lighter one until the image is there. Also whether someone waited for it, and it has
/// only just come.
pub fn soonest(key: &ArtKey, window: &mut Window, cx: &mut App) -> (Option<Loaded>, bool) {
    let there = |key: &ArtKey, cx: &App| cx.try_global::<Shown>()?.art.get(key)?.came;
    let first = key.first().filter(|_| there(key, cx).is_none());
    let loaded = match &first {
        // The other one does not hold it up.
        Some(first) => {
            let light = art(first, window, cx);
            light.and_then(|light| art(key, window, cx).filter(Result::is_ok).or(Some(light)))
        }
        None => art(key, window, cx),
    };
    let shown = &cx.global::<Shown>().art;
    let came = shown.get(&key.first().unwrap_or_else(|| key.clone())).and_then(|seen| Some((seen.asked, seen.came?)));
    // What is on the disk is there at once, and needs no entrance.
    let new = came.is_some_and(|(asked, came)| {
        came - asked > Duration::from_millis(150) && came.elapsed() < Duration::from_millis(400)
    });
    (loaded, new)
}

/// Starts loading without drawing.
pub fn preload(key: &ArtKey, cx: &mut App) {
    cx.fetch_asset::<Loader>(key);
    // As good as drawn: it is wanted soon.
    cx.default_global::<Shown>().art.entry(key.clone()).or_insert_with(Seen::new).drawn = Instant::now();
}

/// Forgets a failed image, so drawing it tries again.
pub fn retry(key: &ArtKey, cx: &mut App) {
    cx.remove_asset::<Loader>(key);
}

/// When each image was last drawn, and its bytes.
fn weigh(cx: &mut App) -> Vec<(Instant, usize, ArtKey)> {
    let shown = cx.default_global::<Shown>().art.iter();
    let mut all: Vec<_> = shown.map(|(key, seen)| (seen.drawn, seen.bytes, key.clone())).collect();
    for (_, bytes, key) in &mut all {
        // Loaded ahead, and not drawn so far.
        if *bytes == 0
            && let Some(Ok(art)) = cx.fetch_asset::<Loader>(key)
        {
            *bytes = art.bytes();
        }
    }
    all
}

/// Drops the images longest not drawn, down to `budget`. What is on screen may not have been drawn for
/// long either, for a page that stays the same is not. So everything is drawn once more before.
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
            // Someone may look at a page for long, and then wants the next at once.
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

/// Nobody is there: keeps only what is on screen.
pub fn rest(cx: &mut App) {
    let_go(0, cx);
}

/// Gives the system the memory that nothing is in now.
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

/// Makes room on the disk, if pictures take more than they may.
pub fn keep_within(core: &Core) {
    let space = core.store.setting("art.space").unwrap_or(SPACE.into()).parse().unwrap_or(1024);
    let art = core.art.clone();
    blocking::unblock(move || trim_disk(&art, space)).detach();
}

/// Deletes the images used longest ago once there are more than `space` MB of them. Blocks.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_dominant_hue() {
        let picture = |f: fn(u32) -> [u8; 4]| DynamicImage::from(RgbaImage::from_fn(96, 96, |x, _| image::Rgba(f(x))));
        let mostly_blue = accent(&picture(|x| if x < 70 { [30, 60, 220, 255] } else { [240, 240, 240, 255] }));
        assert!((0.55..0.72).contains(&mostly_blue.h), "{mostly_blue:?}");
        let grey = accent(&picture(|x| [x as u8, x as u8, x as u8, 255]));
        assert_eq!(grey.s, 0.);
    }

    #[test]
    fn artwork_is_kept_at_its_size() {
        let folder = std::env::temp_dir().join(format!("komado-art-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("cover");
        let cover = DynamicImage::from(RgbaImage::from_pixel(840, 1200, image::Rgba([20, 60, 220, 255]))).into_rgb8();
        cover.save_with_format(&path, ImageFormat::Png).unwrap();
        let first = decode(&path, &path, Fit::Thumb).unwrap();
        assert_eq!((first.width, first.height), (360, 514));
        // The second time what was made is enough.
        std::fs::remove_file(&path).unwrap();
        let again = decode(&path, &path, Fit::Thumb).unwrap();
        assert_eq!((again.width, again.height), (360, 514));
        assert!((first.accent.h - again.accent.h).abs() < 0.02);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_light_cover_comes_first() {
        let large = "https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx1.jpg";
        let first = ArtKey::url(large, Fit::Cover).first().unwrap();
        assert_eq!(first.id(), large.replace("large", "medium"));
        assert!(ArtKey::url("https://example.org/cover/large/1.jpg", Fit::Cover).first().is_none());
        assert!(first.first().is_none());
    }

    #[test]
    fn banners_are_as_wide_as_windows_show() {
        let size = |width, height, fit| {
            let made = fitted(DynamicImage::from(RgbaImage::new(width, height)), fit);
            (made.width(), made.height())
        };
        assert_eq!(size(1900, 400, Fit::Wide), (1920, 600));
        assert_eq!(size(460, 650, Fit::Wide), (460, 650));
        assert_eq!(size(1900, 400, Fit::Still), (640, 360));
    }

    #[test]
    fn panels_lean() {
        let cut = panel(&RgbaImage::from_pixel(500, 700, image::Rgba([9, 9, 9, 255])).into()).into_rgba8();
        let clear = |x, y| cut.get_pixel(x, y).0[3] == 0;
        let (right, bottom) = (cut.width() - 1, cut.height() - 1);
        assert!(clear(0, 0) && clear(right, bottom) && !clear(0, bottom) && !clear(right, 0));
        assert!(!clear(right / 2, bottom / 2));
    }

    #[test]
    fn borders_are_cut_off() {
        let ink = |x: u32, y: u32| (20..90).contains(&x) && (10..150).contains(&y);
        let page = |ink: &dyn Fn(u32, u32) -> bool| {
            RgbaImage::from_fn(100, 160, |x, y| {
                image::Rgba(if ink(x, y) { [0, 0, 0, 255] } else { [250, 250, 250, 255] })
            })
        };
        let cut = trim(page(&ink).into());
        assert_eq!((cut.width(), cut.height()), (70, 140));
        // An empty page keeps its middle.
        let cut = trim(page(&|_, _| false).into());
        assert_eq!((cut.width(), cut.height()), (34, 54));
    }

    #[test]
    fn tall_strips_are_sliced_without_losing_rows() {
        let art = render(RgbaImage::new(8, SLICE * 2 + 700), gpui::black());
        let heights: Vec<_> = art.slices.iter().map(|s| s.size(0).height.0 as u32).collect();
        assert_eq!(heights, [SLICE, SLICE, 700]);
        assert_eq!(render(RgbaImage::new(8, 900), gpui::black()).slices.len(), 1);
    }
}
