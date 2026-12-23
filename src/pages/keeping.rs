//! Backups, as the settings show them.

use crate::app::refresh;
use crate::backup;
use crate::core::Core;
use crate::downloads::size;
use crate::local;
use crate::lock;
use crate::overlay::{Ask, Item, form, menu, say};
use crate::pages::settings::Settings;
use crate::store::now;
use crate::theme::palette;
use crate::ui::*;
use crate::video::{AVOID, PREFER};
use anyhow::Result;
use gpui::{prelude::*, *};
use std::path::PathBuf;

fn about(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_size(px(14.)).line_height(px(21.)).text_color(palette(cx).muted).child(text.into())
}

pub fn backups(cx: &mut Context<Settings>) -> Div {
    panel(cx)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(heading("Backups", cx).text_size(px(25.)))
        .child(about(
            "Your library, lists, progress, extensions and settings in one file. Accounts are not in it. Backups of Mihon, Aniyomi and apps like them can be brought in too, and lists exported from MyAnimeList.",
            cx,
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .pt(px(12.))
                .child(button("save-backup", "Save a backup", Some("save"), Tone::Quiet, cx).on_click(|_, _, cx| save(cx)))
                .child(
                    button("bring-backup", "Bring one in", Some("folder-open"), Tone::Quiet, cx)
                        .on_click(|_, _, cx| bring_in(cx)),
                )
                .when(!backup::copies(&Core::get(cx)).is_empty(), |el| {
                    el.child(
                        button("copies", "Go back a day", Some("history"), Tone::Quiet, cx)
                            .on_click(|event, window, cx| copies_menu(event.position(), window, cx)),
                    )
                }),
        )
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
pub fn own_files(cx: &mut Context<Settings>) -> Div {
    let core = Core::get(cx);
    let root = local::root(&core).filter(|_| !cfg!(target_os = "android"));
    let text = match root {
        Some(root) => format!("{}. Each folder in it is a series.", root.display()),
        None if cfg!(target_os = "android") => "Add CBZ files or videos, and read or watch them here.".into(),
        None => "A folder with one folder for each series: chapters as CBZ files or folders of pictures, episodes as videos.".into(),
    };
    let acts = div().flex().flex_wrap().gap(px(8.)).pt(px(12.));
    let acts = if cfg!(target_os = "android") {
        acts.child(
            button("add-files", "Add files", Some("plus"), Tone::Quiet, cx)
                .on_click(|_, window, cx| add_files(window, cx)),
        )
    } else {
        acts.child(
            button("own-folder", "Choose a folder", Some("folder-open"), Tone::Quiet, cx)
                .on_click(|_, _, cx| choose_root(cx)),
        )
        .when(local::root(&core).is_some(), |el| {
            el.child(
                button("scan", "Look through it", Some("refresh-cw"), Tone::Quiet, cx).on_click(|_, _, cx| scan(cx)),
            )
        })
    };
    panel(cx)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(heading("Your own files", cx).text_size(px(25.)))
        .child(about(text, cx))
        .child(acts)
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

/// What was fetched to be shown again.
pub fn pictures(cx: &App) -> Div {
    panel(cx)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(heading("Kept pictures", cx).text_size(px(25.)))
        .child(about("Covers and pages are kept so they show at once, up to 1 GB. Downloads are not among them.", cx))
        .child(div().flex().pt(px(12.)).child(
            button("empty", "Remove them", Some("trash-2"), Tone::Quiet, cx).on_click(|_, _, cx| {
                let core = Core::get(cx);
                cx.spawn(async move |cx| {
                    let freed =
                        blocking::unblock(move || empty(&core.art) + empty(&core.art.with_file_name("unpacked"))).await;
                    cx.update(|cx| say(format!("{} freed.", size(freed)), cx));
                })
                .detach();
            }),
        ))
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

/// The number that keeps others out.
/// Words that say which server and video to start with.
pub fn words(cx: &App) -> Div {
    let store = &Core::get(cx).store;
    let words = [PREFER, AVOID].map(|name| store.setting(name).unwrap_or_default());
    let said = [("Looks for", &words[0]), ("Stays away from", &words[1])]
        .into_iter()
        .filter(|(_, words)| !words.is_empty())
        .map(|(what, words)| format!("{what}: {words}."));
    let said: Vec<String> = said.collect();
    let text = if said.is_empty() {
        "Names of servers, groups or formats to start with, and those to stay away from.".to_owned()
    } else {
        said.join(" ")
    };
    panel(cx)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(heading("Which video to start with", cx).text_size(px(25.)))
        .child(about(text, cx))
        .child(div().flex().pt(px(12.)).child(
            button("words", "Change the words", Some("pencil"), Tone::Quiet, cx).on_click(move |_, window, cx| {
                let [prefer, avoid] = words.clone();
                let asks = vec![
                    Ask { text: prefer, ..Ask::new("Look for") },
                    Ask { text: avoid, ..Ask::new("Stay away from") },
                ];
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
            }),
        ))
}

pub fn locking(cx: &App) -> Div {
    let on = lock::is_set(&Core::get(cx).store);
    let acts = div()
        .flex()
        .flex_wrap()
        .gap(px(8.))
        .pt(px(12.))
        .child(
            button("set-pin", if on { "Change the PIN" } else { "Set a PIN" }, Some("key"), Tone::Quiet, cx)
                .on_click(move |_, window, cx| change_pin(on, false, window, cx)),
        )
        .when(on, |el| {
            el.child(
                button("no-pin", "Take the lock off", Some("x"), Tone::Quiet, cx)
                    .on_click(|_, window, cx| change_pin(true, true, window, cx)),
            )
        });
    panel(cx)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(heading("Lock", cx).text_size(px(25.)))
        .child(about(
            "Komado asks for a PIN when it opens. Write it down: if it is lost, only removing the app's data opens it again.",
            cx,
        ))
        .child(acts)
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
