use super::*;

impl Store {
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
}
