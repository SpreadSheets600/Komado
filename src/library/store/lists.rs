use super::*;

impl Store {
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
}
