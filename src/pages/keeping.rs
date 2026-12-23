//! Files, backups and the lock, as the settings show them.

use crate::app::refresh;
use crate::backup;
use crate::core::Core;
use crate::downloads::size;
use crate::local;
use crate::lock;
use crate::overlay::{Ask, Item, form, menu, say};
use crate::pages::settings::Row;
use crate::store::now;
use crate::ui::*;
use crate::video::{AVOID, PREFER};
use anyhow::Result;
use gpui::{prelude::*, *};
use std::path::PathBuf;

/// A few buttons beside each other.
fn acts(all: Vec<Stateful<Div>>) -> Div {
    div().flex().flex_wrap().gap(px(10.)).children(all)
}

pub fn backups(cx: &App) -> Row {
    let mut all = vec![
        button("save-backup", "Save a backup", Some("save"), Tone::Quiet, cx).on_click(|_, _, cx| save(cx)),
        button("bring-backup", "Bring one in", Some("folder-open"), Tone::Quiet, cx).on_click(|_, _, cx| bring_in(cx)),
    ];
    if !backup::copies(&Core::get(cx)).is_empty() {
        all.push(
            button("copies", "Go back a day", Some("history"), Tone::Quiet, cx)
                .on_click(|event, window, cx| copies_menu(event.position(), window, cx)),
        );
    }
    Row::new(
        "Everything in one file",
        "Library, lists, progress, extensions and settings, without your accounts. Backups of Mihon, Aniyomi and apps like them come in too, and lists exported from MyAnimeList.",
    )
    .below(acts(all))
}

/// The app keeps a copy of the last days by itself.
fn copies_menu(at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu("The library as it was on", at, window, cx, |cx| {
        let copies = backup::copies(&Core::get(cx)).into_iter();
        let items = copies.map(|path| {
            let day = path.file_name().unwrap_or_default().to_string_lossy().replace(".json.gz", "");
            Item::new(day, "history", move |_, cx| take(path.clone(), true, cx))
        });
        items.collect()
    });
}

/// Series kept as files, which come into the library without any source.
pub fn own_files(cx: &App) -> Row {
    let core = Core::get(cx);
    if cfg!(target_os = "android") {
        let add = button("add-files", "Add files", Some("plus"), Tone::Quiet, cx)
            .on_click(|_, window, cx| add_files(window, cx));
        return Row::new("Files on this device", "CBZ files and videos, to read and watch here.").wide(add);
    }
    let root = local::root(&core);
    let text = match &root {
        Some(root) => format!("{}. Each folder in it is a series.", root.display()),
        None => "A folder with one folder for each series: chapters as CBZ files or folders of pictures, episodes as videos.".into(),
    };
    let mut all = Vec::new();
    if root.is_some() {
        all.push(button("scan", "Look through it", Some("refresh-cw"), Tone::Quiet, cx).on_click(|_, _, cx| scan(cx)));
    }
    all.push(
        button("own-folder", "Choose a folder", Some("folder-open"), Tone::Quiet, cx)
            .on_click(|_, _, cx| choose_root(cx)),
    );
    Row::new("Folder with your series", text).below(acts(all))
}

fn choose_root(cx: &mut App) {
    let options =
        PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Use this folder".into()) };
    let chosen = cx.prompt_for_paths(options);
    let core = Core::get(cx);
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = chosen.await else { return };
        let Some(path) = paths.first() else { return };
        let saved = core.store.set_setting("local.folder", &path.to_string_lossy());
        cx.update(|cx| match saved {
            Ok(()) => scan(cx),
            Err(error) => say(error.to_string(), cx),
        });
    })
    .detach();
}

fn scan(cx: &mut App) {
    let core = Core::get(cx);
    cx.spawn(async move |cx| {
        let found = blocking::unblock(move || local::scan(&core, true)).await;
        cx.update(|cx| {
            let text = match found {
                Ok(0) => "Nothing new in it.".to_owned(),
                Ok(1) => "1 series is new in your library.".into(),
                Ok(count) => format!("{count} series are new in your library."),
                Err(error) => error.to_string(),
            };
            say(text, cx);
            refresh(cx);
        });
    })
    .detach();
}

fn add_files(window: &Window, cx: &mut App) {
    let about = "Files added under the name of a series that is there already join it.";
    form("Add files", about, vec![Ask::new("Name of the series")], "Choose files", window, cx, |texts, _, cx| {
        let title = texts[0].clone();
        if title.is_empty() {
            return say("The series needs a name.", cx);
        }
        let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        let core = Core::get(cx);
        cx.spawn(async move |cx| {
            let paths = match chosen.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(error)) => return cx.update(|cx| say(error.to_string(), cx)),
                _ => return,
            };
            let added = blocking::unblock(move || {
                let count = local::bring(&core, &title, &paths)?;
                local::scan(&core, true)?;
                anyhow::Ok(count)
            })
            .await;
            cx.update(|cx| {
                say(added.map_or_else(|error| error.to_string(), |count| format!("{count} files added.")), cx);
                refresh(cx);
            });
        })
        .detach();
    });
}

/// Takes away what was fetched to be shown again.
pub fn pictures(cx: &App) -> Row {
    let remove = button("empty", "Remove them", Some("trash-2"), Tone::Quiet, cx).on_click(|_, _, cx| {
        let core = Core::get(cx);
        cx.spawn(async move |cx| {
            let freed = blocking::unblock(move || empty(&core.art) + empty(&core.art.with_file_name("unpacked"))).await;
            cx.update(|cx| say(format!("{} freed.", size(freed)), cx));
        })
        .detach();
    });
    Row::new("Remove kept pictures", "They are fetched again as you come across them.").wide(remove)
}

/// Deletes what is in one of the app's own folders, and says how much that was.
fn empty(folder: &std::path::Path) -> u64 {
    let mut freed = 0;
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = file.path();
        if path.is_dir() {
            freed += empty(&path);
            std::fs::remove_dir(&path).ok();
        } else {
            let bytes = file.metadata().map_or(0, |about| about.len());
            if std::fs::remove_file(&path).is_ok() {
                freed += bytes;
            }
        }
    }
    freed
}

/// Words that say which server and video to start with.
pub fn words(cx: &App) -> Row {
    let store = &Core::get(cx).store;
    let words = [PREFER, AVOID].map(|name| store.setting(name).unwrap_or_default());
    let said = [("Looks for", &words[0]), ("Stays away from", &words[1])]
        .into_iter()
        .filter(|(_, words)| !words.is_empty())
        .map(|(what, words)| format!("{what}: {words}."));
    let said: Vec<String> = said.collect();
    let text = if said.is_empty() {
        "Names of servers, groups or formats to look for, and those to stay away from.".to_owned()
    } else {
        said.join(" ")
    };
    let change = button("words", "Change", Some("pencil"), Tone::Quiet, cx).on_click(move |_, window, cx| {
        let [prefer, avoid] = words.clone();
        let asks =
            vec![Ask { text: prefer, ..Ask::new("Look for") }, Ask { text: avoid, ..Ask::new("Stay away from") }];
        let about = "Look for, and stay away from. With commas between them, the most wanted first.";
        form("Which video to start with", about, asks, "Keep", window, cx, |texts, _, cx| {
            let store = &Core::get(cx).store;
            for (name, words) in [PREFER, AVOID].into_iter().zip(texts) {
                if let Err(error) = store.set_setting(name, &words) {
                    say(error.to_string(), cx);
                }
            }
            refresh(cx);
        });
    });
    Row::new("Which video to start with", text).control(change)
}

/// The number that keeps others out.
pub fn locking(cx: &App) -> Row {
    let on = lock::is_set(&Core::get(cx).store);
    let set = button("set-pin", if on { "Change it" } else { "Set a PIN" }, Some("key"), Tone::Quiet, cx)
        .on_click(move |_, window, cx| change_pin(on, false, window, cx));
    let off = on.then(|| {
        button("no-pin", "Take it off", Some("x"), Tone::Quiet, cx)
            .on_click(|_, window, cx| change_pin(true, true, window, cx))
    });
    Row::new(
        "PIN",
        "Asked for when Komado opens. Write it down: if it is lost, only removing the app's data opens it again.",
    )
    .wide(acts(off.into_iter().chain([set]).collect()))
}

fn change_pin(before: bool, off: bool, window: &Window, cx: &mut App) {
    let secret = |hint| Ask { secret: true, ..Ask::new(hint) };
    let mut asks = Vec::new();
    if before {
        asks.push(secret("The PIN it has now"));
    }
    if !off {
        asks.extend([secret("New PIN, 4 digits or more"), secret("The new one again")]);
    }
    let (title, action) = if off { ("Take the lock off", "Take it off") } else { ("Set a PIN", "Lock") };
    form(title, "", asks, action, window, cx, move |texts, _, cx| {
        let store = &Core::get(cx).store;
        let mut texts = texts.into_iter();
        if before && !lock::opens(store, &texts.next().unwrap_or_default()) {
            return say("That is not the PIN it has now.", cx);
        }
        let (new, again) = (texts.next().unwrap_or_default(), texts.next().unwrap_or_default());
        if new != again {
            return say("The two were not the same.", cx);
        }
        if !off && new.is_empty() {
            return say("Use 4 digits or more.", cx);
        }
        let text = match lock::set(store, &new) {
            Ok(()) if off => "The lock is off.".to_owned(),
            Ok(()) => "Komado asks for it from now on.".into(),
            Err(error) => error.to_string(),
        };
        say(text, cx);
        cx.refresh_windows();
    });
}

fn save(cx: &mut App) {
    let core = Core::get(cx);
    let name = format!("komado-{}.json.gz", now() / 60);
    #[cfg(not(target_os = "android"))]
    let chosen = {
        let folders = directories::UserDirs::new();
        let home = folders.as_ref().map(|dirs| dirs.document_dir().unwrap_or(dirs.home_dir()));
        let asked = cx.prompt_for_new_path(home.unwrap_or(std::path::Path::new(".")), Some(&name));
        async move { asked.await? }
    };
    #[cfg(target_os = "android")]
    let chosen = {
        let path = core.data.join(&name);
        async move { Ok::<_, anyhow::Error>(Some(path)) }
    };
    cx.spawn(async move |cx| {
        let saved: Result<Option<String>> = async {
            let Some(path) = chosen.await? else { return Ok(None) };
            blocking::unblock(move || {
                std::fs::write(&path, backup::pack(&backup::everything(&core)?)?)?;
                #[cfg(target_os = "android")]
                {
                    crate::android::save_file(&path, &name)?;
                    Ok(Some(format!("Saved as {name} in Download/Komado.")))
                }
                #[cfg(not(target_os = "android"))]
                Ok(Some(format!("Saved as {}.", path.display())))
            })
            .await
        }
        .await;
        cx.update(|cx| match saved {
            Ok(Some(text)) => say(text, cx),
            Ok(None) => {}
            Err(error) => say(format!("The backup was not saved. {error}"), cx),
        });
    })
    .detach();
}

pub fn bring_in(cx: &mut App) {
    let options =
        PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Bring it in".into()) };
    let chosen = cx.prompt_for_paths(options);
    cx.spawn(async move |cx| {
        let path: PathBuf = match chosen.await {
            Ok(Ok(Some(paths))) if !paths.is_empty() => paths[0].clone(),
            Ok(Err(error)) => return cx.update(|cx| say(error.to_string(), cx)),
            _ => return,
        };
        cx.update(|cx| take(path, false, cx));
    })
    .detach();
}

fn take(path: PathBuf, back: bool, cx: &mut App) {
    let core = Core::get(cx);
    cx.spawn(async move |cx| {
        let own = core.clone();
        let (titles, backup) = match blocking::unblock(move || backup::bring_in(&own, &path, back)).await {
            Ok(found) => found,
            Err(error) => return cx.update(|cx| say(error.to_string(), cx)),
        };
        let more = !backup.repos.is_empty() || !backup.extensions.is_empty();
        cx.update(|cx| {
            let then = if more { " Now their extensions are being installed." } else { "" };
            say(format!("{titles} titles are in your library.{then}"), cx);
            refresh(cx);
        });
        if !more {
            return;
        }
        let failed = backup::reinstall(&core, &backup).await;
        cx.update(|cx| {
            say(
                match failed {
                    0 => "Everything in the backup is here now.".to_owned(),
                    1 => "One repository or extension could not be added. See Extensions.".into(),
                    _ => format!("{failed} repositories or extensions could not be added. See Extensions."),
                },
                cx,
            );
            refresh(cx);
        });
    })
    .detach();
}
