use super::*;

impl Store {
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

    pub(super) fn adopt(&self, extension: &Installed) -> Result<()> {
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
}
