use super::{pieces::Pieces, wire};
use crate::core::Core;
use crate::library::downloads::{Web, attribute, extension};
use crate::look::art::{self, ArtKey};
use crate::watch::video::{Side, Video};
use anyhow::{Context as _, Result, bail, ensure};
use futures::executor::block_on;
use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    runtime::Handle,
    time::timeout,
};
use url::Url;

const PLAYLIST: &[u8] = b"#EXTM3U";
const LIST: &str = "application/vnd.apple.mpegurl";
const LONGEST_LIST: u64 = 16 << 20;
const LONGEST_HEAD: usize = 16 << 10;
const PIECE: usize = 64 << 10;
const PATIENCE: Duration = Duration::from_secs(10);

pub type Body = Box<dyn Read + Send>;

#[derive(Clone)]
pub enum Place {
    Web(Url),
    File(PathBuf),
    Page(ArtKey),
    Text(Arc<[u8]>),
}

impl Place {
    fn find(url: &str) -> Result<Self> {
        match Url::parse(url) {
            Ok(url) if ["http", "https"].contains(&url.scheme()) => Ok(Self::Web(url)),
            Ok(url) if url.scheme() == "file" => {
                Ok(Self::File(url.to_file_path().ok().context("This file has no place.")?))
            }
            _ if Path::new(url).is_absolute() => Ok(Self::File(url.into())),
            _ => bail!("This kind of address cannot be shared."),
        }
    }

    fn beside(&self, uri: &str) -> Option<Self> {
        match self {
            Self::Web(base) => {
                base.join(uri).ok().filter(|url| ["http", "https"].contains(&url.scheme())).map(Self::Web)
            }
            Self::File(list) => {
                let own = !uri.contains(['/', '\\', ':']) && uri != "..";
                own.then(|| Self::File(list.with_file_name(uri)))
            }
            Self::Page(_) | Self::Text(_) => None,
        }
    }

    fn key(&self) -> String {
        match self {
            Self::Web(url) => url.to_string(),
            Self::File(path) => path.to_string_lossy().into_owned(),
            Self::Page(key) => format!("page {}", key.id()),
            Self::Text(_) => "text".into(),
        }
    }
}

struct Item {
    place: Place,
    headers: Arc<HashMap<String, String>>,
}

#[derive(Default)]
struct Shelf {
    items: HashMap<String, Arc<Item>>,
    names: HashMap<String, String>,
    made: usize,
}

pub struct Library {
    core: Core,
    shelf: Mutex<Shelf>,
    pieces: Pieces,
}

#[derive(Serialize, Deserialize)]
pub struct Ask {
    name: String,
    range: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Reply {
    pub status: u16,
    pub length: Option<u64>,
    pub range: Option<String>,
    pub kind: Option<String>,
}

impl Reply {
    pub fn is_list(&self) -> bool {
        self.kind.as_deref() == Some(LIST)
    }
}

fn is_plain(text: &str) -> bool {
    text.len() < 200 && text.chars().all(|c| c.is_ascii_graphic() || c == ' ')
}

fn asked(range: &str) -> Option<(u64, Option<u64>)> {
    let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
    let to = if to.is_empty() { None } else { Some(to.parse().ok()?) };
    Some((from.parse().ok()?, to))
}

impl Library {
    pub fn new(core: Core) -> Self {
        Self { core, shelf: Mutex::default(), pieces: Pieces::default() }
    }

    pub fn clear(&self) {
        let mut shelf = self.shelf.lock().unwrap();
        shelf.items.clear();
        shelf.names.clear();
        self.pieces.clear();
    }

    pub fn lend(&self, video: &Video) -> Result<Video> {
        let headers = Arc::new(video.headers.clone());
        let lend = |url: &str| Ok::<_, anyhow::Error>(self.add(Place::find(url)?, &headers));
        let sides = |sides: &[Side]| -> Vec<Side> {
            let lent =
                sides.iter().filter_map(|side| Some(Side { url: lend(&side.url).ok()?, lang: side.lang.clone() }));
            lent.collect()
        };
        Ok(Video {
            url: lend(&video.url)?,
            headers: HashMap::new(),
            subtitles: sides(&video.subtitles),
            audio: sides(&video.audio),
            ..video.clone()
        })
    }

    pub fn add(&self, place: Place, headers: &Arc<HashMap<String, String>>) -> String {
        let mut shelf = self.shelf.lock().unwrap();
        let key = place.key();
        if let Some(name) = shelf.names.get(&key) {
            return name.clone();
        }
        let kind = match &place {
            Place::Web(url) => extension(url.as_str()),
            Place::File(path) => path.extension().map(|kind| kind.to_string_lossy().to_lowercase()),
            Place::Page(_) | Place::Text(_) => None,
        };
        shelf.made += 1;
        let name = match kind.filter(|kind| kind.chars().all(|c| c.is_ascii_alphanumeric())) {
            Some(kind) => format!("{}.{kind}", shelf.made),
            None => shelf.made.to_string(),
        };
        shelf.names.insert(key, name.clone());
        shelf.items.insert(name.clone(), Arc::new(Item { place, headers: headers.clone() }));
        name
    }

    fn rewrite(&self, text: &str, item: &Item) -> String {
        let lend = |uri: &str| item.place.beside(uri).map(|place| self.add(place, &item.headers));
        let lines = text.lines().map(str::trim).map(|line| {
            if line.is_empty() {
                return String::new();
            }
            if !line.starts_with('#') {
                return lend(line).unwrap_or_else(|| line.to_owned());
            }
            let lent = attribute(line, "URI").and_then(|uri| Some((uri, lend(uri)?)));
            lent.map_or_else(
                || line.to_owned(),
                |(uri, name)| line.replace(&format!("URI=\"{uri}\""), &format!("URI=\"{name}\"")),
            )
        });
        lines.flat_map(|line| [line, "\n".into()]).collect()
    }

    fn open(&self, item: &Item, range: Option<String>) -> Result<(Reply, Body)> {
        match &item.place {
            Place::Web(url) => {
                let web = Web { core: &self.core, headers: &item.headers };
                let found = web.request(url.as_str(), range, None)?;
                let header = |name: &str| Some(found.headers().get(name)?.to_str().ok()?.to_owned());
                let whole = header("content-encoding").is_none_or(|how| how == "identity");
                let reply = Reply {
                    status: found.status().as_u16(),
                    length: header("content-length").filter(|_| whole).and_then(|text| text.parse().ok()),
                    range: header("content-range").filter(|range| is_plain(range)),
                    kind: header("content-type").filter(|kind| is_plain(kind)),
                };
                Ok((reply, Box::new(found.into_body().into_reader())))
            }
            Place::Page(key) => {
                block_on(art::fetch(&self.core, key))?;
                let place = Place::File(art::file(&self.core, key));
                self.open(&Item { place, headers: item.headers.clone() }, range)
            }
            Place::Text(text) => {
                let reply = Reply { status: 200, length: Some(text.len() as u64), ..Reply::default() };
                Ok((reply, Box::new(std::io::Cursor::new(text.clone()))))
            }
            Place::File(path) => {
                let mut file = File::open(path)?;
                let size = file.metadata()?.len();
                let Some((from, to)) = range.as_deref().and_then(asked) else {
                    return Ok((Reply { status: 200, length: Some(size), ..Reply::default() }, Box::new(file)));
                };
                if from >= size {
                    let range = Some(format!("bytes */{size}"));
                    return Ok((Reply { status: 416, length: Some(0), range, kind: None }, Box::new(std::io::empty())));
                }
                let end = to.map_or(size, |to| size.min(to.saturating_add(1))).max(from);
                file.seek(SeekFrom::Start(from))?;
                let range = Some(format!("bytes {from}-{}/{size}", end.saturating_sub(1)));
                let reply = Reply { status: 206, length: Some(end - from), range, kind: None };
                Ok((reply, Box::new(file.take(end - from))))
            }
        }
    }

    fn answer(&self, ask: Ask) -> Result<(Reply, Body)> {
        let item = self.shelf.lock().unwrap().items.get(&ask.name).cloned();
        let Some(item) = item else {
            return Ok((Reply { status: 404, length: Some(0), ..Reply::default() }, Box::new(std::io::empty())));
        };
        if !matches!(item.place, Place::Web(_)) {
            return self.read(&item, ask.range);
        }
        let key = format!("{} {}", ask.name, ask.range.as_deref().unwrap_or_default());
        self.pieces.get(&key, || self.read(&item, ask.range))
    }

    fn read(&self, item: &Item, range: Option<String>) -> Result<(Reply, Body)> {
        let from_start = range.as_deref().is_none_or(|range| range.starts_with("bytes=0-"));
        let (reply, mut body) = self.open(item, range)?;
        if !from_start || reply.status >= 300 {
            return Ok((reply, body));
        }
        let mut start = Vec::new();
        body.by_ref().take(PLAYLIST.len() as u64).read_to_end(&mut start)?;
        if start != PLAYLIST {
            return Ok((reply, Box::new(Read::chain(std::io::Cursor::new(start), body))));
        }
        let mut list = start;
        if reply.status == 206 {
            list.clear();
            body = self.open(item, None)?.1;
        }
        body.take(LONGEST_LIST).read_to_end(&mut list)?;
        let list = self.rewrite(&String::from_utf8_lossy(&list), item).into_bytes();
        let kind = Some(LIST.into());
        let reply = Reply { status: 200, length: Some(list.len() as u64), range: None, kind };
        Ok((reply, Box::new(std::io::Cursor::new(list))))
    }

    pub async fn serve(self: Arc<Self>, mut send: SendStream, mut recv: RecvStream) -> Result<()> {
        let ask: Ask = timeout(PATIENCE, wire::read(&mut recv)).await??;
        ensure!(ask.range.as_deref().is_none_or(|range| asked(range).is_some()), "This part cannot be asked for.");
        let async_side = Handle::current();
        tokio::task::spawn_blocking(move || {
            let (reply, mut body) = self.answer(ask).unwrap_or_else(|error| {
                log::info!("something shared could not be fetched: {error:#}");
                let status = match error.downcast_ref() {
                    Some(ureq::Error::StatusCode(code)) => *code,
                    _ => 502,
                };
                (Reply { status, length: Some(0), ..Reply::default() }, Box::new(std::io::empty()))
            });
            async_side.block_on(wire::write(&mut send, &reply))?;
            let mut piece = vec![0; PIECE];
            loop {
                match body.read(&mut piece) {
                    Ok(0) => break,
                    Ok(read) => async_side.block_on(send.write_all(&piece[..read]))?,
                    Err(error) => {
                        send.reset(VarInt::from_u32(1)).ok();
                        return Err(error.into());
                    }
                }
            }
            send.finish()?;
            Ok(())
        })
        .await?
    }
}

pub fn at_home(video: &Video, home: &str) -> Video {
    let here = |name: &str| format!("{home}{name}");
    let sides =
        |sides: &[Side]| sides.iter().map(|side| Side { url: here(&side.url), lang: side.lang.clone() }).collect();
    Video {
        url: here(&video.url),
        headers: HashMap::new(),
        subtitles: sides(&video.subtitles),
        audio: sides(&video.audio),
        ..video.clone()
    }
}

pub async fn doorway(
    listener: TcpListener,
    path: String,
    line: impl Fn() -> Option<Connection> + Clone + Send + 'static,
) {
    while let Ok((player, _)) = listener.accept().await {
        let (path, line) = (path.clone(), line.clone());
        tokio::spawn(async move {
            if let Err(error) = pass_on(player, &path, line).await {
                log::debug!("the player was not answered: {error:#}");
            }
        });
    }
}

async fn pass_on(mut player: TcpStream, path: &str, line: impl Fn() -> Option<Connection>) -> Result<()> {
    let head = timeout(PATIENCE, read_head(&mut player)).await??;
    let mut lines = head.lines();
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, asked_for) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
    let name = asked_for.strip_prefix(path).filter(|_| ["GET", "HEAD"].contains(&method));
    let Some(name) = name else {
        return Ok(player
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await?);
    };
    let range = lines.filter_map(|line| line.split_once(':')).find(|(name, _)| name.eq_ignore_ascii_case("range"));
    let range = range.map(|(_, range)| range.trim().to_owned());
    let mut waited = Duration::ZERO;
    let line = loop {
        if let Some(line) = line() {
            break line;
        }
        ensure!(waited < PATIENCE, "The party cannot be reached.");
        waited += Duration::from_millis(200);
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let (mut send, mut recv) = line.open_bi().await?;
    wire::write(&mut send, &Ask { name: name.to_owned(), range }).await?;
    send.finish()?;
    let reply: Reply = wire::read(&mut recv).await?;
    let mut head = format!("HTTP/1.1 {} Shared\r\nAccept-Ranges: bytes\r\nConnection: close\r\n", reply.status);
    let kind = reply.kind.filter(|kind| is_plain(kind));
    let range = reply.range.filter(|range| is_plain(range));
    let length = reply.length.map(|length| length.to_string());
    for (name, value) in [("Content-Type", kind), ("Content-Range", range), ("Content-Length", length)] {
        if let Some(value) = value {
            head += &format!("{name}: {value}\r\n");
        }
    }
    player.write_all(format!("{head}\r\n").as_bytes()).await?;
    if method == "GET" {
        tokio::io::copy(&mut recv, &mut player).await?;
    }
    Ok(player.shutdown().await?)
}

async fn read_head(player: &mut TcpStream) -> Result<String> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        ensure!(head.len() < LONGEST_HEAD, "The player asked for too much.");
        head.push(player.read_u8().await?);
    }
    Ok(String::from_utf8(head)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_lent_can_be_asked_for() {
        let folder = std::env::temp_dir().join(format!("komado-share-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let library = Library::new(Core::open(folder.join("data"), folder.join("cache")).unwrap());
        let list = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"video-00000.key\"\nvideo-00001.ts\n../secret.txt\n";
        std::fs::write(folder.join("video.m3u8"), list).unwrap();
        std::fs::write(folder.join("video-00001.ts"), b"0123456789").unwrap();
        let url = Url::from_file_path(folder.join("video.m3u8")).unwrap();
        let name = library.add(Place::find(url.as_str()).unwrap(), &Arc::default());
        let read = |name: &str, range: Option<&str>| {
            let (reply, mut body) = library.answer(Ask { name: name.into(), range: range.map(str::to_owned) }).unwrap();
            let mut bytes = Vec::new();
            body.read_to_end(&mut bytes).unwrap();
            (reply.status, String::from_utf8(bytes).unwrap())
        };
        let (status, list) = read(&name, Some("bytes=0-"));
        assert_eq!(status, 200);
        assert_eq!(list, "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"2.key\"\n3.ts\n../secret.txt\n");
        assert_eq!(read("3.ts", None), (200, "0123456789".into()));
        assert_eq!(read("3.ts", Some("bytes=4-6")), (206, "456".into()));
        assert_eq!(read("3.ts", Some("bytes=8-")), (206, "89".into()));
        assert_eq!(read("3.ts", Some("bytes=10-")).0, 416);
        assert_eq!(read("../secret.txt", None).0, 404);
        library.clear();
        assert_eq!(read("3.ts", None).0, 404);
        assert!(Place::find("secret.txt").is_err() && Place::find("javascript:alert(1)").is_err());

        let web = Place::find("https://example.org/a/list.m3u8?x=1").unwrap();
        assert_eq!(web.beside("../b.ts?t=2").unwrap().key(), "https://example.org/b.ts?t=2");
        assert!(web.beside("data:text/plain;base64,AA").is_none() && web.beside("file:///etc/passwd").is_none());
        std::fs::remove_dir_all(folder).ok();
    }
}
