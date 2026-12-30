use crate::{
    library::downloads::{self, Queue},
    library::model::{Block, Entry, Work},
    library::store::Store,
    lists::anilist,
    lists::trackers,
    look::art::Origin,
    sources::ahead::Ahead,
    sources::host::Host,
    watch::video::Found,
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
    pub anilist: String,
    pub queue: Queue,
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

    pub fn finished(&self, work: &Work, entries: &Arc<Vec<Entry>>, ix: usize) {
        downloads::finished(self.clone(), work.clone(), entries.clone(), ix);
        trackers::reached(self, work, [&entries[ix]]);
    }
}

impl Inner {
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

    pub fn language(&self) -> String {
        self.store.setting("language").unwrap_or_else(|| "en".into())
    }

    pub fn flag(&self, key: &str) -> bool {
        self.store.setting(key).as_deref() == Some("1")
    }
}

fn may_pass(error: &ureq::Error) -> bool {
    match error {
        ureq::Error::StatusCode(code) => *code == 429 || *code >= 500,
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => true,
        _ => false,
    }
}
