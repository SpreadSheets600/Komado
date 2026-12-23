//! Talks to the extension host (`host/`), which runs the extensions.
//!
//! One JSON object per line, answered in any order. On desktop the host is a child process with
//! its own Java runtime; on Android it lives in this process and is called over JNI.

use crate::extensions::Installed;
use anyhow::{Context as _, Result, anyhow};
use futures::channel::oneshot;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use url::Url;

pub const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/144.0.0.0 Safari/537.36";

/// How long the host may do nothing before it is stopped.
const UNUSED: Duration = Duration::from_secs(5 * 60);

/// A site that wants to see a browser before it answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub url: String,
    /// The browser the extension says it is.
    pub agent: String,
}

impl Check {
    fn text(&self) -> String {
        let site = Url::parse(&self.url).ok().and_then(|url| url.host_str().map(str::to_owned));
        format!("{} checks that its visitors use a browser.", site.unwrap_or_else(|| self.url.clone()))
    }
}

#[derive(Clone)]
pub struct Host(Arc<Inner>);

struct Inner {
    root: PathBuf,
    waiting: Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>,
    next: AtomicU64,
    link: Mutex<Option<Link>>,
    checks: Mutex<Vec<Check>>,
    /// When it was last asked something, and those who need it although they ask nothing.
    used: Mutex<Instant>,
    held: Arc<()>,
}

impl Host {
    pub fn new(root: PathBuf) -> Self {
        Self(Arc::new(Inner {
            root,
            waiting: Mutex::default(),
            next: AtomicU64::new(1),
            link: Mutex::new(None),
            checks: Mutex::default(),
            used: Mutex::new(Instant::now()),
            held: Arc::default(),
        }))
    }

    /// Keeps it running for as long as this is kept: a video can come through it without a question.
    pub fn hold(&self) -> Arc<()> {
        self.0.held.clone()
    }

    /// Stops it when nobody has needed it for a while, for it takes a lot of memory. The next question
    /// starts it again. On Android it is part of the app.
    pub fn rest(&self) {
        let inner = &self.0;
        let idle = inner.used.lock().unwrap().elapsed() > UNUSED;
        if cfg!(target_os = "android") || !idle || Arc::strong_count(&inner.held) > 1 {
            return;
        }
        let mut link = inner.link.lock().unwrap();
        if link.is_some() && inner.waiting.lock().unwrap().is_empty() {
            *link = None;
        }
    }

    pub async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let answer = match self.ask(method, &params).await? {
            Some(answer) => answer,
            // It stopped, and a new one is started. Twice for the same question is no accident.
            None => self.ask(method, &params).await?.context("The extension host stopped.")?,
        };
        serde_json::from_value(answer?).context("The extension host sent an answer Komado could not read.")
    }

    /// None if the host stopped before it answered.
    async fn ask(&self, method: &str, params: &Value) -> Result<Option<Result<Value>>> {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        // Dropped after the channel, for `send` to see that nobody listens.
        let _call = Call { inner: self.0.clone(), id };
        let (tx, rx) = oneshot::channel();
        let line = json!({ "id": id, "method": method, "params": params }).to_string();
        let inner = self.0.clone();
        // Starting the host and writing to its pipe both block.
        blocking::unblock(move || inner.send(id, tx, &line)).await?;
        Ok(rx.await.ok())
    }

    /// The check an error is about, if it is about one.
    pub fn check_in(&self, error: &str) -> Option<Check> {
        self.0.checks.lock().unwrap().iter().find(|check| error.contains(&check.text())).cloned()
    }

    /// A call to one source of an installed extension.
    pub async fn source<T: DeserializeOwned>(
        &self,
        extension: &Installed,
        source: &str,
        method: &str,
        mut params: Value,
    ) -> Result<T> {
        params["pkg"] = json!(extension.package.pkg);
        params["apk"] = json!(extension.path);
        params["signer"] = json!(extension.package.signer);
        params["source"] = json!(source);
        self.call(method, params).await
    }
}

/// A question on its way. When nobody waits for the answer any more, the host need not find it.
struct Call {
    inner: Arc<Inner>,
    id: u64,
}

impl Drop for Call {
    fn drop(&mut self) {
        if self.inner.waiting.lock().unwrap().remove(&self.id).is_none() {
            return;
        }
        let (inner, id) = (self.inner.clone(), self.id);
        let cancel = move || {
            let line = json!({ "id": 0, "method": "cancel", "params": { "id": id } }).to_string();
            if let Some(link) = inner.link.lock().unwrap().as_mut() {
                link.write(&line).ok();
            }
        };
        blocking::unblock(cancel).detach();
    }
}

impl Inner {
    fn send(self: &Arc<Self>, id: u64, answer: oneshot::Sender<Result<Value>>, line: &str) -> Result<()> {
        *self.used.lock().unwrap() = Instant::now();
        let mut link = self.link.lock().unwrap();
        let running = match link.as_mut() {
            Some(running) => running,
            None => link.insert(Link::start(self)?),
        };
        {
            let mut waiting = self.waiting.lock().unwrap();
            if answer.is_canceled() {
                return Ok(());
            }
            waiting.insert(id, answer);
        }
        if running.write(line).is_err() {
            self.stopped(&mut link);
        }
        Ok(())
    }

    /// Wakes everyone who waits for it. The next question starts a new one.
    fn stopped(&self, link: &mut Option<Link>) {
        *link = None;
        self.waiting.lock().unwrap().clear();
    }

    /// One line from the host: an answer, or a question of its own.
    fn receive(&self, line: &str) -> Option<String> {
        let mut message: Value = serde_json::from_str(line).ok()?;
        if let Some(ask) = message.get("ask") {
            // The host asks for a browser of the app's own. Komado leaves it to the person instead.
            return Some(json!({ "id": 0, "method": "answer", "params": { "ask": ask, "result": null } }).to_string());
        }
        let waiting = self.waiting.lock().unwrap().remove(&message.get("id")?.as_u64()?)?;
        let result = match message.get("error") {
            Some(error) => {
                // The rest of a long one is for programmers, and in the log.
                let text = error["message"].as_str().and_then(|text| text.lines().next());
                let text = text.unwrap_or("The extension failed.").replace("SCANCORE", "Komado");
                Err(match error["verifyUrl"].as_str() {
                    Some(url) => {
                        let agent = error["verifyAgent"].as_str().unwrap_or(USER_AGENT);
                        let check = Check { url: url.into(), agent: agent.into() };
                        let text = check.text();
                        let mut checks = self.checks.lock().unwrap();
                        checks.retain(|known| known.text() != text);
                        checks.push(check);
                        anyhow!(text)
                    }
                    None => anyhow!(text),
                })
            }
            None => Ok(message["result"].take()),
        };
        waiting.send(result).ok();
        None
    }
}

#[cfg(not(target_os = "android"))]
struct Link {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
}

#[cfg(not(target_os = "android"))]
impl Link {
    fn start(inner: &Arc<Inner>) -> Result<Self> {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let runtime = runtime_dir().context(
            "The extension runtime is missing. Install Komado from a full download, which has it in \"runtime\".",
        )?;
        std::fs::create_dir_all(&inner.root)?;
        let java = runtime.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" });
        let mut command = Command::new(java);
        command
            // Code made from Android's has types the verifier cannot follow, though Android does.
            .args(["-XX:+UnlockDiagnosticVMOptions", "-XX:-BytecodeVerificationRemote"])
            // By default it takes what it likes and gives nothing back.
            .args(["-Xms16m", "-Xmx512m", "-XX:MinHeapFreeRatio=10", "-XX:MaxHeapFreeRatio=25"])
            .args(["-Xss2m", "-XX:+UseSerialGC", "-XX:TieredStopAtLevel=1", "-Dfile.encoding=UTF-8"])
            .args(std::env::var("KOMADO_JAVA_OPTS").iter().flat_map(|opts| opts.split_whitespace()))
            .arg("-cp")
            .arg(runtime.join("lib").join("host").join("*"))
            .arg("com.mediumdev.scancore.host.desktop.MainKt")
            .arg("--root")
            .arg(&inner.root)
            .args(["--user-agent", USER_AGENT, "--app-version", env!("CARGO_PKG_VERSION")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().context("The extension runtime could not start.")?;
        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;
        let stderr = child.stderr.take().context("no stderr")?;
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                log::debug!(target: "host", "{line}");
            }
        });
        let (weak, process) = (Arc::downgrade(inner), child.id());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Some(inner) = weak.upgrade() else { return };
                if let Some(answer) = inner.receive(&line)
                    && let Some(link) = inner.link.lock().unwrap().as_mut()
                {
                    link.write(&answer).ok();
                }
            }
            let Some(inner) = weak.upgrade() else { return };
            let mut link = inner.link.lock().unwrap();
            // Another may be running by now.
            if link.as_ref().is_some_and(|link| link.child.id() == process) {
                log::warn!("the extension host stopped");
                inner.stopped(&mut link);
            }
        });
        Ok(Self { child, stdin })
    }

    fn write(&mut self, line: &str) -> Result<()> {
        use std::io::Write;
        writeln!(self.stdin, "{line}").and_then(|_| self.stdin.flush()).context("The extension host stopped.")
    }
}

#[cfg(not(target_os = "android"))]
impl Drop for Link {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// `runtime/` beside the executable, where the downloads put it. A Mac app may only hold code there, so
/// its runtime is with the resources.
#[cfg(not(target_os = "android"))]
fn runtime_dir() -> Option<PathBuf> {
    let place = if cfg!(target_os = "macos") { "../Resources/runtime" } else { "runtime" };
    let beside = || Some(std::env::current_exe().ok()?.parent()?.join(place));
    std::env::var_os("KOMADO_RUNTIME").map(PathBuf::from).or_else(beside).filter(|dir| dir.join("bin").is_dir())
}

#[cfg(target_os = "android")]
struct Link;

#[cfg(target_os = "android")]
static RUNNING: std::sync::OnceLock<Arc<Inner>> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
const BRIDGE: &str = "com.mediumdev.scancore.host.android.Bridge";

#[cfg(target_os = "android")]
impl Link {
    fn start(inner: &Arc<Inner>) -> Result<Self> {
        use gpui_mobile::android::jni::{activity, find_app_class, with_env};
        use jni::objects::JValue;

        RUNNING.set(inner.clone()).ok();
        let root = inner.root.to_string_lossy().into_owned();
        with_env(|env| {
            let bridge = find_app_class(env, BRIDGE)?;
            let context = activity(env)?;
            let mut text = |value: &str| env.new_string(value).map_err(|e| e.to_string());
            let (root, agent, version, none) =
                (text(&root)?, text(USER_AGENT)?, text(env!("CARGO_PKG_VERSION"))?, text("")?);
            env.call_static_method(
                &bridge,
                jni::jni_str!("start"),
                jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                &[
                    JValue::Object(&context),
                    JValue::Object(&root),
                    JValue::Object(&agent),
                    JValue::Object(&version),
                    JValue::Object(&none),
                    JValue::Object(&none),
                ],
            )
            .map_err(|error| {
                env.exception_describe();
                env.exception_clear();
                error.to_string()
            })?;
            Ok(())
        })
        .map_err(|error| anyhow!("The extension host could not start: {error}"))?;
        Ok(Self)
    }

    fn write(&mut self, line: &str) -> Result<()> {
        use gpui_mobile::android::jni::{find_app_class, with_env};
        use jni::objects::JValue;

        with_env(|env| {
            let bridge = find_app_class(env, BRIDGE)?;
            let line = env.new_string(line).map_err(|e| e.to_string())?;
            env.call_static_method(
                &bridge,
                jni::jni_str!("send"),
                jni::jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&line)],
            )
            .map_err(|error| {
                env.exception_clear();
                error.to_string()
            })?;
            Ok(())
        })
        .map_err(|error| anyhow!("The extension host did not take the request: {error}"))
    }
}

/// `Bridge.reply`: the host's lines on Android.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_mediumdev_scancore_host_android_Bridge_reply<'a>(
    _env: jni::EnvUnowned<'a>,
    _class: jni::objects::JClass<'a>,
    line: jni::objects::JString<'a>,
) {
    let line = line.to_string();
    // Off this thread: answering calls back into the bridge.
    std::thread::spawn(move || {
        let Some(inner) = RUNNING.get() else { return };
        if let Some(answer) = inner.receive(&line)
            && let Some(link) = inner.link.lock().unwrap().as_mut()
        {
            link.write(&answer).ok();
        }
    });
}

#[cfg(all(test, not(target_os = "android")))]
impl Host {
    /// As when the system runs out of memory.
    pub fn crash(&self) {
        self.0.link.lock().unwrap().as_mut().expect("it runs").child.kill().unwrap();
    }

    pub fn waiting(&self) -> usize {
        self.0.waiting.lock().unwrap().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_reach_their_caller() {
        let host = Host::new(PathBuf::new());
        let ask = |id| {
            let (tx, rx) = oneshot::channel();
            host.0.waiting.lock().unwrap().insert(id, tx);
            rx
        };
        let (mut first, mut second) = (ask(1), ask(2));
        assert_eq!(host.0.receive(r#"{"id":2,"result":[7]}"#), None);
        assert_eq!(host.0.receive(r#"{"id":1,"error":{"message":"SCANCORE says no"}}"#), None);
        assert_eq!(second.try_recv().unwrap().unwrap().unwrap(), json!([7]));
        assert_eq!(first.try_recv().unwrap().unwrap().unwrap_err().to_string(), "Komado says no");

        let answer = host.0.receive(r#"{"ask":4,"method":"solveBrowserCheck","params":{}}"#).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&answer).unwrap()["params"]["ask"], 4);
        assert_eq!(host.0.receive("not json"), None);

        let mut third = ask(3);
        let error = json!({ "message": "", "verifyUrl": "https://a.test/", "verifyAgent": "B" });
        host.0.receive(&json!({ "id": 3, "error": error }).to_string());
        let said = third.try_recv().unwrap().unwrap().unwrap_err().to_string();
        assert_eq!(host.check_in(&format!("Oh. {said}")).unwrap().agent, "B");
        assert_eq!(host.check_in("Something else"), None);
    }
}
