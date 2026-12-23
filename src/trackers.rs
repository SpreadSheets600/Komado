//! Lists kept on other sites. What is finished here is marked there, and what is there can come here.

use crate::anilist;
use crate::anilist_sync;
use crate::core::Core;
use crate::extensions::similarity;
use crate::model::{Entry, Kind, Work};
use crate::store::now;
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use url::{Url, form_urlencoded};

/// Where sites send people back to once they agreed. Registered with each site by whoever makes the
/// client number.
const PORT: u16 = 52817;
pub const RETURN: &str = "http://127.0.0.1:52817/";
/// Kitsu publishes these for every app to use.
const KITSU_ID: &str = "dd031b32d2f56c990b1425efe6c42ad847e7fe3ab46bf1299f05ecd856bdb7dd";
const KITSU_SECRET: &str = "54d7307928f63414defd96399fc31ba847961ceaecef3a5fd93144e960c0e151";
/// Shikimori and Bangumi ask every app to say what it is.
const APP: &str = concat!("Komado/", env!("CARGO_PKG_VERSION"), " (", env!("CARGO_PKG_REPOSITORY"), ")");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    AniList,
    MyAnimeList,
    Kitsu,
    MangaUpdates,
    Shikimori,
    Bangumi,
}

/// How someone proves who they are.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    /// In the browser, for an app registered under a number.
    Browser {
        secret: bool,
    },
    Password,
    /// A token made on the site.
    Token(&'static str),
}

impl Service {
    pub const ALL: [Self; 6] =
        [Self::AniList, Self::MyAnimeList, Self::Kitsu, Self::MangaUpdates, Self::Shikimori, Self::Bangumi];

    pub fn name(self) -> &'static str {
        match self {
            Self::AniList => "AniList",
            Self::MyAnimeList => "MyAnimeList",
            Self::Kitsu => "Kitsu",
            Self::MangaUpdates => "MangaUpdates",
            Self::Shikimori => "Shikimori",
            Self::Bangumi => "Bangumi",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|service| service.name() == name)
    }

    pub fn way(self) -> Way {
        match self {
            Self::AniList | Self::MyAnimeList => Way::Browser { secret: false },
            Self::Shikimori => Way::Browser { secret: true },
            Self::Kitsu | Self::MangaUpdates => Way::Password,
            Self::Bangumi => Way::Token("https://next.bgm.tv/demo/access-token"),
        }
    }

    /// Where to register an app, for those that want one.
    pub fn register(self) -> &'static str {
        match self {
            Self::AniList => "https://anilist.co/settings/developer",
            Self::MyAnimeList => "https://myanimelist.net/apiconfig",
            _ => "https://shikimori.io/oauth/applications",
        }
    }

    /// The number of Komado's own registration, in builds that have one.
    pub fn built_in(self) -> Option<&'static str> {
        let id = match self {
            Self::AniList => option_env!("KOMADO_ANILIST_ID"),
            Self::MyAnimeList => option_env!("KOMADO_MAL_ID"),
            _ => None,
        };
        id.filter(|id| !id.is_empty())
    }

    pub fn has(self, kind: Kind) -> bool {
        self != Self::MangaUpdates || kind != Kind::Anime
    }

    pub fn page(self, kind: Kind, id: &str) -> String {
        let word = if kind == Kind::Anime { "anime" } else { "manga" };
        match self {
            Self::AniList => format!("https://anilist.co/{word}/{id}"),
            Self::MyAnimeList => format!("https://myanimelist.net/{word}/{id}"),
            Self::Kitsu => format!("https://kitsu.app/{word}/{id}"),
            Self::MangaUpdates => format!("https://www.mangaupdates.com/series/{}", base36(id.parse().unwrap_or(0))),
            Self::Shikimori => format!("https://shikimori.io/{}/{id}", shikimori_word(kind)),
            Self::Bangumi => format!("https://bgm.tv/subject/{id}"),
        }
    }

    fn setting(self) -> String {
        format!("account.{}", self.name())
    }
}

/// Shikimori keeps novels apart from manga.
fn shikimori_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Anime => "animes",
        Kind::Manga => "mangas",
        Kind::Novel => "ranobe",
    }
}

fn base36(mut number: u64) -> String {
    let mut out = Vec::new();
    loop {
        out.push(char::from_digit((number % 36) as u32, 36).unwrap_or('0'));
        number /= 36;
        if number == 0 {
            return out.iter().rev().collect();
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub name: String,
    pub user: String,
    token: String,
    refresh: String,
    /// When the token stops working. 0 for one that does not.
    expires: i64,
    client: String,
    secret: String,
}

pub fn account(core: &Core, service: Service) -> Option<Account> {
    let text = core.store.setting(&service.setting()).filter(|text| !text.is_empty())?;
    serde_json::from_str(&text).ok()
}

/// Those someone is signed in to that know this kind of title.
pub fn connected(core: &Core, kind: Kind) -> Vec<Service> {
    Service::ALL.into_iter().filter(|service| service.has(kind) && account(core, *service).is_some()).collect()
}

fn keep(core: &Core, service: Service, account: &Account) -> Result<()> {
    core.store.set_setting(&service.setting(), &serde_json::to_string(account)?)
}

pub fn disconnect(core: &Core, service: Service) -> Result<()> {
    if service == Service::AniList {
        anilist_sync::forget(core)?;
    }
    core.store.set_setting(&service.setting(), "")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Current,
    Planned,
    Completed,
    Paused,
    Dropped,
}

impl Status {
    pub const ALL: [Self; 5] = [Self::Current, Self::Planned, Self::Completed, Self::Paused, Self::Dropped];

    pub fn name(self, kind: Kind) -> &'static str {
        match self {
            Self::Current if kind == Kind::Anime => "Watching",
            Self::Current => "Reading",
            Self::Planned => "Planned",
            Self::Completed => "Completed",
            Self::Paused => "Paused",
            Self::Dropped => "Dropped",
        }
    }

    /// Its place among the names a site has for them, in the order of `ALL`.
    pub fn word<T: Copy>(self, words: [T; 5]) -> T {
        words[self as usize]
    }

    pub fn of<T: PartialEq>(words: [T; 5], word: T) -> Self {
        words.iter().position(|known| *known == word).map_or(Self::Current, |ix| Self::ALL[ix])
    }
}

/// Where someone is with a title, on one of the sites.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub status: Status,
    pub progress: u32,
    /// Out of 10. 0 is none.
    pub score: f32,
    /// Episodes or chapters in all, 0 when nobody knows.
    #[serde(default)]
    pub total: u32,
}

/// Which title of a site one of ours is.
#[derive(Clone, Debug)]
pub struct Track {
    pub service: Service,
    /// Empty until it was found there.
    pub id: String,
    pub title: String,
    pub mark: Option<Mark>,
    /// Someone asked not to have it marked there.
    pub off: bool,
}

/// A title found on a site.
#[derive(Clone, Debug)]
pub struct Match {
    pub id: String,
    pub title: String,
    pub detail: String,
    names: Vec<String>,
}

// Asking

enum Body<'a> {
    None,
    Json(Value),
    Form(&'a [(&'a str, &'a str)]),
}

/// Sends a request and reads the answer, whatever its status.
fn send(core: &Core, method: &str, url: &str, headers: &[(&str, &str)], body: Body) -> Result<(u16, Value)> {
    let mut request = ureq::http::Request::builder().method(method).uri(url);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let has = |wanted: &str| headers.iter().any(|(name, _)| *name == wanted);
    if !has("Accept") {
        request = request.header("Accept", "application/json");
    }
    let typed = has("Content-Type");
    let answer = match body {
        Body::None => core.http.run(core.http.configure_request(request.body(())?).http_status_as_error(false).build()),
        Body::Json(value) => {
            let request = if typed { request } else { request.header("Content-Type", "application/json") };
            let request = request.body(serde_json::to_vec(&value)?)?;
            core.http.run(core.http.configure_request(request).http_status_as_error(false).build())
        }
        Body::Form(fields) => {
            let text = form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish();
            let request = request.header("Content-Type", "application/x-www-form-urlencoded").body(text)?;
            core.http.run(core.http.configure_request(request).http_status_as_error(false).build())
        }
    };
    let mut answer = answer.map_err(|_| {
        let host = Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default();
        anyhow!("Could not reach {host}. Check your connection.")
    })?;
    let status = answer.status().as_u16();
    // Some answers have no body.
    Ok((status, answer.body_mut().read_json().unwrap_or(Value::Null)))
}

/// Asks as the person signed in.
fn ask(core: &Core, service: Service, method: &str, path: &str, body: Body) -> Result<(u16, Value)> {
    let base = match service {
        Service::AniList => {
            let Body::Json(body) = body else { bail!("AniList is only asked in JSON.") };
            return Ok((200, ask_anilist(core, 1, 1, &body)?));
        }
        Service::MyAnimeList => "https://api.myanimelist.net/v2",
        Service::Kitsu => "https://kitsu.app/api/edge",
        Service::MangaUpdates => "https://api.mangaupdates.com/v1",
        Service::Shikimori => "https://shikimori.io/api",
        Service::Bangumi => "https://api.bgm.tv",
    };
    let bearer = format!("Bearer {}", token(core, service)?);
    let mut headers = vec![("Authorization", bearer.as_str())];
    match service {
        Service::Kitsu => {
            headers.push(("Accept", "application/vnd.api+json"));
            headers.push(("Content-Type", "application/vnd.api+json"));
        }
        Service::Shikimori | Service::Bangumi => headers.push(("User-Agent", APP)),
        _ => {}
    }
    let (status, answer) = send(core, method, &format!("{base}{path}"), &headers, body)?;
    if status == 401 {
        return Err(signed_out(service));
    }
    Ok((status, answer))
}

/// Asks AniList as the person signed in. See `anilist::ask` for what it costs.
pub fn ask_anilist(core: &Core, cost: u32, spare: u32, body: &Value) -> Result<Value> {
    let service = Service::AniList;
    let (status, answer) = anilist::ask(core, Some(&token(core, service)?), cost, spare, body)?;
    let said = answer["errors"][0]["message"].as_str().unwrap_or_default();
    if status == 401 || said.contains("Invalid token") {
        return Err(signed_out(service));
    }
    // Some of what was asked can have worked.
    if answer["data"].is_null() { good(service, (status, answer)) } else { Ok(answer) }
}

fn signed_out(service: Service) -> anyhow::Error {
    anyhow!("{} signed Komado out. Connect it again in the settings.", service.name())
}

/// The answer, unless the site refused.
fn good(service: Service, (status, answer): (u16, Value)) -> Result<Value> {
    if (200..300).contains(&status) {
        return Ok(answer);
    }
    let said = answer["errors"][0]["message"].as_str().or(answer["message"].as_str()).or(answer["reason"].as_str());
    match said {
        Some(said) => bail!("{}: {said}", service.name()),
        None => bail!("{} answered with error {status}.", service.name()),
    }
}

/// The token, a new one if it is about to run out.
fn token(core: &Core, service: Service) -> Result<String> {
    // Asking twice at once would throw one of the new ones away.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _held = ONE_AT_A_TIME.lock().unwrap();
    let account = account(core, service).ok_or_else(|| anyhow!("{} is not connected.", service.name()))?;
    if account.expires == 0 || account.expires > now() + 300 {
        return Ok(account.token);
    }
    ensure!(!account.refresh.is_empty(), signed_out(service));
    let mut fields = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", account.refresh.as_str()),
        ("client_id", account.client.as_str()),
    ];
    if !account.secret.is_empty() {
        fields.push(("client_secret", &account.secret));
    }
    let (status, answer) = send(core, "POST", grants(service), &[("User-Agent", APP)], Body::Form(&fields))?;
    if (400..500).contains(&status) {
        return Err(signed_out(service));
    }
    let answer = good(service, (status, answer))?;
    let account = granted(account, &answer)?;
    keep(core, service, &account)?;
    Ok(account.token)
}

/// Where tokens are given out.
fn grants(service: Service) -> &'static str {
    match service {
        Service::MyAnimeList => "https://myanimelist.net/v1/oauth2/token",
        Service::Kitsu => "https://kitsu.app/api/oauth/token",
        _ => "https://shikimori.io/oauth/token",
    }
}

fn granted(account: Account, answer: &Value) -> Result<Account> {
    let text = |name: &str| answer[name].as_str().map(str::to_owned);
    Ok(Account {
        token: text("access_token").context("The site gave no token.")?,
        refresh: text("refresh_token").unwrap_or_default(),
        expires: now() + answer["expires_in"].as_i64().unwrap_or(86_400),
        ..account
    })
}

// Signing in

/// A letter for each of 64 random bytes.
fn random_text() -> Result<String> {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bytes = [0; 64];
    getrandom::fill(&mut bytes).map_err(|error| anyhow!("No random numbers: {error}"))?;
    Ok(bytes.iter().map(|byte| LETTERS[(byte % 64) as usize] as char).collect())
}

/// Someone on their way through a site's page in the browser.
pub struct Visit {
    service: Service,
    listener: TcpListener,
    /// Which visit this is. A later one ends it.
    number: usize,
    verifier: String,
    /// Comes back with the answer, so that no other page can answer.
    state: String,
    account: Account,
    /// What to open.
    pub url: String,
}

static VISITS: AtomicUsize = AtomicUsize::new(0);

/// Prepares to sign in with the browser. `finish` waits for it. Blocks for a moment.
pub fn visit(service: Service, client: &str, secret: &str) -> Result<Visit> {
    let number = VISITS.fetch_add(1, Ordering::Relaxed) + 1;
    let until = Instant::now() + Duration::from_secs(2);
    // The visit before this one lets go of the port first.
    let listener = loop {
        match TcpListener::bind(("127.0.0.1", PORT)) {
            Ok(listener) => break listener,
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => bail!("Another program is in the way: port {PORT} is taken. {error}"),
        }
    };
    listener.set_nonblocking(true)?;
    let (verifier, state) = (random_text()?, random_text()?);
    let base = match service {
        Service::AniList => "https://anilist.co/api/v2/oauth/authorize",
        Service::MyAnimeList => "https://myanimelist.net/v1/oauth2/authorize",
        _ => "https://shikimori.io/oauth/authorize",
    };
    let mut url = Url::parse(base)?;
    url.query_pairs_mut().append_pair("client_id", client).append_pair("state", &state);
    match service {
        Service::AniList => {
            url.query_pairs_mut().append_pair("response_type", "token");
        }
        Service::MyAnimeList => {
            let pairs = [("response_type", "code"), ("redirect_uri", RETURN), ("code_challenge", &verifier)];
            url.query_pairs_mut().extend_pairs(pairs);
        }
        _ => {
            let pairs = [("response_type", "code"), ("redirect_uri", RETURN), ("scope", "user_rates")];
            url.query_pairs_mut().extend_pairs(pairs);
        }
    }
    let account = Account { client: client.into(), secret: secret.into(), ..Account::default() };
    Ok(Visit { service, listener, number, verifier, state, account, url: url.into() })
}

/// Waits for the browser to come back, and signs in. Blocks.
pub fn finish(core: &Core, visit: Visit) -> Result<Account> {
    let Visit { service, listener, number, verifier, state, account, .. } = visit;
    let found = come_back(&listener, number)?;
    drop(listener);
    let value = |name: &str| found.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone());
    // AniList does not send it back.
    let ours = value("state").map_or(service == Service::AniList, |text| text == state);
    ensure!(ours, "That answer was not for this sign-in. Try again.");
    let account = if let Some(token) = value("access_token") {
        let lasts = value("expires_in").and_then(|text| text.parse().ok()).unwrap_or(31_536_000);
        Account { token, expires: now() + lasts, ..account }
    } else {
        let code = value("code").with_context(|| format!("{} was not connected.", service.name()))?;
        let mut fields = vec![
            ("grant_type", "authorization_code"),
            ("client_id", account.client.as_str()),
            ("code", code.as_str()),
            ("redirect_uri", RETURN),
        ];
        if service == Service::MyAnimeList {
            fields.push(("code_verifier", &verifier));
        }
        if !account.secret.is_empty() {
            fields.push(("client_secret", &account.secret));
        }
        let answer = send(core, "POST", grants(service), &[("User-Agent", APP)], Body::Form(&fields))?;
        let answer = good(service, answer)?;
        granted(account.clone(), &answer)?
    };
    keep(core, service, &account)?;
    introduce(core, service, account)
}

/// The query of the page the browser comes back to.
fn come_back(listener: &TcpListener, number: usize) -> Result<Vec<(String, String)>> {
    let until = Instant::now() + Duration::from_secs(300);
    while Instant::now() < until {
        ensure!(VISITS.load(Ordering::Relaxed) == number, "Another sign-in took over.");
        let Ok((mut browser, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(120));
            continue;
        };
        browser.set_nonblocking(false)?;
        browser.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut request = vec![0; 16 << 10];
        let read = browser.read(&mut request).unwrap_or(0);
        let request = String::from_utf8_lossy(&request[..read]).into_owned();
        let found = answered(&request);
        // AniList puts the token after a #, which browsers keep to themselves until a page asks.
        let page = if found.is_empty() {
            "<script>if(location.hash)location.replace('/?'+location.hash.slice(1))</script>"
        } else {
            "<title>Komado</title><body style=\"background:#0e0a09;color:#f5f1f0;font:20px sans-serif;display:grid;\
             place-items:center;height:90vh\">You can go back to Komado."
        };
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close";
        browser.write_all(format!("{head}\r\nContent-Length: {}\r\n\r\n{page}", page.len()).as_bytes()).ok();
        if !found.is_empty() {
            return Ok(found);
        }
    }
    bail!("Nobody came back from the browser.")
}

/// What a site said through the browser. Empty for anything else a browser asks for.
fn answered(request: &str) -> Vec<(String, String)> {
    let path = request.strip_prefix("GET ").and_then(|rest| rest.split(' ').next()).unwrap_or_default();
    let query = path.split_once('?').map_or("", |(_, query)| query);
    let found: Vec<_> = form_urlencoded::parse(query.as_bytes()).into_owned().collect();
    let known = |(key, _): &(String, String)| ["code", "access_token", "error"].contains(&key.as_str());
    if found.iter().any(known) { found } else { Vec::new() }
}

/// Signs in with a name and a password. Neither is kept.
pub fn sign_in(core: &Core, service: Service, name: &str, password: &str) -> Result<Account> {
    let refused = || anyhow!("{} did not accept that name and password.", service.name());
    let account = if service == Service::Kitsu {
        let fields = [
            ("grant_type", "password"),
            ("username", name),
            ("password", password),
            ("client_id", KITSU_ID),
            ("client_secret", KITSU_SECRET),
        ];
        let (status, answer) = send(core, "POST", grants(service), &[], Body::Form(&fields))?;
        ensure!(!matches!(status, 400 | 401), refused());
        let account = Account { client: KITSU_ID.into(), secret: KITSU_SECRET.into(), ..Account::default() };
        granted(account, &good(service, (status, answer))?)?
    } else {
        let body = Body::Json(json!({ "username": name, "password": password }));
        let (status, answer) = send(core, "PUT", "https://api.mangaupdates.com/v1/account/login", &[], body)?;
        ensure!(!matches!(status, 400 | 401), refused());
        let answer = good(service, (status, answer))?;
        let token = answer["context"]["session_token"].as_str().context("MangaUpdates gave no token.")?;
        Account { token: token.into(), ..Account::default() }
    };
    keep(core, service, &account)?;
    introduce(core, service, account)
}

pub fn use_token(core: &Core, service: Service, token: &str) -> Result<Account> {
    let account = Account { token: token.into(), ..Account::default() };
    keep(core, service, &account)?;
    introduce(core, service, account)
}

/// Asks whose account it is, and forgets it if the site does not say.
fn introduce(core: &Core, service: Service, account: Account) -> Result<Account> {
    let who = || -> Result<(String, String)> {
        let path = match service {
            Service::AniList => "",
            Service::MyAnimeList => "/users/@me",
            Service::Kitsu => "/users?filter[self]=true",
            Service::MangaUpdates => "/account/profile",
            Service::Shikimori => "/users/whoami",
            Service::Bangumi => "/v0/me",
        };
        let (method, body) = match service {
            Service::AniList => ("POST", Body::Json(json!({ "query": "{ Viewer { id name } }" }))),
            _ => ("GET", Body::None),
        };
        let answer = good(service, ask(core, service, method, path, body)?)?;
        let (id, name) = match service {
            Service::AniList => (&answer["data"]["Viewer"]["id"], &answer["data"]["Viewer"]["name"]),
            Service::Kitsu => (&answer["data"][0]["id"], &answer["data"][0]["attributes"]["name"]),
            Service::MangaUpdates => (&answer["user_id"], &answer["username"]),
            Service::Shikimori => (&answer["id"], &answer["nickname"]),
            Service::Bangumi => (&answer["username"], &answer["nickname"]),
            Service::MyAnimeList => (&answer["id"], &answer["name"]),
        };
        let name = plain(name);
        ensure!(!name.is_empty(), "{} did not say whose account this is.", service.name());
        Ok((plain(id), name))
    };
    let (user, name) = who().inspect_err(|_| {
        disconnect(core, service).ok();
    })?;
    // Asking may have brought a new token.
    let account = Account { user, name, ..self::account(core, service).unwrap_or(account) };
    keep(core, service, &account)?;
    Ok(account)
}

/// A number or a text, as text.
fn plain(value: &Value) -> String {
    value.as_str().map_or_else(|| if value.is_null() { String::new() } else { value.to_string() }, str::to_owned)
}

// Titles there

pub fn search(core: &Core, service: Service, kind: Kind, text: &str) -> Result<Vec<Match>> {
    let anime = kind == Kind::Anime;
    let short: String = text.chars().take(64).collect();
    let words: String = form_urlencoded::byte_serialize(short.as_bytes()).collect();
    let word = if anime { "anime" } else { "manga" };
    let get = |path: String| good(service, ask(core, service, "GET", &path, Body::None)?);
    let post = |path: &str, body: Value| good(service, ask(core, service, "POST", path, Body::Json(body))?);
    let rows = |value: Value| if let Value::Array(rows) = value { rows } else { Vec::new() };
    let found = match service {
        Service::AniList => {
            let query =
                "query ($text: String, $type: MediaType) { Page(perPage: 12) { media(search: $text, type: $type) {
                id title { romaji english native } format startDate { year } } } }";
            let answer =
                post("", json!({ "query": query, "variables": { "text": short, "type": anilist::media_type(kind) } }))?;
            rows(answer["data"]["Page"]["media"].clone())
                .iter()
                .map(|row| {
                    let title = &row["title"];
                    let names = [&title["english"], &title["romaji"], &title["native"]];
                    found(&row["id"], &names, [&row["format"], &row["startDate"]["year"]])
                })
                .collect::<Vec<_>>()
        }
        Service::MyAnimeList => {
            let answer =
                get(format!("/{word}?q={words}&limit=12&nsfw=true&fields=alternative_titles,media_type,start_date"))?;
            rows(answer["data"].clone())
                .iter()
                .map(|row| {
                    let node = &row["node"];
                    let names = [&node["title"], &node["alternative_titles"]["en"], &node["alternative_titles"]["ja"]];
                    found(&node["id"], &names, [&node["media_type"], &node["start_date"]])
                })
                .collect()
        }
        Service::Kitsu => {
            let answer = get(format!("/{word}?filter[text]={words}&page[limit]=12"))?;
            rows(answer["data"].clone())
                .iter()
                .map(|row| {
                    let about = &row["attributes"];
                    let titles = &about["titles"];
                    let names = [&about["canonicalTitle"], &titles["en"], &titles["en_jp"], &titles["ja_jp"]];
                    found(&row["id"], &names, [&about["subtype"], &about["startDate"]])
                })
                .collect()
        }
        Service::MangaUpdates => {
            let answer = post("/series/search", json!({ "search": short, "perpage": 15 }))?;
            rows(answer["results"].clone())
                .iter()
                .map(|row| {
                    let record = &row["record"];
                    found(
                        &record["series_id"],
                        &[&record["title"], &row["hit_title"]],
                        [&record["type"], &record["year"]],
                    )
                })
                .collect()
        }
        Service::Shikimori => rows(get(format!("/{}?search={words}&limit=12", shikimori_word(kind)))?)
            .iter()
            .map(|row| found(&row["id"], &[&row["name"], &row["russian"]], [&row["kind"], &row["aired_on"]]))
            .collect(),
        Service::Bangumi => {
            // 1 is books, 2 is anime.
            let filter = json!({ "type": [if anime { 2 } else { 1 }] });
            let body = json!({ "keyword": short, "sort": "match", "filter": filter });
            let answer = post("/v0/search/subjects?limit=15", body)?;
            rows(answer["data"].clone())
                .iter()
                .map(|row| found(&row["id"], &[&row["name"], &row["name_cn"]], [&row["platform"], &row["date"]]))
                .collect()
        }
    };
    Ok(found.into_iter().filter(|found| !found.id.is_empty() && !found.title.is_empty()).collect())
}

fn found(id: &Value, names: &[&Value], detail: [&Value; 2]) -> Match {
    let mut names: Vec<String> = names.iter().map(|name| plain(name)).filter(|name| !name.is_empty()).collect();
    names.dedup();
    let [kind, date] = detail.map(plain);
    let year: String = date.chars().take(4).collect();
    let detail = [kind.replace('_', " ").to_uppercase(), year];
    let detail: Vec<_> = detail.into_iter().filter(|part| !part.is_empty()).collect();
    Match { id: plain(id), title: names.first().cloned().unwrap_or_default(), detail: detail.join(" · "), names }
}

fn unmatched(service: Service, work: &Work) -> String {
    format!("unmatched:{}:{}", service.name(), work.key)
}

/// Whether the site had nothing by that name a few days ago.
pub fn missed(core: &Core, service: Service, work: &Work) -> bool {
    core.store.cached::<()>(&unmatched(service, work)).is_some_and(|((), age)| age < 7 * 86_400)
}

/// Which of a site's titles this is. Known, or found by its number or its name. Blocks.
pub fn track(core: &Core, service: Service, work: &Work) -> Result<Option<Track>> {
    let known = core.store.tracks(&work.key)?.into_iter().find(|track| track.service == service);
    if let Some(known) = known.filter(|known| known.off || !known.id.is_empty()) {
        return Ok(Some(known));
    }
    let id = match (service, work.anilist) {
        (Service::AniList, Some(id)) => Some((id.to_string(), work.title.clone())),
        (Service::MyAnimeList | Service::Shikimori, Some(_)) => {
            // Shikimori goes by MyAnimeList's numbers.
            anilist::mal_id(core, work)?.map(|id| (id.to_string(), work.title.clone()))
        }
        _ => {
            let ours: Vec<&String> = std::iter::once(&work.title).chain(&work.aliases).chain(&work.native).collect();
            let near = |found: &Match| {
                let pairs = found.names.iter().flat_map(|name| ours.iter().map(move |own| similarity(name, own)));
                pairs.fold(0f32, f32::max)
            };
            if missed(core, service, work) {
                return Ok(None);
            }
            let all = search(core, service, work.kind, &work.title)?;
            // A novel and the manga made from it share their name.
            let same_kind = |found: &Match| found.detail.contains("NOVEL") == (work.kind == Kind::Novel);
            let best = all
                .into_iter()
                .map(|found| (near(&found), found))
                .max_by(|a, b| a.0.total_cmp(&b.0).then(same_kind(&a.1).cmp(&same_kind(&b.1))));
            let best = best.filter(|(near, _)| *near > 0.9).map(|(_, found)| (found.id, found.title));
            if best.is_none() {
                core.store.cache(&unmatched(service, work), &())?;
            }
            best
        }
    };
    let Some((id, title)) = id else { return Ok(None) };
    let track = Track { service, id, title, mark: None, off: false };
    core.store.save_track(work, &track)?;
    Ok(Some(track))
}

/// What the site has for a title. None when it is not on the list.
pub fn read(core: &Core, service: Service, kind: Kind, id: &str) -> Result<Option<Mark>> {
    let anime = kind == Kind::Anime;
    let account = account(core, service).ok_or_else(|| signed_out(service))?;
    let get = |path: String| ask(core, service, "GET", &path, Body::None);
    let number = |value: &Value| value.as_f64().or(value.as_str().and_then(|text| text.parse().ok())).unwrap_or(0.);
    let mark = |status, progress: &Value, score: f64, total: &Value| {
        Some(Mark { status, progress: number(progress) as u32, score: score as f32, total: number(total) as u32 })
    };
    Ok(match service {
        Service::AniList => {
            let query = "query ($id: Int) { Media(id: $id) { episodes chapters
                mediaListEntry { status progress score(format: POINT_10_DECIMAL) } } }";
            let body = json!({ "query": query, "variables": { "id": id.parse::<i64>()? } });
            let answer = good(service, ask(core, service, "POST", "", Body::Json(body))?)?;
            let media = &answer["data"]["Media"];
            let entry = &media["mediaListEntry"];
            let status = Status::of(ANILIST, entry["status"].as_str().unwrap_or_default());
            let total = &media[if anime { "episodes" } else { "chapters" }];
            if entry.is_null() { None } else { mark(status, &entry["progress"], number(&entry["score"]), total) }
        }
        Service::MyAnimeList => {
            let (word, total) = if anime { ("anime", "num_episodes") } else { ("manga", "num_chapters") };
            let answer = good(service, get(format!("/{word}/{id}?fields=my_list_status,{total}"))?)?;
            let entry = &answer["my_list_status"];
            let status = Status::of(mal_words(anime), entry["status"].as_str().unwrap_or_default());
            let progress = &entry[if anime { "num_episodes_watched" } else { "num_chapters_read" }];
            if entry.is_null() { None } else { mark(status, progress, number(&entry["score"]), &answer[total]) }
        }
        Service::Kitsu => {
            let answer = good(service, get(kitsu_entry(&account, anime, id))?)?;
            let entry = &answer["data"][0]["attributes"];
            let status = Status::of(KITSU, entry["status"].as_str().unwrap_or_default());
            let total = &answer["included"][0]["attributes"][if anime { "episodeCount" } else { "chapterCount" }];
            let score = number(&entry["ratingTwenty"]) / 2.;
            if entry.is_null() { None } else { mark(status, &entry["progress"], score, total) }
        }
        Service::MangaUpdates => {
            let (status, entry) = get(format!("/lists/series/{id}"))?;
            if status == 404 {
                return Ok(None);
            }
            let entry = good(service, (status, entry))?;
            let (_, rating) = get(format!("/series/{id}/rating"))?;
            let status = Status::of(MANGA_UPDATES, entry["list_id"].as_i64().unwrap_or(0));
            mark(status, &entry["status"]["chapter"], number(&rating["rating"]), &Value::Null)
        }
        Service::Shikimori => {
            let (entry, total) = shikimori_entry(core, &account, kind, id)?;
            let status = Status::of(SHIKIMORI, entry["status"].as_str().unwrap_or_default());
            let progress = &entry[if anime { "episodes" } else { "chapters" }];
            if entry.is_null() { None } else { mark(status, progress, number(&entry["score"]), &total) }
        }
        Service::Bangumi => {
            let (status, entry) = get(format!("/v0/users/{}/collections/{id}", account.user))?;
            if status == 404 {
                return Ok(None);
            }
            let entry = good(service, (status, entry))?;
            let status = Status::of(BANGUMI, entry["type"].as_i64().unwrap_or(3));
            mark(status, &entry["ep_status"], number(&entry["rate"]), &entry["subject"]["eps"])
        }
    })
}

// In the order of `Status::ALL`.
pub const ANILIST: [&str; 5] = ["CURRENT", "PLANNING", "COMPLETED", "PAUSED", "DROPPED"];
const KITSU: [&str; 5] = ["current", "planned", "completed", "on_hold", "dropped"];
const SHIKIMORI: [&str; 5] = ["watching", "planned", "completed", "on_hold", "dropped"];
const MANGA_UPDATES: [i64; 5] = [0, 1, 2, 4, 3];
const BANGUMI: [i64; 5] = [3, 1, 2, 4, 5];

fn mal_words(anime: bool) -> [&'static str; 5] {
    let (current, planned) = if anime { ("watching", "plan_to_watch") } else { ("reading", "plan_to_read") };
    [current, planned, "completed", "on_hold", "dropped"]
}

fn kitsu_entry(account: &Account, anime: bool, id: &str) -> String {
    let word = if anime { "anime" } else { "manga" };
    format!("/library-entries?filter[userId]={}&filter[{word}Id]={id}&include={word}", account.user)
}

/// Someone's entry there, and how many episodes or chapters the title has.
fn shikimori_entry(core: &Core, account: &Account, kind: Kind, id: &str) -> Result<(Value, Value)> {
    let service = Service::Shikimori;
    let word = shikimori_word(kind);
    let (kind, field) = if kind == Kind::Anime { ("Anime", "episodes") } else { ("Manga", "chapters") };
    let path = format!("/v2/user_rates?user_id={}&target_id={id}&target_type={kind}", account.user);
    let entry = good(service, ask(core, service, "GET", &path, Body::None)?)?;
    let (_, title) = ask(core, service, "GET", &format!("/{word}/{id}"), Body::None)?;
    Ok((entry[0].clone(), title[field].clone()))
}

/// Writes where someone is, adding the title to the list if it is not there.
pub fn write(core: &Core, service: Service, kind: Kind, id: &str, mark: &Mark) -> Result<()> {
    let anime = kind == Kind::Anime;
    let account = account(core, service).ok_or_else(|| signed_out(service))?;
    let ask = |method: &str, path: &str, body: Value| ask(core, service, method, path, Body::Json(body));
    let score = mark.score.clamp(0., 10.);
    let answer = match service {
        Service::AniList => {
            let query = "mutation ($id: Int, $progress: Int, $status: MediaListStatus, $score: Int) {
                SaveMediaListEntry(mediaId: $id, progress: $progress, status: $status, scoreRaw: $score) { id } }";
            let variables = json!({
                "id": id.parse::<i64>()?, "progress": mark.progress, "status": mark.status.word(ANILIST),
                "score": (score * 10.).round() as i64,
            });
            ask("POST", "", json!({ "query": query, "variables": variables }))?
        }
        Service::MyAnimeList => {
            let (word, field) = if anime { ("anime", "num_watched_episodes") } else { ("manga", "num_chapters_read") };
            let (progress, score) = (mark.progress.to_string(), format!("{score:.0}"));
            let fields =
                [("status", mark.status.word(mal_words(anime))), (field, progress.as_str()), ("score", score.as_str())];
            self::ask(core, service, "PATCH", &format!("/{word}/{id}/my_list_status"), Body::Form(&fields))?
        }
        Service::Kitsu => {
            let path = kitsu_entry(&account, anime, id);
            let known = good(service, self::ask(core, service, "GET", &path, Body::None)?)?;
            let word = if anime { "anime" } else { "manga" };
            // Kitsu has no ratings below 1.
            let rating = if score < 1. { Value::Null } else { json!((score * 2.).round() as i64) };
            let about = json!({ "status": mark.status.word(KITSU), "progress": mark.progress, "ratingTwenty": rating });
            match known["data"][0]["id"].as_str() {
                Some(entry) => {
                    let data = json!({ "id": entry, "type": "libraryEntries", "attributes": about });
                    ask("PATCH", &format!("/library-entries/{entry}"), json!({ "data": data }))?
                }
                None => {
                    let whose = json!({
                        "user": { "data": { "type": "users", "id": account.user } },
                        word: { "data": { "type": word, "id": id } },
                    });
                    let data = json!({ "type": "libraryEntries", "attributes": about, "relationships": whose });
                    ask("POST", "/library-entries", json!({ "data": data }))?
                }
            }
        }
        Service::MangaUpdates => {
            let series: i64 = id.parse()?;
            let (known, _) = self::ask(core, service, "GET", &format!("/lists/series/{id}"), Body::None)?;
            let path = if known == 404 { "/lists/series" } else { "/lists/series/update" };
            let row = json!({
                "series": { "id": series }, "list_id": mark.status.word(MANGA_UPDATES),
                "status": { "chapter": mark.progress },
            });
            let answer = ask("POST", path, json!([row]))?;
            if score > 0. {
                ask("PUT", &format!("/series/{id}/rating"), json!({ "rating": score }))?;
            }
            answer
        }
        Service::Shikimori => {
            let (entry, _) = shikimori_entry(core, &account, kind, id)?;
            let field = if anime { "episodes" } else { "chapters" };
            let mut rate = json!({
                "status": mark.status.word(SHIKIMORI), field: mark.progress, "score": score.round() as i64,
            });
            match entry["id"].as_i64() {
                Some(entry) => ask("PATCH", &format!("/v2/user_rates/{entry}"), json!({ "user_rate": rate }))?,
                None => {
                    rate["user_id"] = json!(account.user.parse::<i64>()?);
                    rate["target_id"] = json!(id.parse::<i64>()?);
                    rate["target_type"] = json!(if anime { "Anime" } else { "Manga" });
                    ask("POST", "/v2/user_rates", json!({ "user_rate": rate }))?
                }
            }
        }
        Service::Bangumi => {
            let path = format!("/v0/users/-/collections/{id}");
            let mut about = json!({ "type": mark.status.word(BANGUMI), "rate": score.round() as i64 });
            if !anime {
                about["ep_status"] = json!(mark.progress);
            }
            let answer = ask("POST", &path, about)?;
            // Shows are marked episode by episode there.
            if anime && mark.progress > 0 {
                good(service, answer)?;
                let all = format!("/v0/episodes?subject_id={id}&type=0&limit=200");
                let all = good(service, self::ask(core, service, "GET", &all, Body::None)?)?;
                let episodes = all["data"].as_array().into_iter().flatten();
                let seen = episodes.filter(|row| {
                    let number = row["ep"].as_f64().or(row["sort"].as_f64()).unwrap_or(0.);
                    (1. ..=mark.progress as f64).contains(&number)
                });
                let seen: Vec<_> = seen.map(|row| row["id"].clone()).collect();
                ask("PATCH", &format!("{path}/episodes"), json!({ "episode_id": seen, "type": 2 }))?
            } else {
                answer
            }
        }
    };
    good(service, answer)?;
    Ok(())
}

// What the rest of the app calls

/// Marks the last of these as reached on every site connected, now or as soon as they answer.
pub fn reached<'a>(core: &Core, work: &Work, entries: impl IntoIterator<Item = &'a Entry>) {
    let number = entries.into_iter().map(|entry| entry.number).fold(0., f64::max).floor();
    if number < 1. || core.flag("incognito") {
        return;
    }
    for service in connected(core, work.kind) {
        if let Err(error) = core.store.await_track(work, service, number as u32) {
            log::error!("keeping what {} has to hear: {error}", service.name());
        }
    }
    anilist_sync::soon();
    let core = core.clone();
    std::thread::spawn(move || deliver(&core));
}

/// Tells the sites what they have not heard yet, except AniList: see `anilist_sync`. Blocks.
pub fn deliver(core: &Core) {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _held = ONE_AT_A_TIME.lock().unwrap();
    for (work, service, number) in core.store.awaiting().unwrap_or_default() {
        if service == Service::AniList || account(core, service).is_none() {
            continue;
        }
        let told = move_up(core, service, &work, number);
        if let Err(error) = told.and_then(|()| core.store.heard(&work.key, service, number)) {
            log::warn!("telling {} about {}: {error}", service.name(), work.title);
        }
    }
}

fn move_up(core: &Core, service: Service, work: &Work, number: u32) -> Result<()> {
    // Nothing by that name there: that will not change by asking again.
    let Some(mut track) = track(core, service, work)?.filter(|track| !track.off) else { return Ok(()) };
    let mark = read(core, service, work.kind, &track.id)?;
    let new = moved(mark.clone().unwrap_or_default(), number);
    if mark.as_ref() != Some(&new) {
        write(core, service, work.kind, &track.id, &new)?;
    }
    track.mark = Some(new);
    core.store.save_track(work, &track)
}

/// The mark after `number` was finished. It never goes back, and what is completed stays so.
pub fn moved(mark: Mark, number: u32) -> Mark {
    if mark.progress >= number || mark.status == Status::Completed {
        return mark;
    }
    let status = if mark.total > 0 && number >= mark.total { Status::Completed } else { Status::Current };
    Mark { status, progress: number, ..mark }
}

/// Brings someone's MyAnimeList into the library, and says how many titles came. Blocks.
pub fn bring_in(core: &Core) -> Result<usize> {
    let mut count = 0;
    for kind in [Kind::Anime, Kind::Manga] {
        count += shelve_mal(core, kind, &mal_list(core, kind)?)?;
    }
    Ok(count)
}

/// The status and progress of titles, by their number on MyAnimeList.
pub type MalList = std::collections::HashMap<i64, (Status, u32)>;

/// Puts what is on a list of MyAnimeList into the library, and says how many titles came. Blocks.
pub fn shelve_mal(core: &Core, kind: Kind, list: &MalList) -> Result<usize> {
    let mut count = 0;
    let ids: Vec<i64> = list.iter().filter(|(_, (status, _))| *status != Status::Dropped).map(|(id, _)| *id).collect();
    for (id, work) in anilist::by_mal_ids(core, kind, &ids)? {
        let Some(&(status, progress)) = list.get(&id) else { continue };
        // The one already here knows its source.
        let work = core.store.work(&work.key)?.unwrap_or(work);
        if !core.store.in_library(&work.key)? {
            core.store.set_in_library(&work, true)?;
        }
        anilist_sync::shelve(core, &work, status)?;
        // Only their numbers are known until a source lists them.
        let done: Vec<Entry> = (1..=progress).map(|number| Entry::numbered(number as f64)).collect();
        core.store.set_done(&work, &done.iter().collect::<Vec<_>>(), true)?;
        count += 1;
    }
    Ok(count)
}

/// The file MyAnimeList gives people who export a list there.
pub fn mal_export(text: &str) -> Option<(Kind, MalList)> {
    let (_, text) = text.split_once("<myanimelist>")?;
    let anime = text.contains("<anime>");
    let (kind, row, id, seen) = if anime {
        (Kind::Anime, "<anime>", "series_animedb_id", "my_watched_episodes")
    } else {
        (Kind::Manga, "<manga>", "manga_mangadb_id", "my_read_chapters")
    };
    let list = text.split(row).skip(1).filter_map(|row| {
        let field = |name: &str| {
            let (_, rest) = row.split_once(&format!("<{name}>"))?;
            Some(rest.split_once("</")?.0.trim())
        };
        let status = field("my_status")?.to_lowercase().replace(['-', ' '], "_");
        // No title has more, and a file can say anything.
        let progress = field(seen).and_then(|text| text.parse().ok()).unwrap_or(0u32).min(20_000);
        Some((field(id)?.parse().ok()?, (Status::of(mal_words(anime), &status), progress)))
    });
    Some((kind, list.collect()))
}

fn mal_list(core: &Core, kind: Kind) -> Result<MalList> {
    let service = Service::MyAnimeList;
    let anime = kind == Kind::Anime;
    let (word, field) = if anime { ("anime", "num_episodes_watched") } else { ("manga", "num_chapters_read") };
    let mut marks = MalList::new();
    for page in 0..20 {
        let path = format!("/users/@me/{word}list?fields=list_status&limit=500&nsfw=true&offset={}", page * 500);
        let answer = good(service, ask(core, service, "GET", &path, Body::None)?)?;
        for row in answer["data"].as_array().into_iter().flatten() {
            let (Some(id), about) = (row["node"]["id"].as_i64(), &row["list_status"]) else { continue };
            let status = Status::of(mal_words(anime), about["status"].as_str().unwrap_or_default());
            marks.insert(id, (status, about[field].as_u64().unwrap_or(0) as u32));
        }
        if answer["paging"]["next"].is_null() {
            break;
        }
    }
    Ok(marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_export_of_myanimelist() {
        let text = "<?xml version=\"1.0\"?><myanimelist><myinfo><user_export_type>1</user_export_type></myinfo>
            <anime><series_animedb_id>52991</series_animedb_id><series_title><![CDATA[A <b>]]></series_title>
            <my_watched_episodes>12</my_watched_episodes><my_status>On-Hold</my_status></anime>
            <anime><series_animedb_id>1</series_animedb_id><my_status>Plan to Watch</my_status></anime>
            <anime><series_animedb_id>none</series_animedb_id></anime></myanimelist>";
        let (kind, list) = mal_export(text).unwrap();
        assert_eq!((kind, list.len()), (Kind::Anime, 2));
        assert_eq!((list[&52991], list[&1]), ((Status::Paused, 12), (Status::Planned, 0)));
        assert!(mal_export("<html></html>").is_none());
    }

    #[test]
    fn marks_only_move_up() {
        let mark = Mark { status: Status::Planned, progress: 0, score: 0., total: 12 };
        let next = moved(mark.clone(), 5);
        assert_eq!((next.status, next.progress), (Status::Current, 5));
        assert_eq!(moved(next.clone(), 3), next);
        assert_eq!(moved(next, 12).status, Status::Completed);
        let done = Mark { status: Status::Completed, progress: 10, ..mark };
        assert_eq!(moved(done.clone(), 11), done);
        assert_eq!(moved(Mark::default(), 900).status, Status::Current);
    }

    #[test]
    fn reads_what_the_browser_brings_back() {
        let found = answered("GET /?code=a%2Bb&state=x HTTP/1.1\r\nHost: 127.0.0.1\r\n");
        assert_eq!(found[0], ("code".to_owned(), "a+b".to_owned()));
        assert!(answered("GET /favicon.ico HTTP/1.1\r\n").is_empty());
        assert!(answered("GET / HTTP/1.1\r\n").is_empty());
        assert!(answered("").is_empty());
    }

    #[test]
    fn every_status_goes_there_and_back() {
        for status in Status::ALL {
            assert_eq!(Status::of(ANILIST, status.word(ANILIST)), status);
            assert_eq!(Status::of(MANGA_UPDATES, status.word(MANGA_UPDATES)), status);
            assert_eq!(Status::of(mal_words(false), status.word(mal_words(false))), status);
        }
        assert_eq!(Status::of(ANILIST, "REPEATING"), Status::Current);
        assert_eq!(base36(55_099_564_912), "pb8uwds");
    }
}
