use super::{Act, Down, HOST, Party, State, Up, share::Place};
use crate::library::model::{Block, BlockKind, Kind};
use crate::look::art::{ArtKey, Fit, Origin};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub number: u64,
    pub kind: Kind,
    pub title: String,
    pub label: String,
    pub previous: bool,
    pub next: bool,
    pub strip: bool,
    pub right_to_left: bool,
    pub pages: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub book: u64,
    pub count: u32,
    pub who: u8,
    pub at: f32,
}

pub enum Contents {
    Pages(Vec<Origin>),
    Text { blocks: Vec<Block>, pictures: Vec<Origin> },
}

impl Party {
    fn lend_page(&self, origin: Origin) -> String {
        self.library.add(Place::Page(ArtKey { origin, fit: Fit::Page }), &Arc::default())
    }

    fn lend_contents(&self, contents: Contents) -> Result<Vec<String>> {
        let (mut blocks, pictures) = match contents {
            Contents::Pages(pages) => return Ok(pages.into_iter().map(|page| self.lend_page(page)).collect()),
            Contents::Text { blocks, pictures } => (blocks, pictures),
        };
        let drawn = blocks.iter_mut().filter(|block| block.kind == BlockKind::Image);
        for (block, picture) in drawn.zip(pictures) {
            block.url = Some(self.lend_page(picture));
        }
        let text = serde_json::to_vec(&blocks)?;
        Ok(vec![self.library.add(Place::Text(text.into()), &Arc::default())])
    }

    pub fn open_book(&self, book: Book, contents: Contents, at: f32) -> Result<u64> {
        ensure!(self.hosts, "Only who started the party chooses what is read.");
        self.library.clear();
        let pages = self.lend_contents(contents)?;
        let mut state = self.state.lock().unwrap();
        if state.show.take().is_some() {
            self.tell_guests(&state, |_| Down::Show(None));
        }
        state.shows += 1;
        state.between = false;
        state.wishes.clear();
        state.places.clear();
        state.places.insert(HOST, at);
        let number = state.shows;
        state.turn = Turn { book: number, count: 0, who: HOST, at };
        state.book = Some(Box::new(Book { number, pages, ..book }));
        self.tell_guests(&state, |_| Down::Book(state.book.clone()));
        self.tell_guests(&state, |_| Down::Turn(state.turn));
        self.tell_places(&state);
        drop(state);
        self.watch(true);
        self.changed();
        Ok(number)
    }

    pub fn close_book(&self) {
        let mut state = self.state.lock().unwrap();
        if self.hosts && self.drop_book(&mut state) {
            self.library.clear();
            drop(state);
            self.watch(false);
            self.changed();
        }
    }

    pub(super) fn drop_book(&self, state: &mut State) -> bool {
        let open = state.book.take().is_some();
        if open {
            state.places.clear();
            self.tell_guests(state, |_| Down::Book(None));
        }
        open
    }

    pub(super) fn tell_places(&self, state: &State) {
        self.tell_guests(state, |_| Down::Places(state.places.iter().map(|(who, at)| (*who, *at)).collect()));
    }

    pub fn book(&self) -> Option<Book> {
        let mut book = *self.state.lock().unwrap().book.clone()?;
        if !self.hosts {
            let home = self.home.lock().unwrap();
            book.pages.iter_mut().for_each(|page| *page = format!("{home}{page}"));
        }
        Some(book)
    }

    pub fn book_number(&self) -> Option<u64> {
        self.state.lock().unwrap().book.as_ref().map(|book| book.number)
    }

    pub fn lent(&self, name: &str) -> String {
        format!("{}{name}", self.home.lock().unwrap())
    }

    pub fn turn(&self) -> Turn {
        self.state.lock().unwrap().turn
    }

    pub fn places(&self) -> Vec<(u8, f32)> {
        self.state.lock().unwrap().places.iter().map(|(who, at)| (*who, *at)).collect()
    }

    pub fn read_at(&self, book: u64, at: f32, leads: bool) {
        if self.hosts {
            self.turned(HOST, book, at, leads);
        } else {
            self.ask(Up::At { book, at, leads });
        }
    }

    pub(super) fn turned(&self, who: u8, book: u64, at: f32, leads: bool) {
        let mut state = self.state.lock().unwrap();
        if !at.is_finite() || at < 0. || state.book.as_ref().is_none_or(|open| open.number != book) {
            return;
        }
        state.places.insert(who, at);
        if leads {
            state.turn = Turn { book, count: state.turn.count + 1, who, at };
            self.tell_guests(&state, |_| Down::Turn(state.turn));
        }
        self.tell_places(&state);
        drop(state);
        self.changed();
    }

    pub fn ask_beside(&self, book: u64, forward: bool) {
        self.ask(Up::Beside { book, forward });
    }

    pub(super) fn beside(&self, who: u8, book: u64, forward: bool) {
        let mut state = self.state.lock().unwrap();
        let open = state.book.as_ref().filter(|open| open.number == book);
        if !open.is_some_and(|open| if forward { open.next } else { open.previous }) {
            return;
        }
        state.wishes.push(if forward { Act::Next } else { Act::Previous });
        drop(state);
        self.changed();
        self.announce(who, if forward { "chose the next chapter" } else { "chose the chapter before" });
    }
}

pub fn read_text(bytes: &[u8]) -> Result<Vec<Block>> {
    serde_json::from_slice(bytes).context("This chapter could not be read.")
}
