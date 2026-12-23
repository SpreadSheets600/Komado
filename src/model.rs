use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Kind {
    Anime,
    Manga,
    Novel,
}

impl Kind {
    /// In the order they are offered.
    pub const ALL: [Self; 3] = [Self::Manga, Self::Novel, Self::Anime];

    pub fn unit(self) -> &'static str {
        match self {
            Kind::Anime => "Episode",
            Kind::Manga | Kind::Novel => "Chapter",
        }
    }

    /// What the tab with these is called.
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

/// Where a title's episodes or chapters come from: one source of an installed extension.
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

/// A series, from AniList or straight from a source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Work {
    /// `al:<id>` or `src:<source>:<url>`.
    pub key: String,
    pub kind: Kind,
    pub title: String,
    /// Other names to look for it by.
    #[serde(default)]
    pub aliases: Vec<String>,
    pub native: Option<String>,
    pub cover: Option<String>,
    pub banner: Option<String>,
    pub color: Option<String>,
    pub blurb: Option<String>,
    /// The studio, or the author.
    #[serde(default)]
    pub credit: Option<String>,
    /// Short facts: format, year, score.
    #[serde(default)]
    pub facts: Vec<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    pub anilist: Option<i64>,
    pub link: Option<Link>,
    /// The source the title and its cover are from, once its chapters or episodes come from another.
    #[serde(default)]
    pub origin: Option<Link>,
}

impl Work {
    pub fn origin(&self) -> Option<&Link> {
        self.origin.as_ref().or(self.link.as_ref())
    }

    /// Drawn to be scrolled through, as far as anyone says.
    pub fn is_strip(&self) -> bool {
        let strips = ["manhwa", "manhua", "webtoon", "webtoons", "long strip"];
        self.facts.iter().chain(&self.genres).any(|word| strips.contains(&word.to_lowercase().as_str()))
    }

    /// AniList says when a title is still running.
    pub fn has_ended(&self) -> bool {
        let running = ["Ongoing", "Upcoming", "On hiatus"];
        self.anilist.is_some() && self.facts.iter().all(|fact| !running.contains(&fact.as_str()))
    }

    /// A title known only by its AniList number, until its page has loaded.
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

/// An episode or a chapter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub url: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "unnumbered")]
    pub number: f64,
    /// Milliseconds since 1970, 0 when the source does not say.
    #[serde(default)]
    pub uploaded: i64,
    pub scanlator: Option<String>,
    #[serde(alias = "thumbnail")]
    pub preview: Option<String>,
}

fn unnumbered() -> f64 {
    -1.
}

impl Entry {
    /// One known only by its number, until a source lists it.
    pub fn numbered(number: f64) -> Self {
        Self { url: String::new(), name: String::new(), number, uploaded: 0, scanlator: None, preview: None }
    }

    /// Progress follows the number, so it survives switching to another source.
    pub fn key(&self) -> String {
        if self.number >= 0. { format!("n{}", self.number) } else { self.url.clone() }
    }

    /// "Episode 5", or the source's own name for one without a number.
    pub fn label(&self, kind: Kind) -> String {
        if self.number >= 0. { format!("{} {}", kind.unit(), trim_number(self.number)) } else { self.name.clone() }
    }

    pub fn number_label(&self) -> String {
        if self.number >= 0. { trim_number(self.number) } else { "–".into() }
    }
}

/// The number in a name such as "Vol.2 Ch.10.5 - The Second Visit". Many sources leave finding it
/// to the app.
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

/// Sources send numbers as 32-bit floats: 10.1 arrives as 10.100000381.
pub fn trim_number(number: f64) -> String {
    format!("{}", (number * 100.).round() / 100.)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub entry: String,
    pub label: String,
    /// Seconds watched, or the page or paragraph reached.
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

    /// "4 min left", "page 3 of 20" or "40%".
    pub fn place(&self, kind: Kind) -> String {
        match kind {
            Kind::Anime => format!("{} min left", ((self.total - self.position) / 60.).ceil().max(1.)),
            // Backups of other apps do not say how many pages there are.
            Kind::Manga if self.total == 0. => format!("page {}", self.position),
            Kind::Manga => format!("page {} of {}", self.position, self.total),
            Kind::Novel => format!("{:.0}%", self.fraction() * 100.),
        }
    }
}

/// A piece of a novel's chapter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub kind: BlockKind,
    #[serde(default)]
    pub runs: Vec<Run>,
    /// Where a picture is, or the name of its file in a download.
    pub url: Option<String>,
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

/// Words in one style.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
}

/// Indices from the first entry to the last, whatever order the source lists them in.
pub fn story_order(entries: &[Entry]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    if entries.iter().all(|e| e.number >= 0.) {
        order.sort_by(|a, b| entries[*a].number.total_cmp(&entries[*b].number));
    } else {
        // Sources list the newest first.
        order.reverse();
    }
    order
}

/// The entry after `ix` in the story, or before it. Skips other uploads of the same one.
pub fn neighbour(entries: &[Entry], ix: usize, forward: bool) -> Option<usize> {
    let order = story_order(entries);
    let at = order.iter().position(|i| *i == ix)?;
    let other = |i: &usize| entries[*i].key() != entries[ix].key();
    if forward { order[at + 1..].iter().copied().find(other) } else { order[..at].iter().rev().copied().find(other) }
}

/// The entry to open next: the one left half-way, else the first after the last finished.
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

    fn entry(number: f64) -> Entry {
        Entry { url: format!("/{number}"), ..Entry::numbered(number) }
    }

    #[test]
    fn resumes_where_it_should() {
        let entries = [entry(3.), entry(2.), entry(1.)];
        let state = |done: &'static [&'static str], half: &'static str| {
            move |key: &str| {
                let is_done = done.contains(&key);
                (is_done || key == half).then(|| Progress { position: 5., done: is_done, ..Default::default() })
            }
        };
        assert_eq!(resume_index(&entries, state(&[], "")), 2, "starts at the first");
        assert_eq!(resume_index(&entries, state(&["n1"], "")), 1, "moves to the next");
        assert_eq!(resume_index(&entries, state(&["n1"], "n2")), 1, "returns to a half-read one");
        assert_eq!(resume_index(&entries, state(&["n1", "n2", "n3"], "")), 0, "stays on the last");
        assert_eq!(resume_index(&[], state(&[], "")), 0);
    }

    #[test]
    fn next_skips_other_uploads_of_the_same_chapter() {
        let entries = [entry(3.), entry(2.), entry(2.), entry(1.)];
        assert_eq!(neighbour(&entries, 3, true), Some(1));
        assert_eq!(neighbour(&entries, 1, true), Some(0));
        assert_eq!(neighbour(&entries, 0, true), None);
        assert_eq!(neighbour(&entries, 2, false), Some(3));
    }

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
    fn numbers_lose_float_noise() {
        assert_eq!(trim_number(10.100000381), "10.1");
        assert_eq!(trim_number(12.), "12");
    }
}
