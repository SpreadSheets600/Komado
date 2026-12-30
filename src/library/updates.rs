use crate::app;
use crate::core::Core;
use crate::library::downloads;
use crate::library::model::{Entry, Work};
use crate::library::store::{Saved, now};
use crate::look::overlay::say;
use crate::sources::extensions::entries;
use anyhow::{Result, bail};
use futures::{StreamExt, stream};
use gpui::{App, Global, Task};

const AT_ONCE: usize = 4;
const LAST: &str = "updates.at";

#[derive(Default)]
pub struct Updates {
    done: usize,
    total: usize,
    _task: Option<Task<()>>,
}

impl Global for Updates {}

pub fn running(cx: &App) -> Option<(usize, usize)> {
    cx.try_global::<Updates>().filter(|updates| updates.done < updates.total).map(|u| (u.done, u.total))
}

pub const EVERY: &[(&str, &str)] =
    &[("0", "Each time"), ("6", "Every 6 hours"), ("12", "Every 12 hours"), ("24", "Once a day"), ("off", "Never")];

pub fn check_if_due(cx: &mut App) {
    let store = &Core::get(cx).store;
    let Ok(hours) = store.setting("updates.every").as_deref().unwrap_or("12").parse::<i64>() else { return };
    let last = store.setting(LAST).and_then(|at| at.parse::<i64>().ok()).unwrap_or(0);
    if now() - last >= hours * 3600 {
        check(false, cx);
    }
}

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

pub const ONLY: &[(&str, &str)] =
    &[("", "All still running"), ("started", "Those I have started"), ("caught", "Those I am up to date with")];

fn is_due(saved: &Saved, only: &str, apart: &[i64]) -> bool {
    let ended = saved.total > 0 && saved.work.has_ended();
    let wanted = match only {
        "started" => saved.done > 0 || saved.opened > 0,
        "caught" => saved.left() == 0,
        _ => true,
    };
    !ended && wanted && !saved.categories.iter().any(|list| apart.contains(list))
}

pub async fn look(core: &Core, work: &Work) -> Result<Vec<Entry>> {
    let mut failure = None;
    for link in core.store.tries(work)? {
        match entries(core, work.kind, &link).await {
            Ok(found) if work.link.as_ref() == Some(&link) => return core.store.save_entries(&work.key, &found),
            Ok(found) => {
                let known = core.store.entries(&work.key)?;
                let highest = known.iter().map(|entry| entry.number).fold(-1., f64::max);
                if highest < 0. || found.iter().all(|entry| entry.number <= highest) {
                    continue;
                }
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

fn line(work: &Work, new: &[Entry]) -> String {
    match new {
        [one] => format!("{}: {}", work.title, one.label(work.kind).to_lowercase()),
        many => format!("{}: {} new {}s", work.title, many.len(), work.kind.unit().to_lowercase()),
    }
}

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
        crate::system::android::notify(title, body);
    }
}
