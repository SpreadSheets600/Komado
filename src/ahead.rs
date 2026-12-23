//! What comes after the chapter or episode on screen, asked for while that one still is.

use crate::model::{Entry, Work};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Many sources give addresses that end after a quarter of an hour.
const LASTS: Duration = Duration::from_secs(10 * 60);

/// Holds one thing, until it is taken or another takes its place.
pub struct Ahead<T>(Mutex<Option<(String, Instant, T)>>);

impl<T> Default for Ahead<T> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

/// Another source of the same title has other files.
fn name(work: &Work, entry: &Entry) -> String {
    let source = work.link.as_ref().map_or("", |link| &link.source);
    format!("{}|{source}|{}", work.key, entry.url)
}

impl<T> Ahead<T> {
    pub fn keep(&self, work: &Work, entry: &Entry, found: T) {
        *self.0.lock().unwrap() = Some((name(work, entry), Instant::now(), found));
    }

    pub fn take(&self, work: &Work, entry: &Entry) -> Option<T> {
        let name = name(work, entry);
        let (_, at, found) = self.0.lock().unwrap().take_if(|(kept, ..)| *kept == name)?;
        (at.elapsed() < LASTS).then_some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::Ahead;
    use crate::model::{Entry, Work};

    #[test]
    fn gives_only_what_was_kept_and_once() {
        let (ahead, work) = (Ahead::default(), Work::unknown("al:1".into(), 1));
        let entry = |url: &str| serde_json::from_value::<Entry>(serde_json::json!({ "url": url })).unwrap();
        ahead.keep(&work, &entry("/2"), 7);
        assert_eq!(ahead.take(&work, &entry("/3")), None);
        assert_eq!(ahead.take(&work, &entry("/2")), Some(7));
        assert_eq!(ahead.take(&work, &entry("/2")), None);
    }
}
