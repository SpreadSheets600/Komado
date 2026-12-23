//! Lets someone pass a site's check in the browser they have, and takes the pass it gives them.

use crate::core::Core;
use crate::host::Check;
use anyhow::{Context as _, Result, bail, ensure};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use url::Url;

/// What Cloudflare gives those who passed.
const PASS: &str = "cf_clearance";

/// Opens the site in a window of its own and waits until its check is passed. Blocks. Returns the
/// cookies, as a site would set them.
pub fn pass(core: &Core, check: &Check) -> Result<Vec<String>> {
    let program = installed().context("This needs Chrome, Chromium, Edge or Brave, and none is installed.")?;
    let profile = core.data.join("browser");
    std::fs::create_dir_all(&profile)?;
    let ready = profile.join("DevToolsActivePort");
    std::fs::remove_file(&ready).ok();
    let mut window = Window(
        Command::new(program)
            .arg(format!("--user-data-dir={}", profile.display()))
            // The pass only counts for the browser it was given to, as far as the site can tell.
            .arg(format!("--user-agent={}", check.agent))
            .args([
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-default-browser-check",
                "--window-size=520,720",
            ])
            .arg(format!("--app={}", check.url))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("The browser did not start.")?,
    );
    let site = Url::parse(&check.url)?.host_str().unwrap_or_default().to_owned();
    let mut talk = Talk::start(&ready)?;
    let until = Instant::now() + Duration::from_secs(300);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_secs(1));
        let answer = talk.ask("Storage.getCookies").context("The browser was closed before the check was passed.")?;
        let own: Vec<&Value> =
            answer["cookies"].as_array().into_iter().flatten().filter(|c| is_for(c, &site)).collect();
        if own.iter().any(|cookie| cookie["name"] == PASS) {
            talk.ask("Browser.close").ok();
            window.0.wait().ok();
            return Ok(own.iter().map(|cookie| line(cookie)).collect());
        }
    }
    bail!("The check was not passed in five minutes.")
}

/// Goes away with the wait for it.
struct Window(Child);

impl Drop for Window {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn is_for(cookie: &Value, site: &str) -> bool {
    let domain = cookie["domain"].as_str().unwrap_or_default().trim_start_matches('.');
    !domain.is_empty() && (site == domain || site.ends_with(&format!(".{domain}")))
}

fn line(cookie: &Value) -> String {
    let text = |name: &str| cookie[name].as_str().unwrap_or_default();
    let domain = text("domain");
    let whole = if domain.starts_with('.') { format!("; Domain={domain}") } else { String::new() };
    format!("{}={}{whole}; Path={}; Max-Age=31536000", text("name"), text("value"), text("path"))
}

fn installed() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let folders = ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"].map(std::env::var_os);
        let programs = [
            r"Google\Chrome\Application\chrome.exe",
            r"Microsoft\Edge\Application\msedge.exe",
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
            r"Chromium\Application\chrome.exe",
        ];
        let folders: Vec<PathBuf> = folders.into_iter().flatten().map(PathBuf::from).collect();
        programs.iter().flat_map(|program| folders.iter().map(move |f| f.join(program))).find(|path| path.is_file())
    }
    #[cfg(target_os = "macos")]
    {
        let names = ["Google Chrome", "Chromium", "Microsoft Edge", "Brave Browser"];
        let path = |name: &str| PathBuf::from(format!("/Applications/{name}.app/Contents/MacOS/{name}"));
        names.into_iter().map(path).find(|path| path.is_file())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let names = [
            "google-chrome-stable",
            "google-chrome",
            "chromium",
            "chromium-browser",
            "microsoft-edge-stable",
            "brave-browser",
        ];
        let folders: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH")?).collect();
        names.iter().flat_map(|name| folders.iter().map(move |f| f.join(name))).find(|path| path.is_file())
    }
}

/// Talks to the browser over a WebSocket, which is how it listens.
struct Talk {
    stream: TcpStream,
    asked: u64,
}

impl Talk {
    /// Waits for the browser to write down where it listens.
    fn start(ready: &Path) -> Result<Self> {
        let until = Instant::now() + Duration::from_secs(20);
        let (port, path) = loop {
            let text = std::fs::read_to_string(ready).unwrap_or_default();
            if let Some((port, path)) = text.trim().split_once('\n')
                && let Ok(port) = port.trim().parse::<u16>()
            {
                break (port, path.trim().to_owned());
            }
            ensure!(Instant::now() < until, "The browser did not start.");
            std::thread::sleep(Duration::from_millis(200));
        };
        let mut stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut key = [0; 16];
        getrandom::fill(&mut key).map_err(|error| anyhow::anyhow!("No random numbers: {error}"))?;
        let key = BASE64_STANDARD.encode(key);
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )?;
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte)?;
            head.push(byte[0]);
            ensure!(head.len() < 8192, "The browser answered something else.");
        }
        ensure!(head.starts_with(b"HTTP/1.1 101"), "The browser does not let Komado listen.");
        Ok(Self { stream, asked: 0 })
    }

    fn ask(&mut self, method: &str) -> Result<Value> {
        self.asked += 1;
        self.stream.write_all(&frame(&json!({ "id": self.asked, "method": method }).to_string()))?;
        loop {
            let mut answer: Value = serde_json::from_slice(&message(&mut self.stream)?)?;
            if answer["id"] == self.asked {
                return Ok(answer["result"].take());
            }
        }
    }
}

/// A whole text message. Clients have to mask theirs, and a mask of zeros changes nothing.
fn frame(text: &str) -> Vec<u8> {
    let mut out = vec![0x81];
    match text.len() {
        short @ 0..=125 => out.push(0x80 | short as u8),
        size => {
            // Nothing Komado says is longer than this can count.
            out.push(0x80 | 126);
            out.extend((size as u16).to_be_bytes());
        }
    }
    out.extend([0; 4]);
    out.extend(text.as_bytes());
    out
}

/// The next message, however many parts it comes in.
fn message(from: &mut impl Read) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let mut head = [0; 2];
        from.read_exact(&mut head)?;
        let size = match head[1] & 0x7f {
            126 => {
                let mut size = [0; 2];
                from.read_exact(&mut size)?;
                u16::from_be_bytes(size).into()
            }
            127 => {
                let mut size = [0; 8];
                from.read_exact(&mut size)?;
                u64::from_be_bytes(size)
            }
            size => size.into(),
        };
        ensure!(size < 64 << 20, "The browser said too much.");
        let mut part = vec![0; size as usize];
        from.read_exact(&mut part)?;
        match head[0] & 0x0f {
            0..=2 => out.extend(part),
            8 => bail!("The browser hung up."),
            // Only a sign of life.
            _ => continue,
        }
        if head[0] & 0x80 != 0 {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_messages_in_parts() {
        let long = "x".repeat(300);
        let mut bytes = vec![0x01, 2, b'a', b'b', 0x89, 0, 0x80, 1, b'c', 0x81, 126, 1, 44];
        bytes.extend(long.as_bytes());
        let mut bytes = bytes.as_slice();
        assert_eq!(message(&mut bytes).unwrap(), b"abc");
        assert_eq!(message(&mut bytes).unwrap(), long.as_bytes());
        assert!(message(&mut bytes).is_err());
        assert!(message(&mut [0x88, 0].as_slice()).is_err());
        assert_eq!(frame("hi"), [0x81, 0x82, 0, 0, 0, 0, b'h', b'i']);
        assert_eq!(frame(&long)[..4], [0x81, 0xfe, 1, 44]);
    }

    #[test]
    fn takes_only_the_cookies_of_the_site() {
        let cookie = |domain: &str| json!({ "name": PASS, "value": "v", "domain": domain, "path": "/" });
        assert!(is_for(&cookie(".site.test"), "www.site.test"));
        assert!(is_for(&cookie("site.test"), "site.test"));
        assert!(!is_for(&cookie("other-site.test"), "site.test"));
        assert!(!is_for(&cookie(""), "site.test"));
        assert_eq!(line(&cookie(".site.test")), "cf_clearance=v; Domain=.site.test; Path=/; Max-Age=31536000");
    }
}
