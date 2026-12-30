mod downloads;
mod history;
mod kept;
mod lists;
mod settings;
mod sources;
mod tracks;

use history::{bookmarks_in, marks_in, save_bookmark, save_mark};

use crate::library::backup::{Kept, Row};
use crate::library::downloads::{Download, State};
use crate::library::local::LOCAL;
use crate::library::model::{Entry, Kind, Link, Progress, Work};
use crate::lists::trackers::{Service, Track};
use crate::read::marks::Mark;
use crate::sources::extensions::{Installed, Repo};
use anyhow::{Context as _, Result};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Mutex, MutexGuard, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Store {
    main: Mutex<Connection>,
    reader: Option<Mutex<Connection>>,
    settings: RwLock<HashMap<String, String>>,
    guests: Mutex<HashMap<String, Installed>>,
    hidden: Mutex<HashSet<(String, String)>>,
}

const TAKEN_BACK: [&str; 4] = ["progress", "work_categories", "bookmarks", "marks"];

pub struct Before {
    keys: Vec<String>,
    works: Vec<(String, Option<i64>, i64)>,
    lists: Vec<(i64, String)>,
    rows: Vec<(&'static str, Vec<Vec<Value>>)>,
}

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
    CREATE TABLE IF NOT EXISTS bookmarks (
        work TEXT NOT NULL REFERENCES works(key) ON DELETE CASCADE,
        entry TEXT NOT NULL,
        label TEXT NOT NULL,
        page INTEGER NOT NULL,
        note TEXT NOT NULL,
        at INTEGER NOT NULL,
        PRIMARY KEY (work, entry, page)
    );
    CREATE TABLE IF NOT EXISTS marks (
        work TEXT NOT NULL REFERENCES works(key) ON DELETE CASCADE,
        entry TEXT NOT NULL,
        label TEXT NOT NULL,
        block INTEGER NOT NULL,
        start INTEGER NOT NULL,
        words TEXT NOT NULL,
        color INTEGER NOT NULL,
        note TEXT NOT NULL,
        at INTEGER NOT NULL,
        PRIMARY KEY (work, entry, block, start)
    );
    CREATE TABLE IF NOT EXISTS links (
        work TEXT NOT NULL,
        pkg TEXT NOT NULL,
        source TEXT NOT NULL,
        body TEXT NOT NULL,
        PRIMARY KEY (work, pkg, source)
    );
    CREATE TABLE IF NOT EXISTS entries (
        work TEXT NOT NULL REFERENCES works(key) ON DELETE CASCADE,
        key TEXT NOT NULL,
        body TEXT NOT NULL,
        found_at INTEGER NOT NULL
    );
    DROP INDEX IF EXISTS entries_work;
    CREATE INDEX IF NOT EXISTS entries_of ON entries(work, key, found_at);
    CREATE INDEX IF NOT EXISTS entries_found ON entries(found_at DESC) WHERE found_at > 0;
    CREATE TABLE IF NOT EXISTS categories (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
    CREATE TABLE IF NOT EXISTS work_categories (
        work TEXT NOT NULL REFERENCES works(key) ON DELETE CASCADE,
        category INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
        PRIMARY KEY (work, category)
    );
    CREATE TABLE IF NOT EXISTS downloads (
        work TEXT NOT NULL REFERENCES works(key) ON DELETE CASCADE,
        key TEXT NOT NULL,
        entry TEXT NOT NULL,
        link TEXT NOT NULL,
        folder TEXT NOT NULL,
        state TEXT NOT NULL DEFAULT 'waiting',
        error TEXT,
        done INTEGER NOT NULL DEFAULT 0,
        total INTEGER NOT NULL DEFAULT 0,
        bytes INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (work, key)
    );
    CREATE TABLE IF NOT EXISTS tracks (
        work TEXT NOT NULL REFERENCES works(key) ON DELETE CASCADE,
        service TEXT NOT NULL,
        id TEXT NOT NULL DEFAULT '',
        title TEXT NOT NULL DEFAULT '',
        mark TEXT,
        off INTEGER NOT NULL DEFAULT 0,
        waiting INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (work, service)
    );
    CREATE TABLE IF NOT EXISTS repos (url TEXT PRIMARY KEY, body TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS extensions (pkg TEXT PRIMARY KEY, body TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS cache (key TEXT PRIMARY KEY, body TEXT NOT NULL, at INTEGER NOT NULL);
";

#[derive(Clone, Debug)]
pub struct Saved {
    pub work: Work,
    pub opened: i64,
    pub found: i64,
    pub total: usize,
    pub done: usize,
    pub kept: usize,
    pub trouble: Option<String>,
    pub categories: Vec<i64>,
}

impl Saved {
    pub fn left(&self) -> usize {
        self.total.saturating_sub(self.done)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub title: String,
    pub cover: String,
    pub blurb: String,
    pub color: String,
    pub note: String,
}

impl Own {
    pub fn over(self, mut work: Work) -> Work {
        if !self.title.is_empty() && self.title != work.title {
            let before = std::mem::replace(&mut work.title, self.title);
            if !before.is_empty() && !work.aliases.contains(&before) {
                work.aliases.insert(0, before);
            }
        }
        if !self.cover.is_empty() {
            work.cover = Some(self.cover);
            work.color = None;
        }
        if !self.blurb.is_empty() {
            work.blurb = Some(self.blurb);
        }
        if !self.color.is_empty() {
            work.color = Some(self.color);
        }
        work
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub entry: String,
    pub label: String,
    pub page: usize,
    pub note: String,
    pub at: i64,
}

#[derive(Clone, Debug)]
pub struct Found {
    pub work: Work,
    pub entry: Entry,
    pub at: i64,
    pub done: bool,
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Anime => "anime",
        Kind::Manga => "manga",
        Kind::Novel => "novel",
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let store = Self::with(Connection::open(path)?)?;
        Ok(Self { reader: Some(Mutex::new(Connection::open(path)?)), ..store })
    }

    fn with(connection: Connection) -> Result<Self> {
        connection.execute_batch(SCHEMA)?;
        for (table, known) in [("works", "saved_at"), ("progress", "max(updated_at, 1)")] {
            let sql = "SELECT count(*) FROM pragma_table_info(?1) WHERE name = 'changed_at'";
            if connection.query_row(sql, [table], |row| row.get::<_, i64>(0))? == 0 {
                connection.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN changed_at INTEGER NOT NULL DEFAULT 0;
                     UPDATE {table} SET changed_at = coalesce({known}, 0);"
                ))?;
            }
        }
        let settings = connection
            .prepare("SELECT key, value FROM settings")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(Self {
            main: Mutex::new(connection),
            reader: None,
            settings: RwLock::new(settings),
            guests: Mutex::default(),
            hidden: Mutex::default(),
        })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.main.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn reader(&self) -> MutexGuard<'_, Connection> {
        self.reader.as_ref().unwrap_or(&self.main).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn bodies<T: DeserializeOwned>(&self, sql: &str) -> Result<Vec<T>> {
        let db = self.db();
        let mut statement = db.prepare(sql)?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows.iter().filter_map(|body| serde_json::from_str(body).ok()).collect())
    }

    pub fn save_work(&self, work: &Work) -> Result<()> {
        let work = &self.renamed(work.clone());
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

    pub fn own(&self, key: &str) -> Own {
        self.setting(&format!("own:{key}")).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn set_own(&self, key: &str, own: &Own) -> Result<()> {
        self.set_setting(&format!("own:{key}"), &serde_json::to_string(own)?)
    }

    pub fn renamed(&self, work: Work) -> Work {
        self.own(&work.key).over(work)
    }

    pub fn join(&self, from: &Work, to: &Work) -> Result<()> {
        let to = Work { link: to.link.clone().or(from.link.clone()), ..to.clone() };
        self.set_in_library(&to, true)?;
        let mut db = self.db();
        let change = db.transaction()?;
        change.execute(
            "INSERT INTO progress (work, entry, label, position, total, done, updated_at, changed_at)
             SELECT ?2, entry, label, position, total, done, updated_at, ?3 FROM progress WHERE work = ?1
             ON CONFLICT(work, entry) DO UPDATE SET
                position = iif(excluded.updated_at > updated_at, excluded.position, position),
                total = iif(excluded.updated_at > updated_at, excluded.total, total),
                done = max(done, excluded.done), updated_at = max(updated_at, excluded.updated_at),
                changed_at = excluded.changed_at",
            params![from.key, to.key, now()],
        )?;
        for table in ["bookmarks", "marks", "links", "work_categories", "downloads", "tracks"] {
            let sql = format!("UPDATE OR IGNORE {table} SET work = ?2 WHERE work = ?1");
            change.execute(&sql, params![from.key, to.key])?;
        }
        change.execute("UPDATE works SET saved_at = NULL, changed_at = ?2 WHERE key = ?1", params![from.key, now()])?;
        Ok(change.commit()?)
    }

    pub fn in_library(&self, key: &str) -> Result<bool> {
        let saved: Option<Option<i64>> =
            self.db().query_row("SELECT saved_at FROM works WHERE key = ?1", [key], |r| r.get(0)).optional()?;
        Ok(saved.flatten().is_some())
    }

    pub fn set_in_library(&self, work: &Work, saved: bool) -> Result<()> {
        self.save_work(work)?;
        self.db().execute(
            "UPDATE works SET saved_at = ?2, changed_at = ?3 WHERE key = ?1",
            params![work.key, saved.then(now), now()],
        )?;
        Ok(())
    }

    pub fn before(&self, works: &[String]) -> Result<Before> {
        let lists = self.categories()?;
        let db = self.db();
        let keys = serde_json::to_string(works)?;
        let here = "IN (SELECT value FROM json_each(?1))";
        let mut rows = Vec::new();
        for table in TAKEN_BACK {
            let mut statement = db.prepare(&format!("SELECT * FROM {table} WHERE work {here}"))?;
            let wide = statement.column_count();
            let all = statement.query_map([&keys], |row| (0..wide).map(|ix| row.get(ix)).collect())?;
            rows.push((table, all.collect::<Result<_, _>>()?));
        }
        let mut statement = db.prepare(&format!("SELECT key, saved_at, changed_at FROM works WHERE key {here}"))?;
        let saved = statement.query_map([&keys], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(Before { keys: works.to_owned(), works: saved.collect::<Result<_, _>>()?, lists, rows })
    }

    pub fn put_back(&self, before: &Before) -> Result<()> {
        let mut db = self.db();
        let change = db.transaction()?;
        for (id, name) in &before.lists {
            change.execute("INSERT OR IGNORE INTO categories (id, name) VALUES (?1, ?2)", params![id, name])?;
        }
        for table in TAKEN_BACK {
            let mut statement = change.prepare(&format!("DELETE FROM {table} WHERE work = ?1"))?;
            for key in &before.keys {
                statement.execute([key])?;
            }
        }
        for (key, saved, changed) in &before.works {
            change.execute(
                "UPDATE works SET saved_at = ?2, changed_at = ?4
                 WHERE key = ?1 AND (saved_at IS NOT ?2 OR changed_at != ?3)",
                params![key, saved, changed, now()],
            )?;
        }
        for (table, rows) in &before.rows {
            for row in rows {
                let places = vec!["?"; row.len()].join(", ");
                let sql = format!("INSERT OR IGNORE INTO {table} VALUES ({places})");
                change.prepare_cached(&sql)?.execute(params_from_iter(row))?;
            }
        }
        Ok(change.commit()?)
    }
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

    fn mark(entry: &str) -> Mark {
        let words = "She left.".to_owned();
        let label = entry.to_owned();
        Mark { entry: entry.into(), label, block: 3, start: 9, words, color: 2, note: "Why?".into(), at: 7 }
    }

    fn page(entry: &str) -> Bookmark {
        Bookmark { entry: entry.into(), label: entry.into(), page: 4, note: String::new(), at: 5 }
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

    #[test]
    fn the_last_change_counts() {
        let store = Store::with(Connection::open_in_memory().unwrap()).unwrap();
        store.set_in_library(&work("a"), true).unwrap();
        store.set_progress(&work("a"), &at("n1", 20., true)).unwrap();
        let mark = mark("n1");
        store.set_mark(&work("a"), &mark).unwrap();
        store.set_bookmark(&work("a"), &page("n1")).unwrap();
        let mut kept = store.kept().unwrap().remove(0);
        let (saved, then) = (kept.saved_at, kept.changed_at);
        kept.saved_at = None;
        kept.progress[0].done = false;
        store.merge(&[kept.clone()]).unwrap();
        assert!(store.in_library("a").unwrap() && store.progress("a").unwrap()["n1"].done, "no later than this one");
        kept.changed_at += 1;
        kept.progress[0].changed_at += 1;
        kept.lists = vec!["Later".into()];
        store.merge(&[kept.clone()]).unwrap();
        assert!(!store.in_library("a").unwrap() && !store.progress("a").unwrap()["n1"].done);
        assert_eq!(store.kept().unwrap(), [kept.clone()]);
        store.remove_mark("a", &mark).unwrap();
        store.remove_bookmark("a", &page("n1")).unwrap();
        store.merge(&[kept.clone()]).unwrap();
        assert_eq!((store.marks("a").unwrap(), store.bookmarks("a").unwrap()), (vec![mark], vec![page("n1")]));
        store.merge(&[Kept { saved_at: saved, changed_at: then, ..kept }]).unwrap();
        assert!(!store.in_library("a").unwrap());
    }

    #[test]
    fn undo_puts_everything_back() {
        let store = Store::with(Connection::open_in_memory().unwrap()).unwrap();
        let (a, b) = (work("a"), work("b"));
        store.set_in_library(&a, true).unwrap();
        for work in [&a, &b] {
            store.set_progress(work, &at("n1", 7., false)).unwrap();
        }
        let list = store.add_category("Friday").unwrap();
        store.set_category("a", list, true).unwrap();
        store.set_mark(&a, &mark("n1")).unwrap();
        store.set_bookmark(&a, &page("n1")).unwrap();
        let (then, before) = (store.kept().unwrap(), store.before(&["a".into()]).unwrap());
        store.set_in_library(&a, false).unwrap();
        store.set_progress(&a, &at("n1", 20., true)).unwrap();
        store.set_progress(&a, &at("n2", 1., false)).unwrap();
        store.set_progress(&b, &at("n2", 1., false)).unwrap();
        store.remove_category(list).unwrap();
        store.remove_mark("a", &mark("n1")).unwrap();
        store.remove_bookmark("a", &page("n1")).unwrap();
        store.put_back(&before).unwrap();
        let of = |all: Vec<Kept>| {
            let kept = all.into_iter().find(|kept| kept.work.key == "a").unwrap();
            Kept { changed_at: 0, ..kept }
        };
        assert_eq!(of(store.kept().unwrap()), of(then));
        assert_eq!(store.progress("b").unwrap().len(), 2, "other titles are left alone");
    }

    #[test]
    fn sites_hear_of_everything_once() {
        let store = Store::with(Connection::open_in_memory().unwrap()).unwrap();
        let (a, service) = (work("a"), Service::Kitsu);
        store.await_track(&a, service, 4).unwrap();
        store.await_track(&a, service, 3).unwrap();
        assert_eq!(store.awaiting().unwrap()[0].2, 4);
        let track = Track { service, id: "7".into(), title: "A".into(), mark: None, off: false };
        store.save_track(&a, &track).unwrap();
        store.await_track(&a, service, 5).unwrap();
        store.heard("a", service, 4).unwrap();
        assert_eq!(store.awaiting().unwrap().len(), 1, "5 was finished meanwhile");
        store.heard("a", service, 5).unwrap();
        assert!(store.awaiting().unwrap().is_empty());
        assert_eq!(store.tracks("a").unwrap()[0].id, "7");
        store.save_track(&a, &Track { off: true, ..track }).unwrap();
        store.await_track(&a, service, 6).unwrap();
        assert!(store.awaiting().unwrap().is_empty(), "not while it is off");
    }

    #[test]
    fn two_of_one_title_become_one() {
        let store = Store::with(Connection::open_in_memory().unwrap()).unwrap();
        let (from, to) = (work("src:a"), work("al:1"));
        store.set_in_library(&from, true).unwrap();
        for (work, progress) in [
            (&from, at("n1", 20., true)),
            (&from, at("n2", 7., false)),
            (&to, at("n1", 3., false)),
            (&to, at("n3", 5., false)),
        ] {
            store.set_progress(work, &progress).unwrap();
        }
        let list = store.add_category("Friday").unwrap();
        store.set_category("src:a", list, true).unwrap();
        store.set_mark(&from, &mark("n2")).unwrap();
        store.join(&from, &to).unwrap();
        let progress = store.progress("al:1").unwrap();
        assert!(progress["n1"].done);
        assert_eq!((progress["n2"].position, progress["n3"].position), (7., 5.));
        let library = store.library().unwrap();
        assert_eq!((library.len(), library[0].work.key.as_str()), (1, "al:1"));
        assert_eq!(library[0].categories, [list]);
        assert_eq!(store.marks("al:1").unwrap(), [mark("n2")]);
    }
}
