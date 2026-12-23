//! Extension repositories people add, the extensions installed from them, and finding a title in
//! their sources.

use crate::core::Core;
use crate::model::{Kind, Link, Work};
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use url::Url;

const MAX_INDEX: u64 = 32 << 20;
const MAX_APK: u64 = 64 << 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Repo {
    pub url: String,
    pub name: String,
    pub signer: Option<String>,
    pub packages: Vec<Package>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub pkg: String,
    pub name: String,
    pub version: String,
    pub code: i64,
    pub lang: String,
    pub adult: bool,
    pub apk: String,
    pub icon: String,
    pub kind: Kind,
    /// SHA-256 of the certificate the repository says it signs with. The host refuses others.
    pub signer: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Installed {
    pub package: Package,
    pub path: PathBuf,
    pub sources: Vec<Source>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub lang: String,
}

/// A row in a source's catalogue.
#[derive(Clone, Debug, Deserialize)]
pub struct Item {
    pub url: String,
    pub title: String,
    pub cover: Option<String>,
    #[serde(default, rename = "fetchType")]
    pub fetch_type: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Items {
    pub items: Vec<Item>,
    #[serde(default)]
    pub has_next_page: bool,
}

impl Installed {
    pub fn link(&self, source: &Source, item: &Item) -> Link {
        Link {
            pkg: self.package.pkg.clone(),
            source: source.id.clone(),
            source_name: source.name.clone(),
            url: item.url.clone(),
            title: item.title.clone(),
            seasons: item.fetch_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("seasons")),
        }
    }

    pub fn work(&self, source: &Source, item: &Item) -> Work {
        Work {
            key: format!("src:{}:{}", source.id, item.url),
            kind: self.package.kind,
            title: item.title.clone(),
            aliases: Vec::new(),
            native: None,
            cover: item.cover.clone(),
            banner: None,
            color: None,
            blurb: None,
            credit: None,
            facts: vec![source.name.clone()],
            genres: Vec::new(),
            anilist: None,
            link: Some(self.link(source, item)),
        }
    }
}

// Repositories

/// Reads a repository from the address people paste, whichever of its files that is.
pub fn fetch_repo(core: &Core, address: &str) -> Result<Repo> {
    let mut url = Url::parse(address.trim()).context("That is not a link.")?;
    ensure!(url.scheme() == "https", "Repository links have to start with https://.");
    // The same store is published as protobuf and as JSON.
    if let Some(path) = url.path().strip_suffix(".pb").map(|path| format!("{path}.json")) {
        url.set_path(&path);
    }
    let body = core.get(url.as_str(), MAX_INDEX)?;
    let index: Value = serde_json::from_slice(&body).context("That link is not an extension repository.")?;

    if let Some(meta) = index.get("meta") {
        // An older repo.json, with its list beside it.
        let list = url.join(index["index_v2"].as_str().unwrap_or("index.min.json"))?;
        if list.path().ends_with(".pb") {
            bail!("This repository uses a format Komado does not read yet. Try its index.json link.");
        }
        let list_body = core.get(list.as_str(), MAX_INDEX)?;
        return parse_index(&serde_json::from_slice(&list_body)?, Some(meta), &list, url.as_str());
    }
    if index.is_array() {
        let meta = url
            .join("repo.json")
            .ok()
            .and_then(|meta| core.get(meta.as_str(), MAX_INDEX).ok())
            .and_then(|body| serde_json::from_slice::<Value>(&body).ok());
        return parse_index(&index, meta.as_ref().map(|m| &m["meta"]), &url, url.as_str());
    }
    parse_index(&index, None, &url, url.as_str())
}

fn parse_index(index: &Value, meta: Option<&Value>, from: &Url, address: &str) -> Result<Repo> {
    let host = || from.host_str().unwrap_or("Repository").to_owned();
    let (name, signer, rows, legacy) = match index.as_array() {
        Some(rows) => {
            let meta = meta.unwrap_or(&Value::Null);
            (text(&meta["name"]), text(&meta["signingKeyFingerprint"]), rows, true)
        }
        None => {
            let rows =
                index["extensionList"]["extensions"].as_array().context("That link is not an extension repository.")?;
            (text(&index["name"]), text(&index["signingKey"]), rows, false)
        }
    };
    let signer = signer.map(|key| key.replace(':', "").to_lowercase());
    let package = |row: &Value| {
        let package = if legacy { legacy_package(row, from) } else { store_package(row, from) }?;
        Some(Package { signer: signer.clone(), ..package })
    };
    let mut packages: Vec<_> = rows.iter().filter_map(package).collect();
    packages.sort_by_key(|p| p.name.to_lowercase());
    Ok(Repo { url: address.to_owned(), name: name.unwrap_or_else(host), signer, packages })
}

fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.is_empty()).map(str::to_owned)
}

fn kind_of(pkg: &str) -> Kind {
    if pkg.contains(".animeextension.") { Kind::Anime } else { Kind::Manga }
}

/// A link from an index, only if it is one the app may download.
fn link(from: &Url, path: &str) -> Option<String> {
    from.join(path).ok().filter(|url| url.scheme() == "https").map(String::from)
}

/// Package names become file names.
fn valid_pkg(pkg: &str) -> bool {
    !pkg.is_empty() && pkg.len() < 200 && pkg.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
}

fn legacy_package(row: &Value, from: &Url) -> Option<Package> {
    let pkg = text(&row["pkg"]).filter(|pkg| valid_pkg(pkg))?;
    let name = text(&row["name"])?;
    Some(Package {
        name: name.trim_start_matches("Tachiyomi: ").trim_start_matches("Aniyomi: ").to_owned(),
        version: text(&row["version"]).unwrap_or_default(),
        code: row["code"].as_i64()?,
        lang: text(&row["lang"]).unwrap_or_else(|| "all".into()),
        adult: row["nsfw"].as_i64() == Some(1),
        apk: link(from, &format!("apk/{}", text(&row["apk"])?))?,
        icon: link(from, &format!("icon/{pkg}.png"))?,
        kind: kind_of(&pkg),
        signer: None,
        pkg,
    })
}

fn store_package(row: &Value, from: &Url) -> Option<Package> {
    let pkg = text(&row["packageName"]).filter(|pkg| valid_pkg(pkg))?;
    let code = &row["versionCode"];
    let mut langs: Vec<_> =
        row["sources"].as_array().into_iter().flatten().filter_map(|s| text(&s["language"])).collect();
    langs.dedup();
    Some(Package {
        name: text(&row["name"])?,
        version: text(&row["versionName"]).unwrap_or_default(),
        code: code.as_i64().or_else(|| code.as_str()?.parse().ok())?,
        lang: if langs.len() == 1 { langs.remove(0) } else { "all".into() },
        adult: row["contentWarning"].as_str().is_some_and(|w| w.ends_with("NSFW")) || row["contentWarning"] == 3,
        apk: link(from, row["resources"]["apkUrl"].as_str()?)?,
        icon: row["resources"]["iconUrl"].as_str().and_then(|icon| link(from, icon)).unwrap_or_default(),
        kind: kind_of(&pkg),
        signer: None,
        pkg,
    })
}

// Installing

pub async fn install(core: Core, package: Package) -> Result<Installed> {
    let path = {
        let (core, package) = (core.clone(), package.clone());
        blocking::unblock(move || -> Result<PathBuf> {
            let dir = core.data.join("extensions");
            std::fs::create_dir_all(&dir)?;
            let path = dir.join(format!("{}-{}.apk", package.pkg, package.code));
            if !path.exists() {
                let part = path.with_extension("part");
                std::fs::write(&part, core.get(&package.apk, MAX_APK)?)?;
                std::fs::rename(part, &path)?;
            }
            Ok(path)
        })
        .await?
    };
    let previous = core.store.extensions()?.into_iter().find(|e| e.package.pkg == package.pkg);
    if previous.is_some() {
        core.host.call::<Value>("unload", json!({ "pkg": package.pkg })).await.ok();
    }
    let loaded = core
        .host
        .call::<Vec<Source>>("load", json!({ "pkg": package.pkg, "apk": path, "signer": package.signer }))
        .await;
    let sources = match loaded {
        Ok(sources) => sources,
        Err(error) => {
            if previous.as_ref().is_none_or(|p| p.path != path) {
                remove_file(&path);
            }
            return Err(error);
        }
    };
    let installed = Installed { package, path, sources };
    core.store.save_extension(&installed)?;
    if let Some(previous) = previous.filter(|p| p.path != installed.path) {
        remove_file(&previous.path);
    }
    Ok(installed)
}

pub async fn uninstall(core: Core, extension: Installed) -> Result<()> {
    core.store.remove_extension(&extension.package.pkg)?;
    core.host.call::<Value>("unload", json!({ "pkg": extension.package.pkg })).await.ok();
    remove_file(&extension.path);
    Ok(())
}

/// The host makes these read-only, which Windows refuses to delete.
#[allow(clippy::permissions_set_readonly_false)]
fn remove_file(path: &std::path::Path) {
    #[cfg(windows)]
    if let Ok(metadata) = path.metadata() {
        let mut permissions = metadata.permissions();
        permissions.set_readonly(false);
        std::fs::set_permissions(path, permissions).ok();
    }
    std::fs::remove_file(path).ok();
}

// Finding a title

/// Every source of `kind` in the reader's language.
pub fn sources(core: &Core, kind: Kind) -> Vec<(Installed, Source)> {
    let wanted = core.language();
    let mut out = Vec::new();
    for extension in core.store.extensions().unwrap_or_default() {
        if extension.package.kind != kind {
            continue;
        }
        for source in extension.sources.clone() {
            let lang = source.lang.as_str();
            if lang.is_empty() || lang == "all" || lang == "multi" || lang == wanted {
                out.push((extension.clone(), source));
            }
        }
    }
    out
}

/// The best match for a title in one source, with how close it is from 0 to 1.
pub async fn find(core: &Core, work: &Work, extension: &Installed, source: &Source) -> Result<Option<(f32, Link)>> {
    let mut best: Option<(f32, Link)> = None;
    for name in std::iter::once(&work.title).chain(&work.aliases).take(3) {
        let found: Items = core.host.source(extension, &source.id, "search", json!({ "query": name })).await?;
        for item in &found.items {
            let names = std::iter::once(&work.title).chain(&work.aliases);
            let score = names.map(|name| similarity(name, &item.title)).fold(0., f32::max);
            if best.as_ref().is_none_or(|(top, _)| score > *top) {
                best = Some((score, extension.link(source, item)));
            }
        }
        if best.as_ref().is_some_and(|(score, _)| *score > 0.9) {
            break;
        }
    }
    Ok(best.filter(|(score, _)| *score >= 0.6))
}

/// How alike two titles are: shared letter pairs, ignoring case and punctuation.
fn similarity(a: &str, b: &str) -> f32 {
    let normal = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<Vec<_>>();
    let (a, b) = (normal(a), normal(b));
    if a == b {
        return if a.is_empty() { 0. } else { 1. };
    }
    if a.len() < 2 || b.len() < 2 {
        return 0.;
    }
    let mut pairs: Vec<_> = b.windows(2).collect();
    let mut shared = 0;
    for pair in a.windows(2) {
        if let Some(at) = pairs.iter().position(|p| *p == pair) {
            pairs.swap_remove(at);
            shared += 1;
        }
    }
    2. * shared as f32 / (a.len() + b.len() - 2) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_match_loosely() {
        assert_eq!(similarity("Frieren: Beyond Journey's End", "frieren - beyond journeys end"), 1.);
        assert!(similarity("Solo Leveling", "Solo Leveling (Official)") > 0.7);
        assert!(similarity("One Piece", "One Punch Man") < 0.6);
        assert_eq!(similarity("", ""), 0.);
        assert_eq!(similarity("X", "Y"), 0.);
    }

    #[test]
    fn reads_both_index_formats() {
        let from = Url::parse("https://example.org/repo/index.json").unwrap();
        let store = json!({
            "name": "Example", "signingKey": "AB:CD",
            "extensionList": { "extensions": [{
                "name": "Site", "packageName": "eu.kanade.tachiyomi.animeextension.en.site",
                "resources": { "apkUrl": "site.apk", "iconUrl": "https://example.org/i.png" },
                "versionCode": "106001", "versionName": "16.1",
                "contentWarning": "CONTENT_WARNING_NSFW", "sources": [{ "id": "9", "language": "en" }]
            }] }
        });
        let repo = parse_index(&store, None, &from, from.as_str()).unwrap();
        assert_eq!(repo.signer.as_deref(), Some("abcd"));
        let package = &repo.packages[0];
        assert_eq!((package.kind, package.code, package.lang.as_str()), (Kind::Anime, 106001, "en"));
        assert_eq!(package.apk, "https://example.org/repo/site.apk");
        assert!(package.adult);
        assert_eq!(package.signer.as_deref(), Some("abcd"));

        let row = |pkg: &str| json!({ "name": "Tachiyomi: Site", "pkg": pkg, "apk": "s.apk", "code": 3, "version": "1.4.3", "lang": "en", "nsfw": 0 });
        let legacy = json!([row("eu.kanade.tachiyomi.extension.en.site"), row("../../evil")]);
        let repo = parse_index(&legacy, None, &from, from.as_str()).unwrap();
        assert_eq!(repo.packages.len(), 1, "a package name that is a path is refused");
        assert_eq!(repo.packages[0].name, "Site");
        assert_eq!(repo.packages[0].apk, "https://example.org/repo/apk/s.apk");
        assert_eq!(repo.name, "example.org");
    }

    #[test]
    fn refuses_downloads_over_http() {
        let from = Url::parse("https://example.org/").unwrap();
        assert_eq!(link(&from, "http://example.org/a.apk"), None);
        assert_eq!(link(&from, "file:///etc/passwd"), None);
    }
}
