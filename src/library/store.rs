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

    pub fn works_in(&self, list: i64) -> Result<Vec<String>> {
        self.keys("SELECT work FROM work_categories WHERE category = ?1", [list])
    }

    pub fn opened(&self) -> Result<Vec<String>> {
        self.keys("SELECT DISTINCT work FROM progress WHERE updated_at > 0", [])
    }

    fn keys(&self, sql: &str, values: impl rusqlite::Params) -> Result<Vec<String>> {
        let db = self.db();
        let mut statement = db.prepare(sql)?;
        Ok(statement.query_map(values, |row| row.get(0))?.collect::<Result<_, _>>()?)
    }

    pub fn saved_keys(&self) -> Result<Vec<String>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT key FROM works WHERE saved_at IS NOT NULL")?;
        Ok(statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?)
    }

    pub fn library(&self) -> Result<Vec<Saved>> {
        let db = self.reader();
        let mut statement = db.prepare(
            "SELECT w.body,
                (SELECT max(updated_at) FROM progress p WHERE p.work = w.key),
                (SELECT max(found_at) FROM entries e WHERE e.work = w.key),
                (SELECT count(DISTINCT key) FROM entries e WHERE e.work = w.key),
                (SELECT count(*) FROM progress p WHERE p.work = w.key AND p.done
                    AND EXISTS (SELECT 1 FROM entries e WHERE e.work = p.work AND e.key = p.entry)),
                (SELECT group_concat(category) FROM work_categories c WHERE c.work = w.key),
                (SELECT count(*) FROM downloads d WHERE d.work = w.key AND d.state = 'done'),
                (SELECT value FROM settings s WHERE s.key = 'trouble:' || w.key AND s.value != '')
             FROM works w WHERE w.saved_at IS NOT NULL ORDER BY w.saved_at DESC, w.rowid DESC",
        )?;
        let mut rows = statement.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let Ok(work) = serde_json::from_str(&row.get::<_, String>(0)?) else { continue };
            let categories: Option<String> = row.get(5)?;
            out.push(Saved {
                work,
                opened: row.get::<_, Option<i64>>(1)?.unwrap_or(0),
                found: row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                total: row.get::<_, i64>(3)? as usize,
                done: row.get::<_, i64>(4)? as usize,
                kept: row.get::<_, i64>(6)? as usize,
                trouble: row.get(7)?,
                categories: categories.iter().flat_map(|ids| ids.split(',')).flat_map(str::parse).collect(),
            });
        }
        Ok(out)
    }

    pub fn categories(&self) -> Result<Vec<(i64, String)>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT id, name FROM categories ORDER BY id")?;
        let mut lists: Vec<(i64, String)> =
            statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
        drop(statement);
        drop(db);
        let front = self.lists_with("lists.front");
        lists.sort_by_key(|(id, _)| std::cmp::Reverse(front.iter().position(|other| other == id)));
        Ok(lists)
    }

    pub fn lists_with(&self, setting: &str) -> Vec<i64> {
        self.setting(setting).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn set_list_with(&self, setting: &str, list: i64, on: bool) -> Result<()> {
        let mut lists = self.lists_with(setting);
        lists.retain(|other| *other != list);
        if on {
            lists.push(list);
        }
        self.set_setting(setting, &serde_json::to_string(&lists)?)
    }

    pub fn add_category(&self, name: &str) -> Result<i64> {
        let db = self.db();
        db.execute("INSERT OR IGNORE INTO categories (name) VALUES (?1)", [name])?;
        Ok(db.query_row("SELECT id FROM categories WHERE name = ?1", [name], |row| row.get(0))?)
    }

    pub fn rename_category(&self, id: i64, name: &str) -> Result<()> {
        self.db().execute("UPDATE OR IGNORE categories SET name = ?2 WHERE id = ?1", params![id, name])?;
        self.touch_category(id)
    }

    pub fn remove_category(&self, id: i64) -> Result<()> {
        self.touch_category(id)?;
        self.db().execute("DELETE FROM categories WHERE id = ?1", [id])?;
        Ok(())
    }

    fn touch_category(&self, id: i64) -> Result<()> {
        self.db().execute(
            "UPDATE works SET changed_at = ?2 WHERE key IN (SELECT work FROM work_categories WHERE category = ?1)",
            params![id, now()],
        )?;
        Ok(())
    }

    pub fn categories_of(&self, work: &str) -> Result<Vec<i64>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT category FROM work_categories WHERE work = ?1")?;
        Ok(statement.query_map([work], |row| row.get(0))?.collect::<Result<_, _>>()?)
    }

    pub fn set_category(&self, work: &str, category: i64, on: bool) -> Result<()> {
        let sql = if on {
            "INSERT OR IGNORE INTO work_categories (work, category) VALUES (?1, ?2)"
        } else {
            "DELETE FROM work_categories WHERE work = ?1 AND category = ?2"
        };
        let db = self.db();
        db.execute(sql, params![work, category])?;
        db.execute("UPDATE works SET changed_at = ?2 WHERE key = ?1", params![work, now()])?;
        Ok(())
    }

    pub fn save_entries(&self, work: &str, entries: &[Entry]) -> Result<Vec<Entry>> {
        let mut db = self.db();
        let change = db.transaction()?;
        let known: HashMap<String, i64> = {
            let mut statement = change.prepare("SELECT key, found_at FROM entries WHERE work = ?1")?;
            statement.query_map([work], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?
        };
        let same_list = entries.iter().any(|entry| known.contains_key(&entry.key()));
        change.execute("DELETE FROM entries WHERE work = ?1", [work])?;
        let mut new: Vec<Entry> = Vec::new();
        {
            let mut insert =
                change.prepare("INSERT INTO entries (work, key, body, found_at) VALUES (?1, ?2, ?3, ?4)")?;
            for entry in entries {
                let key = entry.key();
                let found = match known.get(&key) {
                    Some(at) => *at,
                    None if same_list => {
                        if new.iter().all(|other| other.key() != key) {
                            new.push(entry.clone());
                        }
                        now()
                    }
                    None => 0,
                };
                insert.execute(params![work, key, serde_json::to_string(entry)?, found])?;
            }
        }
        change.commit()?;
        Ok(new)
    }

    pub fn entries(&self, work: &str) -> Result<Vec<Entry>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT body FROM entries WHERE work = ?1 ORDER BY rowid")?;
        let rows = statement.query_map([work], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows.iter().filter_map(|body| serde_json::from_str(body).ok()).collect())
    }

    pub fn found(&self, limit: usize) -> Result<Vec<Found>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT w.body, e.body, e.found_at, coalesce(p.done, 0) FROM entries e
             JOIN works w ON w.key = e.work LEFT JOIN progress p ON p.work = e.work AND p.entry = e.key
             WHERE e.found_at > 0 AND w.saved_at IS NOT NULL
             GROUP BY e.work, e.key ORDER BY e.found_at DESC, e.rowid LIMIT ?1",
        )?;
        let rows = statement.query_map([limit as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get(2)?, row.get(3)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (work, entry, at, done) = row?;
            if let (Ok(work), Ok(entry)) = (serde_json::from_str(&work), serde_json::from_str(&entry)) {
                out.push(Found { work, entry, at, done });
            }
        }
        Ok(out)
    }

    pub fn set_done(&self, work: &Work, entries: &[&Entry], done: bool) -> Result<()> {
        self.save_work(work)?;
        let mut db = self.db();
        let change = db.transaction()?;
        for entry in entries {
            change.execute(
                "INSERT INTO progress (work, entry, label, position, total, done, updated_at, changed_at)
                 VALUES (?1, ?2, ?3, 0, 0, ?4, 0, ?5)
                 ON CONFLICT(work, entry) DO UPDATE SET done = excluded.done, position = 0,
                     changed_at = excluded.changed_at",
                params![work.key, entry.key(), entry.label(work.kind), done, now()],
            )?;
        }
        Ok(change.commit()?)
    }

    pub fn history(&self, limit: usize) -> Result<Vec<(Work, Progress, i64)>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT p.entry, p.label, p.position, p.total, p.done, w.body, p.updated_at
             FROM progress p JOIN works w ON w.key = p.work
             WHERE p.updated_at > 0 ORDER BY p.updated_at DESC LIMIT ?1",
        )?;
        let rows = statement
            .query_map([limit as i64], |row| Ok((row.get::<_, String>(5)?, progress_row(row)?, row.get(6)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (body, progress, at) = row?;
            if let Ok(work) = serde_json::from_str(&body) {
                out.push((work, progress, at));
            }
        }
        Ok(out)
    }

    pub fn forget(&self, work: Option<&str>, entry: Option<&str>) -> Result<()> {
        self.db().execute(
            "UPDATE progress SET updated_at = 0, changed_at = ?3
             WHERE updated_at > 0 AND (?1 IS NULL OR work = ?1) AND (?2 IS NULL OR entry = ?2)",
            params![work, entry, now()],
        )?;
        Ok(())
    }

    pub fn set_progress(&self, work: &Work, progress: &Progress) -> Result<()> {
        if self.setting("incognito").as_deref() == Some("1") {
            return Ok(());
        }
        self.save_work(work)?;
        self.db().execute(
            "INSERT INTO progress (work, entry, label, position, total, done, updated_at, changed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT(work, entry) DO UPDATE SET label = excluded.label, position = excluded.position,
                total = excluded.total, done = max(done, excluded.done), updated_at = excluded.updated_at,
                changed_at = excluded.changed_at",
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

    pub fn bookmarks(&self, work: &str) -> Result<Vec<Bookmark>> {
        bookmarks_in(&self.db(), work)
    }

    pub fn set_bookmark(&self, work: &Work, mark: &Bookmark) -> Result<()> {
        self.save_work(work)?;
        save_bookmark(&self.db(), &work.key, mark)
    }

    pub fn remove_bookmark(&self, work: &str, mark: &Bookmark) -> Result<()> {
        let sql = "DELETE FROM bookmarks WHERE work = ?1 AND entry = ?2 AND page = ?3";
        self.db().execute(sql, params![work, mark.entry, mark.page as i64])?;
        Ok(())
    }

    pub fn marks(&self, work: &str) -> Result<Vec<Mark>> {
        marks_in(&self.db(), work)
    }

    pub fn set_mark(&self, work: &Work, mark: &Mark) -> Result<()> {
        self.save_work(work)?;
        save_mark(&self.db(), &work.key, mark)
    }

    pub fn remove_mark(&self, work: &str, mark: &Mark) -> Result<()> {
        let sql = "DELETE FROM marks WHERE work = ?1 AND entry = ?2 AND block = ?3 AND start = ?4";
        self.db().execute(sql, params![work, mark.entry, mark.block as i64, mark.start as i64])?;
        Ok(())
    }

    pub fn recent(&self, limit: usize) -> Result<Vec<(Work, Progress)>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT p.entry, p.label, p.position, p.total, p.done, w.body
             FROM (SELECT work, max(updated_at) AS at FROM progress WHERE updated_at > 0
                   GROUP BY work ORDER BY at DESC LIMIT ?1) last
             JOIN progress p ON p.work = last.work AND p.updated_at = last.at JOIN works w ON w.key = p.work
             GROUP BY p.work ORDER BY last.at DESC",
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

    pub fn save_link(&self, work: &str, link: &Link) -> Result<()> {
        self.db().execute(
            "INSERT INTO links (work, pkg, source, body) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(work, pkg, source) DO UPDATE SET body = excluded.body",
            params![work, link.pkg, link.source, serde_json::to_string(link)?],
        )?;
        Ok(())
    }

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
        links.retain(|link| link.pkg == LOCAL || installed.iter().any(|ext| ext.package.pkg == link.pkg));
        Ok(links)
    }

    pub fn stays(&self, work: &Work) -> bool {
        self.setting(&format!("title.source:{}", work.key)).as_deref() == Some("1")
    }

    pub fn tries(&self, work: &Work) -> Result<Vec<Link>> {
        let mut links = self.links(work)?;
        if self.stays(work) && links.first() == work.link.as_ref() {
            links.truncate(1);
        }
        Ok(links)
    }

    fn hidden(&self) -> MutexGuard<'_, HashSet<(String, String)>> {
        self.hidden.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn hide_download(&self, work: &str, key: &str) {
        self.hidden().insert((work.to_owned(), key.to_owned()));
    }

    pub fn show_downloads(&self, work: &str, keys: &[String]) {
        self.hidden().retain(|(own, key)| own != work || !keys.contains(key));
    }

    pub fn is_hidden(&self, work: &str, key: &str) -> bool {
        self.hidden().contains(&(work.to_owned(), key.to_owned()))
    }

    pub fn add_download(&self, work: &Work, link: &Link, entry: &Entry, folder: &str) -> Result<()> {
        self.show_downloads(&work.key, &[entry.key()]);
        self.db().execute(
            "INSERT INTO downloads (work, key, entry, link, folder) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(work, key) DO UPDATE SET state = 'waiting', error = NULL WHERE state = 'failed'",
            params![work.key, entry.key(), serde_json::to_string(entry)?, serde_json::to_string(link)?, folder],
        )?;
        Ok(())
    }

    fn downloads_where(&self, filter: &str, values: impl rusqlite::Params) -> Result<Vec<Download>> {
        let db = self.db();
        let mut statement = db.prepare(&format!(
            "SELECT w.body, d.entry, d.link, d.folder, d.state, d.error, d.done, d.total, d.bytes
             FROM downloads d JOIN works w ON w.key = d.work WHERE {filter} ORDER BY d.rowid"
        ))?;
        let mut rows = statement.query(values)?;
        let hidden = self.hidden().clone();
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let text = |ix| row.get::<_, String>(ix);
            let download = Download {
                work: serde_json::from_str(&text(0)?)?,
                entry: serde_json::from_str(&text(1)?)?,
                link: serde_json::from_str(&text(2)?)?,
                folder: text(3)?,
                state: match text(4)?.as_str() {
                    "done" => State::Done,
                    "failed" => State::Failed,
                    _ => State::Waiting,
                },
                error: row.get(5)?,
                done: row.get::<_, i64>(6)? as u64,
                total: row.get::<_, i64>(7)? as u64,
                bytes: row.get::<_, i64>(8)? as u64,
            };
            if hidden.is_empty() || !hidden.contains(&(download.work.key.clone(), download.entry.key())) {
                out.push(download);
            }
        }
        Ok(out)
    }

    pub fn downloads(&self) -> Result<Vec<Download>> {
        self.downloads_where("1", [])
    }

    pub fn downloads_of(&self, work: &str) -> Result<Vec<Download>> {
        self.downloads_where("d.work = ?1", [work])
    }

    pub fn download(&self, work: &str, key: &str) -> Result<Option<Download>> {
        Ok(self.downloads_where("d.work = ?1 AND d.key = ?2", [work, key])?.pop())
    }

    pub fn next_download(&self) -> Result<Option<Download>> {
        let first = "d.rowid = (SELECT min(rowid) FROM downloads WHERE state = 'waiting')";
        Ok(self.downloads_where(first, [])?.pop())
    }

    pub fn set_download(&self, work: &str, key: &str, state: State, error: Option<&str>) -> Result<()> {
        let state = match state {
            State::Waiting => "waiting",
            State::Done => "done",
            State::Failed => "failed",
        };
        self.db().execute(
            "UPDATE downloads SET state = ?3, error = ?4 WHERE work = ?1 AND key = ?2",
            params![work, key, state, error],
        )?;
        Ok(())
    }

    pub fn count_download(&self, work: &str, key: &str, done: u64, total: u64, bytes: u64) -> Result<()> {
        self.db().execute(
            "UPDATE downloads SET done = ?3, total = ?4, bytes = ?5 WHERE work = ?1 AND key = ?2",
            params![work, key, done as i64, total as i64, bytes as i64],
        )?;
        Ok(())
    }

    pub fn remove_download(&self, work: &str, key: &str) -> Result<()> {
        self.db().execute("DELETE FROM downloads WHERE work = ?1 AND key = ?2", [work, key])?;
        Ok(())
    }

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
        let sql = "SELECT body FROM extensions WHERE pkg = ?1";
        let body: Option<String> = self.db().query_row(sql, [pkg], |row| row.get(0)).optional()?;
        let found = body
            .and_then(|body| serde_json::from_str(&body).ok())
            .or_else(|| self.guests.lock().unwrap().get(pkg).cloned());
        found.with_context(|| format!("The extension {pkg} is not installed."))
    }

    pub fn set_guest(&self, pkg: &str, extension: Option<Installed>) {
        let mut guests = self.guests.lock().unwrap();
        match extension {
            Some(extension) => guests.insert(pkg.to_owned(), extension),
            None => guests.remove(pkg),
        };
    }

    pub fn save_extension(&self, extension: &Installed) -> Result<()> {
        self.db().execute(
            "INSERT INTO extensions (pkg, body) VALUES (?1, ?2) ON CONFLICT(pkg) DO UPDATE SET body = excluded.body",
            params![extension.package.pkg, serde_json::to_string(extension)?],
        )?;
        self.adopt(extension)
    }

    pub fn remove_extension(&self, pkg: &str) -> Result<()> {
        self.db().execute("DELETE FROM extensions WHERE pkg = ?1", [pkg])?;
        Ok(())
    }

    pub fn tracks(&self, work: &str) -> Result<Vec<Track>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT service, id, title, mark, off FROM tracks WHERE work = ?1")?;
        let mut rows = statement.query([work])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let Some(service) = Service::named(&row.get::<_, String>(0)?) else { continue };
            let mark: Option<String> = row.get(3)?;
            out.push(Track {
                service,
                id: row.get(1)?,
                title: row.get(2)?,
                mark: mark.and_then(|mark| serde_json::from_str(&mark).ok()),
                off: row.get(4)?,
            });
        }
        Ok(out)
    }

    pub fn work_tracked(&self, service: Service, id: &str) -> Result<Option<Work>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT w.body FROM tracks t JOIN works w ON w.key = t.work WHERE t.service = ?1 AND t.id = ?2
             ORDER BY w.saved_at IS NULL LIMIT 1",
        )?;
        let mut rows = statement.query([service.name(), id])?;
        let body: Option<String> = rows.next()?.map(|row| row.get(0)).transpose()?;
        Ok(body.and_then(|body| serde_json::from_str(&body).ok()))
    }

    pub fn save_track(&self, work: &Work, track: &Track) -> Result<()> {
        if self.work(&work.key)?.is_none() {
            self.save_work(work)?;
        }
        let mark = track.mark.as_ref().map(serde_json::to_string).transpose()?;
        self.db().execute(
            "INSERT INTO tracks (work, service, id, title, mark, off) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(work, service) DO UPDATE SET id = excluded.id, title = excluded.title,
                 mark = excluded.mark, off = excluded.off",
            params![work.key, track.service.name(), track.id, track.title, mark, track.off],
        )?;
        Ok(())
    }

    pub fn marked(&self, service: Service) -> Result<Vec<(Work, Track)>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT w.body, t.id, t.title, t.mark FROM tracks t JOIN works w ON w.key = t.work
             WHERE t.service = ?1 AND t.mark IS NOT NULL AND NOT t.off",
        )?;
        let mut rows = statement.query([service.name()])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let (body, mark): (String, String) = (row.get(0)?, row.get(3)?);
            if let (Ok(work), Ok(mark)) = (serde_json::from_str(&body), serde_json::from_str(&mark)) {
                out.push((work, Track { service, id: row.get(1)?, title: row.get(2)?, mark: Some(mark), off: false }));
            }
        }
        Ok(out)
    }

    pub fn forget_marks(&self, service: Service) -> Result<()> {
        self.db().execute("UPDATE tracks SET mark = NULL WHERE service = ?1", [service.name()])?;
        Ok(())
    }

    pub fn await_track(&self, work: &Work, service: Service, number: u32) -> Result<()> {
        if self.work(&work.key)?.is_none() {
            self.save_work(work)?;
        }
        self.db().execute(
            "INSERT INTO tracks (work, service, waiting) VALUES (?1, ?2, ?3)
             ON CONFLICT(work, service) DO UPDATE SET waiting = max(waiting, excluded.waiting) WHERE NOT off",
            params![work.key, service.name(), number],
        )?;
        Ok(())
    }

    pub fn awaiting(&self) -> Result<Vec<(Work, Service, u32)>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT w.body, t.service, t.waiting FROM tracks t JOIN works w ON w.key = t.work
             WHERE t.waiting > 0 AND NOT t.off",
        )?;
        let mut rows = statement.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let (body, service): (String, String) = (row.get(0)?, row.get(1)?);
            if let (Ok(work), Some(service)) = (serde_json::from_str(&body), Service::named(&service)) {
                out.push((work, service, row.get(2)?));
            }
        }
        Ok(out)
    }

    pub fn heard(&self, work: &str, service: Service, number: u32) -> Result<()> {
        self.db().execute(
            "UPDATE tracks SET waiting = 0 WHERE work = ?1 AND service = ?2 AND waiting <= ?3",
            params![work, service.name(), number],
        )?;
        Ok(())
    }

    pub fn kept(&self) -> Result<Vec<Kept>> {
        let db = self.db();
        let mut works = db.prepare(
            "SELECT key, body, saved_at, changed_at FROM works w
             WHERE changed_at > 0 OR EXISTS (SELECT 1 FROM progress p WHERE p.work = w.key)
                OR EXISTS (SELECT 1 FROM bookmarks b WHERE b.work = w.key)
                OR EXISTS (SELECT 1 FROM marks m WHERE m.work = w.key) ORDER BY key",
        )?;
        let mut lists = db.prepare(
            "SELECT c.name FROM work_categories w JOIN categories c ON c.id = w.category WHERE w.work = ?1 ORDER BY c.name",
        )?;
        let mut progress = db.prepare(
            "SELECT entry, label, position, total, done, updated_at, changed_at FROM progress WHERE work = ?1 ORDER BY entry",
        )?;
        let mut links = db.prepare("SELECT body FROM links WHERE work = ?1 ORDER BY rowid")?;
        let mut tracks = db.prepare("SELECT service, id, title FROM tracks WHERE work = ?1 AND id != ''")?;
        let mut rows = works.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            let Ok(work) = serde_json::from_str(&row.get::<_, String>(1)?) else { continue };
            let bodies = links.query_map([&key], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            out.push(Kept {
                work,
                saved_at: row.get(2)?,
                changed_at: row.get(3)?,
                lists: lists.query_map([&key], |row| row.get(0))?.collect::<Result<_, _>>()?,
                progress: progress
                    .query_map([&key], |row| {
                        Ok(Row {
                            entry: row.get(0)?,
                            label: row.get(1)?,
                            position: row.get(2)?,
                            total: row.get(3)?,
                            done: row.get(4)?,
                            at: row.get(5)?,
                            changed_at: row.get(6)?,
                        })
                    })?
                    .collect::<Result<_, _>>()?,
                links: bodies.iter().filter_map(|body| serde_json::from_str(body).ok()).collect(),
                tracks: tracks
                    .query_map([&key], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                    .collect::<Result<_, _>>()?,
                bookmarks: bookmarks_in(&db, &key)?,
                marks: marks_in(&db, &key)?,
                entries: Vec::new(),
            });
        }
        Ok(out)
    }

    pub fn merge(&self, works: &[Kept]) -> Result<()> {
        let mut db = self.db();
        let change = db.transaction()?;
        for kept in works {
            let key = &kept.work.key;
            change.execute(
                "INSERT OR IGNORE INTO works (key, kind, body) VALUES (?1, ?2, ?3)",
                params![key, kind_name(kept.work.kind), serde_json::to_string(&kept.work)?],
            )?;
            let newer = change.execute(
                "UPDATE works SET saved_at = ?2, changed_at = ?3 WHERE key = ?1 AND changed_at < ?3",
                params![key, kept.saved_at, kept.changed_at],
            )?;
            if newer > 0 {
                change.execute("DELETE FROM work_categories WHERE work = ?1", [key])?;
                for list in &kept.lists {
                    change.execute("INSERT OR IGNORE INTO categories (name) VALUES (?1)", [list])?;
                    change.execute(
                        "INSERT OR IGNORE INTO work_categories (work, category)
                         SELECT ?1, id FROM categories WHERE name = ?2",
                        params![key, list],
                    )?;
                }
            }
            for row in &kept.progress {
                change.execute(
                    "INSERT INTO progress (work, entry, label, position, total, done, updated_at, changed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(work, entry) DO UPDATE SET label = excluded.label, position = excluded.position,
                        total = excluded.total, done = excluded.done, updated_at = excluded.updated_at,
                        changed_at = excluded.changed_at
                     WHERE excluded.changed_at > changed_at",
                    params![key, row.entry, row.label, row.position, row.total, row.done, row.at, row.changed_at],
                )?;
            }
            for link in &kept.links {
                change.execute(
                    "INSERT OR IGNORE INTO links (work, pkg, source, body) VALUES (?1, ?2, ?3, ?4)",
                    params![key, link.pkg, link.source, serde_json::to_string(link)?],
                )?;
            }
            for (service, id, title) in &kept.tracks {
                change.execute(
                    "INSERT OR IGNORE INTO tracks (work, service, id, title) VALUES (?1, ?2, ?3, ?4)",
                    params![key, service, id, title],
                )?;
            }
            for mark in &kept.bookmarks {
                save_bookmark(&change, key, mark)?;
            }
            for mark in &kept.marks {
                save_mark(&change, key, mark)?;
            }
            let known: i64 =
                change.query_row("SELECT count(*) FROM entries WHERE work = ?1", [key], |row| row.get(0))?;
            for entry in kept.entries.iter().filter(|_| known == 0) {
                change.execute(
                    "INSERT INTO entries (work, key, body, found_at) VALUES (?1, ?2, ?3, 0)",
                    params![key, entry.key(), serde_json::to_string(entry)?],
                )?;
            }
        }
        change.commit()?;
        drop(db);
        for extension in self.extensions()? {
            self.adopt(&extension)?;
        }
        Ok(())
    }

    fn adopt(&self, extension: &Installed) -> Result<()> {
        let mut db = self.db();
        let change = db.transaction()?;
        for source in &extension.sources {
            for (table, field) in [("works", "$.link.pkg"), ("links", "$.pkg")] {
                let id = field.replace("pkg", "source");
                change.execute(
                    &format!(
                        "UPDATE {table} SET body = json_set(body, '{field}', ?1)
                         WHERE json_extract(body, '{field}') = '' AND json_extract(body, '{id}') = ?2"
                    ),
                    params![extension.package.pkg, source.id],
                )?;
            }
            change.execute(
                "UPDATE OR REPLACE links SET pkg = ?1 WHERE pkg = '' AND source = ?2",
                params![extension.package.pkg, source.id],
            )?;
        }
        Ok(change.commit()?)
    }

    pub fn settings(&self) -> HashMap<String, String> {
        self.settings.read().unwrap().clone()
    }

    pub fn clock_offset(&self) -> i64 {
        let asked = "SELECT strftime('%s', 'now', 'localtime') - strftime('%s', 'now')";
        self.db().query_row(asked, [], |row| row.get(0)).unwrap_or(0)
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.settings.read().unwrap().get(key).cloned()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let db = self.db();
        db.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        self.settings.write().unwrap().insert(key.to_owned(), value.to_owned());
        Ok(())
    }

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

fn bookmarks_in(db: &Connection, work: &str) -> Result<Vec<Bookmark>> {
    let sql = "SELECT entry, label, page, note, at FROM bookmarks WHERE work = ?1 ORDER BY at DESC, rowid DESC";
    let mut statement = db.prepare_cached(sql)?;
    let rows = statement.query_map([work], |row| {
        Ok(Bookmark {
            entry: row.get(0)?,
            label: row.get(1)?,
            page: row.get::<_, i64>(2)? as usize,
            note: row.get(3)?,
            at: row.get(4)?,
        })
    })?;
    rows.map(|row| row.map_err(Into::into)).collect()
}

fn save_bookmark(db: &Connection, work: &str, mark: &Bookmark) -> Result<()> {
    db.execute(
        "INSERT INTO bookmarks (work, entry, label, page, note, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(work, entry, page) DO UPDATE SET note = excluded.note, at = excluded.at
         WHERE excluded.at >= at",
        params![work, mark.entry, mark.label, mark.page as i64, mark.note, mark.at],
    )?;
    Ok(())
}

fn marks_in(db: &Connection, work: &str) -> Result<Vec<Mark>> {
    let sql = "SELECT entry, label, block, start, words, color, note, at FROM marks
               WHERE work = ?1 ORDER BY at DESC, rowid DESC";
    let mut statement = db.prepare_cached(sql)?;
    let rows = statement.query_map([work], |row| {
        Ok(Mark {
            entry: row.get(0)?,
            label: row.get(1)?,
            block: row.get::<_, i64>(2)? as usize,
            start: row.get::<_, i64>(3)? as usize,
            words: row.get(4)?,
            color: row.get(5)?,
            note: row.get(6)?,
            at: row.get(7)?,
        })
    })?;
    rows.map(|row| row.map_err(Into::into)).collect()
}

fn save_mark(db: &Connection, work: &str, mark: &Mark) -> Result<()> {
    let (block, start) = (mark.block as i64, mark.start as i64);
    db.execute(
        "INSERT INTO marks (work, entry, label, block, start, words, color, note, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(work, entry, block, start) DO UPDATE SET label = excluded.label, words = excluded.words,
            color = excluded.color, note = excluded.note, at = excluded.at WHERE excluded.at >= at",
        params![work, mark.entry, mark.label, block, start, mark.words, mark.color, mark.note, mark.at],
    )?;
    Ok(())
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
