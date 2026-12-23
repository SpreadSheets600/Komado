//! A number that keeps others out of the app. It guards the screen, not the files.

use crate::app::unlock;
use crate::core::Core;
use crate::input::{FieldEvent, TextField};
use crate::mascot::{Pose, cat};
use crate::pages::browse::field;
use crate::store::Store;
use crate::theme::{DISPLAY, palette};
use crate::ui::*;
use anyhow::{Result, anyhow, ensure};
use gpui::{prelude::*, *};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const PIN: &str = "lock.pin";
/// Wrong ones before each further try has to wait.
const FREE: u32 = 5;
const WAIT: Duration = Duration::from_secs(30);

fn stretched(salt: &[u8], pin: &str) -> String {
    let mut hash = Sha256::digest([salt, pin.as_bytes()].concat());
    // Takes a moment, which makes trying them all slower.
    for _ in 0..50_000 {
        hash = Sha256::digest([&hash[..], salt].concat());
    }
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn is_set(store: &Store) -> bool {
    store.setting(PIN).is_some_and(|kept| !kept.is_empty())
}

/// An empty one takes the lock off.
pub fn set(store: &Store, pin: &str) -> Result<()> {
    if pin.is_empty() {
        return store.set_setting(PIN, "");
    }
    ensure!(pin.len() >= 4 && pin.bytes().all(|byte| byte.is_ascii_digit()), "Use 4 digits or more.");
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(|error| anyhow!("No random numbers: {error}"))?;
    // In hexadecimal, as it is compared and stored.
    let salt: String = salt.iter().map(|byte| format!("{byte:02x}")).collect();
    store.set_setting(PIN, &format!("{salt}:{}", stretched(salt.as_bytes(), pin)))
}

pub fn opens(store: &Store, pin: &str) -> bool {
    let kept = store.setting(PIN).unwrap_or_default();
    kept.split_once(':').is_some_and(|(salt, hash)| stretched(salt.as_bytes(), pin) == hash)
}

/// Whether being away this long locks the app.
pub fn after(store: &Store, away: Duration) -> bool {
    let minutes = store.setting("lock.after").unwrap_or_else(|| "5".into());
    // "start" is for only locking when the app opens.
    is_set(store) && minutes.parse::<u64>().is_ok_and(|minutes| away >= Duration::from_secs(minutes * 60))
}

pub struct Lock {
    field: Entity<TextField>,
    wrong: u32,
    /// No tries before this.
    until: Option<Instant>,
    said: Option<&'static str>,
    _typed: Subscription,
}

impl Lock {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| {
            let mut field = TextField::new("PIN", cx);
            field.secret = true;
            field
        });
        let typed = cx.subscribe_in(&field, window, |lock, _, event, window, cx| {
            if matches!(event, FieldEvent::Submitted) {
                lock.open(window, cx);
            }
        });
        let lock = Self { field, wrong: 0, until: None, said: None, _typed: typed };
        lock.focus(window, cx);
        lock
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.field.focus_handle(cx), cx);
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.until.is_some_and(|until| until > Instant::now()) {
            self.said = Some("Too many wrong ones. Wait half a minute.");
            return cx.notify();
        }
        let pin = self.field.read(cx).text().trim().to_owned();
        self.field.update(cx, |field, cx| field.set_text("", window, cx));
        if opens(&Core::get(cx).store, &pin) {
            return unlock(window, cx);
        }
        self.wrong += 1;
        self.until = (self.wrong >= FREE).then(|| Instant::now() + WAIT);
        self.said = Some("That is not it.");
        cx.notify();
    }
}

impl Render for Lock {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        div().size_full().flex().items_center().justify_center().p(px(24.)).child(
            div()
                .w_full()
                .max_w(px(320.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(16.))
                .child(cat(if self.wrong == 0 { Pose::Sleep } else { Pose::Worry }, 150.))
                .child(
                    div().font_family(DISPLAY).text_size(px(40.)).line_height(relative(1.)).child("Komado is locked"),
                )
                .child(field("key", &self.field, cx).w_full())
                .child(div().h(px(20.)).text_size(px(14.)).text_color(colors.muted).children(self.said))
                .child(
                    button("open", "Open", Some("arrow-right"), Tone::Primary, cx)
                        .on_click(cx.listener(|lock, _, window, cx| lock.open(window, cx))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{after, is_set, opens, set};
    use crate::store::Store;
    use std::time::Duration;

    #[test]
    fn only_the_right_one_opens() {
        let path = std::env::temp_dir().join(format!("komado-lock-{}.db", std::process::id()));
        let store = Store::open(&path).unwrap();
        assert!(!is_set(&store) && !opens(&store, "") && !after(&store, Duration::MAX));
        assert!(set(&store, "12a4").is_err() && set(&store, "123").is_err());
        set(&store, "2580").unwrap();
        assert!(opens(&store, "2580") && !opens(&store, "2581") && !opens(&store, ""));
        assert!(!store.setting("lock.pin").unwrap().contains("2580:"));
        assert!(after(&store, Duration::from_secs(300)) && !after(&store, Duration::from_secs(299)));
        store.set_setting("lock.after", "start").unwrap();
        assert!(!after(&store, Duration::MAX));
        set(&store, "").unwrap();
        assert!(!is_set(&store));
        std::fs::remove_file(path).ok();
    }
}
