use gpui::{Canvas, Styled, canvas};
use std::{
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

const EVERY: Duration = Duration::from_secs(5);
const SMOOTH: Duration = Duration::from_micros(16_667);

static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("KOMADO_MEASURE").is_some());
static FRAMES: Mutex<(Option<Instant>, Vec<Duration>)> = Mutex::new((None, Vec::new()));

pub fn frame() -> Option<Canvas<()>> {
    let began = ON.then(Instant::now)?;
    Some(canvas(|_, _, _| (), move |_, _, _, _| count(began.elapsed())).absolute().size_0())
}

fn count(took: Duration) {
    let (since, frames) = &mut *FRAMES.lock().unwrap();
    frames.push(took);
    if since.get_or_insert_with(Instant::now).elapsed() < EVERY {
        return;
    }
    frames.sort();
    let at = |part: usize| frames[(frames.len() * part / 100).min(frames.len() - 1)].as_secs_f64() * 1000.;
    let late = frames.iter().filter(|took| **took > SMOOTH).count();
    log::info!("{} frames, middle {:.1} ms, slowest {:.1} ms, {late} late", frames.len(), at(50), at(99));
    frames.clear();
    *since = None;
}
