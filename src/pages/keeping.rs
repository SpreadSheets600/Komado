//! Backups and syncing, as the settings show them.

use crate::app::refresh;
use crate::backup;
use crate::core::Core;
use crate::overlay::{Ask, Item, form, menu, say};
use crate::pages::settings::Settings;
use crate::store::now;
use crate::sync::{self, Place};
use crate::theme::palette;
use crate::ui::*;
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
        .child(heading("Backups", cx).text_size(px(17.)))
        .child(about(
            "Your library, lists, progress, extensions and settings in one file. Accounts are not in it. Backups of Mihon, Aniyomi and apps like them can be brought in too.",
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
                ),
        )
}

fn save(cx: &mut App) {
    let core = Core::get(cx);
    let name = format!("komado-{}.json.gz", now() / 60);
    #[cfg(not(target_os = "android"))]
    let chosen = {
        let folders = directories::UserDirs::new();
        let home = folders.as_ref().map(|dirs| dirs.document_dir().unwrap_or(dirs.home_dir()));
        let asked = cx.prompt_for_new_path(home.unwrap_or(std::path::Path::new(".")), Some(&name));
        async move { Ok::<_, anyhow::Error>(asked.await??) }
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

fn bring_in(cx: &mut App) {
    let core = Core::get(cx);
    let options =
        PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Bring it in".into()) };
    let chosen = cx.prompt_for_paths(options);
    cx.spawn(async move |cx| {
        let path: PathBuf = match chosen.await {
            Ok(Ok(Some(paths))) if !paths.is_empty() => paths[0].clone(),
            Ok(Err(error)) => return cx.update(|cx| say(error.to_string(), cx)),
            _ => return,
        };
        let own = core.clone();
        let (titles, backup) = match blocking::unblock(move || backup::bring_in(&own, &path)).await {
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

pub fn syncing(cx: &mut Context<Settings>) -> Div {
    let core = Core::get(cx);
    let setting = |key: &str| core.store.setting(key).filter(|text| !text.is_empty());
    let place = sync::place(&core);
    let state = match &place {
        None => {
            "Keeps your library, lists and progress alike on several devices, through a WebDAV folder such as one on \
                 Nextcloud or a NAS, or a folder another program keeps in step."
                .to_owned()
        }
        Some(place) => {
            let at = match place {
                Place::Folder(folder) => folder.clone(),
                Place::Web { url, .. } => url.clone(),
            };
            let when = match (setting("sync.error"), setting("sync.at").and_then(|at| at.parse::<i64>().ok())) {
                (Some(error), _) => error,
                (None, Some(at)) if now() - at < 90 => "Synced just now.".into(),
                (None, Some(at)) => format!("Synced {} minutes ago.", (now() - at) / 60),
                (None, None) => "Not synced yet.".into(),
            };
            format!("{at}\n{when}")
        }
    };
    let on = place.is_some();
    panel(cx).flex().flex_col().gap(px(4.)).child(heading("Sync", cx).text_size(px(17.))).child(about(state, cx)).child(
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .pt(px(12.))
            .when(on, |el| {
                el.child(
                    button("sync-now", "Sync now", Some("refresh-cw"), Tone::Quiet, cx).on_click(|_, _, cx| run(cx)),
                )
                .child(button("sync-off", "Turn off", Some("x"), Tone::Quiet, cx).on_click(|_, _, cx| set(None, cx)))
            })
            .when(!on, |el| {
                el.child(
                    button("sync-on", "Choose a place", Some("cloud"), Tone::Quiet, cx)
                        .on_click(|event: &ClickEvent, window, cx| choose(event.position(), window, cx)),
                )
            }),
    )
}

fn choose(at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu("Sync through", at, window, cx, |_| {
        let mut items = vec![Item::new("A WebDAV server", "globe", |window, cx| {
            let asks = vec![
                Ask::new("https://example.com/dav/komado"),
                Ask::new("Name"),
                Ask { secret: true, ..Ask::new("Password") },
            ];
            let about =
                "The address of a folder on it. Many servers want an app password here, made in your account there.";
            form("Sync through WebDAV", about, asks, "Start", window, cx, |mut texts, _, cx| {
                let password = texts.pop().unwrap_or_default();
                let user = texts.pop().unwrap_or_default();
                set(Some(Place::Web { url: texts.pop().unwrap_or_default(), user, password }), cx);
            });
        })];
        // Android gives apps no folders of others.
        if cfg!(not(target_os = "android")) {
            items.push(Item::new("A folder", "folder", |_, cx| {
                let options = PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Sync here".into()),
                };
                let chosen = cx.prompt_for_paths(options);
                cx.spawn(async move |cx| {
                    let Ok(Ok(Some(paths))) = chosen.await else { return };
                    let Some(path) = paths.first() else { return };
                    let folder = path.to_string_lossy().into_owned();
                    cx.update(|cx| set(Some(Place::Folder(folder)), cx));
                })
                .detach();
            }));
        }
        items
    });
}

fn set(place: Option<Place>, cx: &mut App) {
    let on = place.is_some();
    if let Err(error) = sync::set_place(&Core::get(cx), place) {
        return say(error.to_string(), cx);
    }
    refresh(cx);
    cx.refresh_windows();
    if on {
        run(cx);
    }
}

fn run(cx: &mut App) {
    let core = Core::get(cx);
    cx.spawn(async move |cx| {
        let done = blocking::unblock(move || sync::sync(&core)).await;
        cx.update(|cx| {
            say(done.map_or_else(|error| error.to_string(), |()| "Synced.".into()), cx);
            refresh(cx);
            cx.refresh_windows();
        });
    })
    .detach();
}
