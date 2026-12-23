//! What Komado remembers, in one SQLite file.

use crate::extensions::{Installed, Repo};
use crate::model::{Kind, Link, Progress, Work};
use anyhow::{Context as _, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Store(Mutex<Connection>);

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

const SCHEMA: &str = "
    PRAGMA journal_mode = WAL;
    PRAGMA synchronous = NORMAL;
    PRAGMA foreign_keys = ON;
    CREATE TABLE IF NOT EXISTS works (
        key TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        body TEXT NOT NULL,
        saved_at INTEGER
    );
    CREATE TABLE IF NOT EXISTS progress (
        work TEXT NOT NULL REFERENCES works(key) ON DELETE CASCADE,
        entry TEXT NOT NULL,
        label TEXT NOT NULL,
        position REAL NOT NULL,
        total REAL NOT NULL,
        done INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        PRIMARY KEY (work, entry)
    );
    CREATE INDEX IF NOT EXISTS progress_recent ON progress(updated_at DESC);
    CREATE TABLE IF NOT EXISTS links (
        work TEXT NOT NULL,
        pkg TEXT NOT NULL,
        source TEXT NOT NULL,
        body TEXT NOT NULL,
        PRIMARY KEY (work, pkg, source)
    );
    CREATE TABLE IF NOT EXISTS repos (url TEXT PRIMARY KEY, body TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS extensions (pkg TEXT PRIMARY KEY, body TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS cache (key TEXT PRIMARY KEY, body TEXT NOT NULL, at INTEGER NOT NULL);
";

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Anime => "anime",
        Kind::Manga => "manga",
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::with(Connection::open(path)?)
    }

    fn with(connection: Connection) -> Result<Self> {
        connection.execute_batch(SCHEMA)?;
        Ok(Self(Mutex::new(connection)))
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn bodies<T: DeserializeOwned>(&self, sql: &str) -> Result<Vec<T>> {
        let db = self.db();
        let mut statement = db.prepare(sql)?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows.iter().filter_map(|body| serde_json::from_str(body).ok()).collect())
    }

    // Library and progress

    /// Remembers a title's details without changing whether it is in the library.
    pub fn save_work(&self, work: &Work) -> Result<()> {
        self.db().execute(
            "INSERT INTO works (key, kind, body) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET body = excluded.body",
            params![work.key, kind_name(work.kind), serde_json::to_string(work)?],
        )?;
        Ok(())
    }

    pub fn work(&self, key: &str) -> Result<Option<Work>> {
        let body: Option<String> =
            self.db().query_row("SELECT body FROM works WHERE key = ?1", [key], |r| r.get(0)).optional()?;
        Ok(body.and_then(|body| serde_json::from_str(&body).ok()))
    }

    pub fn in_library(&self, key: &str) -> Result<bool> {
        let saved: Option<Option<i64>> =
            self.db().query_row("SELECT saved_at FROM works WHERE key = ?1", [key], |r| r.get(0)).optional()?;
        Ok(saved.flatten().is_some())
    }

    pub fn set_in_library(&self, work: &Work, saved: bool) -> Result<()> {
        self.save_work(work)?;
        self.db().execute("UPDATE works SET saved_at = ?2 WHERE key = ?1", params![work.key, saved.then(now)])?;
        Ok(())
    }

    pub fn library(&self) -> Result<Vec<Work>> {
        self.bodies("SELECT body FROM works WHERE saved_at IS NOT NULL ORDER BY saved_at DESC")
    }

    pub fn set_progress(&self, work: &Work, progress: &Progress) -> Result<()> {
        self.save_work(work)?;
        self.db().execute(
            // Going back to an earlier page does not make a finished chapter unread.
            "INSERT INTO progress (work, entry, label, position, total, done, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(work, entry) DO UPDATE SET label = excluded.label, position = excluded.position,
                total = excluded.total, done = max(done, excluded.done), updated_at = excluded.updated_at",
            params![work.key, progress.entry, progress.label, progress.position, progress.total, progress.done, now()],
        )?;
        Ok(())
    }

    pub fn progress(&self, work: &str) -> Result<HashMap<String, Progress>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT entry, label, position, total, done FROM progress WHERE work = ?1")?;
        let rows = statement.query_map([work], progress_row)?;
        rows.map(|row| row.map(|p| (p.entry.clone(), p)).map_err(Into::into)).collect()
    }

    /// The titles last watched or read, newest first, each with its latest entry.
    pub fn recent(&self, limit: usize) -> Result<Vec<(Work, Progress)>> {
        let db = self.db();
        // With a bare max(), SQLite takes the other columns from the row that has it.
        let mut statement = db.prepare(
            "SELECT p.entry, p.label, p.position, p.total, p.done, w.body, max(p.updated_at) AS at
             FROM progress p JOIN works w ON w.key = p.work GROUP BY p.work ORDER BY at DESC LIMIT ?1",
        )?;
        let rows = statement.query_map([limit as i64], |row| Ok((row.get::<_, String>(5)?, progress_row(row)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (body, progress) = row?;
            if let Ok(work) = serde_json::from_str(&body) {
                out.push((work, progress));
            }
        }
        Ok(out)
    }

    /// Remembers that a title is in a source.
    pub fn save_link(&self, work: &str, link: &Link) -> Result<()> {
        self.db().execute(
            "INSERT INTO links (work, pkg, source, body) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(work, pkg, source) DO UPDATE SET body = excluded.body",
            params![work, link.pkg, link.source, serde_json::to_string(link)?],
        )?;
        Ok(())
    }

    /// Every installed source a title is known to be in, the one it uses first.
    pub fn links(&self, work: &Work) -> Result<Vec<Link>> {
        let bodies: Vec<String> = {
            let db = self.db();
            let mut statement = db.prepare("SELECT body FROM links WHERE work = ?1 ORDER BY rowid")?;
            statement.query_map([&work.key], |row| row.get(0))?.collect::<Result<_, _>>()?
        };
        let mut links: Vec<Link> = work.link.iter().cloned().collect();
        for link in bodies.iter().filter_map(|body| serde_json::from_str::<Link>(body).ok()) {
            if links.iter().all(|known| !known.same_source(&link)) {
                links.push(link);
            }
        }
        let installed = self.extensions()?;
        links.retain(|link| installed.iter().any(|extension| extension.package.pkg == link.pkg));
        Ok(links)
    }

    // Extensions

    pub fn repos(&self) -> Result<Vec<Repo>> {
        self.bodies("SELECT body FROM repos ORDER BY rowid")
    }

    pub fn save_repo(&self, repo: &Repo) -> Result<()> {
        self.db().execute(
            "INSERT INTO repos (url, body) VALUES (?1, ?2) ON CONFLICT(url) DO UPDATE SET body = excluded.body",
            params![repo.url, serde_json::to_string(repo)?],
        )?;
        Ok(())
    }

    pub fn remove_repo(&self, url: &str) -> Result<()> {
        self.db().execute("DELETE FROM repos WHERE url = ?1", [url])?;
        Ok(())
    }

    pub fn extensions(&self) -> Result<Vec<Installed>> {
        self.bodies("SELECT body FROM extensions ORDER BY pkg")
    }

    pub fn extension(&self, pkg: &str) -> Result<Installed> {
        let found = self.extensions()?.into_iter().find(|e| e.package.pkg == pkg);
        found.with_context(|| format!("The extension {pkg} is not installed."))
    }

    pub fn save_extension(&self, extension: &Installed) -> Result<()> {
        self.db().execute(
            "INSERT INTO extensions (pkg, body) VALUES (?1, ?2) ON CONFLICT(pkg) DO UPDATE SET body = excluded.body",
            params![extension.package.pkg, serde_json::to_string(extension)?],
        )?;
        Ok(())
    }

    pub fn remove_extension(&self, pkg: &str) -> Result<()> {
        self.db().execute("DELETE FROM extensions WHERE pkg = ?1", [pkg])?;
        Ok(())
    }

    // Settings and cached answers

    pub fn setting(&self, key: &str) -> Option<String> {
        self.db().query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional().ok()?
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// A cached answer and its age in seconds.
    pub fn cached<T: DeserializeOwned>(&self, key: &str) -> Option<(T, i64)> {
        let (body, at): (String, i64) = self
            .db()
            .query_row("SELECT body, at FROM cache WHERE key = ?1", [key], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .ok()??;
        Some((serde_json::from_str(&body).ok()?, now() - at))
    }

    pub fn cache<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let db = self.db();
        db.execute("DELETE FROM cache WHERE at < ?1", [now() - 30 * 86_400])?;
        db.execute(
            "INSERT INTO cache (key, body, at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET body = excluded.body, at = excluded.at",
            params![key, serde_json::to_string(value)?, now()],
        )?;
        Ok(())
    }
}

fn progress_row(row: &rusqlite::Row) -> rusqlite::Result<Progress> {
    Ok(Progress {
        entry: row.get("entry")?,
        label: row.get("label")?,
        position: row.get("position")?,
        total: row.get("total")?,
        done: row.get("done")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(key: &str) -> Work {
        serde_json::from_value(serde_json::json!({ "key": key, "kind": "MANGA", "title": key })).unwrap()
    }

    fn at(entry: &str, position: f64, done: bool) -> Progress {
        Progress { entry: entry.into(), label: entry.into(), position, total: 20., done }
    }

    #[test]
    fn remembers_every_source_of_a_title() {
        let store = Store::with(Connection::open_in_memory().unwrap()).unwrap();
        let link = |pkg: &str, url: &str| -> Link {
            let body = serde_json::json!({ "pkg": pkg, "source": "1", "source_name": pkg, "url": url, "title": "" });
            serde_json::from_value(body).unwrap()
        };
        for pkg in ["a", "b"] {
            let package = serde_json::json!({
                "pkg": pkg, "name": pkg, "version": "1", "code": 1, "lang": "en", "adult": false, "apk": "",
                "icon": "", "kind": "MANGA"
            });
            let extension = serde_json::json!({ "package": package, "path": "", "sources": [] });
            store.save_extension(&serde_json::from_value(extension).unwrap()).unwrap();
        }
        for link in [link("a", "/old"), link("gone", "/"), link("b", "/b"), link("a", "/a")] {
            store.save_link("x", &link).unwrap();
        }
        let urls = |work: &Work| store.links(work).unwrap().into_iter().map(|link| link.url).collect::<Vec<_>>();
        assert_eq!(urls(&work("x")), ["/a", "/b"]);
        assert_eq!(urls(&Work { link: Some(link("b", "/b")), ..work("x") }), ["/b", "/a"], "the one in use is first");
        assert!(urls(&work("y")).is_empty());
    }

    #[test]
    fn library_and_progress() {
        let store = Store::with(Connection::open_in_memory().unwrap()).unwrap();
        let (a, b) = (work("a"), work("b"));
        store.set_progress(&a, &at("n1", 20., true)).unwrap();
        store.set_progress(&a, &at("n1", 3., false)).unwrap();
        let progress = store.progress("a").unwrap();
        assert!(progress["n1"].done, "re-reading keeps it finished");
        assert_eq!(progress["n1"].position, 3.);

        assert!(store.library().unwrap().is_empty(), "reading alone does not add to the library");
        store.set_in_library(&b, true).unwrap();
        store.save_work(&b).unwrap();
        assert!(store.in_library("b").unwrap(), "saving details keeps it in the library");
        store.set_in_library(&b, false).unwrap();
        assert!(!store.in_library("b").unwrap());

        let recent = store.recent(10).unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].0.key, "a");
    }
}
