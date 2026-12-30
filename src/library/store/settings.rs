use super::*;

impl Store {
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
