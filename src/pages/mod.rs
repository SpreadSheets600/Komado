pub mod activity;
pub mod browse;
pub mod calendar;
pub mod chat;
pub mod company;
pub mod connect;
pub mod downloads;
pub mod entry;
pub mod extensions;
pub mod find;
pub mod health;
pub mod home;
pub mod keeping;
pub mod library;
pub mod listen;
pub mod looks;
pub mod novel;
#[cfg(not(target_os = "android"))]
pub mod player;
pub mod reader;
pub mod settings;
pub mod setup;
pub mod source;
pub mod subtitles;
pub mod surprise;
pub mod title;
pub mod together;
pub mod tracking;
pub mod welcome;
pub mod year;

use gpui::{App, AppContext, Task};

pub fn give(text: String, said: &'static str, cx: &mut App) {
    #[cfg(target_os = "android")]
    {
        let _ = said;
        if let Err(error) = crate::system::android::share(&text) {
            crate::look::overlay::say(error.to_string(), cx);
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        crate::look::overlay::say(said, cx);
    }
}

#[cfg(not(target_os = "android"))]
pub fn pictures() -> anyhow::Result<std::path::PathBuf> {
    let folders = directories::UserDirs::new();
    let folder = folders.as_ref().and_then(|dirs| dirs.picture_dir().or(dirs.download_dir()));
    let folder = folder
        .map(|folder| folder.join("Komado"))
        .ok_or_else(|| anyhow::anyhow!("This computer has no folder for pictures."))?;
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

pub fn stay_awake(reason: &str, cx: &App) -> Task<()> {
    #[cfg(target_os = "android")]
    {
        struct Awake;
        impl Drop for Awake {
            fn drop(&mut self) {
                crate::system::android::stay_awake(false);
            }
        }
        let _ = reason;
        crate::system::android::stay_awake(true);
        let awake = Awake;
        cx.background_spawn(async move {
            let _awake = awake;
            futures::future::pending::<()>().await
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let asked = cx.prevent_idle_sleep(reason);
        cx.background_spawn(async move {
            match asked.await {
                Ok(_guard) => futures::future::pending::<()>().await,
                Err(error) => log::warn!("the screen may turn off: {error}"),
            }
        })
    }
}
