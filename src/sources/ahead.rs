use crate::library::model::{Entry, Work};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const LASTS: Duration = Duration::from_secs(10 * 60);

pub struct Ahead<T>(Mutex<Option<(String, Instant, T)>>);

impl<T> Default for Ahead<T> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

fn name(work: &Work, entry: &Entry) -> String {
    let source = work.link.as_ref().map_or("", |link| &link.source);
    format!("{}|{source}|{}", work.key, entry.url)
}

impl<T> Ahead<T> {
    pub fn keep(&self, work: &Work, entry: &Entry, found: T) {
        *self.0.lock().unwrap() = Some((name(work, entry), Instant::now(), found));
    }

    pub fn has(&self, work: &Work, entry: &Entry) -> bool {
        let name = name(work, entry);
        self.0.lock().unwrap().as_ref().is_some_and(|(kept, at, _)| *kept == name && at.elapsed() < LASTS)
    }

    pub fn take(&self, work: &Work, entry: &Entry) -> Option<T> {
        let name = name(work, entry);
        let (_, at, found) = self.0.lock().unwrap().take_if(|(kept, ..)| *kept == name)?;
        (at.elapsed() < LASTS).then_some(found)
    }
}
