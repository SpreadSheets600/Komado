use crate::core::Core;
use crate::library::downloads::Stopped;
use crate::library::local::{self, LOCAL};
use crate::library::model::{Entry, Kind, Link, Work, number_in};
use anyhow::{Context as _, Result, bail, ensure};
use futures::future::{Either, select};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;
use url::Url;

pub const AT_ONCE: usize = if cfg!(target_os = "android") { 3 } else { 6 };
const MAX_INDEX: u64 = 32 << 20;
const MAX_FILE: u64 = 64 << 20;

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
    pub signer: Option<String>,
    #[serde(default)]
    pub script: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Installed {
    pub package: Package,
    pub path: PathBuf,
    pub sources: Vec<Source>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub supports_latest: Option<bool>,
    #[serde(default)]
    pub base_url: Option<String>,
}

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
    pub fn rank(&self, front: &[String]) -> usize {
        let own = |known: &String| *known == self.package.pkg || self.sources.iter().any(|source| source.id == *known);
        front.iter().position(own).unwrap_or(usize::MAX)
    }

    pub fn speaking(&self, wanted: &str) -> Vec<&Source> {
        let mut found: Vec<_> = self.sources.iter().filter(|source| speaks(&source.lang, wanted)).collect();
        if found.iter().any(|source| source.lang == wanted) {
            found.retain(|source| source.lang == wanted);
        }
        found
    }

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
            origin: None,
        }
    }
}

pub fn fetch_repo(core: &Core, address: &str) -> Result<Repo> {
    let mut url = Url::parse(address.trim()).context("That is not a link.")?;
    ensure!(url.scheme() == "https", "Repository links have to start with https://.");
    if let Some(path) = url.path().strip_suffix(".pb").map(|path| format!("{path}.json")) {
        url.set_path(&path);
    }
    if let Some(raw) = github_index(&url) {
        url = raw;
    }
    let mut body = core.get(url.as_str(), MAX_INDEX);
    if missing(&body)
        && let Some(path) = url.path().strip_suffix(".min.json").map(|path| format!("{path}.json"))
    {
        url.set_path(&path);
        body = core.get(url.as_str(), MAX_INDEX);
    }
    ensure!(!missing(&body), "There is nothing at that address. Look for a newer link to this repository.");
    let body = body?;
    let index: Value = serde_json::from_slice(&body).context("That link is not an extension repository.")?;

    if let Some(meta) = index.get("meta") {
        let list = url.join(index["index_v2"].as_str().unwrap_or("index.min.json"))?;
        if list.path().ends_with(".pb") {
            bail!("This repository uses a format Komado does not read yet. Try its index.json link.");
        }
        let list_body = core.get(list.as_str(), MAX_INDEX)?;
        return parse_index(&serde_json::from_slice(&list_body)?, Some(meta), &list, url.as_str());
    }
    if let Some(rows) = index.as_array() {
        let meta = url
            .join("repo.json")
            .ok()
            .and_then(|meta| core.get(meta.as_str(), MAX_INDEX).ok())
            .and_then(|body| serde_json::from_slice::<Value>(&body).ok());
        if rows.iter().any(|row| row["site"].is_string()) {
            let packages: Vec<_> = rows.iter().filter_map(|row| lnreader_package(row, &url)).collect();
            ensure!(!packages.is_empty(), "There is nothing in this repository that Komado can use.");
            let name = url.path_segments().and_then(|mut parts| parts.next()).filter(|name| !name.is_empty());
            let name = name.or(url.host_str()).unwrap_or("Repository").to_owned();
            return Ok(Repo { url: url.to_string(), name, signer: None, packages });
        }
        if rows.iter().all(|row| row["pkg"].is_null()) {
            return mangayomi_repo(core, &url, meta.as_ref());
        }
        return parse_index(&index, meta.as_ref().map(|m| &m["meta"]), &url, url.as_str());
    }
    parse_index(&index, None, &url, url.as_str())
}

fn missing(answer: &Result<Vec<u8>>) -> bool {
    let error = answer.as_ref().err().and_then(|error| error.downcast_ref());
    matches!(error, Some(ureq::Error::StatusCode(404)))
}

fn github_index(url: &Url) -> Option<Url> {
    let path = url.path().trim_matches('/');
    (url.host_str() == Some("github.com") && path.split('/').count() == 2)
        .then(|| Url::parse(&format!("https://raw.githubusercontent.com/{path}/HEAD/index.json")).ok())?
}

fn mangayomi_repo(core: &Core, url: &Url, meta: Option<&Value>) -> Result<Repo> {
    let mut packages = Vec::new();
    for file in ["index.json", "anime_index.json"] {
        let from = url.join(file)?;
        let Ok(body) = core.get(from.as_str(), MAX_INDEX) else { continue };
        let index: Value = serde_json::from_slice(&body)?;
        packages.extend(index.as_array().into_iter().flatten().filter_map(|row| mangayomi_package(row, &from)));
    }
    ensure!(!packages.is_empty(), "There is nothing in this repository that Komado can use.");
    packages.sort_by_key(|p| p.name.to_lowercase());
    let name = meta.and_then(|meta| text(&meta["name"]));
    let name = name.unwrap_or_else(|| url.host_str().unwrap_or("Repository").to_owned());
    Ok(Repo { url: url.to_string(), name, signer: None, packages })
}

fn mangayomi_package(row: &Value, from: &Url) -> Option<Package> {
    let kind = match (row["itemType"].as_i64(), row["isManga"].as_bool()) {
        (Some(0), _) | (None, Some(true)) => Kind::Manga,
        (Some(1), _) | (None, Some(false)) => Kind::Anime,
        (Some(2), _) => Kind::Novel,
        _ => return None,
    };
    if row["sourceCodeLanguage"].as_i64() != Some(1) {
        return None;
    }
    let lang = text(&row["lang"])?;
    let version = text(&row["version"])?;
    Some(Package {
        pkg: format!("mangayomi.{}.{lang}", row["id"].as_i64()?).replace('-', "_"),
        name: text(&row["name"])?,
        code: version_code(&version),
        version,
        lang,
        adult: row["isNsfw"].as_bool().unwrap_or_default(),
        apk: link(from, row["sourceCodeUrl"].as_str()?)?,
        icon: row["iconUrl"].as_str().and_then(|icon| link(from, icon)).unwrap_or_default(),
        kind,
        signer: None,
        script: Some(row.clone()),
    })
    .filter(|package| valid_pkg(&package.pkg))
}

fn version_code(version: &str) -> i64 {
    version.split('.').fold(0, |code, part| code * 1000 + part.parse::<i64>().unwrap_or(0).min(999))
}

fn lnreader_package(row: &Value, from: &Url) -> Option<Package> {
    let version = text(&row["version"])?;
    let id = text(&row["id"])?;
    let safe = |c: char| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' };
    let lang = language_code(row["lang"].as_str().unwrap_or_default());
    let mut script = row.clone();
    script["lang"] = json!(lang);
    Some(Package {
        pkg: format!("lnreader.{}", id.chars().map(safe).collect::<String>()),
        name: text(&row["name"])?,
        code: version_code(&version),
        version,
        lang: lang.into(),
        adult: false,
        apk: link(from, row["url"].as_str()?)?,
        icon: row["iconUrl"].as_str().and_then(|icon| link(from, icon)).unwrap_or_default(),
        kind: Kind::Novel,
        signer: None,
        script: Some(script),
    })
    .filter(|package| valid_pkg(&package.pkg))
}

fn language_code(name: &str) -> &'static str {
    const NAMES: [(&str, &str); 15] = [
        ("English", "en"),
        ("العربية", "ar"),
        ("中文", "zh"),
        ("Français", "fr"),
        ("Bahasa Indonesia", "id"),
        ("日本語", "ja"),
        ("조선말", "ko"),
        ("한국어", "ko"),
        ("Polski", "pl"),
        ("Português", "pt"),
        ("Русский", "ru"),
        ("Español", "es"),
        ("ไทย", "th"),
        ("Türkçe", "tr"),
        ("Українська", "uk"),
    ];
    let found = NAMES.iter().find(|(own, _)| name.contains(own)).map(|(_, code)| *code);
    found.unwrap_or(if name.contains("Việt") { "vi" } else { "all" })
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

fn link(from: &Url, path: &str) -> Option<String> {
    from.join(path).ok().filter(|url| url.scheme() == "https").map(String::from)
}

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
        script: None,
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
        script: None,
        pkg,
    })
}

struct Own {
    pkg: &'static str,
    name: &'static str,
    kind: Kind,
    site: &'static str,
    gone: &'static str,
    code: i64,
    script: &'static [u8],
}

const OWN: [Own; 3] = [
    Own {
        pkg: "komado.mangadex",
        name: "MangaDex",
        kind: Kind::Manga,
        site: "https://mangadex.org",
        gone: "own.removed",
        code: 2,
        script: include_bytes!("../../assets/sources/mangadex.js"),
    },
    Own {
        pkg: "komado.gutenberg",
        name: "Project Gutenberg",
        kind: Kind::Novel,
        site: "https://www.gutenberg.org",
        gone: "own.removed.gutenberg",
        code: 1,
        script: include_bytes!("../../assets/sources/gutenberg.js"),
    },
    Own {
        pkg: "komado.vidrift",
        name: "VidRift",
        kind: Kind::Anime,
        site: "https://vidrift.net",
        gone: "own.removed.vidrift",
        code: 2,
        script: include_bytes!("../../assets/sources/vidrift.js"),
    },
];

fn own_of(pkg: &str) -> Option<&'static Own> {
    OWN.iter().find(|own| own.pkg == pkg)
}

pub fn is_own(pkg: &str) -> bool {
    own_of(pkg).is_some()
}

pub fn own(lang: &str) -> Vec<Package> {
    let package = |(ix, own): (usize, &Own)| {
        let lang = if own.kind == Kind::Anime { "all" } else { lang };
        let item = match own.kind {
            Kind::Manga => 0,
            Kind::Anime => 1,
            Kind::Novel => 2,
        };
        let entry = json!({
            "name": own.name, "id": 7_362_001 + ix, "lang": lang, "baseUrl": own.site,
            "isManga": own.kind != Kind::Anime, "itemType": item,
        });
        Package {
            pkg: own.pkg.into(),
            name: own.name.into(),
            version: own.code.to_string(),
            code: own.code,
            lang: lang.into(),
            adult: false,
            apk: String::new(),
            icon: String::new(),
            kind: own.kind,
            signer: None,
            script: Some(entry),
        }
    };
    OWN.iter().enumerate().map(package).collect()
}

pub async fn keep_own(core: Core) -> Result<()> {
    if let Ok(old) = core.store.extension("komado.archive") {
        uninstall(core.clone(), old).await?;
    }
    let known = core.store.extensions()?;
    for package in own(&core.language()) {
        let gone = own_of(&package.pkg).is_some_and(|own| core.flag(own.gone));
        if !gone && known.iter().all(|extension| extension.package != package) {
            install(core.clone(), package).await?;
        }
    }
    Ok(())
}

pub async fn fetch(core: &Core, package: &Package, dir: PathBuf) -> Result<PathBuf> {
    let (core, package) = (core.clone(), package.clone());
    blocking::unblock(move || {
        std::fs::create_dir_all(&dir)?;
        let kind = if package.script.is_some() { "js" } else { "apk" };
        let own = own_of(&package.pkg);
        let version =
            if own.is_some() { format!("{}-{}", package.code, package.lang) } else { package.code.to_string() };
        let path = dir.join(format!("{}-{version}.{kind}", package.pkg));
        if !path.exists() {
            let mut file = match own {
                Some(own) => own.script.to_vec(),
                None => core.get(&package.apk, MAX_FILE)?,
            };
            if let Some(entry) = &package.script {
                file.splice(0..0, format!("//{entry}\n").into_bytes());
            }
            let part = path.with_extension("part");
            std::fs::write(&part, file)?;
            std::fs::rename(part, &path)?;
        }
        Ok(path)
    })
    .await
}

async fn open(core: &Core, package: &Package, path: &Path) -> Result<Vec<Source>> {
    let params = json!({ "pkg": package.pkg, "apk": path, "signer": package.signer });
    core.host.call("load", params).await
}

pub struct Guest {
    core: Core,
    pub extension: Installed,
}

impl Guest {
    pub async fn invite(core: &Core, package: &Package, path: PathBuf) -> Result<Self> {
        let extension = Installed { package: package.clone(), path, sources: Vec::new() };
        let mut guest = Self { core: core.clone(), extension };
        guest.extension.sources = open(core, package, &guest.extension.path).await?;
        core.store.set_guest(&package.pkg, Some(guest.extension.clone()));
        Ok(guest)
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        let (core, extension) = (self.core.clone(), self.extension.clone());
        core.store.set_guest(&extension.package.pkg, None);
        let leave = move || {
            let params = json!({ "pkg": extension.package.pkg });
            futures::executor::block_on(core.host.call::<Value>("unload", params)).ok();
            remove_file(&extension.path);
        };
        blocking::unblock(leave).detach();
    }
}

pub async fn install(core: Core, package: Package) -> Result<Installed> {
    let path = fetch(&core, &package, core.data.join("extensions")).await?;
    let previous = core.store.extensions()?.into_iter().find(|e| e.package.pkg == package.pkg);
    if previous.is_some() {
        core.host.call::<Value>("unload", json!({ "pkg": package.pkg })).await.ok();
    }
    let sources = match open(&core, &package, &path).await {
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
    if let Some(own) = own_of(&installed.package.pkg) {
        core.store.set_setting(own.gone, "0")?;
    }
    if let Some(previous) = previous.filter(|p| p.path != installed.path) {
        remove_file(&previous.path);
    }
    Ok(installed)
}

pub async fn uninstall(core: Core, extension: Installed) -> Result<()> {
    core.store.remove_extension(&extension.package.pkg)?;
    if let Some(own) = own_of(&extension.package.pkg) {
        core.store.set_setting(own.gone, "1")?;
    }
    core.host.call::<Value>("unload", json!({ "pkg": extension.package.pkg })).await.ok();
    remove_file(&extension.path);
    Ok(())
}

#[allow(clippy::permissions_set_readonly_false)]
fn remove_file(path: &Path) {
    #[cfg(windows)]
    if let Ok(metadata) = path.metadata() {
        let mut permissions = metadata.permissions();
        permissions.set_readonly(false);
        std::fs::set_permissions(path, permissions).ok();
    }
    std::fs::remove_file(path).ok();
}

pub fn speaks(lang: &str, wanted: &str) -> bool {
    let rest = lang.strip_prefix(wanted).or_else(|| wanted.strip_prefix(lang));
    matches!(lang, "" | "all" | "multi") || rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

pub fn sources(core: &Core, kind: impl Into<Option<Kind>>) -> Vec<(Installed, Source)> {
    let (hidden, front) = (marked(core, HIDDEN), marked(core, FRONT));
    let mut all = all_sources(core, kind);
    all.retain(|(_, source)| !hidden.contains(&source.id));
    all.sort_by_key(|(extension, _)| extension.rank(&front));
    all
}

pub fn in_order(core: &Core) -> Result<Vec<Installed>> {
    let front = marked(core, FRONT);
    let mut installed = core.store.extensions()?;
    installed.sort_by_key(|extension| extension.rank(&front));
    Ok(installed)
}

pub fn put_first(core: &Core, mut pkgs: Vec<String>) -> Result<()> {
    let rest = marked(core, FRONT).into_iter().filter(|known| !pkgs.contains(known)).collect::<Vec<_>>();
    pkgs.extend(rest);
    core.store.set_setting(FRONT, &json!(pkgs).to_string())
}

pub const HIDDEN: &str = "sources.hidden";
pub const FRONT: &str = "sources.front";

pub fn marked(core: &Core, setting: &str) -> Vec<String> {
    core.store.setting(setting).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

pub fn mark(core: &Core, setting: &str, source: &str, on: bool) -> Result<()> {
    let mut all = marked(core, setting);
    all.retain(|other| other != source);
    if on {
        all.push(source.to_owned());
    }
    core.store.set_setting(setting, &json!(all).to_string())
}

pub fn all_sources(core: &Core, kind: impl Into<Option<Kind>>) -> Vec<(Installed, Source)> {
    let (kind, wanted) = (kind.into(), core.language());
    let mut out = Vec::new();
    for extension in core.store.extensions().unwrap_or_default() {
        if kind.is_some_and(|kind| extension.package.kind != kind) {
            continue;
        }
        out.extend(extension.speaking(&wanted).into_iter().map(|source| (extension.clone(), source.clone())));
    }
    out
}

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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct About {
    pub cover: Option<String>,
    pub background: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
}

pub async fn about(core: &Core, link: &Link) -> Result<About> {
    if link.pkg == LOCAL {
        bail!("Nothing more is known about files.");
    }
    let extension = core.store.extension(&link.pkg)?;
    let params = json!({ "url": link.url, "title": link.title });
    core.host.source(&extension, &link.source, "details", params).await
}

fn count_right(entries: &mut [Entry], title: &str) {
    if entries.iter().any(|entry| entry.number == 0. && number_in(&entry.name, title) == Some(1.)) {
        entries.iter_mut().filter(|entry| entry.number >= 0.).for_each(|entry| entry.number += 1.);
    }
    let numbers: HashSet<_> = entries.iter().map(|entry| entry.number.to_bits()).collect();
    if numbers.len() * 10 < entries.len() * 9 {
        entries.iter_mut().for_each(|entry| entry.number = -1.);
    }
}

pub async fn entries(core: &Core, kind: Kind, link: &Link) -> Result<Vec<Entry>> {
    if link.pkg == LOCAL {
        let link = link.clone();
        return blocking::unblock(move || local::entries(&link)).await;
    }
    let extension = core.store.extension(&link.pkg)?;
    let params = json!({ "url": link.url, "title": link.title });
    let ask = |method: &'static str, params| core.host.source(&extension, &link.source, method, params);
    if kind != Kind::Anime || !link.seasons {
        let method = if kind == Kind::Anime { "episodes" } else { "chapters" };
        let mut entries: Vec<Entry> = ask(method, params).await?;
        for entry in entries.iter_mut().filter(|entry| entry.number < 0.) {
            entry.number = number_in(&entry.name, &link.title).unwrap_or(-1.);
        }
        if kind == Kind::Novel {
            count_right(&mut entries, &link.title);
        }
        return Ok(entries);
    }
    let seasons: Vec<Item> = core.host.source(&extension, &link.source, "seasons", params).await?;
    let mut entries = Vec::new();
    for season in seasons.iter().rev() {
        let params = json!({ "url": season.url, "title": season.title });
        let episodes: Vec<Entry> = ask("episodes", params).await?;
        entries.extend(episodes.into_iter().map(|episode| Entry {
            name: format!("{} · {}", season.title, episode.name),
            number: -1.,
            ..episode
        }));
    }
    Ok(entries)
}

pub async fn from_any<T>(
    core: &Core,
    work: &Work,
    entry: &Entry,
    ask: impl AsyncFn(&Work, &Entry) -> Result<T>,
) -> Result<T> {
    match ask(work, entry).await {
        Ok(found) => Ok(found),
        Err(failure) if failure.is::<Stopped>() => Err(failure),
        Err(failure) => elsewhere(core, work, entry, &ask).await.ok_or(failure),
    }
}

const PATIENCE: Duration = Duration::from_secs(4);

pub async fn from_fastest<T>(
    core: &Core,
    work: &Work,
    entry: &Entry,
    ask: impl AsyncFn(&Work, &Entry) -> Result<T>,
) -> Result<T> {
    let own = pin!(ask(work, entry));
    let slow = pin!(blocking::unblock(|| std::thread::sleep(PATIENCE)));
    let own = match select(own, slow).await {
        Either::Left((Ok(found), _)) => return Ok(found),
        Either::Left((Err(failure), _)) => return elsewhere(core, work, entry, &ask).await.ok_or(failure),
        Either::Right((_, own)) => own,
    };
    let others = pin!(elsewhere(core, work, entry, &ask));
    match select(own, others).await {
        Either::Left((Ok(found), _)) | Either::Right((Some(found), _)) => Ok(found),
        Either::Left((Err(failure), others)) => others.await.ok_or(failure),
        Either::Right((None, own)) => own.await,
    }
}

async fn elsewhere<T>(
    core: &Core,
    work: &Work,
    entry: &Entry,
    ask: &impl AsyncFn(&Work, &Entry) -> Result<T>,
) -> Option<T> {
    if entry.number < 0. {
        return None;
    }
    for link in core.store.tries(work).ok()? {
        if work.link.as_ref().is_some_and(|own| own.same_source(&link)) {
            continue;
        }
        let Ok(listed) = entries(core, work.kind, &link).await else { continue };
        let Some(same) = listed.iter().find(|other| other.number == entry.number) else { continue };
        log::info!("{} from {} instead", work.title, link.source_name);
        if let Ok(found) = ask(&Work { link: Some(link), ..work.clone() }, same).await {
            return Some(found);
        }
    }
    None
}

pub fn similarity(a: &str, b: &str) -> f32 {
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
    fn reads_mangayomi_entries() {
        let from = Url::parse("https://example.org/repo/index.json").unwrap();
        let row = json!({
            "name": "Site", "id": 12, "lang": "pt-br", "itemType": 1, "isManga": false, "version": "1.12.3",
            "sourceCodeUrl": "https://example.org/site.js", "sourceCodeLanguage": 1, "isNsfw": true
        });
        let package = mangayomi_package(&row, &from).unwrap();
        assert_eq!((package.pkg.as_str(), package.kind, package.code), ("mangayomi.12.pt_br", Kind::Anime, 1012003));
        assert!(package.adult);
        assert_eq!(package.script.as_ref(), Some(&row));
        let refused = [("itemType", json!(7)), ("sourceCodeLanguage", json!(0)), ("sourceCodeUrl", json!("file:///a"))];
        for (key, value) in refused {
            let mut row = row.clone();
            row[key] = value;
            assert_eq!(mangayomi_package(&row, &from), None, "{key}");
        }
        let page = Url::parse("https://github.com/someone/extensions/").unwrap();
        let index = github_index(&page).unwrap();
        assert_eq!(index.as_str(), "https://raw.githubusercontent.com/someone/extensions/HEAD/index.json");
        assert_eq!(github_index(&from), None);
    }

    #[test]
    fn reads_lnreader_entries() {
        let from = Url::parse("https://example.org/plugins.min.json").unwrap();
        let row = json!({
            "id": "some-site", "name": "Some Site", "site": "https://some.example/", "lang": "\u{200e}English",
            "version": "2.1.0", "url": "https://example.org/js/some.js", "iconUrl": "https://example.org/i.png"
        });
        let package = lnreader_package(&row, &from).unwrap();
        assert_eq!((package.pkg.as_str(), package.lang.as_str()), ("lnreader.some_site", "en"));
        assert_eq!((package.kind, package.code), (Kind::Novel, 2001000));
        assert_eq!(language_code("中文, 汉语, 漢語"), "zh");
        assert_eq!(language_code("Multi"), "all");
    }

    #[test]
    fn refuses_downloads_over_http() {
        let from = Url::parse("https://example.org/").unwrap();
        assert_eq!(link(&from, "http://example.org/a.apk"), None);
        assert_eq!(link(&from, "file:///etc/passwd"), None);
    }

    #[test]
    fn ships_vidrift_for_anime() {
        let packages = own("en");
        assert_eq!(
            packages.iter().map(|package| package.pkg.as_str()).collect::<Vec<_>>(),
            ["komado.mangadex", "komado.gutenberg", "komado.vidrift"]
        );
        let anime = packages.iter().find(|package| package.kind == Kind::Anime).unwrap();
        assert_eq!((anime.name.as_str(), anime.lang.as_str()), ("VidRift", "all"));
        assert_eq!(anime.script.as_ref().unwrap()["baseUrl"], "https://vidrift.net");
    }
}
