use super::*;

impl Store {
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
}
