use super::*;

impl Store {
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
}
