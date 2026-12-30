use crate::library::model::Block;
use crate::library::store::now;
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub entry: String,
    pub label: String,
    pub block: usize,
    pub start: usize,
    pub words: String,
    pub color: u8,
    pub note: String,
    pub at: i64,
}

impl Mark {
    pub fn is_kept(&self) -> bool {
        self.at > 0
    }

    pub fn colored(self, color: u8) -> Self {
        Self { color, at: now(), ..self }
    }

    pub fn noted(self, note: String) -> Self {
        Self { note, at: now(), ..self }
    }

    pub fn place(&self, texts: &[String]) -> Option<(usize, Range<usize>)> {
        let there = texts.get(self.block).and_then(|text| text.get(self.start..));
        if there.is_some_and(|text| text.starts_with(&self.words)) {
            return Some((self.block, self.start..self.start + self.words.len()));
        }
        let found = texts.iter().enumerate().filter_map(|(block, text)| Some((block, text.find(&self.words)?)));
        let (block, start) = found.min_by_key(|(block, _)| block.abs_diff(self.block))?;
        Some((block, start..start + self.words.len()))
    }
}

pub fn texts(blocks: &[Block]) -> Vec<String> {
    blocks.iter().map(Block::text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_found_again_when_the_chapter_changed() {
        let mark = Mark {
            entry: "n1".into(),
            label: "Chapter 1".into(),
            block: 1,
            start: 4,
            words: "She left.".into(),
            color: 0,
            note: String::new(),
            at: 1,
        };
        let place = |texts: &[&str]| mark.place(&texts.iter().map(|text| (*text).to_owned()).collect::<Vec<_>>());
        assert_eq!(place(&["One.", "Oh. She left."]), Some((1, 4..13)));
        assert_eq!(place(&["She left.", "By a reader.", "New.", "é é She left. Then"]), Some((0, 0..9)));
        assert_eq!(place(&["One.", "ééé", "She left."]), Some((2, 0..9)));
        assert_eq!(place(&["One."]), None);
    }
}
