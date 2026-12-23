//! Discovery: what is airing, trending and popular, from AniList's public API.

use crate::core::Core;
use crate::model::{Kind, Work};
use crate::store::now;
use anyhow::{Result, anyhow, bail, ensure};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

pub const API: &str = "https://graphql.anilist.co";
const HOUR: i64 = 3600;

const CARD: &str = "fragment card on Media {
    id type format countryOfOrigin status seasonYear startDate { year } episodes chapters averageScore genres
    title { romaji english native } synonyms
    coverImage { extraLarge color } bannerImage description(asHtml: false)
    studios(isMain: true) { nodes { name } } staff(perPage: 1, sort: RELEVANCE) { nodes { name { full } } }
}";

/// A list of titles AniList keeps: a shelf, and the whole of it behind "See all".
pub struct Listing {
    pub id: &'static str,
    pub title: &'static str,
    pub kind: Kind,
    /// What its query asks for, besides the kind.
    filter: &'static str,
}

impl Listing {
    fn filter(&self) -> String {
        let (season, year) = season(now());
        format!("type: {}, {}", media_type(self.kind), self.filter)
            .replace("$season", season)
            .replace("$year", &year.to_string())
    }

    /// How long it stays true, in seconds.
    fn lasts(&self) -> i64 {
        if self.filter.contains("TRENDING") { 6 * HOUR } else { 48 * HOUR }
    }
}

const fn listing(id: &'static str, title: &'static str, kind: Kind, filter: &'static str) -> Listing {
    Listing { id, title, kind, filter }
}

/// The first of each kind is what the app opens with.
pub const LISTINGS: &[Listing] = &[
    listing("anime", "Trending anime", Kind::Anime, "sort: TRENDING_DESC"),
    listing("season", "This season", Kind::Anime, "sort: POPULARITY_DESC, season: $season, seasonYear: $year"),
    listing("films", "Popular films", Kind::Anime, "sort: POPULARITY_DESC, format: MOVIE"),
    listing("best-anime", "Best-rated anime", Kind::Anime, "sort: SCORE_DESC"),
    listing("manga", "Trending manga", Kind::Manga, "sort: TRENDING_DESC, format_not: NOVEL"),
    listing("ongoing", "Popular ongoing", Kind::Manga, "sort: POPULARITY_DESC, format_not: NOVEL, status: RELEASING"),
    listing("manhwa", "Trending manhwa", Kind::Manga, "sort: TRENDING_DESC, format_not: NOVEL, countryOfOrigin: KR"),
    listing("best-manga", "Best-rated manga", Kind::Manga, "sort: SCORE_DESC, format_not: NOVEL"),
    listing("novels", "Trending novels", Kind::Novel, "sort: TRENDING_DESC, format: NOVEL"),
    listing("ongoing-novels", "Ongoing novels", Kind::Novel, "sort: POPULARITY_DESC, format: NOVEL, status: RELEASING"),
    listing("best-novels", "Best-rated novels", Kind::Novel, "sort: SCORE_DESC, format: NOVEL"),
];

pub fn listings(kind: impl Into<Option<Kind>>) -> impl Iterator<Item = &'static Listing> {
    let kind = kind.into();
    LISTINGS.iter().filter(move |listing| kind.is_none_or(|kind| listing.kind == kind))
}

/// AniList has novels among the manga, as a format.
pub fn media_type(kind: Kind) -> &'static str {
    if kind == Kind::Anime { "ANIME" } else { "MANGA" }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    id: i64,
    #[serde(rename = "type")]
    kind: Kind,
    format: Option<String>,
    country_of_origin: Option<String>,
    status: Option<String>,
    season_year: Option<i64>,
    start_date: Option<Date>,
    episodes: Option<i64>,
    chapters: Option<i64>,
    average_score: Option<i64>,
    #[serde(default, deserialize_with = "nullable")]
    genres: Vec<String>,
    title: Names,
    #[serde(default, deserialize_with = "nullable")]
    synonyms: Vec<String>,
    cover_image: Option<Cover>,
    banner_image: Option<String>,
    description: Option<String>,
    studios: Option<Studios>,
    staff: Option<Staff>,
    // Only the title page asks for these.
    #[serde(default, deserialize_with = "nullable")]
    streaming_episodes: Vec<Still>,
    relations: Option<Relations>,
    recommendations: Option<Recommendations>,
    characters: Option<Cast>,
    next_airing_episode: Option<Next>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Date {
    year: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Names {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cover {
    extra_large: Option<String>,
    color: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Studios {
    nodes: Vec<Studio>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Studio {
    name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Staff {
    nodes: Vec<Person>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Person {
    name: PersonName,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PersonName {
    full: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Still {
    title: Option<String>,
    thumbnail: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Relations {
    nodes: Vec<Media>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Recommendations {
    nodes: Vec<Recommended>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recommended {
    media_recommendation: Option<Media>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Cast {
    edges: Vec<Role>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Role {
    role: Option<String>,
    node: Option<Character>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Character {
    name: PersonName,
    image: Option<Portrait>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Portrait {
    large: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Next {
    episode: i64,
    airing_at: i64,
}

fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(from: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

impl Media {
    fn work(&self) -> Work {
        let kind = if self.format.as_deref() == Some("NOVEL") { Kind::Novel } else { self.kind };
        let names = &self.title;
        let title = names.english.as_ref().or(names.romaji.as_ref()).or(names.native.as_ref());
        let title = title.cloned().unwrap_or_else(|| format!("#{}", self.id));
        let mut aliases: Vec<String> = names.romaji.iter().chain(&self.synonyms).cloned().collect();
        aliases.retain(|name| *name != title && name.is_ascii());

        let year = self.season_year.or_else(|| self.start_date.as_ref()?.year);
        let length = match kind {
            Kind::Anime => self.episodes.filter(|n| *n > 1).map(|n| format!("{n} episodes")),
            Kind::Manga | Kind::Novel => self.chapters.filter(|n| *n > 1).map(|n| format!("{n} chapters")),
        };
        let status = match self.status.as_deref() {
            Some("RELEASING") => Some("Ongoing"),
            Some("NOT_YET_RELEASED") => Some("Upcoming"),
            Some("HIATUS") => Some("On hiatus"),
            Some("CANCELLED") => Some("Cancelled"),
            _ => None,
        };
        let credit = match kind {
            Kind::Anime => self.studios.as_ref().and_then(|studios| Some(studios.nodes.first()?.name.clone())),
            Kind::Manga | Kind::Novel => self.staff.as_ref().and_then(|staff| staff.nodes.first()?.name.full.clone()),
        };
        let cover = self.cover_image.as_ref();
        Work {
            key: format!("al:{}", self.id),
            kind,
            title,
            aliases,
            native: names.native.clone(),
            cover: cover.and_then(|c| c.extra_large.clone()),
            banner: self.banner_image.clone(),
            color: cover.and_then(|c| c.color.clone()),
            blurb: self.description.as_deref().map(plain_text),
            credit,
            facts: [
                self.format.as_deref().map(|format| format_name(format, self.country_of_origin.as_deref())),
                year.map(|year| year.to_string()),
                length,
                status.map(str::to_owned),
                self.average_score.map(|score| format!("{score}%")),
            ]
            .into_iter()
            .flatten()
            .collect(),
            genres: self.genres.clone(),
            anilist: Some(self.id),
            link: None,
            origin: None,
        }
    }
}

fn format_name(format: &str, country: Option<&str>) -> String {
    match format {
        "MANGA" if country == Some("KR") => "Manhwa".into(),
        "MANGA" if matches!(country, Some("CN" | "TW")) => "Manhua".into(),
        "TV_SHORT" => "TV short".into(),
        "ONE_SHOT" => "One shot".into(),
        "MOVIE" => "Film".into(),
        "SPECIAL" => "Special".into(),
        "MUSIC" => "Music".into(),
        "MANGA" => "Manga".into(),
        "NOVEL" => "Novel".into(),
        other => other.to_owned(),
    }
}

/// AniList descriptions carry a little HTML, those of some sources Markdown.
pub fn plain_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("**", "");
    let lines: Vec<_> = out.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    lines.join("\n")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Airing {
    pub work: Work,
    pub episode: i64,
    pub at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Discover {
    pub airing: Vec<Airing>,
    /// The start of each listing, by its id.
    pub lists: HashMap<String, Vec<Work>>,
    /// When each was asked for.
    #[serde(default)]
    at: HashMap<String, i64>,
}

const AIRING: &str = "airing";

impl Discover {
    fn is_old(&self, id: &str, lasts: i64) -> bool {
        self.at.get(id).is_none_or(|at| now() - at >= lasts)
    }

    fn airing_is_old(&self) -> bool {
        self.is_old(AIRING, 2 * HOUR)
    }

    pub fn is_fresh(&self) -> bool {
        !self.airing_is_old() && LISTINGS.iter().all(|listing| !self.is_old(listing.id, listing.lasts()))
    }

    pub fn list(&self, listing: &Listing) -> &[Work] {
        self.lists.get(listing.id).map_or(&[], Vec::as_slice)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Details {
    pub work: Option<Work>,
    /// Stills by episode number.
    pub stills: Vec<(f64, String)>,
    pub related: Vec<Work>,
    pub similar: Vec<Work>,
    /// Names, what they are to the story, and portraits.
    pub cast: Vec<(String, String, Option<String>)>,
    /// The episode that airs next, and when.
    pub next: Option<(i64, i64)>,
}

// Asking

/// AniList answers only so many lists a minute, 30 as this is written. It counts every list a
/// question names and every title a change saves, so putting them in one question saves nothing.
struct Budget {
    limit: u32,
    spent: VecDeque<(Instant, u32)>,
    /// AniList said to come back then.
    closed: Option<Instant>,
}

static BUDGET: Mutex<Budget> = Mutex::new(Budget { limit: 30, spent: VecDeque::new(), closed: None });

/// What is left alone by questions nobody waits for, so that the screens can still ask.
pub const SPARE: u32 = 12;

impl Budget {
    fn used(&self) -> u32 {
        self.spent.iter().map(|(_, cost)| cost).sum()
    }

    /// Spends `cost` and returns zero, or how long to wait before trying again.
    fn spend(&mut self, now: Instant, cost: u32, spare: u32) -> Duration {
        // A little more than a minute, for the time a question is on its way.
        const MINUTE: Duration = Duration::from_secs(62);
        if let Some(until) = self.closed.filter(|until| *until > now) {
            return until - now;
        }
        while self.spent.front().is_some_and(|(at, _)| *at + MINUTE <= now) {
            self.spent.pop_front();
        }
        match self.spent.front() {
            Some((oldest, _)) if self.used() + cost + spare > self.limit => *oldest + MINUTE - now,
            _ => {
                self.spent.push_back((now, cost));
                Duration::ZERO
            }
        }
    }

    /// Others behind the same address spend from the same.
    fn learn(&mut self, now: Instant, limit: u32, left: u32) {
        self.limit = limit;
        let others = limit.saturating_sub(left).saturating_sub(self.used());
        if others > 0 {
            self.spent.push_back((now, others));
        }
    }
}

/// Asks AniList once there is room for it. `cost` is the number of lists in the question or of
/// titles it saves. Blocks, for up to a few minutes when much is asked at once.
pub fn ask(core: &Core, token: Option<&str>, cost: u32, spare: u32, body: &Value) -> Result<(u16, Value)> {
    for _ in 0..3 {
        loop {
            let wait = BUDGET.lock().unwrap().spend(Instant::now(), cost, spare);
            if wait.is_zero() {
                break;
            }
            std::thread::sleep(wait);
        }
        let mut request = core.http.post(&core.anilist).header("Accept", "application/json");
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let answer = request.config().http_status_as_error(false).build().send_json(body);
        let mut answer = answer.map_err(|_| anyhow!("Could not reach AniList. Check your connection."))?;
        let header = |name: &str| answer.headers().get(name)?.to_str().ok()?.parse::<u32>().ok();
        let (limit, left, retry) =
            (header("x-ratelimit-limit"), header("x-ratelimit-remaining"), header("retry-after"));
        let status = answer.status().as_u16();
        let mut budget = BUDGET.lock().unwrap();
        if status == 429 {
            budget.closed = Some(Instant::now() + Duration::from_secs(retry.unwrap_or(60).clamp(1, 120).into()));
            continue;
        }
        if let (Some(limit), Some(left)) = (limit, left) {
            budget.learn(Instant::now(), limit, left);
        }
        drop(budget);
        return Ok((status, answer.body_mut().read_json().unwrap_or(Value::Null)));
    }
    bail!("AniList is busy. Try again in a minute.")
}

/// A query that asks for `...card`, with what that is.
pub fn with_card(query: &str) -> String {
    format!("{query} {CARD}")
}

fn query(core: &Core, cost: u32, query: &str, variables: Value) -> Result<Value> {
    match ask(core, None, cost, 1, &json!({ "query": with_card(query), "variables": variables }))? {
        (200, mut answer) => Ok(answer["data"].take()),
        (status, _) => bail!("AniList answered with error {status}."),
    }
}

pub fn works(value: &Value) -> Vec<Work> {
    let rows = value.as_array().into_iter().flatten();
    rows.filter_map(|row| Some(Media::deserialize(row).ok()?.work())).collect()
}

fn airings(rows: &Value) -> Vec<Airing> {
    let rows = rows.as_array().into_iter().flatten().filter(|row| row["media"]["isAdult"] != true);
    let airing = |row: &Value| {
        Some(Airing {
            work: Media::deserialize(&row["media"]).ok()?.work(),
            episode: row["episode"].as_i64()?,
            at: row["airingAt"].as_i64()?,
        })
    };
    rows.filter_map(airing).collect()
}

/// Everything that airs in the day after `from`.
pub fn airing_day(core: &Core, from: i64) -> Result<Vec<Airing>> {
    let page = |name: &str, page: usize| {
        format!(
            "{name}: Page(page: {page}, perPage: 50) {{
                airingSchedules(airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) {{
                    episode airingAt media {{ ...card isAdult }} }} }}"
        )
    };
    let data = query(
        core,
        2,
        &format!("query ($from: Int, $to: Int) {{ {} {} }}", page("first", 1), page("second", 2)),
        json!({ "from": from - 1, "to": from + 86_400 }),
    )?;
    let part = |name: &str| airings(&data[name]["airingSchedules"]);
    Ok([part("first"), part("second")].concat())
}

/// Year, month and day.
pub fn civil(at: i64) -> (i64, i64, i64) {
    // Days since 1970 to a civil date (Howard Hinnant's algorithm).
    let z = at.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

/// The month decides the season, as AniList counts them.
fn season(at: i64) -> (&'static str, i64) {
    let (year, month, _) = civil(at);
    let name = match month {
        1..=3 => "WINTER",
        4..=6 => "SPRING",
        7..=9 => "SUMMER",
        _ => "FALL",
    };
    (name, year)
}

/// Asks again for what is old in `known`.
pub fn discover(core: &Core, mut known: Discover) -> Result<Discover> {
    let at = now();
    let old: Vec<&Listing> = LISTINGS.iter().filter(|listing| known.is_old(listing.id, listing.lasts())).collect();
    let mut parts: Vec<String> = old
        .iter()
        .enumerate()
        .map(|(ix, listing)| {
            format!("list{ix}: Page(perPage: 24) {{ media(isAdult: false, {}) {{ ...card }} }}", listing.filter())
        })
        .collect();
    let airing = known.airing_is_old();
    if airing {
        let (from, to) = (at - HOUR, at + 24 * HOUR);
        parts.push(format!(
            "airing: Page(perPage: 40) {{
                airingSchedules(airingAt_greater: {from}, airingAt_lesser: {to}, sort: TIME) {{
                    episode airingAt media {{ ...card isAdult }} }} }}"
        ));
    }
    if parts.is_empty() {
        return Ok(known);
    }
    let data = query(core, parts.len() as u32, &format!("{{ {} }}", parts.join("\n")), json!({}))?;
    for (ix, listing) in old.iter().enumerate() {
        known.lists.insert(listing.id.into(), works(&data[format!("list{ix}")]["media"]));
        known.at.insert(listing.id.into(), at);
    }
    if airing {
        known.airing = airings(&data[AIRING]["airingSchedules"]).into_iter().take(24).collect();
        known.at.insert(AIRING.into(), at);
    }
    Ok(known)
}

/// A page of a listing, and whether there are more.
pub fn browse(core: &Core, listing: &Listing, page: usize) -> Result<(Vec<Work>, bool)> {
    results(core, "$page: Int", &listing.filter(), json!({ "page": page }))
}

/// What one may want a title at random to be. AniList's own names.
pub const GENRES: [&str; 13] = [
    "Action",
    "Adventure",
    "Comedy",
    "Drama",
    "Fantasy",
    "Horror",
    "Mystery",
    "Psychological",
    "Romance",
    "Sci-Fi",
    "Slice of Life",
    "Sports",
    "Thriller",
];

/// A number below `below`, any of them.
pub fn roll(below: usize) -> usize {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    (u64::from_le_bytes(bytes) % below as u64) as usize
}

/// Well-liked titles in no order, out of all there are, without those in the library.
pub fn lucky(core: &Core, kind: Kind, genre: Option<&'static str>) -> Result<Vec<Work>> {
    let format = match kind {
        Kind::Anime => "format_not: MUSIC",
        Kind::Manga => "format_not: NOVEL",
        Kind::Novel => "format: NOVEL",
    };
    let genre_is = genre.map(|genre| format!(", genre: \"{genre}\"")).unwrap_or_default();
    let filter =
        format!("type: {}, {format}{genre_is}, sort: POPULARITY_DESC, averageScore_greater: 64", media_type(kind));
    // How many pages there are, AniList does not say truly.
    let mut last = match (kind, genre) {
        (Kind::Novel, None) => 10,
        (Kind::Novel, _) => 4,
        (_, None) => 50,
        (_, _) => 10,
    };
    loop {
        let page = 1 + roll(last);
        let (mut found, _) = results(core, "$page: Int", &filter, json!({ "page": page }))?;
        found.retain(|work| !core.store.in_library(&work.key).unwrap_or_default());
        if !found.is_empty() {
            shuffle(&mut found);
            return Ok(found);
        }
        ensure!(page > 1, "AniList has nothing like that. Try another genre.");
        last = page / 2;
    }
}

fn shuffle<T>(all: &mut [T]) {
    for end in (1..all.len()).rev() {
        all.swap(end, roll(end + 1));
    }
}

/// A page of results, and whether there are more.
pub fn search(core: &Core, kind: Option<Kind>, text: &str, page: usize) -> Result<(Vec<Work>, bool)> {
    let only = match kind {
        None => "",
        Some(Kind::Anime) => "type: ANIME, ",
        Some(Kind::Manga) => "type: MANGA, format_not: NOVEL, ",
        Some(Kind::Novel) => "type: MANGA, format: NOVEL, ",
    };
    let filter = format!("{only}search: $search, sort: SEARCH_MATCH");
    results(core, "$page: Int, $search: String", &filter, json!({ "page": page, "search": text }))
}

fn results(core: &Core, declared: &str, filter: &str, variables: Value) -> Result<(Vec<Work>, bool)> {
    let key = format!("list:{filter}:{variables}");
    if let Some((found, _)) = core.store.cached(&key).filter(|(_, age)| *age < 6 * HOUR) {
        return Ok(found);
    }
    let data = query(
        core,
        1,
        &format!(
            "query ({declared}) {{ Page(page: $page, perPage: 40) {{ pageInfo {{ hasNextPage }}
                media(isAdult: false, {filter}) {{ ...card }} }} }}"
        ),
        variables,
    )?;
    let found = (works(&data["Page"]["media"]), data["Page"]["pageInfo"]["hasNextPage"] == true);
    core.store.cache(&key, &found)?;
    Ok(found)
}

pub fn details(core: &Core, id: i64) -> Result<Details> {
    let mut data = query(
        core,
        1,
        "query ($id: Int) { Media(id: $id) { ...card idMal streamingEpisodes { title thumbnail }
            nextAiringEpisode { episode airingAt }
            characters(perPage: 16, sort: [ROLE, RELEVANCE]) { edges { role node { name { full } image { large } } } }
            relations { nodes { ...card } }
            recommendations(perPage: 16, sort: RATING_DESC) { nodes { mediaRecommendation { ...card } } } } }",
        json!({ "id": id }),
    )?;
    core.store.cache(&mal_key(id), &data["Media"]["idMal"].as_i64())?;
    let media: Media = serde_json::from_value(data["Media"].take())?;
    let stills = media.streaming_episodes.iter().filter_map(|still| {
        // "Episode 12 - The Hero's Party"
        let title = still.title.as_deref()?.strip_prefix("Episode ")?;
        let number = title.split(|c: char| !c.is_ascii_digit() && c != '.').next()?.parse().ok()?;
        Some((number, still.thumbnail.clone()?))
    });
    let similar = media.recommendations.iter().flat_map(|r| &r.nodes);
    let cast = media.characters.iter().flat_map(|cast| &cast.edges).filter_map(|edge| {
        let role = match edge.role.as_deref() {
            Some("MAIN") => "Main",
            Some("SUPPORTING") => "Supporting",
            _ => "Background",
        };
        let who = edge.node.as_ref()?;
        Some((who.name.full.clone()?, role.to_owned(), who.image.as_ref()?.large.clone()))
    });
    Ok(Details {
        work: Some(media.work()),
        stills: stills.collect(),
        cast: cast.collect(),
        next: media.next_airing_episode.as_ref().map(|next| (next.episode, next.airing_at)),
        related: media
            .relations
            .iter()
            .flat_map(|r| &r.nodes)
            .filter(|m| !matches!(m.format.as_deref(), Some("MUSIC")))
            .map(Media::work)
            .collect(),
        similar: similar.filter_map(|r| Some(r.media_recommendation.as_ref()?.work())).collect(),
    })
}

fn mal_key(id: i64) -> String {
    format!("mal:{id}")
}

/// The title's number on MyAnimeList, which AniSkip and others go by.
pub fn mal_id(core: &Core, work: &Work) -> Result<Option<i64>> {
    let Some(id) = work.anilist else { return Ok(None) };
    if let Some((found, _)) = core.store.cached::<Option<i64>>(&mal_key(id)) {
        return Ok(found);
    }
    let body = json!({ "query": "query ($id: Int) { Media(id: $id) { idMal } }", "variables": { "id": id } });
    let (status, answer) = ask(core, None, 1, 1, &body)?;
    ensure!(status == 200, "AniList answered with error {status}.");
    let found = answer["data"]["Media"]["idMal"].as_i64();
    core.store.cache(&mal_key(id), &found)?;
    Ok(found)
}

/// The titles with these numbers on MyAnimeList.
pub fn by_mal_ids(core: &Core, kind: Kind, ids: &[i64]) -> Result<Vec<(i64, Work)>> {
    let mut out = Vec::new();
    for some in ids.chunks(50) {
        let data = query(
            core,
            1,
            "query ($ids: [Int], $type: MediaType) { Page(perPage: 50) {
                media(idMal_in: $ids, type: $type) { idMal ...card } } }",
            json!({ "ids": some, "type": media_type(kind) }),
        )?;
        let rows = data["Page"]["media"].as_array().into_iter().flatten();
        out.extend(rows.filter_map(|row| Some((row["idMal"].as_i64()?, Media::deserialize(row).ok()?.work()))));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_within_the_limit() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut budget = Budget { limit: 30, spent: VecDeque::new(), closed: None };
        assert_eq!(budget.spend(start, 12, 1), Duration::ZERO);
        assert_eq!(budget.spend(after(10), 6, SPARE), Duration::ZERO);
        assert_eq!(budget.spend(after(10), 1, SPARE), Duration::from_secs(52), "the rest is for the screens");
        assert_eq!(budget.spend(after(10), 11, 1), Duration::ZERO);
        assert_eq!(budget.spend(after(20), 1, 1), Duration::from_secs(42), "all of it is spent");
        assert_eq!(budget.spend(after(62), 11, 1), Duration::ZERO, "the first is a minute ago");
        budget.learn(after(63), 30, 0);
        assert_eq!((budget.used(), budget.spent.len()), (30, 4), "someone else spent the last two");
        budget.closed = Some(after(300));
        assert_eq!(budget.spend(after(200), 1, 0), Duration::from_secs(100));
        assert_eq!(budget.spend(after(301), 40, 0), Duration::ZERO, "what never fits is asked anyway");
    }

    #[test]
    fn everything_has_its_turn() {
        let mut first = std::collections::HashSet::new();
        for _ in 0..400 {
            let mut all = [1, 2, 3, 4];
            shuffle(&mut all);
            first.insert(all[0]);
            all.sort();
            assert_eq!(all, [1, 2, 3, 4]);
        }
        assert_eq!(first.len(), 4);
    }

    #[test]
    fn seasons() {
        assert_eq!(season(1_798_000_000), ("FALL", 2026)); // 22 December 2026
        assert_eq!(season(1_798_761_600), ("WINTER", 2027)); // 1 January 2027
        assert_eq!(season(1_709_164_800), ("WINTER", 2024)); // 29 February 2024
        assert_eq!(season(0), ("WINTER", 1970));
        assert_eq!(civil(1_709_164_800), (2024, 2, 29));
        assert_eq!(civil(1_798_761_599), (2026, 12, 31));
    }

    #[test]
    fn descriptions_become_plain_text() {
        assert_eq!(plain_text("A <i>hero</i>&#039;s end.<br><br>\n\n**Source:** X"), "A hero's end.\nSource: X");
    }

    #[test]
    fn sparse_media_still_makes_a_card() {
        let row = json!({ "id": 5, "type": "MANGA", "title": { "romaji": "Yotsuba to!" }, "genres": null });
        let work = Media::deserialize(&row).unwrap().work();
        assert_eq!((work.key.as_str(), work.title.as_str()), ("al:5", "Yotsuba to!"));
        assert!(work.facts.is_empty() && work.aliases.is_empty());
        let row = json!({ "id": 6, "type": "MANGA", "format": "NOVEL", "title": {} });
        assert_eq!(Media::deserialize(&row).unwrap().work().kind, Kind::Novel);
    }
}
