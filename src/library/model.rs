use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Kind {
    Anime,
    Manga,
    Novel,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Manga, Self::Novel, Self::Anime];

    pub fn unit(self) -> &'static str {
        match self {
            Kind::Anime => "Episode",
            Kind::Manga | Kind::Novel => "Chapter",
        }
    }

    pub fn shelf(self) -> &'static str {
        match self {
            Kind::Anime => "Anime",
            Kind::Manga => "Manga",
            Kind::Novel => "Novels",
        }
    }

    pub fn verb(self) -> &'static str {
        match self {
            Kind::Anime => "Watch",
            Kind::Manga | Kind::Novel => "Read",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Kind::Anime => "play",
            Kind::Manga => "book-open",
            Kind::Novel => "file-text",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub pkg: String,
    pub source: String,
    pub source_name: String,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub seasons: bool,
}

impl Link {
    pub fn same_source(&self, other: &Link) -> bool {
        (&self.pkg, &self.source) == (&other.pkg, &other.source)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Work {
    pub key: String,
    pub kind: Kind,
    pub title: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub native: Option<String>,
    pub cover: Option<String>,
    pub banner: Option<String>,
    pub color: Option<String>,
    pub blurb: Option<String>,
    #[serde(default)]
    pub credit: Option<String>,
    #[serde(default)]
    pub facts: Vec<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    pub anilist: Option<i64>,
    pub link: Option<Link>,
    #[serde(default)]
    pub origin: Option<Link>,
}

impl Work {
    pub fn origin(&self) -> Option<&Link> {
        self.origin.as_ref().or(self.link.as_ref())
    }

    pub fn is_strip(&self) -> bool {
        let strips = ["manhwa", "manhua", "webtoon", "webtoons", "long strip"];
        self.facts.iter().chain(&self.genres).any(|word| strips.contains(&word.to_lowercase().as_str()))
    }

    pub fn has_ended(&self) -> bool {
        let running = ["Ongoing", "Upcoming", "On hiatus"];
        self.anilist.is_some() && self.facts.iter().all(|fact| !running.contains(&fact.as_str()))
    }

    pub fn unknown(key: String, anilist: i64) -> Self {
        Self {
            key,
            kind: Kind::Anime,
            title: String::new(),
            aliases: Vec::new(),
            native: None,
            cover: None,
            banner: None,
            color: None,
            blurb: None,
            credit: None,
            facts: Vec::new(),
            genres: Vec::new(),
            anilist: Some(anilist),
            link: None,
            origin: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub url: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "unnumbered")]
    pub number: f64,
    #[serde(default)]
    pub uploaded: i64,
    pub scanlator: Option<String>,
    #[serde(alias = "thumbnail")]
    pub preview: Option<String>,
    #[serde(default)]
    pub filler: bool,
}

fn unnumbered() -> f64 {
    -1.
}

impl Entry {
    pub fn numbered(number: f64) -> Self {
        Self {
            url: String::new(),
            name: String::new(),
            number,
            uploaded: 0,
            scanlator: None,
            preview: None,
            filler: false,
        }
    }

    pub fn key(&self) -> String {
        if self.number >= 0. { format!("n{}", self.number) } else { self.url.clone() }
    }

    pub fn aside(&self) -> Option<&'static str> {
        let mut words = self.name.split(|c: char| !c.is_alphanumeric());
        match self.filler {
            true => Some("Filler"),
            false => words.any(|word| word.eq_ignore_ascii_case("recap")).then_some("Recap"),
        }
    }

    pub fn label(&self, kind: Kind) -> String {
        if self.number >= 0. { format!("{} {}", kind.unit(), trim_number(self.number)) } else { self.name.clone() }
    }

    pub fn number_label(&self) -> String {
        if self.number >= 0. { trim_number(self.number) } else { "–".into() }
    }
}

pub fn number_in(name: &str, title: &str) -> Option<f64> {
    let name = name.to_lowercase();
    let mut rest = name.strip_prefix(&title.to_lowercase()).unwrap_or(&name);
    let mut first = None;
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
        let before = rest[..at].trim_end_matches(|c: char| !c.is_alphabetic());
        let word = before.rsplit(|c: char| !c.is_alphabetic()).next().unwrap_or_default();
        let digits = &rest[at..];
        let end = digits.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(digits.len());
        let number = digits[..end].trim_end_matches('.').parse().ok();
        if matches!(word, "c" | "ch" | "chap" | "chapter" | "e" | "ep" | "episode") && number.is_some() {
            return number;
        }
        if !matches!(word, "v" | "vol" | "volume" | "s" | "season") {
            first = first.or(number);
        }
        rest = &digits[end..];
    }
    first
}

pub fn trim_number(number: f64) -> String {
    format!("{}", (number * 100.).round() / 100.)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub entry: String,
    pub label: String,
    pub position: f64,
    pub total: f64,
    pub done: bool,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        if self.done {
            1.
        } else if self.total > 0. {
            (self.position / self.total).clamp(0., 1.) as f32
        } else {
            0.
        }
    }

    pub fn place(&self, kind: Kind) -> String {
        match kind {
            Kind::Anime => format!("{} min left", ((self.total - self.position) / 60.).ceil().max(1.)),
            Kind::Manga if self.total == 0. => format!("page {}", self.position),
            Kind::Manga => format!("page {} of {}", self.position, self.total),
            Kind::Novel => format!("{:.0}%", self.fraction() * 100.),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub kind: BlockKind,
    #[serde(default)]
    pub runs: Vec<Run>,
    pub url: Option<String>,
}

impl Block {
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlockKind {
    Text,
    Heading,
    Quote,
    Break,
    Image,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
}

pub fn story_order(entries: &[Entry]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    if entries.iter().all(|e| e.number >= 0.) {
        order.sort_by(|a, b| entries[*a].number.total_cmp(&entries[*b].number));
    } else {
        order.reverse();
    }
    order
}

pub fn neighbour(entries: &[Entry], ix: usize, forward: bool) -> Option<usize> {
    let order = story_order(entries);
    let at = order.iter().position(|i| *i == ix)?;
    let other = |i: &usize| entries[*i].key() != entries[ix].key();
    if forward { order[at + 1..].iter().copied().find(other) } else { order[..at].iter().rev().copied().find(other) }
}

pub fn following(entries: &[Entry], ix: usize, skips: bool) -> Option<usize> {
    let order = story_order(entries);
    let at = order.iter().position(|i| *i == ix)?;
    let fits = |i: &usize| entries[*i].key() != entries[ix].key() && !(skips && entries[*i].aside().is_some());
    order[at + 1..].iter().copied().find(fits)
}

pub fn resume_index(entries: &[Entry], progress: impl Fn(&str) -> Option<Progress>) -> usize {
    let order = story_order(entries);
    let mut next = 0;
    for (at, ix) in order.iter().enumerate() {
        match progress(&entries[*ix].key()) {
            Some(p) if p.done => next = at + 1,
            Some(p) if p.position > 0. => next = at,
            _ => {}
        }
    }
    order.get(next.min(order.len().saturating_sub(1))).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_numbers_in_names() {
        let of = |name| number_in(name, "Mob Psycho 100");
        assert_eq!(of("Chapter 12"), Some(12.));
        assert_eq!(of("Vol.2 Ch.10.5 - 3 Visits"), Some(10.5));
        assert_eq!(of("S2 E05"), Some(5.));
        assert_eq!(of("Mob Psycho 100 #7"), Some(7.));
        assert_eq!(of("Season 2 - 04 (1080p)"), Some(4.));
        assert_eq!(of("第5話"), Some(5.));
        assert_eq!(of("Extra"), None);
    }

    #[test]
    fn what_is_beside_the_story_is_skipped() {
        let story = r#"[{"url": "1", "number": 1}, {"url": "2", "number": 2, "filler": true},
            {"url": "3", "number": 3, "name": "3 - Recap: the journey"}, {"url": "4", "number": 4, "name": "Recapture"}]"#;
        let entries: Vec<Entry> = serde_json::from_str(story).unwrap();
        assert_eq!(entries.iter().map(Entry::aside).collect::<Vec<_>>(), [None, Some("Filler"), Some("Recap"), None]);
        assert_eq!((following(&entries, 0, false), following(&entries, 0, true)), (Some(1), Some(3)));
        assert_eq!(following(&entries, 3, true), None);
    }
}
