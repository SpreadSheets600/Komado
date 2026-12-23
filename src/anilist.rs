//! Discovery: what is airing, trending and popular, from AniList's public API.

use crate::core::Core;
use crate::model::{Kind, Work};
use crate::store::now;
use anyhow::{Result, anyhow};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const API: &str = "https://graphql.anilist.co";

const CARD: &str = "fragment card on Media {
    id type format status seasonYear startDate { year } episodes chapters averageScore genres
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

const fn listing(id: &'static str, title: &'static str, kind: Kind, filter: &'static str) -> Listing {
    Listing { id, title, kind, filter }
}

/// The first of each kind is what the app opens with.
pub const LISTINGS: &[Listing] = &[
    listing("shows", "Trending shows", Kind::Anime, "sort: TRENDING_DESC"),
    listing("season", "This season", Kind::Anime, "sort: POPULARITY_DESC, season: $season, seasonYear: $year"),
    listing("films", "Popular films", Kind::Anime, "sort: POPULARITY_DESC, format: MOVIE"),
    listing("best-shows", "Best-rated shows", Kind::Anime, "sort: SCORE_DESC"),
    listing("comics", "Trending comics", Kind::Manga, "sort: TRENDING_DESC, format_not: NOVEL"),
    listing("ongoing", "Popular ongoing", Kind::Manga, "sort: POPULARITY_DESC, format_not: NOVEL, status: RELEASING"),
    listing("manhwa", "Trending manhwa", Kind::Manga, "sort: TRENDING_DESC, format_not: NOVEL, countryOfOrigin: KR"),
    listing("best-comics", "Best-rated comics", Kind::Manga, "sort: SCORE_DESC, format_not: NOVEL"),
    listing("novels", "Trending novels", Kind::Novel, "sort: TRENDING_DESC, format: NOVEL"),
    listing(
        "ongoing-novels",
        "Popular ongoing",
        Kind::Novel,
        "sort: POPULARITY_DESC, format: NOVEL, status: RELEASING",
    ),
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
        let names = &self.title;
        let title = names.english.as_ref().or(names.romaji.as_ref()).or(names.native.as_ref());
        let title = title.cloned().unwrap_or_else(|| format!("#{}", self.id));
        let mut aliases: Vec<String> = names.romaji.iter().chain(&self.synonyms).cloned().collect();
        aliases.retain(|name| *name != title && name.is_ascii());

        let year = self.season_year.or_else(|| self.start_date.as_ref()?.year);
        let kind = if self.format.as_deref() == Some("NOVEL") { Kind::Novel } else { self.kind };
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
                self.format.as_deref().map(format_name),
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

fn format_name(format: &str) -> String {
    match format {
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
}

impl Discover {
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

/// A query that asks for `...card`, with what that is.
pub fn with_card(query: &str) -> String {
    format!("{query} {CARD}")
}

fn query(core: &Core, query: &str, variables: Value) -> Result<Value> {
    let body = json!({ "query": with_card(query), "variables": variables });
    let mut answer: Value = core
        .http
        .post(API)
        .send_json(&body)
        .map_err(|error| match error {
            ureq::Error::StatusCode(429) => anyhow!("AniList is busy. Try again in a minute."),
            ureq::Error::StatusCode(code) => anyhow!("AniList answered with error {code}."),
            _ => anyhow!("Could not reach AniList. Check your connection."),
        })?
        .body_mut()
        .read_json()?;
    Ok(answer["data"].take())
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

pub fn discover(core: &Core) -> Result<Discover> {
    let at = now();
    let (season, year) = season(at);
    let lists: String = LISTINGS
        .iter()
        .enumerate()
        .map(|(ix, listing)| {
            let kind = media_type(listing.kind);
            format!(
                "list{ix}: Page(perPage: 24) {{ media(type: {kind}, isAdult: false, {}) {{ ...card }} }}\n",
                listing.filter
            )
        })
        .collect();
    let data = query(
        core,
        &format!(
            "query ($season: MediaSeason, $year: Int, $from: Int, $to: Int) {{
                airing: Page(perPage: 40) {{ airingSchedules(airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) {{
                    episode airingAt media {{ ...card isAdult }} }} }}
                {lists} }}"
        ),
        json!({ "season": season, "year": year, "from": at - 3_600, "to": at + 86_400 }),
    )?;
    let list = |(ix, listing): (usize, &Listing)| (listing.id.to_owned(), works(&data[format!("list{ix}")]["media"]));
    Ok(Discover {
        airing: airings(&data["airing"]["airingSchedules"]).into_iter().take(24).collect(),
        lists: LISTINGS.iter().enumerate().map(list).collect(),
    })
}

/// A page of a listing, and whether there are more.
pub fn browse(core: &Core, listing: &Listing, page: usize) -> Result<(Vec<Work>, bool)> {
    let (season, year) = season(now());
    let variables = json!({ "page": page, "season": season, "year": year });
    // GraphQL refuses variables a query declares and does not use.
    let seasonal = if listing.filter.contains("$season") { ", $season: MediaSeason, $year: Int" } else { "" };
    let filter = format!("type: {}, {}", media_type(listing.kind), listing.filter);
    results(core, &format!("$page: Int{seasonal}"), &filter, variables)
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
    let data = query(
        core,
        &format!(
            "query ({declared}) {{ Page(page: $page, perPage: 40) {{ pageInfo {{ hasNextPage }}
                media(isAdult: false, {filter}) {{ ...card }} }} }}"
        ),
        variables,
    )?;
    Ok((works(&data["Page"]["media"]), data["Page"]["pageInfo"]["hasNextPage"] == true))
}

pub fn details(core: &Core, id: i64) -> Result<Details> {
    let mut data = query(
        core,
        "query ($id: Int) { Media(id: $id) { ...card streamingEpisodes { title thumbnail }
            nextAiringEpisode { episode airingAt }
            characters(perPage: 16, sort: [ROLE, RELEVANCE]) { edges { role node { name { full } image { large } } } }
            relations { nodes { ...card } }
            recommendations(perPage: 16, sort: RATING_DESC) { nodes { mediaRecommendation { ...card } } } } }",
        json!({ "id": id }),
    )?;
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

/// The title's number on MyAnimeList, which AniSkip and others go by.
pub fn mal_id(core: &Core, work: &Work) -> Result<Option<i64>> {
    let Some(id) = work.anilist else { return Ok(None) };
    let key = format!("mal:{id}");
    if let Some((found, _)) = core.store.cached::<Option<i64>>(&key) {
        return Ok(found);
    }
    let body = json!({ "query": "query ($id: Int) { Media(id: $id) { idMal } }", "variables": { "id": id } });
    let answer: Value = core.http.post(API).send_json(&body)?.body_mut().read_json()?;
    let found = answer["data"]["Media"]["idMal"].as_i64();
    core.store.cache(&key, &found)?;
    Ok(found)
}

/// The titles with these numbers on MyAnimeList.
pub fn by_mal_ids(core: &Core, kind: Kind, ids: &[i64]) -> Result<Vec<(i64, Work)>> {
    let mut out = Vec::new();
    for (ix, some) in ids.chunks(50).enumerate() {
        if ix > 0 {
            // AniList answers 30 questions a minute.
            std::thread::sleep(std::time::Duration::from_millis(2100));
        }
        let data = query(
            core,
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
