pub mod activity;
pub mod browse;
pub mod calendar;
pub mod chat;
pub mod connect;
pub mod downloads;
pub mod entry;
pub mod extensions;
pub mod health;
pub mod home;
pub mod keeping;
pub mod library;
pub mod listen;
pub mod novel;
#[cfg(not(target_os = "android"))]
pub mod player;
pub mod reader;
pub mod settings;
pub mod source;
pub mod subtitles;
pub mod surprise;
pub mod title;
pub mod together;
pub mod tracking;
pub mod welcome;

use gpui::{App, AppContext, Task};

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
                crate::android::stay_awake(false);
            }
        }
        let _ = reason;
        crate::android::stay_awake(true);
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
