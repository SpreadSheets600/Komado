use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};
use std::io::{Read, Write};

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const PING: u32 = 3;
const PONG: u32 = 4;
const LONGEST: u32 = 1 << 16;

pub fn show(pipe: &mut Option<Pipe>, app: &str, command: &Value) -> Result<()> {
    let pipe = match pipe {
        Some(pipe) => pipe,
        None => {
            let mut new = connect().context("it is not open")?;
            ask(&mut new, HANDSHAKE, &json!({ "v": 1, "client_id": app }))?;
            pipe.insert(new)
        }
    };
    ask(pipe, FRAME, command)
}

#[cfg(unix)]
pub type Pipe = std::os::unix::net::UnixStream;
#[cfg(windows)]
pub type Pipe = std::fs::File;

#[cfg(unix)]
fn connect() -> Option<Pipe> {
    let named = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].into_iter().find_map(std::env::var_os);
    let base = std::path::PathBuf::from(named.unwrap_or("/tmp".into()));
    for folder in ["", "app/com.discordapp.Discord", "snap.discord"] {
        for number in 0..10 {
            let place = base.join(folder).join(format!("discord-ipc-{number}"));
            if let Ok(pipe) = Pipe::connect(place) {
                return Some(pipe);
            }
        }
    }
    None
}

#[cfg(windows)]
fn connect() -> Option<Pipe> {
    let mut options = Pipe::options();
    options.read(true).write(true);
    (0..10).find_map(|number| options.open(format!(r"\\.\pipe\discord-ipc-{number}")).ok())
}

fn send(pipe: &mut impl Write, code: u32, body: &[u8]) -> Result<()> {
    let length = body.len() as u32;
    let frame = [code.to_le_bytes().as_slice(), &length.to_le_bytes(), body].concat();
    Ok(pipe.write_all(&frame)?)
}

fn ask(pipe: &mut (impl Read + Write), code: u32, body: &Value) -> Result<()> {
    send(pipe, code, body.to_string().as_bytes())?;
    loop {
        let (mut code, mut length) = ([0; 4], [0; 4]);
        pipe.read_exact(&mut code)?;
        pipe.read_exact(&mut length)?;
        let (code, length) = (u32::from_le_bytes(code), u32::from_le_bytes(length));
        ensure!(length <= LONGEST, "an answer of {length} bytes");
        let mut body = vec![0; length as usize];
        pipe.read_exact(&mut body)?;
        if code == PING {
            send(pipe, PONG, &body)?;
            continue;
        }
        let answer: Value = serde_json::from_slice(&body)?;
        if code != FRAME || answer["evt"] == "ERROR" {
            bail!("{answer}");
        }
        return Ok(());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn discord_is_answered_and_its_refusals_are_heard() {
        let (mut komado, mut discord) = Pipe::pair().unwrap();
        let hello = json!({ "v": 1 });
        send(&mut discord, PING, b"1").unwrap();
        send(&mut discord, FRAME, br#"{"evt":"READY"}"#).unwrap();
        ask(&mut komado, HANDSHAKE, &hello).unwrap();
        send(&mut discord, FRAME, br#"{"evt":"ERROR"}"#).unwrap();
        assert!(ask(&mut komado, FRAME, &hello).is_err());
        send(&mut discord, 2, br#"{"code":4000}"#).unwrap();
        assert!(ask(&mut komado, FRAME, &hello).is_err());
        discord.write_all(&[1, 0, 0, 0, 255, 255, 255, 255]).unwrap();
        assert!(ask(&mut komado, FRAME, &hello).is_err());

        drop(komado);
        let mut heard = Vec::new();
        discord.read_to_end(&mut heard).unwrap();
        let asked = [[0, 0, 0, 0, 7, 0, 0, 0].as_slice(), br#"{"v":1}"#].concat();
        let answered = [4, 0, 0, 0, 1, 0, 0, 0, b'1'];
        assert!(heard.starts_with(&[asked.as_slice(), &answered].concat()));
    }
}
