use crate::app::refresh;
use crate::core::Core;
use crate::library::downloads;
use crate::library::model::{Entry, Work};
use crate::lists::anilist_sync;
use crate::lists::trackers;
use crate::look::overlay::{offer, say};
use crate::read::marks::Mark;
use anyhow::Result;
use gpui::App;

pub fn change(
    text: impl Into<String>,
    works: &[String],
    act: impl FnOnce(&Core) -> Result<()>,
    after: impl FnOnce(&Core) + Send + 'static,
    cx: &mut App,
) {
    let core = Core::get(cx);
    let changed = core.store.before(works).and_then(|before| act(&core).map(|()| before));
    match changed {
        Ok(before) => offer(text.into(), move |core| core.store.put_back(&before), after, cx),
        Err(error) => say(format!("That was not saved. {error}"), cx),
    }
    refresh(cx);
}

pub fn keep(works: &[Work], saved: bool, cx: &mut App) {
    let act = |core: &Core| works.iter().try_for_each(|work| core.store.set_in_library(work, saved));
    if saved {
        if let Err(error) = act(&Core::get(cx)) {
            say(format!("That was not saved. {error}"), cx);
        }
        anilist_sync::shortly();
        return refresh(cx);
    }
    let text = match works {
        [work] => format!("“{}” is out of your library.", work.title),
        _ => format!("{} titles are out of your library.", works.len()),
    };
    change(text, &keys(works), act, |_| anilist_sync::shortly(), cx);
}

pub fn finish(all: Vec<(Work, Vec<Entry>)>, done: bool, cx: &mut App) {
    let works: Vec<String> = all.iter().map(|(work, _)| work.key.clone()).collect();
    let count: usize = all.iter().map(|(_, entries)| entries.len()).sum();
    let marked = all.clone();
    change(
        format!("{count} marked as {}finished.", if done { "" } else { "not " }),
        &works,
        |core| {
            all.iter()
                .try_for_each(|(work, entries)| core.store.set_done(work, &entries.iter().collect::<Vec<_>>(), done))
        },
        move |core| {
            for (work, entries) in &marked {
                if done { trackers::reached(core, work, entries) } else { anilist_sync::went_back(core, work) }
            }
        },
        cx,
    );
}

pub fn remove_mark(work: &str, mark: &Mark, cx: &mut App) {
    let remove = |core: &Core| core.store.remove_mark(work, mark);
    change("The mark is gone.", &[work.to_owned()], remove, |_| (), cx);
}

pub fn drop_downloads(work: &str, keys: &[String], cx: &mut App) {
    let core = Core::get(cx);
    let hidden = match downloads::hide(&core, work, keys) {
        Ok(hidden) => hidden,
        Err(error) => return say(error.to_string(), cx),
    };
    if !hidden.is_empty() {
        let text = match hidden.len() {
            1 => "1 download removed.".to_owned(),
            count => format!("{count} downloads removed."),
        };
        let (work, back) = (work.to_owned(), hidden.iter().map(|download| download.entry.key()).collect::<Vec<_>>());
        offer(
            text,
            move |core| {
                core.store.show_downloads(&work, &back);
                core.queue.changed();
                Ok(())
            },
            move |core| {
                if let Err(error) = downloads::remove_hidden(core, &hidden) {
                    log::error!("removing downloads: {error}");
                }
            },
            cx,
        );
    }
    refresh(cx);
}

fn keys(works: &[Work]) -> Vec<String> {
    works.iter().map(|work| work.key.clone()).collect()
}
