//! Looks for new episodes and chapters of the titles in the library.

use crate::app;
use crate::core::Core;
use crate::downloads;
use crate::extensions::entries;
use crate::model::{Entry, Work};
use crate::overlay::say;
use crate::store::{Saved, now};
use anyhow::{Result, bail};
use futures::{StreamExt, stream};
use gpui::{App, Global, Task};

/// Asked at once. More would only queue in the extensions, which limit how often they ask a site.
const AT_ONCE: usize = 4;
const LAST: &str = "updates.at";

#[derive(Default)]
pub struct Updates {
    done: usize,
    total: usize,
    _task: Option<Task<()>>,
}

impl Global for Updates {}

/// How many titles were looked at, and of how many, while it runs.
pub fn running(cx: &App) -> Option<(usize, usize)> {
    cx.try_global::<Updates>().filter(|updates| updates.done < updates.total).map(|u| (u.done, u.total))
}

/// The choices for how often to look on its own, in hours. Every time the app opens, or never.
pub const EVERY: &[(&str, &str)] =
    &[("0", "Each time"), ("6", "Every 6 hours"), ("12", "Every 12 hours"), ("24", "Once a day"), ("off", "Never")];

/// Looks if it was long enough ago.
pub fn check_if_due(cx: &mut App) {
    let store = &Core::get(cx).store;
    let Ok(hours) = store.setting("updates.every").as_deref().unwrap_or("12").parse::<i64>() else { return };
    let last = store.setting(LAST).and_then(|at| at.parse::<i64>().ok()).unwrap_or(0);
    if now() - last >= hours * 3600 {
        check(false, cx);
    }
}

/// Looks through the whole library, or on its own only through what is not known to have ended.
pub fn check(by_hand: bool, cx: &mut App) {
    if running(cx).is_some() {
        return;
    }
    let core = Core::get(cx);
    let library = core.store.library().unwrap_or_default();
    let only = core.store.setting("updates.only").unwrap_or_default();
    let apart = core.store.lists_with("lists.unasked");
    let due: Vec<Work> = library
        .into_iter()
        .filter(|saved| by_hand || is_due(saved, &only, &apart))
        .map(|saved| saved.work)
        .filter(|work| work.link.as_ref().is_some_and(|link| !link.pkg.is_empty()))
        .collect();
    if due.is_empty() {
        if by_hand {
            say("Nothing to look for: no title in your library has a source yet.", cx);
        }
        return;
    }
    let total = due.len();
    core.store.set_setting(LAST, &now().to_string()).ok();
    let task = cx.spawn(async move |cx| {
        let looks = due.into_iter().map(|work| {
            let core = core.clone();
            async move {
                let found = look(&core, &work).await;
                (work, found)
            }
        });
        let mut looks = stream::iter(looks).buffer_unordered(AT_ONCE);
        let (mut news, mut failed) = (Vec::new(), 0);
        while let Some((work, found)) = looks.next().await {
            let trouble = found.as_ref().err().map(ToString::to_string).unwrap_or_default();
            if let Err(error) = core.store.set_setting(&format!("trouble:{}", work.key), &trouble) {
                log::error!("remembering what did not answer: {error}");
            }
            match found {
                Ok(new) if new.is_empty() => {}
                Ok(new) => news.push((work, new)),
                Err(error) => {
                    failed += 1;
                    log::warn!("looking for more of {}: {error}", work.title);
                }
            }
            cx.update(|cx| {
                cx.global_mut::<Updates>().done += 1;
                app::refresh(cx);
            });
        }
        cx.update(|cx| tell(&news, failed, by_hand, cx));
    });
    cx.set_global(Updates { done: 0, total, _task: Some(task) });
}

/// Which titles are looked at without being asked to.
pub const ONLY: &[(&str, &str)] =
    &[("", "All still running"), ("started", "Those I have started"), ("caught", "Those I am up to date with")];

/// `apart` are the lists nobody looks at on their own.
fn is_due(saved: &Saved, only: &str, apart: &[i64]) -> bool {
    // One without a list yet is worth a look anyway.
    let ended = saved.total > 0 && saved.work.has_ended();
    let wanted = match only {
        "started" => saved.done > 0 || saved.opened > 0,
        "caught" => saved.left() == 0,
        _ => true,
    };
    !ended && wanted && !saved.categories.iter().any(|list| apart.contains(list))
}

/// What is new in the first of a title's sources that answers.
pub async fn look(core: &Core, work: &Work) -> Result<Vec<Entry>> {
    let mut failure = None;
    for link in core.store.links(work)? {
        match entries(core, work.kind, &link).await {
            // Another source may order or number it differently, so only the title's own changes the list.
            Ok(found) if work.link.as_ref() == Some(&link) => return core.store.save_entries(&work.key, &found),
            Ok(found) => {
                let known = core.store.entries(&work.key)?;
                let highest = known.iter().map(|entry| entry.number).fold(-1., f64::max);
                if highest < 0. || found.iter().all(|entry| entry.number <= highest) {
                    continue;
                }
                // The title's page moves it to this source once it is opened.
                let more = found.into_iter().filter(|entry| entry.number > highest);
                let all: Vec<_> = more.chain(known).collect();
                return core.store.save_entries(&work.key, &all);
            }
            Err(error) => {
                failure.get_or_insert(error);
            }
        }
    }
    match failure {
        Some(error) => Err(error),
        None if work.link.is_none() => bail!("It has no source."),
        None => Ok(Vec::new()),
    }
}

fn tell(news: &[(Work, Vec<Entry>)], failed: usize, by_hand: bool, cx: &mut App) {
    let core = Core::get(cx);
    if !news.is_empty() && core.store.setting("updates.notify").as_deref() != Some("0") {
        let body: Vec<_> = news.iter().take(6).map(|(work, new)| line(work, new)).collect();
        notify("New in your library", &body.join("\n"), cx);
    }
    if core.flag("downloads.new") {
        for (work, new) in news {
            if let Err(error) = downloads::add(&core, work, &new.iter().collect::<Vec<_>>()) {
                log::warn!("downloading what is new of {}: {error}", work.title);
            }
        }
    }
    let count: usize = news.iter().map(|(_, new)| new.len()).sum();
    let failures = match failed {
        0 => String::new(),
        1 => " 1 title did not answer.".into(),
        count => format!(" {count} titles did not answer."),
    };
    match count {
        0 if by_hand || failed > 0 => say(format!("Nothing new.{failures}"), cx),
        0 => {}
        1 => say(format!("{}{failures}", line(&news[0].0, &news[0].1)), cx),
        count => say(format!("{count} new episodes and chapters.{failures}"), cx),
    }
    app::refresh(cx);
}

/// "Yotsuba: chapter 12", or how many there are.
fn line(work: &Work, new: &[Entry]) -> String {
    match new {
        [one] => format!("{}: {}", work.title, one.label(work.kind).to_lowercase()),
        many => format!("{}: {} new {}s", work.title, many.len(), work.kind.unit().to_lowercase()),
    }
}

/// A notification of the system's own.
pub fn notify(title: &str, body: &str, cx: &App) {
    #[cfg(not(target_os = "android"))]
    cx.show_system_notification(gpui::SystemNotification {
        tag: "komado".into(),
        title: title.to_owned().into(),
        body: body.to_owned().into(),
        actions: Vec::new(),
    });
    #[cfg(target_os = "android")]
    {
        let _ = cx;
        crate::android::notify(title, body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_only_where_it_should() {
        let work = Work { facts: vec!["Ongoing".into()], ..Work::unknown("al:1".into(), 1) };
        let saved = |total, done, lists: &[i64]| Saved {
            work: work.clone(),
            opened: 0,
            found: 0,
            total,
            done,
            kept: 0,
            trouble: None,
            categories: lists.to_vec(),
        };
        assert!(is_due(&saved(9, 0, &[]), "", &[]));
        assert!(!is_due(&saved(9, 0, &[]), "started", &[]) && is_due(&saved(9, 1, &[]), "started", &[]));
        assert!(!is_due(&saved(9, 8, &[]), "caught", &[]) && is_due(&saved(9, 9, &[]), "caught", &[]));
        assert!(!is_due(&saved(9, 9, &[1, 2]), "", &[2]));
        let ended = Saved { work: Work::unknown("al:2".into(), 2), ..saved(9, 0, &[]) };
        assert!(!is_due(&ended, "", &[]) && is_due(&Saved { total: 0, ..ended }, "", &[]));
    }
}
