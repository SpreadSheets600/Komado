//! What every screen shares: storage, network, the extension host.

use crate::{
    downloads::{self, Queue},
    host::Host,
    model::{Entry, Work},
    store::Store,
    trackers,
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
    pub queue: Queue,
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
            queue: Queue::default(),
            data,
            art,
        })))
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
        Ok(self.http.get(url).call()?.body_mut().with_config().limit(limit).read_to_vec()?)
    }

    /// The language sources are shown in, as a code such as "en".
    pub fn language(&self) -> String {
        self.store.setting("language").unwrap_or_else(|| "en".into())
    }

    pub fn flag(&self, key: &str) -> bool {
        self.store.setting(key).as_deref() == Some("1")
    }
}
