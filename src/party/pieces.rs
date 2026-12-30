use super::share::{Body, Reply};
use anyhow::Result;
use std::{
    collections::VecDeque,
    io::{self, Read},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

const LONGEST: u64 = 24 << 20;
const MOST: u64 = 64 << 20;
const PATIENCE: Duration = Duration::from_secs(20);
const LIST_LASTS: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Got {
    bytes: Vec<u8>,
    whole: Option<bool>,
}

struct Piece {
    reply: Reply,
    until: Option<Instant>,
    got: Mutex<Got>,
    grew: Condvar,
}

impl Piece {
    fn fill(&self, mut body: Body, length: u64) {
        let mut part = vec![0; 64 << 10];
        let whole = loop {
            match body.read(&mut part) {
                Ok(0) => break true,
                Ok(read) => self.got.lock().unwrap().bytes.extend_from_slice(&part[..read]),
                Err(error) => {
                    log::info!("a shared piece broke off: {error}");
                    break false;
                }
            }
            self.grew.notify_all();
        };
        let mut got = self.got.lock().unwrap();
        got.whole = Some(whole && got.bytes.len() as u64 == length);
        self.grew.notify_all();
    }

    fn is_good(&self) -> bool {
        self.until.is_none_or(|until| Instant::now() < until) && self.got.lock().unwrap().whole != Some(false)
    }
}

struct Tap {
    piece: Arc<Piece>,
    at: usize,
}

impl Read for Tap {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let mut got = self.piece.got.lock().unwrap();
        loop {
            if self.at < got.bytes.len() {
                let read = (&got.bytes[self.at..]).read(into)?;
                self.at += read;
                return Ok(read);
            }
            match got.whole {
                Some(true) => return Ok(0),
                Some(false) => return Err(io::ErrorKind::UnexpectedEof.into()),
                None => {}
            }
            let (next, waited) = self.piece.grew.wait_timeout(got, PATIENCE).unwrap();
            got = next;
            if waited.timed_out() && self.at == got.bytes.len() && got.whole.is_none() {
                got.whole = Some(false);
                self.piece.grew.notify_all();
            }
        }
    }
}

type Slot = Arc<Mutex<Option<Arc<Piece>>>>;

struct Place {
    key: String,
    slot: Slot,
    length: u64,
}

#[derive(Default)]
pub struct Pieces(Mutex<VecDeque<Place>>);

impl Pieces {
    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    pub fn get(&self, key: &str, fetch: impl FnOnce() -> Result<(Reply, Body)>) -> Result<(Reply, Body)> {
        let slot = self.slot(key);
        let mut slot = slot.lock().unwrap();
        if let Some(piece) = slot.as_ref().filter(|piece| piece.is_good()) {
            return Ok((piece.reply.clone(), Box::new(Tap { piece: piece.clone(), at: 0 })));
        }
        *slot = None;
        let fetched = fetch();
        let length = fetched.as_ref().ok().and_then(|(reply, _)| reply.length.filter(|_| reply.status < 300));
        let Some(length) = length.filter(|length| (1..=LONGEST).contains(length)) else {
            self.0.lock().unwrap().retain(|place| place.key != key);
            return fetched;
        };
        let (reply, body) = fetched?;
        let until = reply.is_list().then(|| Instant::now() + LIST_LASTS);
        let piece = Arc::new(Piece { reply: reply.clone(), until, got: Mutex::default(), grew: Condvar::new() });
        *slot = Some(piece.clone());
        self.make_room(key, length);
        let filled = piece.clone();
        std::thread::Builder::new().name("party-piece".into()).spawn(move || filled.fill(body, length))?;
        Ok((reply, Box::new(Tap { piece, at: 0 })))
    }

    fn slot(&self, key: &str) -> Slot {
        let mut places = self.0.lock().unwrap();
        if let Some(place) = places.iter().find(|place| place.key == key) {
            return place.slot.clone();
        }
        let slot = Slot::default();
        places.push_back(Place { key: key.into(), slot: slot.clone(), length: 0 });
        slot
    }

    fn make_room(&self, key: &str, length: u64) {
        let mut places = self.0.lock().unwrap();
        if let Some(place) = places.iter_mut().find(|place| place.key == key) {
            place.length = length;
        }
        while places.len() > 1 && places.iter().map(|place| place.length).sum::<u64>() > MOST {
            places.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn reply(length: u64) -> Reply {
        Reply { status: 200, length: Some(length), ..Reply::default() }
    }

    #[test]
    fn a_piece_is_fetched_once_and_again_when_it_broke_off() {
        let pieces = Pieces::default();
        let read = |bytes: &'static [u8], length: u64| {
            let mut fetched = false;
            let (_, mut body) = pieces
                .get("1.ts bytes=0-", || {
                    fetched = true;
                    Ok((reply(length), Box::new(Cursor::new(bytes))))
                })
                .unwrap();
            let mut all = Vec::new();
            (body.read_to_end(&mut all).is_ok(), fetched, all)
        };
        assert_eq!(read(b"01234", 10), (false, true, b"01234".into()));
        assert_eq!(read(b"0123456789", 10), (true, true, b"0123456789".into()));
        assert_eq!(read(b"", 10), (true, false, b"0123456789".into()));
        pieces.clear();
        assert_eq!(read(b"abc", 3), (true, true, b"abc".into()));

        let mut fetches = 0;
        for _ in 0..2 {
            let film = || {
                fetches += 1;
                Ok((reply(LONGEST + 1), Box::new(std::io::empty()) as Body))
            };
            pieces.get("film", film).unwrap();
        }
        assert_eq!(fetches, 2, "a whole film is not kept in memory");
    }
}
