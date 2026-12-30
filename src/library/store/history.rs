use super::*;

impl Store {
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
}

pub(super) fn bookmarks_in(db: &Connection, work: &str) -> Result<Vec<Bookmark>> {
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

pub(super) fn save_bookmark(db: &Connection, work: &str, mark: &Bookmark) -> Result<()> {
    db.execute(
        "INSERT INTO bookmarks (work, entry, label, page, note, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(work, entry, page) DO UPDATE SET note = excluded.note, at = excluded.at
         WHERE excluded.at >= at",
        params![work, mark.entry, mark.label, mark.page as i64, mark.note, mark.at],
    )?;
    Ok(())
}

pub(super) fn marks_in(db: &Connection, work: &str) -> Result<Vec<Mark>> {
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

pub(super) fn save_mark(db: &Connection, work: &str, mark: &Mark) -> Result<()> {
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
