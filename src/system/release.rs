use crate::app;
use crate::core::Core;
use crate::library::downloads;
use crate::look::overlay::{propose, say};
#[cfg(not(target_os = "android"))]
use crate::system::links::run;
use anyhow::Result;
#[cfg(not(target_os = "android"))]
use anyhow::{Context as _, bail};
use futures::{StreamExt, channel::mpsc};
use gpui::{App, Global, Window};
use serde::Deserialize;
use std::{fs, path::PathBuf, time::Duration};

pub const BY_ITSELF: &str = "release.look";
pub const PAGE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest");
const NEWEST: &str = "https://api.github.com/repos/SpreadSheets600/Komado/releases/latest";
const HERE: &str = env!("CARGO_PKG_VERSION");
const FILE: &str = if cfg!(windows) {
    "komado-windows-x64.zip"
} else if cfg!(target_os = "macos") {
    "komado-macos-arm64.zip"
} else if cfg!(not(target_os = "android")) {
    "komado-linux-x64.tar.gz"
} else if cfg!(target_arch = "aarch64") {
    "komado-android-arm64.apk"
} else {
    "komado-android-x86_64.apk"
};
#[cfg(not(target_os = "android"))]
pub const RENEWED: &str = "--renewed";
#[cfg(not(target_os = "android"))]
pub const VERSION: &str = "--version";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub size: u64,
    from: String,
    sum: String,
}

#[derive(Clone, Default)]
pub enum Step {
    #[default]
    Unknown,
    Looking,
    Newest,
    Known(Release),
    Getting(Release, u8),
    Ready(Release),
}

impl Global for Step {}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
    digest: Option<String>,
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let numbers: Option<Vec<u32>> = version.trim_start_matches('v').split('.').map(|part| part.parse().ok()).collect();
    numbers?.try_into().ok()
}

fn newer(answer: &[u8], than: &str) -> Result<Option<Release>> {
    let Answer { tag_name, assets } = serde_json::from_slice(answer)?;
    let Some(found) = numbers(&tag_name).filter(|found| Some(*found) > numbers(than)) else { return Ok(None) };
    let file = assets.into_iter().find(|asset| asset.name == FILE);
    Ok(file.and_then(|file| {
        Some(Release {
            version: found.map(|number| number.to_string()).join("."),
            size: file.size,
            from: file.browser_download_url.strip_suffix(&format!("/{FILE}"))?.into(),
            sum: file.digest?.strip_prefix("sha256:")?.into(),
        })
    }))
}

fn address() -> String {
    #[cfg(target_os = "android")]
    if let Ok(told) = std::process::Command::new("getprop").arg("debug.komado.releases").output()
        && let Ok(told) = String::from_utf8(told.stdout)
        && !told.trim().is_empty()
    {
        return told.trim().into();
    }
    std::env::var("KOMADO_RELEASES").unwrap_or_else(|_| NEWEST.into())
}

fn step(step: Step, cx: &mut App) {
    cx.set_global(step);
    cx.refresh_windows();
}

pub fn look_by_itself(cx: &mut App) {
    if !can_renew() || Core::get(cx).store.setting(BY_ITSELF).as_deref() == Some("0") {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(4)).await;
        cx.update(|cx| {
            if matches!(cx.global::<Step>(), Step::Unknown) {
                look(
                    |release, cx| {
                        let text = format!("Komado {} is here.", release.version);
                        propose(text, "Update", renew_in_sight, cx);
                    },
                    false,
                    cx,
                );
            }
        });
    })
    .detach();
}

pub fn look_now(cx: &mut App) {
    look(|_, _| {}, true, cx);
}

fn look(then: impl FnOnce(Release, &mut App) + 'static, by_hand: bool, cx: &mut App) {
    let core = Core::get(cx);
    step(Step::Looking, cx);
    let looking = blocking::unblock(move || newer(&core.get(&address(), 4 << 20)?, HERE));
    cx.spawn(async move |cx| {
        let found = looking.await;
        cx.update(|cx| match found {
            Ok(Some(release)) => {
                step(Step::Known(release.clone()), cx);
                then(release, cx);
            }
            Ok(None) => step(Step::Newest, cx),
            Err(error) => {
                log::warn!("looking for a new version: {error:#}");
                step(Step::Unknown, cx);
                if by_hand {
                    say("GitHub did not answer. Check your connection.", cx);
                }
            }
        });
    })
    .detach();
}

pub fn renew(cx: &mut App) {
    match cx.global::<Step>().clone() {
        Step::Unknown | Step::Newest => look(get, true, cx),
        Step::Known(release) => get(release, cx),
        Step::Ready(release) => put_in(release, cx),
        Step::Looking | Step::Getting(..) => {}
    }
}

fn renew_in_sight(window: &mut Window, cx: &mut App) {
    app::open_settings("about", window, cx);
    renew(cx);
}

fn get(release: Release, cx: &mut App) {
    let core = Core::get(cx);
    step(Step::Getting(release.clone(), 0), cx);
    let (tell, mut told) = mpsc::unbounded();
    let wanted = release.clone();
    let getting = blocking::unblock(move || {
        tidy(&core);
        bring(&core, &wanted, move |part| {
            tell.unbounded_send((part * 100.) as u8).ok();
        })
    });
    cx.spawn(async move |cx| {
        let mut shown = 0;
        while let Some(percent) = told.next().await {
            if percent != shown {
                shown = percent;
                cx.update(|cx| step(Step::Getting(release.clone(), percent), cx));
            }
        }
        let got = getting.await;
        cx.update(|cx| match got {
            Ok(()) => {
                step(Step::Ready(release.clone()), cx);
                if app::is_in_use(cx) {
                    propose(format!("Komado {} is ready.", release.version), ACT, |_, cx| renew(cx), cx);
                } else {
                    put_in(release, cx);
                }
            }
            Err(error) => failed(release, error, cx),
        });
    })
    .detach();
}

fn failed(release: Release, error: anyhow::Error, cx: &mut App) {
    log::warn!("getting Komado {}: {error:#}", release.version);
    step(Step::Known(release), cx);
    let why = error.to_string();
    let text = format!("Komado is as it was. {}", why.lines().next().unwrap_or_default());
    propose(text, "Try again", renew_in_sight, cx);
}

#[cfg(target_os = "android")]
pub const ACT: &str = "Install";
#[cfg(target_os = "android")]
pub const NEXT: &str = "Android asks you once more, and closes Komado while it does this.";
#[cfg(not(target_os = "android"))]
pub const ACT: &str = "Restart";
#[cfg(not(target_os = "android"))]
pub const NEXT: &str = "Komado closes, and opens again by itself.";

#[cfg(target_os = "android")]
pub fn can_renew() -> bool {
    true
}

#[cfg(target_os = "android")]
fn folder(core: &Core) -> Result<PathBuf> {
    Ok(core.data.join("release"))
}

#[cfg(target_os = "android")]
fn bring(core: &Core, release: &Release, told: impl Fn(f32)) -> Result<()> {
    let folder = folder(core)?.join(&release.version);
    downloads::fetch_files(core, &folder, &release.from, &[(FILE, release.size, &release.sum)], told)
}

#[cfg(target_os = "android")]
fn put_in(release: Release, cx: &mut App) {
    let asked = folder(&Core::get(cx))
        .and_then(|folder| crate::system::android::install(&folder.join(&release.version).join(FILE)));
    if let Err(error) = asked {
        failed(release, error, cx);
    }
}

#[cfg(not(target_os = "android"))]
const TOP: &str = if cfg!(target_os = "macos") { "Komado.app" } else { "komado" };
#[cfg(not(target_os = "android"))]
const PROGRAM: &str = if cfg!(target_os = "macos") {
    "Contents/MacOS/komado"
} else if cfg!(windows) {
    "komado.exe"
} else {
    "komado"
};

#[cfg(not(target_os = "android"))]
fn root() -> Option<PathBuf> {
    let (up, runtime) = if cfg!(target_os = "macos") { (3, "Contents/Resources/runtime") } else { (1, "runtime") };
    let root = std::env::current_exe().ok()?.ancestors().nth(up)?.to_owned();
    root.join(runtime).is_dir().then_some(root)
}

#[cfg(not(target_os = "android"))]
pub fn can_renew() -> bool {
    static CAN: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| root().is_some());
    *CAN
}

#[cfg(not(target_os = "android"))]
fn folder(_: &Core) -> Result<PathBuf> {
    Ok(root().context("This Komado was not made by its own release. Update it the way you got it.")?.join(".renew"))
}

#[cfg(not(target_os = "android"))]
fn bring(core: &Core, release: &Release, told: impl Fn(f32)) -> Result<()> {
    let folder = folder(core)?.join(&release.version);
    let new = folder.join("new");
    if new.exists() {
        fs::remove_dir_all(&new)?;
    }
    fs::create_dir_all(&new).context("It may not change its own folder. Move it to a folder of yours.")?;
    downloads::fetch_files(core, &folder, &release.from, &[(FILE, release.size, &release.sum)], &told)?;
    told(1.);
    let (archive, to) = (folder.join(FILE), new.to_string_lossy().into_owned());
    let archive = archive.to_string_lossy();
    if cfg!(target_os = "macos") {
        run("ditto", &["-x", "-k", &archive, &to])?;
    } else {
        run("tar", &["-xf", &archive, "-C", &to])?;
    }
    run(&new.join(TOP).join(PROGRAM).to_string_lossy(), &[VERSION]).context("The new version does not start here.")
}

#[cfg(not(target_os = "android"))]
fn put_in(release: Release, cx: &mut App) {
    step(Step::Getting(release.clone(), 100), cx);
    let core = Core::get(cx);
    let version = release.version.clone();
    let swapping = blocking::unblock(move || {
        let root = root().context("Komado is no longer where it was.")?;
        let folder = folder(&core)?.join(version);
        core.host.stopped_during(|| swap(&root, &folder.join("new").join(TOP), &folder.join("old")))?;
        let mut new = std::process::Command::new(root.join(PROGRAM));
        new.arg(RENEWED).env_remove("KOMADO_OPEN").spawn().context("Open it again by hand.")?;
        anyhow::Ok(())
    });
    cx.spawn(async move |cx| {
        let swapped = swapping.await;
        cx.update(|cx| match swapped {
            Ok(()) => cx.quit(),
            Err(error) => failed(release, error, cx),
        });
    })
    .detach();
}

#[cfg(not(target_os = "android"))]
fn put(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    let tries = if cfg!(windows) { 20 } else { 0 };
    for _ in 0..tries {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    fs::rename(from, to)
}

#[cfg(not(target_os = "android"))]
fn swap(root: &std::path::Path, new: &std::path::Path, old: &std::path::Path) -> Result<()> {
    fs::create_dir_all(old)?;
    let names = fs::read_dir(new)?.map(|entry| Ok(entry?.file_name())).collect::<Result<Vec<_>>>()?;
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    for name in &names {
        let (here, fresh, kept) = (root.join(name), new.join(name), old.join(name));
        let moves = here.exists().then(|| (here.clone(), kept)).into_iter().chain([(fresh, here)]);
        for (from, to) in moves {
            let Err(error) = put(&from, &to) else {
                done.push((from, to));
                continue;
            };
            for (from, to) in done.iter().rev() {
                put(to, from).with_context(|| format!("{} is now at {}", from.display(), to.display()))?;
            }
            bail!("{} is in use. {error}", from.display());
        }
    }
    Ok(())
}

pub fn tidy(core: &Core) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(folder) = folder(core)
            && folder.exists()
            && let Err(error) = fs::remove_dir_all(&folder)
        {
            log::warn!("what is left of an update: {error}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str, name: &str, digest: &str) -> Vec<u8> {
        format!(
            r#"{{"tag_name":"{tag}","assets":[{{"name":"{name}","size":7,"digest":{digest},
            "browser_download_url":"https://example.org/{tag}/{name}"}}]}}"#
        )
        .into_bytes()
    }

    #[test]
    fn only_a_newer_version_with_a_hash_is_offered() {
        let hash = r#""sha256:ab""#;
        let found = newer(&answer("v1.10.0", FILE, hash), "1.9.3").unwrap().expect("ten comes after nine");
        assert_eq!((found.version.as_str(), found.size, found.sum.as_str()), ("1.10.0", 7, "ab"));
        assert_eq!(found.from, "https://example.org/v1.10.0");
        for (tag, name, digest) in [
            ("v1.9.3", FILE, hash),
            ("v1.9.2", FILE, hash),
            ("../../x", FILE, hash),
            ("v2.0.0", "other.zip", hash),
            ("v2.0.0", FILE, "null"),
        ] {
            assert_eq!(newer(&answer(tag, name, digest), "1.9.3").unwrap(), None, "{tag} {name} {digest}");
        }
    }

    #[test]
    fn an_update_that_fails_leaves_everything_as_it_was() {
        let home = std::env::temp_dir().join(format!("komado-release-{}", std::process::id()));
        let (root, new, old) = (home.join("root"), home.join("new"), home.join("old"));
        for (folder, text) in [(&root, "before"), (&new, "after")] {
            for part in ["runtime", "voices"] {
                fs::create_dir_all(folder.join(part)).unwrap();
                fs::write(folder.join(part).join("file"), text).unwrap();
            }
            fs::write(folder.join("komado"), text).unwrap();
        }
        fs::write(root.join("mine"), "mine").unwrap();
        let reads = |name: &str| fs::read_to_string(root.join(name)).unwrap();
        fs::create_dir_all(old.join("runtime/taken")).unwrap();
        assert!(swap(&root, &new, &old).is_err());
        assert_eq!(
            ["komado", "runtime/file", "voices/file", "mine"].map(reads),
            ["before", "before", "before", "mine"]
        );
        fs::remove_dir_all(&old).unwrap();
        swap(&root, &new, &old).unwrap();
        assert_eq!(["komado", "runtime/file", "voices/file", "mine"].map(reads), ["after", "after", "after", "mine"]);
        fs::remove_dir_all(home).unwrap();
    }
}
