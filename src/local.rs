//! Series kept as folders on the device: chapters as folders of pictures or CBZ files, episodes as videos.

use crate::cbz;
use crate::core::Core;
use crate::downloads;
use crate::model::{Entry, Kind, Link, Work, number_in};
use crate::video::Video;
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    cmp::Ordering,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use url::Url;

/// Stands in for the extension of what is here.
pub const LOCAL: &str = "local";
const PICTURES: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "jfif"];
const ARCHIVES: [&str; 2] = ["cbz", "zip"];
const VIDEOS: [&str; 7] = ["mp4", "mkv", "webm", "m4v", "mov", "avi", "ts"];
/// Chapters kept unpacked.
const UNPACKED: usize = 6;

/// Where the series are, one folder for each.
pub fn root(core: &Core) -> Option<PathBuf> {
    let chosen = core.store.setting("local.folder").filter(|folder| !folder.is_empty());
    // Phones do not let apps read just any folder, so files are copied to one of its own.
    chosen.map(PathBuf::from).or_else(|| cfg!(target_os = "android").then(|| core.data.join("local")))
}

fn is(path: &Path, kinds: &[&str]) -> bool {
    let kind = path.extension().and_then(|kind| kind.to_str()).unwrap_or_default().to_lowercase();
    kinds.contains(&kind.as_str())
}

/// Text as people order it, with 2 before 10.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    let number = |text: &mut std::iter::Peekable<std::str::Chars>| {
        let mut value = 0u64;
        while let Some(digit) = text.peek().and_then(|c| c.to_digit(10)) {
            value = value.saturating_mul(10).saturating_add(digit.into());
            text.next();
        }
        value
    };
    loop {
        let order = match (a.peek(), b.peek()) {
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => number(&mut a).cmp(&number(&mut b)),
            (None, None) => return Ordering::Equal,
            _ => a.next().map(|c| c.to_ascii_lowercase()).cmp(&b.next().map(|c| c.to_ascii_lowercase())),
        };
        if order.is_ne() {
            return order;
        }
    }
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// What a folder holds, in order, without what systems hide.
fn inside(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut all: Vec<_> = fs::read_dir(folder)
        .with_context(|| format!("{} could not be read.", folder.display()))?
        .flatten()
        .map(|file| file.path())
        .filter(|path| !name(path).starts_with('.') && name(path) != "__MACOSX")
        .collect();
    all.sort_by(|a, b| natural(&name(a), &name(b)));
    Ok(all)
}

fn of_kind(folder: &Path, kinds: &[&str]) -> Vec<PathBuf> {
    let mut all = inside(folder).unwrap_or_default();
    all.retain(|path| is(path, kinds) && path.is_file());
    all
}

/// The files or folders that are a series' episodes or chapters.
fn parts(folder: &Path) -> Result<(Kind, Vec<PathBuf>)> {
    let all = inside(folder)?;
    let folders: Vec<_> = all.iter().filter(|path| path.is_dir()).collect();
    let mut videos = of_kind(folder, &VIDEOS);
    videos.extend(folders.iter().flat_map(|season| of_kind(season, &VIDEOS)));
    if !videos.is_empty() {
        return Ok((Kind::Anime, videos));
    }
    let mut chapters = all.clone();
    chapters.retain(|path| if path.is_dir() { !of_kind(path, &PICTURES).is_empty() } else { is(path, &ARCHIVES) });
    // Pictures and no chapters: it is one itself. A cover alone is none.
    if chapters.is_empty() && of_kind(folder, &PICTURES).len() > 1 {
        chapters.push(folder.to_path_buf());
    }
    Ok((Kind::Manga, chapters))
}

/// The episodes or chapters of a series, newest first as sources have them.
pub fn entries(link: &Link) -> Result<Vec<Entry>> {
    let (_, parts) = parts(Path::new(&link.url))?;
    let entry = |path: PathBuf| {
        let title = path.file_stem().filter(|_| path.is_file()).map(|stem| stem.to_string_lossy().into_owned());
        let title = title.unwrap_or_else(|| name(&path));
        let changed = path.metadata().and_then(|about| about.modified()).ok();
        let changed = changed.and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |at| at.as_millis() as i64);
        Entry {
            url: path.to_string_lossy().into_owned(),
            number: number_in(&title, &link.title).unwrap_or(-1.),
            name: title,
            uploaded: changed,
            scanlator: None,
            preview: None,
        }
    };
    let mut entries: Vec<Entry> = parts.into_iter().map(entry).collect();
    if let [only] = &mut entries[..]
        && only.number < 0.
    {
        only.number = 1.;
    }
    entries.reverse();
    Ok(entries)
}

/// The pages of a chapter, unpacked if they are in an archive.
pub fn pages(core: &Core, entry: &Entry) -> Result<Vec<PathBuf>> {
    let path = Path::new(&entry.url);
    let pages = if path.is_dir() { of_kind(path, &PICTURES) } else { unpacked(core, path)? };
    ensure!(!pages.is_empty(), "There are no pictures in {}.", path.display());
    Ok(pages)
}

fn mark(of: impl AsRef<[u8]>) -> String {
    Sha256::digest(of).iter().take(12).map(|byte| format!("{byte:02x}")).collect()
}

/// The pictures of an archive, in order.
fn pictures(reader: &cbz::Reader) -> Vec<cbz::Piece> {
    let mut pieces = reader.pieces.clone();
    pieces.retain(|piece| {
        let path = Path::new(&piece.name);
        is(path, &PICTURES) && !piece.name.starts_with("__MACOSX") && !name(path).starts_with('.')
    });
    pieces.sort_by(|a, b| natural(&a.name, &b.name));
    pieces
}

fn unpacked(core: &Core, archive: &Path) -> Result<Vec<PathBuf>> {
    let all = core.art.with_file_name("unpacked");
    let changed = archive.metadata()?.modified()?.duration_since(UNIX_EPOCH)?.as_secs();
    let folder = all.join(mark(format!("{}|{changed}", archive.display())));
    if !folder.is_dir() {
        make_room(&all);
        let part = folder.with_extension("part");
        if part.is_dir() {
            fs::remove_dir_all(&part)?;
        }
        fs::create_dir_all(&part)?;
        let mut reader = cbz::Reader::open(archive)?;
        for (ix, piece) in pictures(&reader).iter().enumerate() {
            // Nothing of a name in there but its kind is used.
            let kind = Path::new(&piece.name).extension().unwrap_or_default();
            fs::write(part.join(format!("{:04}", ix + 1)).with_extension(kind), reader.read(piece)?)?;
        }
        fs::rename(&part, &folder)?;
    }
    Ok(of_kind(&folder, &PICTURES))
}

/// Leaves the chapters unpacked last.
fn make_room(all: &Path) {
    let mut there: Vec<_> = fs::read_dir(all)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|folder| Some((folder.metadata().ok()?.modified().ok()?, folder.path())))
        .collect();
    there.sort_by(|a, b| b.cmp(a));
    for (_, folder) in there.iter().skip(UNPACKED - 1) {
        fs::remove_dir_all(folder).ok();
    }
}

/// An episode, with the subtitles beside it.
pub fn video(entry: &Entry) -> Option<Video> {
    let path = Path::new(&entry.url);
    let address = |path: &Path| Url::from_file_path(path).ok().map(String::from);
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let beside = of_kind(path.parent()?, &["srt", "ass", "ssa", "vtt"]);
    let subtitles = beside.iter().filter(|side| name(side).starts_with(&stem)).filter_map(|side| {
        let rest = side.file_stem()?.to_string_lossy()[stem.len()..].trim_matches(['.', ' ', '-', '_']).to_owned();
        Some(crate::video::Side { url: address(side)?, lang: rest })
    });
    Some(Video {
        id: entry.url.clone(),
        url: address(path)?,
        title: "This device".into(),
        preferred: true,
        headers: HashMap::new(),
        subtitles: subtitles.collect(),
        audio: Vec::new(),
        timestamps: Vec::new(),
    })
}

/// A picture as the cover of a title: a copy in the app's own folder.
pub fn cover_from(core: &Core, key: &str, picture: &[u8]) -> Result<String> {
    let folder = core.data.join("covers");
    fs::create_dir_all(&folder)?;
    // Named after what is in it too, so a new one is not mistaken for the one before.
    let path = folder.join(format!("{}-{}", mark(key), mark(picture)));
    fs::write(&path, picture)?;
    Url::from_file_path(&path).map(String::from).map_err(|()| anyhow::anyhow!("The cover has no address."))
}

fn cover(core: &Core, key: &str, folder: &Path, chapter: Option<&PathBuf>) -> Option<String> {
    let own = of_kind(folder, &PICTURES).into_iter().find(|path| {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        ["cover", "folder", "poster"].contains(&stem.as_str())
    });
    let picture = match (own, chapter) {
        (Some(own), _) => fs::read(own).ok()?,
        (None, Some(chapter)) if chapter.is_dir() => fs::read(of_kind(chapter, &PICTURES).first()?).ok()?,
        (None, Some(chapter)) if is(chapter, &ARCHIVES) => {
            let mut reader = cbz::Reader::open(chapter).ok()?;
            let first = pictures(&reader).first()?.clone();
            reader.read(&first).ok()?
        }
        _ => return None,
    };
    cover_from(core, key, &picture).ok()
}

/// Puts the series in the folder into the library, and says how many are new there. Those taken out
/// before come back only when someone asks. Blocks.
pub fn scan(core: &Core, by_hand: bool) -> Result<usize> {
    let Some(root) = root(core).filter(|root| root.is_dir()) else { return Ok(0) };
    let mut added = 0;
    for folder in inside(&root)?.into_iter().filter(|path| path.is_dir()) {
        let title = name(&folder);
        let key = format!("{LOCAL}:{title}");
        if core.store.in_library(&key)? || !by_hand && core.store.work(&key)?.is_some() {
            continue;
        }
        let (kind, parts) = parts(&folder)?;
        if parts.is_empty() {
            continue;
        }
        let link = Link {
            pkg: LOCAL.into(),
            source: LOCAL.into(),
            source_name: "This device".into(),
            url: folder.to_string_lossy().into_owned(),
            title: title.clone(),
            seasons: false,
        };
        let work = Work {
            kind,
            title,
            cover: cover(core, &key, &folder, parts.first()),
            facts: vec!["On this device".into()],
            anilist: None,
            link: Some(link.clone()),
            ..Work::unknown(key, 0)
        };
        core.store.set_in_library(&work, true)?;
        core.store.save_entries(&work.key, &entries(&link)?)?;
        added += 1;
    }
    Ok(added)
}

/// Copies files into a series of the app's own folder, for systems without folders to choose.
pub fn bring(core: &Core, title: &str, files: &[PathBuf]) -> Result<usize> {
    let root = root(core).context("There is no folder for your own files yet.")?;
    let folder = root.join(downloads::file_name(title));
    fs::create_dir_all(&folder)?;
    let mut count = 0;
    for file in files.iter().filter(|file| is(file, &ARCHIVES) || is(file, &VIDEOS)) {
        fs::copy(file, folder.join(name(file)))?;
        count += 1;
    }
    ensure!(count > 0, "Only CBZ files and videos can be added.");
    Ok(count)
}

// Out of the app

/// Chapters on the device as CBZ files, which any reader opens. Says where they are. Blocks.
pub fn export(core: &Core, work: &Work, entries: &[Entry]) -> Result<String> {
    #[cfg(target_os = "android")]
    let folder = core.data.clone();
    #[cfg(not(target_os = "android"))]
    let folder = {
        let folders = directories::UserDirs::new().context("There is no home folder to save to.")?;
        let folder = folders.download_dir().unwrap_or(folders.home_dir()).join("Komado");
        fs::create_dir_all(&folder)?;
        folder
    };
    let mut count = 0;
    for entry in entries {
        let Some(pages) = downloads::pages(core, work, entry) else { continue };
        let name = format!("{}.cbz", downloads::file_name(&format!("{} - {}", work.title, entry.label(work.kind))));
        let path = folder.join(&name);
        let pictures = pages.iter().enumerate().map(|(ix, page)| -> Result<(String, Vec<u8>)> {
            let kind = page.extension().unwrap_or_default().to_string_lossy().into_owned();
            Ok((format!("{:04}.{kind}", ix + 1), fs::read(page)?))
        });
        cbz::write(&path, pictures.chain([Ok(("ComicInfo.xml".to_owned(), about(work, entry).into_bytes()))]))?;
        #[cfg(target_os = "android")]
        {
            crate::android::save_file(&path, &name)?;
            fs::remove_file(&path).ok();
        }
        count += 1;
    }
    ensure!(count > 0, "Download it first.");
    let place = if cfg!(target_os = "android") { "Download/Komado".into() } else { folder.display().to_string() };
    Ok(if count == 1 { format!("Saved in {place}.") } else { format!("{count} files saved in {place}.") })
}

/// What other readers look for in the file.
fn about(work: &Work, entry: &Entry) -> String {
    let plain = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let number = if entry.number >= 0. { format!("<Number>{}</Number>", entry.number_label()) } else { String::new() };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<ComicInfo><Series>{}</Series>{number}<Title>{}</Title></ComicInfo>\n",
        plain(&work.title),
        plain(&entry.name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_count_like_this() {
        let mut names = ["Ch 10", "ch 2", "Ch 1 b", "Ch 1"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["Ch 1", "Ch 1 b", "ch 2", "Ch 10"]);
    }

    #[test]
    fn folders_become_series() {
        let dir = std::env::temp_dir().join(format!("komado-local-{}", std::process::id()));
        let core = Core::open(dir.join("data"), dir.join("cache")).unwrap();
        let files = dir.join("files");
        core.store.set_setting("local.folder", &files.to_string_lossy()).unwrap();
        for page in ["Mine/Chapter 1/1.png", "Mine/Chapter 1/2.png", "Mine/Chapter 10/1.png", "Show/S1/Show - 02.mkv"] {
            fs::create_dir_all(files.join(page).parent().unwrap()).unwrap();
            fs::write(files.join(page), b"x").unwrap();
        }
        let zipped = ["b/10.png", "b/9.png", "notes.txt"].map(|name| Ok((name.to_owned(), name.as_bytes().to_vec())));
        cbz::write(&files.join("Mine/Chapter 2.cbz"), zipped.into_iter()).unwrap();
        fs::create_dir_all(files.join("Empty")).unwrap();

        assert_eq!(scan(&core, false).unwrap(), 2);
        assert_eq!(scan(&core, true).unwrap(), 0);
        let mine = core.store.work("local:Mine").unwrap().unwrap();
        assert!(mine.cover.unwrap().starts_with("file:///"));
        let entries = core.store.entries("local:Mine").unwrap();
        assert_eq!(entries.iter().map(|entry| entry.number).collect::<Vec<_>>(), [10., 2., 1.]);
        let read: Vec<_> = pages(&core, &entries[1]).unwrap().iter().map(|page| fs::read(page).unwrap()).collect();
        assert_eq!(read, [b"b/9.png".to_vec(), b"b/10.png".to_vec()], "from the archive, in order");
        assert_eq!(pages(&core, &entries[2]).unwrap().len(), 2);

        let show = core.store.work("local:Show").unwrap().unwrap();
        assert_eq!((show.kind, show.cover), (Kind::Anime, None));
        assert_eq!(core.store.entries("local:Show").unwrap()[0].number, 2.);
        core.store.set_in_library(&core.store.work("local:Show").unwrap().unwrap(), false).unwrap();
        assert_eq!(scan(&core, false).unwrap(), 0, "it was taken out");
        fs::remove_dir_all(dir).ok();
    }
}
