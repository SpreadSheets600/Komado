//! What every screen shares: storage, network, the extension host.

use crate::{
    ahead::Ahead,
    anilist,
    art::Origin,
    downloads::{self, Queue},
    host::Host,
    model::{Block, Entry, Work},
    store::Store,
    trackers,
    video::Found,
};
use anyhow::Result;
use gpui::{App, Global};
use std::{ops::Deref, path::PathBuf, sync::Arc, time::Duration};

#[derive(Clone)]
pub struct Core(Arc<Inner>);

pub struct Inner {
    pub store: Store,
    pub host: Host,
    pub http: ureq::Agent,
    /// Where AniList answers. `KOMADO_ANILIST` puts tests/site/anilist.py in its place.
    pub anilist: String,
    pub queue: Queue,
    /// The next chapter's pages or text, and the next episode's videos.
    pub pages: Ahead<Vec<Origin>>,
    pub texts: Ahead<Vec<Block>>,
    pub videos: Ahead<Found>,
    pub data: PathBuf,
    pub art: PathBuf,
}

impl Global for Core {}

impl Deref for Core {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl Core {
    pub fn open(data: PathBuf, cache: PathBuf) -> Result<Self> {
        let art = cache.join("art");
        std::fs::create_dir_all(&data)?;
        std::fs::create_dir_all(&art)?;
        let http = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .timeout_connect(Some(Duration::from_secs(12)))
            // A page of covers is many small files from one place. Connecting takes longer than they do.
            .max_idle_connections(32)
            .max_idle_connections_per_host(16)
            .user_agent(concat!("Komado/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Ok(Self(Arc::new(Inner {
            store: Store::open(&data.join("komado.db"))?,
            host: Host::new(data.join("host")),
            http,
            anilist: std::env::var("KOMADO_ANILIST").unwrap_or_else(|_| anilist::API.into()),
            queue: Queue::default(),
            pages: Ahead::default(),
            texts: Ahead::default(),
            videos: Ahead::default(),
            data,
            art,
        })))
    }

    #[cfg(test)]
    pub fn answered_at(&mut self, anilist: &str) {
        Arc::get_mut(&mut self.0).expect("nobody else has it yet").anilist = anilist.into();
    }

    pub fn get(cx: &App) -> Self {
        cx.global::<Self>().clone()
    }

    /// What follows once an episode or chapter was finished and left.
    pub fn finished(&self, work: &Work, entries: &Arc<Vec<Entry>>, ix: usize) {
        downloads::finished(self.clone(), work.clone(), entries.clone(), ix);
        trackers::reached(self, work, [&entries[ix]]);
    }
}

impl Inner {
    /// Downloads into memory. Blocks.
    pub fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        let ask = || self.http.get(url).call()?.body_mut().with_config().limit(limit).read_to_vec();
        for wait in [500, 1500] {
            match ask() {
                Err(error) if may_pass(&error) => std::thread::sleep(Duration::from_millis(wait)),
                body => return Ok(body?),
            }
        }
        Ok(ask()?)
    }

    /// The language sources are shown in, as a code such as "en".
    pub fn language(&self) -> String {
        self.store.setting("language").unwrap_or_else(|| "en".into())
    }

    pub fn flag(&self, key: &str) -> bool {
        self.store.setting(key).as_deref() == Some("1")
    }
}

/// Whether the same question may get an answer in a moment.
fn may_pass(error: &ureq::Error) -> bool {
    match error {
        ureq::Error::StatusCode(code) => *code == 429 || *code >= 500,
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::Core;
    use std::io::{Read, Write};

    #[test]
    fn a_dropped_connection_is_not_the_end() {
        let site = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", site.local_addr().unwrap());
        let answers = std::thread::spawn(move || {
            for answer in [
                "",
                "HTTP/1.1 503 Busy\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi",
            ] {
                let (mut one, _) = site.accept().unwrap();
                let _ = one.read(&mut [0; 1024]).unwrap();
                one.write_all(answer.as_bytes()).unwrap();
            }
        });
        let folder = std::env::temp_dir().join(format!("komado-core-{}", std::process::id()));
        let core = Core::open(folder.join("data"), folder.join("cache")).unwrap();
        assert_eq!(core.get(&address, 9).unwrap(), b"hi");
        answers.join().unwrap();
        drop(core);
        std::fs::remove_dir_all(folder).ok();
    }
}
