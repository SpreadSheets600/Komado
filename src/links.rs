use anyhow::{Context as _, Result, ensure};
use std::{
    fs::{self, File, TryLockError},
    path::Path,
    process::Command,
    time::Duration,
};

const SCHEME: &str = "komado://";
const LEFT: &str = "link";

pub fn asked() -> Option<String> {
    std::env::args().nth(1).filter(|link| link.starts_with(SCHEME))
}

fn door(data: &Path) -> Result<(File, bool)> {
    fs::create_dir_all(data)?;
    let door = File::options().write(true).create(true).truncate(false).open(data.join("open.lock"))?;
    let taken = matches!(door.try_lock(), Err(TryLockError::WouldBlock));
    Ok((door, taken))
}

pub fn wait_until_left(data: &Path) -> Result<()> {
    for _ in 0..100 {
        if !door(data)?.1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

pub fn enter(data: &Path, link: Option<&str>) -> Result<Option<File>> {
    let (door, taken) = door(data)?;
    let Some(link) = link else { return Ok(Some(door)) };
    leave(data, link)?;
    Ok((!taken).then_some(door))
}

pub fn leave(data: &Path, link: &str) -> Result<()> {
    let part = data.join("link.part");
    fs::write(&part, link)?;
    Ok(fs::rename(part, data.join(LEFT))?)
}

pub fn take(data: &Path) -> Option<String> {
    let path = data.join(LEFT);
    let link = fs::read_to_string(&path).ok()?;
    fs::remove_file(path).ok()?;
    Some(link)
}

pub fn run(program: &str, args: &[&str]) -> Result<()> {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let done = command.args(args).output().with_context(|| format!("{program} did not start"))?;
    ensure!(done.status.success(), "{program}: {}", String::from_utf8_lossy(&done.stderr).trim());
    Ok(())
}

pub fn register(app: &str) -> Result<()> {
    if cfg!(windows) {
        let key = r"HKCU\Software\Classes\komado";
        run("reg", &["add", key, "/ve", "/d", "URL:Komado", "/f"])?;
        run("reg", &["add", key, "/v", "URL Protocol", "/d", "", "/f"])?;
        let open = format!(r"{key}\shell\open\command");
        return run("reg", &["add", &open, "/ve", "/d", &format!("\"{app}\" \"%1\""), "/f"]);
    }
    if cfg!(target_os = "linux") {
        const FILE: &str = "komado-link.desktop";
        let folders = directories::BaseDirs::new().context("There is no home folder.")?;
        let folder = folders.data_dir().join("applications");
        fs::create_dir_all(&folder)?;
        fs::write(folder.join(FILE), desktop_file(app)?)?;
        return run("xdg-mime", &["default", FILE, "x-scheme-handler/komado"]);
    }
    Ok(())
}

fn desktop_file(app: &str) -> Result<String> {
    ensure!(!app.contains(['"', '`', '$', '\\', '\n']), "{app} cannot be named in a desktop file");
    let app = app.replace('%', "%%");
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Komado\nExec=\"{app}\" %u\nIcon=komado\nNoDisplay=true\nMimeType=x-scheme-handler/komado;\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_reaches_the_app_that_is_open() {
        let data = std::env::temp_dir().join(format!("komado-links-{}", std::process::id()));
        let open = enter(&data, None).unwrap().expect("the first one opens");
        assert!(enter(&data, Some("komado://party/1")).unwrap().is_none(), "the second one leaves again");
        assert_eq!(take(&data).as_deref(), Some("komado://party/1"));
        assert_eq!(take(&data), None);
        drop(open);
        assert!(enter(&data, Some("komado://party/2")).unwrap().is_some(), "nobody else could open it");
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_folder_cannot_add_to_the_command() {
        assert!(desktop_file("/a/100% mine/komado").unwrap().contains("Exec=\"/a/100%% mine/komado\" %u\n"));
        assert!(desktop_file("/a/$(b)/komado").is_err());
    }
}
