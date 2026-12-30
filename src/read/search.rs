use crate::core::Core;
use crate::library::downloads::{self, File};
use crate::library::model::Work;
use crate::library::store::Saved;
use anyhow::{Context as _, Result, ensure};
use std::{
    cmp::{Ordering, Reverse},
    collections::HashMap,
    fs,
    ops::Range,
    path::PathBuf,
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const FROM: &str = "https://huggingface.co/minishlab/potion-base-8M/resolve/bf8b056651a2c21b8d2565580b8569da283cab23";
const ROWS: &str = "model.safetensors";
const VOCABULARY: &str = "vocab.txt";
const FILES: [File; 2] = [
    (ROWS, 30_236_760, "f65d0f325faadc1e121c319e2faa41170d3fa07d8c89abd48ca5358d9a223de2"),
    (VOCABULARY, 219_690, "1394523a67ddd404a825428018c0582a6998bcfa044ecbcbf1f4d71adb94c61c"),
];
const WIDE: usize = 256;
const LONGEST_WORD: usize = 100;
const ALIKE: f32 = 0.2;
const MOST: usize = 100;
const MOST_ALIKE: usize = 10;
const MOST_OWN: usize = 20;

fn folded(text: &str) -> (String, Vec<usize>) {
    let (mut out, mut places) = (String::with_capacity(text.len()), Vec::with_capacity(text.len()));
    for (at, c) in text.char_indices() {
        for c in std::iter::once(c).nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase) {
            let c = match c {
                '’' | '‘' => '\'',
                '“' | '”' => '"',
                c if c.is_whitespace() => ' ',
                c => c,
            };
            if c != ' ' || !out.ends_with(' ') {
                out.push(c);
                places.resize(out.len(), at);
            }
        }
    }
    (out, places)
}

pub fn fold(text: &str) -> String {
    folded(text).0.trim().to_owned()
}

fn find(text: &str, asked: &str) -> Option<Range<usize>> {
    let (folded, places) = folded(text);
    let start = folded.find(asked)?;
    let last = places[start + asked.len() - 1];
    Some(places[start]..last + text[last..].chars().next()?.len_utf8())
}

fn split(text: &str) -> Vec<String> {
    fold(text).split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

fn slips(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![(0..=b.len()).collect::<Vec<_>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let change = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut least = change.min(rows[i - 1][j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            row.push(least);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

fn is_slip(asked: &str, word: &str) -> bool {
    let long = asked.chars().count();
    let allowed = match long {
        0..=3 => return false,
        4..=7 => 1,
        _ => 2,
    };
    let start: String = word.chars().take(long).collect();
    slips(asked, word) <= allowed || slips(asked, &start) <= allowed
}

pub struct Titled {
    names: Vec<(String, Vec<String>)>,
    about: Vec<String>,
}

impl Titled {
    fn new(work: &Work, about: &[&str]) -> Self {
        let names = std::iter::once(&work.title).chain(&work.native).chain(&work.aliases);
        let about = work.genres.iter().chain(&work.credit).map(String::as_str).chain(about.iter().copied());
        Self {
            names: names.map(|name| split(name)).map(|words| (words.concat(), words)).collect(),
            about: about.flat_map(split).collect(),
        }
    }

    fn fit(&self, asked: &[String], slips: bool) -> Option<usize> {
        let whole = asked.concat();
        let whole = self.names.iter().filter_map(|(name, _)| match name.find(&whole)? {
            0 if name.len() == whole.len() => Some(100),
            0 => Some(60),
            _ => Some(20),
        });
        let each = asked.iter().map(|asked| {
            let of_name = self.names.iter().flat_map(|(_, words)| words).filter_map(|word| match word.find(asked) {
                Some(0) if word.len() == asked.len() => Some(28),
                Some(0) => Some(24),
                Some(_) => Some(16),
                None => (slips && is_slip(asked, word)).then_some(8),
            });
            let of_rest = self.about.iter().filter_map(|word| word.starts_with(asked).then_some(12));
            of_name.chain(of_rest).max()
        });
        whole.max().max(each.sum::<Option<usize>>().map(|sum| sum / asked.len()))
    }
}

pub fn titled(library: &[Saved], lists: &[(i64, String)], note: impl Fn(&str) -> String) -> Vec<Titled> {
    let known = library.iter().map(|saved| {
        let note = note(&saved.work.key);
        let lists = lists.iter().filter(|(id, _)| saved.categories.contains(id)).map(|(_, name)| name.as_str());
        Titled::new(&saved.work, &lists.chain([note.as_str()]).collect::<Vec<_>>())
    });
    known.collect()
}

pub fn titles(known: &[Titled], among: &[usize], asked: &str) -> Option<HashMap<usize, usize>> {
    let asked = split(asked);
    if asked.is_empty() {
        return None;
    }
    let found = |slips: bool| -> HashMap<usize, usize> {
        among.iter().filter_map(|ix| Some((*ix, known[*ix].fit(&asked, slips)?))).collect()
    };
    Some(Some(found(false)).filter(|found| !found.is_empty()).unwrap_or_else(|| found(true)))
}

pub fn in_library(core: &Core, asked: &str, fits: impl Fn(&Work) -> bool) -> Vec<Work> {
    let mut library = core.store.library().unwrap_or_default();
    library.retain(|saved| fits(&saved.work));
    let known = titled(&library, &core.store.categories().unwrap_or_default(), |key| core.store.own(key).note);
    let mut among: Vec<usize> = (0..library.len()).collect();
    let Some(found) = titles(&known, &among, asked) else { return Vec::new() };
    among.retain(|ix| found.contains_key(ix));
    among.sort_by_key(|ix| (Reverse(found[ix]), Reverse(library[*ix].opened)));
    among.into_iter().take(MOST_OWN).map(|ix| library[ix].work.clone()).collect()
}

pub struct Chapter {
    pub ix: usize,
    pub texts: Vec<String>,
    folded: Vec<String>,
}

impl Chapter {
    pub fn new(ix: usize, texts: Vec<String>) -> Self {
        Self { ix, folded: texts.iter().map(|text| folded(text).0).collect(), texts }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub ix: usize,
    pub block: usize,
    pub before: String,
    pub words: String,
    pub after: String,
}

impl Hit {
    fn new(chapter: &Chapter, block: usize, range: Range<usize>) -> Self {
        let text = &chapter.texts[block];
        let start = text[..range.start].char_indices().rev().take(60).last().map_or(range.start, |(at, _)| at);
        let start =
            if start == 0 { 0 } else { text[start..range.start].find(' ').map_or(start, |space| start + space + 1) };
        let end = text[range.end..].char_indices().nth(160).map_or(text.len(), |(at, _)| range.end + at);
        let end = if end == text.len() {
            end
        } else {
            text[range.end..end].rfind(' ').map_or(end, |space| range.end + space)
        };
        let cut = if start > 0 { "…" } else { "" };
        let more = if end < text.len() { "…" } else { "" };
        Self {
            ix: chapter.ix,
            block,
            before: format!("{cut}{}", &text[start..range.start]),
            words: text[range.clone()].to_owned(),
            after: format!("{}{more}", &text[range.end..end]),
        }
    }
}

pub fn words(chapters: &[Chapter], asked: &str) -> Vec<Hit> {
    let asked = fold(asked);
    if asked.is_empty() {
        return Vec::new();
    }
    let every: Vec<&str> = asked.split(' ').collect();
    let (mut whole, mut scattered) = (Vec::new(), Vec::new());
    for chapter in chapters {
        for (block, text) in chapter.folded.iter().enumerate() {
            let (sought, found) = if text.contains(&asked) {
                (asked.as_str(), &mut whole)
            } else if every.len() > 1 && every.iter().all(|word| text.contains(word)) {
                (*every.iter().max_by_key(|word| word.len()).unwrap_or(&every[0]), &mut scattered)
            } else {
                continue;
            };
            if found.len() < MOST
                && let Some(range) = find(&chapter.texts[block], sought)
            {
                found.push(Hit::new(chapter, block, range));
            }
        }
    }
    whole.extend(scattered);
    whole.truncate(MOST);
    whole
}

pub struct Meaning {
    vocabulary: HashMap<String, usize>,
    rows: Vec<f32>,
}

fn folder(core: &Core) -> PathBuf {
    core.data.join("meaning")
}

pub fn size() -> u64 {
    FILES.iter().map(|(_, size, _)| size).sum()
}

pub fn is_here(core: &Core) -> bool {
    downloads::are_here(&folder(core), &FILES)
}

pub fn fetch(core: &Core, told: impl Fn(f32)) -> Result<()> {
    downloads::fetch_files(core, &folder(core), FROM, &FILES, told)
}

pub fn remove(core: &Core) -> Result<()> {
    Ok(fs::remove_dir_all(folder(core))?)
}

impl Meaning {
    pub fn open(core: &Core) -> Result<Self> {
        let folder = folder(core);
        let vocabulary = fs::read_to_string(folder.join(VOCABULARY))?;
        let vocabulary: HashMap<_, _> =
            vocabulary.lines().enumerate().map(|(ix, word)| (word.to_owned(), ix)).collect();
        let bytes = fs::read(folder.join(ROWS))?;
        let (long, rest) = bytes.split_first_chunk().context("The search by meaning is damaged.")?;
        let rows = rest.get(u64::from_le_bytes(*long) as usize..).context("The search by meaning is damaged.")?;
        let rows: Vec<f32> = rows.as_chunks().0.iter().map(|four| f32::from_le_bytes(*four)).collect();
        ensure!(rows.len() == vocabulary.len() * WIDE, "The search by meaning is damaged.");
        Ok(Self { vocabulary, rows })
    }

    fn pieces(&self, text: &str) -> Vec<usize> {
        let (text, _) = folded(text);
        let mut found = Vec::new();
        let mut word = String::new();
        for c in text.chars().chain([' ']) {
            if c.is_alphanumeric() && !is_chinese(c) {
                word.push(c);
                continue;
            }
            found.extend(self.word(&std::mem::take(&mut word)));
            if c != ' ' {
                found.extend(self.vocabulary.get(c.encode_utf8(&mut [0; 4]) as &str));
            }
        }
        found
    }

    fn word(&self, word: &str) -> Vec<usize> {
        if word.chars().count() > LONGEST_WORD {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut start = 0;
        while start < word.len() {
            let ends = word[start..].char_indices().rev().map(|(at, c)| start + at + c.len_utf8());
            let known = ends.into_iter().find_map(|end| {
                let piece = &word[start..end];
                let ix =
                    if start == 0 { self.vocabulary.get(piece) } else { self.vocabulary.get(&format!("##{piece}")) };
                Some((end, *ix?))
            });
            let Some((end, ix)) = known else { return Vec::new() };
            found.push(ix);
            start = end;
        }
        found
    }

    pub fn of(&self, text: &str) -> Vec<f32> {
        let mut sum = vec![0.; WIDE];
        for ix in self.pieces(text) {
            sum.iter_mut().zip(&self.rows[ix * WIDE..]).for_each(|(sum, value)| *sum += value);
        }
        let long = sum.iter().map(|value| value * value).sum::<f32>().sqrt();
        if long > 0. {
            sum.iter_mut().for_each(|value| *value /= long);
        }
        sum
    }

    pub fn all(&self, chapters: &[Chapter]) -> Vec<Vec<Vec<f32>>> {
        chapters.iter().map(|chapter| chapter.texts.iter().map(|text| self.of(text)).collect()).collect()
    }
}

pub fn alike(chapters: &[Chapter], all: &[Vec<Vec<f32>>], asked: &[f32]) -> Vec<Hit> {
    let mut found = Vec::new();
    for (chapter, rows) in chapters.iter().zip(all) {
        for (block, row) in rows.iter().enumerate() {
            let near: f32 = row.iter().zip(asked).map(|(a, b)| a * b).sum();
            if near > ALIKE {
                found.push((near, chapter, block));
            }
        }
    }
    found.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
    found.into_iter().take(MOST_ALIKE).map(|(_, chapter, block)| Hit::new(chapter, block, 0..0)).collect()
}

fn is_chinese(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{2fa1f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_as_people_type_them() {
        let texts = ["", "“Où est Élodie?”  he  asked.", "각하, 가자.", "The door. Then he closed it."];
        let chapters = [Chapter::new(4, texts.map(str::to_owned).to_vec())];
        let found =
            |asked: &str| words(&chapters, asked).into_iter().map(|hit| (hit.block, hit.words)).collect::<Vec<_>>();
        assert_eq!(found("ou EST elodie"), [(1, "Où est Élodie".to_owned())]);
        assert_eq!(found("elodie?\" he asked"), [(1, "Élodie?”  he  asked".to_owned())]);
        assert_eq!(found("closed door"), [(3, "closed".to_owned())]);
        assert_eq!(found("가"), [(2, "각".to_owned())]);
        assert!(found("  ").is_empty() && found("window").is_empty());
    }

    #[test]
    fn titles_are_found_as_people_remember_them() {
        let known = [
            ("Frieren: Beyond Journey's End", &["Sousou no Frieren"][..], "Adventure"),
            ("One Piece", &[], "Adventure"),
            ("Pokémon", &["ポケットモンスター"], "Comedy"),
            ("The Apothecary Diaries", &["Kusuriya no Hitorigoto"], "Mystery later"),
        ];
        let known = known.map(|(title, aliases, about)| Titled {
            names: std::iter::once(&title).chain(aliases).map(|name| (split(name).concat(), split(name))).collect(),
            about: split(about),
        });
        let found = |asked: &str| {
            let mut found: Vec<_> = titles(&known, &[0, 1, 2, 3], asked).unwrap().into_iter().collect();
            found.sort_by_key(|(ix, score)| (Reverse(*score), *ix));
            found.into_iter().map(|(ix, _)| ix).collect::<Vec<_>>()
        };
        assert_eq!(found("journey frieren"), [0]);
        assert_eq!(found("frierne"), [0]);
        assert_eq!(found("onepiece"), [1]);
        assert_eq!(found("pokemon"), [2]);
        assert_eq!(found("モンスター"), [2]);
        assert_eq!(found("apotecary"), [3]);
        assert_eq!(found("adventure"), [0, 1]);
        assert_eq!(found("later diaries"), [3]);
        assert!(found("bleach").is_empty());
        assert!(titles(&known, &[0], " - ").is_none());
    }

    #[test]
    fn words_become_the_pieces_the_model_knows() {
        let known = ["[PAD]", "[UNK]", "cafe", "un", "##read", "##able", ",", "人", "##r"];
        let vocabulary = known.iter().enumerate().map(|(ix, word)| ((*word).to_owned(), ix)).collect();
        let rows = (0..known.len()).flat_map(|ix| (0..WIDE).map(move |at| f32::from(at == ix))).collect();
        let meaning = Meaning { vocabulary, rows };
        assert_eq!(meaning.pieces("Café, unreadable 人人 unknown"), [2, 6, 3, 4, 5, 7, 7]);
        assert_eq!(meaning.of("CAFE")[2], 1.);
        assert!(meaning.of("nothing").iter().all(|value| *value == 0.));
    }
}
