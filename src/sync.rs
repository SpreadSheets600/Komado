//! Keeps the library alike on several devices, through one file in a place they all reach.

use crate::backup::{Backup, Kept, pack, unpack};
use crate::core::Core;
use crate::store::now;
use anyhow::{Context as _, Result, bail, ensure};
use std::{path::Path, sync::Mutex, time::Duration};
use ureq::http::{Request, Response};
use url::{Host, Url};

const FILE: &str = "komado-sync.json.gz";
const MOST: u64 = 64 << 20;

/// Where the file is.
pub enum Place {
    Folder(String),
    Web { url: String, user: String, password: String },
}

pub fn place(core: &Core) -> Option<Place> {
    let setting = |key: &str| core.store.setting(key).filter(|text| !text.is_empty());
    if let Some(folder) = setting("sync.folder") {
        return Some(Place::Folder(folder));
    }
    let url = setting("sync.url")?;
    let [user, password] = ["sync.user", "sync.password"].map(|key| setting(key).unwrap_or_default());
    Some(Place::Web { url, user, password })
}

/// Uses a place from now on, or none.
pub fn set_place(core: &Core, place: Option<Place>) -> Result<()> {
    let (folder, url, user, password) = match place {
        None => Default::default(),
        Some(Place::Folder(folder)) => (folder, String::new(), String::new(), String::new()),
        Some(Place::Web { url, user, password }) => (String::new(), checked(&url)?, user, password),
    };
    for (key, value) in [("sync.folder", folder), ("sync.url", url), ("sync.user", user), ("sync.password", password)] {
        core.store.set_setting(key, &value)?;
    }
    core.store.set_setting("sync.at", "")?;
    core.store.set_setting("sync.error", "")
}

/// A folder's address, if a password can be sent there.
fn checked(address: &str) -> Result<String> {
    let mut url = Url::parse(address.trim()).context("That is not an address.")?;
    let at_home = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_private() || ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".local") || name.ends_with(".lan"),
        None => false,
    };
    ensure!(
        url.scheme() == "https" || url.scheme() == "http" && at_home,
        "The address has to start with https://, unless it is in your own network."
    );
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path()));
    }
    Ok(url.into())
}

/// Takes what is new there, and leaves what is new here. Blocks.
pub fn sync(core: &Core) -> Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _held = ONE_AT_A_TIME.lock().unwrap();
    let Some(place) = place(core) else { return Ok(()) };
    let done = exchange(core, &place);
    core.store.set_setting("sync.error", &done.as_ref().err().map(ToString::to_string).unwrap_or_default())?;
    if done.is_ok() {
        core.store.set_setting("sync.at", &now().to_string())?;
    }
    done
}

fn exchange(core: &Core, place: &Place) -> Result<()> {
    // Another device may write between reading and writing.
    for _ in 0..4 {
        let there = read(core, place)?;
        let theirs = there.as_ref().map(|(file, _)| unpack(file)).transpose()?.unwrap_or_default().works;
        core.store.merge(&theirs)?;
        let ours = core.store.kept()?;
        if there.is_some() && alike(&ours, &theirs) {
            return Ok(());
        }
        let file = pack(&Backup { komado: 1, at: now(), works: ours, ..Backup::default() })?;
        if write(core, place, &file, there.map(|(_, version)| version))? {
            return Ok(());
        }
    }
    bail!("Other devices keep changing the file. Komado tries again later.")
}

/// Whether nothing would be news to the other. What titles look like is each device's own.
fn alike(ours: &[Kept], theirs: &[Kept]) -> bool {
    ours.len() == theirs.len()
        && ours.iter().zip(theirs).all(|(a, b)| {
            (&a.work.key, a.saved_at, a.changed_at, &a.lists) == (&b.work.key, b.saved_at, b.changed_at, &b.lists)
                && a.progress == b.progress
        })
}

/// The file, and which version of it this is.
fn read(core: &Core, place: &Place) -> Result<Option<(Vec<u8>, String)>> {
    let Place::Web { url, .. } = place else {
        let Place::Folder(folder) = place else { unreachable!() };
        return match std::fs::read(Path::new(folder).join(FILE)) {
            Ok(file) => Ok(Some((file, String::new()))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                ensure!(Path::new(folder).is_dir(), "The folder {folder} is not there.");
                Ok(None)
            }
            Err(error) => Err(error.into()),
        };
    };
    let mut answer = send(core, place, "GET", &format!("{url}{FILE}"), None, Vec::new())?;
    match answer.status().as_u16() {
        200 => {
            let version = answer.headers().get("etag").and_then(|tag| tag.to_str().ok()).unwrap_or_default().to_owned();
            Ok(Some((answer.body_mut().with_config().limit(MOST).read_to_vec()?, version)))
        }
        404 | 409 => Ok(None),
        status => Err(refused(status)),
    }
}

/// False when the file changed since it was read.
fn write(core: &Core, place: &Place, file: &[u8], version: Option<String>) -> Result<bool> {
    let Place::Web { url, .. } = place else {
        let Place::Folder(folder) = place else { unreachable!() };
        let folder = Path::new(folder);
        // Whole or not at all, for the program that copies it elsewhere.
        let part = folder.join(format!("{FILE}.part"));
        std::fs::write(&part, file)?;
        std::fs::rename(part, folder.join(FILE))?;
        return Ok(true);
    };
    let condition = match &version {
        None => Some(("If-None-Match", "*")),
        // Weak ones cannot be compared, and some servers have none.
        Some(tag) if tag.is_empty() || tag.starts_with("W/") => None,
        Some(tag) => Some(("If-Match", tag.as_str())),
    };
    let put = || {
        Ok::<_, anyhow::Error>(
            send(core, place, "PUT", &format!("{url}{FILE}"), condition, file.to_vec())?.status().as_u16(),
        )
    };
    let mut status = put()?;
    if matches!(status, 404 | 409) {
        send(core, place, "MKCOL", url, None, Vec::new())?;
        status = put()?;
    }
    match status {
        200..=299 => Ok(true),
        412 => Ok(false),
        status => Err(refused(status)),
    }
}

fn send(
    core: &Core,
    place: &Place,
    method: &str,
    url: &str,
    condition: Option<(&str, &str)>,
    body: Vec<u8>,
) -> Result<Response<ureq::Body>> {
    use base64::{Engine as _, prelude::BASE64_STANDARD};
    let Place::Web { user, password, .. } = place else { bail!("A folder has no address.") };
    let mut request = Request::builder().method(method).uri(url);
    if !user.is_empty() {
        let who = BASE64_STANDARD.encode(format!("{user}:{password}"));
        request = request.header("Authorization", format!("Basic {who}"));
    }
    if let Some((name, value)) = condition {
        request = request.header(name, value);
    }
    let answer = if method == "PUT" {
        let request = request.header("Content-Type", "application/gzip").body(body)?;
        core.http.run(core.http.configure_request(request).http_status_as_error(false).build())
    } else {
        let request = request.body(())?;
        // Folders are made with a method only WebDAV has.
        let config = core.http.configure_request(request).http_status_as_error(false).allow_non_standard_methods(true);
        core.http.run(config.build())
    };
    answer.context("The server did not answer. Check the address and your connection.")
}

fn refused(status: u16) -> anyhow::Error {
    match status {
        401 | 403 => anyhow::anyhow!("The server did not accept that name and password."),
        _ => anyhow::anyhow!("The server answered with error {status}."),
    }
}

/// Syncs now, and every few minutes for as long as the app is open.
pub fn start(core: Core) {
    std::thread::spawn(move || {
        loop {
            if let Err(error) = sync(&core) {
                log::warn!("syncing: {error:#}");
            }
            std::thread::sleep(Duration::from_secs(300));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Progress, Work};
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };

    #[test]
    fn passwords_only_go_where_it_is_safe() {
        assert_eq!(checked("https://dav.test/me").unwrap(), "https://dav.test/me/");
        assert!(checked("http://192.168.1.4:8080/").is_ok());
        assert!(checked("http://nas.local/dav").is_ok());
        assert!(checked("http://dav.test/").is_err());
        assert!(checked("file:///etc").is_err());
    }

    /// A WebDAV folder that has to be made first, and a file with a version.
    fn server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/dav/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut made, mut file, mut version) = (false, Vec::new(), 0);
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    if stream.read_line(&mut head).unwrap() == 0 {
                        break;
                    }
                }
                let head = head.to_lowercase();
                let header = |name: &str| {
                    head.lines().find_map(|line| line.strip_prefix(&format!("{name}: "))).unwrap_or_default().to_owned()
                };
                let mut body = vec![0; header("content-length").parse().unwrap_or(0)];
                stream.read_exact(&mut body).unwrap();
                let own = format!("\"{version}\"");
                let stale = !header("if-match").is_empty() && header("if-match") != own
                    || header("if-none-match") == "*" && version > 0;
                let (status, answer) = match head.split(' ').next().unwrap() {
                    _ if header("authorization") != "basic bwu6c2vjcmv0" => (401, Vec::new()),
                    "mkcol" => {
                        made = true;
                        (201, Vec::new())
                    }
                    "get" if version > 0 => (200, file.clone()),
                    "put" if !made => (409, Vec::new()),
                    "put" if stale => (412, Vec::new()),
                    "put" => {
                        (file, version) = (body, version + 1);
                        (201, Vec::new())
                    }
                    _ => (404, Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {status} X\r\nETag: \"{version}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    answer.len()
                );
                stream.get_mut().write_all(&[head.into_bytes(), answer].concat()).unwrap();
            }
        });
        url
    }

    #[test]
    fn two_devices_become_alike() {
        let dir = std::env::temp_dir().join(format!("komado-sync-{}", std::process::id()));
        let device = |name: &str| Core::open(dir.join(name), dir.join(name).join("cache")).unwrap();
        let (phone, desk) = (device("phone"), device("desk"));
        let url = server();
        for core in [&phone, &desk] {
            let place = Place::Web { url: url.clone(), user: "me".into(), password: "secret".into() };
            set_place(core, Some(place)).unwrap();
        }
        let work = |key: &str| -> Work {
            serde_json::from_value(serde_json::json!({ "key": key, "kind": "MANGA", "title": key })).unwrap()
        };
        phone.store.set_in_library(&work("a"), true).unwrap();
        let done = Progress { entry: "n1".into(), label: "Chapter 1".into(), done: true, ..Progress::default() };
        phone.store.set_progress(&work("a"), &done).unwrap();
        desk.store.set_in_library(&work("b"), true).unwrap();
        sync(&phone).unwrap();
        sync(&desk).unwrap();
        sync(&phone).unwrap();
        for core in [&phone, &desk] {
            assert_eq!(core.store.library().unwrap().len(), 2);
            assert!(core.store.progress("a").unwrap()["n1"].done);
        }
        // The newest change counts, and times are kept in seconds.
        std::thread::sleep(Duration::from_millis(1100));
        desk.store.set_in_library(&work("a"), false).unwrap();
        sync(&desk).unwrap();
        sync(&phone).unwrap();
        assert_eq!(phone.store.library().unwrap().len(), 1, "removed there, removed here");
        assert!(phone.store.setting("sync.error").unwrap().is_empty());
        set_place(&phone, Some(Place::Web { url, user: "me".into(), password: "wrong".into() })).unwrap();
        assert!(sync(&phone).unwrap_err().to_string().contains("password"));
        std::fs::remove_dir_all(dir).ok();
    }
}
