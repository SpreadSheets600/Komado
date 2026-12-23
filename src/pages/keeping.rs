//! Backups, as the settings show them.

use crate::app::refresh;
use crate::backup;
use crate::core::Core;
use crate::overlay::say;
use crate::pages::settings::Settings;
use crate::store::now;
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
        .child(heading("Backups", cx).text_size(px(25.)))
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
