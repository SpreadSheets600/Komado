use anyhow::{Context as _, Result, anyhow, bail};
use futures::channel::oneshot;
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use libloading::Library;
use serde::Deserialize;
use smallvec::smallvec;
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int, c_void},
    path::Path,
    ptr,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

const NAMES: &[&str] = if cfg!(windows) {
    &["libmpv-2.dll", "mpv-2.dll"]
} else if cfg!(target_os = "macos") {
    &["libmpv.2.dylib", "/opt/homebrew/lib/libmpv.2.dylib", "/usr/local/lib/libmpv.2.dylib"]
} else {
    &["libmpv.so.2", "libmpv.so"]
};

const PICTURE: u64 = 1;
const MAX_HEIGHT: u32 = 1440;
const SOUND_TRIES: u8 = 3;
const SOUND_PAUSE: Duration = Duration::from_secs(1);

const EVENT_NONE: c_int = 0;
const EVENT_SHUTDOWN: c_int = 1;
const EVENT_COMMAND_REPLY: c_int = 5;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_PROPERTY_CHANGE: c_int = 22;
const END_FILE_ERROR: c_int = 4;
const FORMAT_NONE: c_int = 0;
const FORMAT_STRING: c_int = 1;
const FORMAT_FLAG: c_int = 3;
const FORMAT_DOUBLE: c_int = 5;
const RENDER_API_TYPE: c_int = 1;
const RENDER_SW_SIZE: c_int = 17;
const RENDER_SW_FORMAT: c_int = 18;
const RENDER_SW_STRIDE: c_int = 19;
const RENDER_SW_POINTER: c_int = 20;
const UPDATE_FRAME: u64 = 1;

type Handle = *mut c_void;

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct Property {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

macro_rules! functions {
    ($($field:ident = $name:literal: $type:ty;)*) => {
        struct Api {
            $($field: $type,)*
            _library: Library,
        }

        impl Api {
            fn from(library: Library) -> Result<Self> {
                unsafe {
                    $(let $field = *library.get::<$type>(concat!($name, "\0").as_bytes())?;)*
                    Ok(Self { $($field,)* _library: library })
                }
            }
        }
    };
}

functions! {
    create = "mpv_create": unsafe extern "C" fn() -> Handle;
    initialize = "mpv_initialize": unsafe extern "C" fn(Handle) -> c_int;
    destroy = "mpv_terminate_destroy": unsafe extern "C" fn(Handle);
    error_string = "mpv_error_string": unsafe extern "C" fn(c_int) -> *const c_char;
    set_option = "mpv_set_option_string": unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int;
    set_property = "mpv_set_property_string": unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int;
    command_async = "mpv_command_async": unsafe extern "C" fn(Handle, u64, *const *const c_char) -> c_int;
    observe = "mpv_observe_property": unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int;
    wait_event = "mpv_wait_event": unsafe extern "C" fn(Handle, f64) -> *const Event;
    wakeup = "mpv_wakeup": unsafe extern "C" fn(Handle);
    render_create = "mpv_render_context_create": unsafe extern "C" fn(*mut Handle, Handle, *mut Param) -> c_int;
    render_callback = "mpv_render_context_set_update_callback":
        unsafe extern "C" fn(Handle, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void);
    render_update = "mpv_render_context_update": unsafe extern "C" fn(Handle) -> u64;
    render = "mpv_render_context_render": unsafe extern "C" fn(Handle, *mut Param) -> c_int;
    render_free = "mpv_render_context_free": unsafe extern "C" fn(Handle);
}

impl Api {
    fn load() -> Result<Self> {
        let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(NAMES[0])));
        let paths = beside.into_iter().chain(NAMES.iter().map(Into::into));
        let library = paths.into_iter().find_map(|path| unsafe { Library::new(path) }.ok()).context(
            if cfg!(target_os = "macos") {
                "Playing video needs mpv. Install it with \"brew install mpv\"."
            } else if cfg!(windows) {
                "libmpv-2.dll is missing. It belongs beside komado.exe."
            } else {
                "Playing video needs libmpv. Install the package named libmpv2, mpv-libs or mpv."
            },
        )?;
        Self::from(library).context("This version of libmpv is too old.")
    }

    fn check(&self, code: c_int) -> Result<()> {
        if code >= 0 {
            return Ok(());
        }
        let text = unsafe { CStr::from_ptr((self.error_string)(code)) };
        Err(anyhow!("{}", text.to_string_lossy()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Track {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub selected: bool,
}

impl Track {
    pub fn name(&self) -> String {
        match (&self.title, &self.lang) {
            (Some(title), Some(lang)) if !title.eq_ignore_ascii_case(lang) => format!("{title} ({lang})"),
            (Some(name), _) | (None, Some(name)) => name.clone(),
            _ => format!("Track {}", self.id),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub position: f64,
    pub duration: f64,
    pub cached: f64,
    pub paused: bool,
    pub waiting: bool,
    pub seeking: bool,
    pub shown: Option<Instant>,
    pub ended: bool,
    pub loaded: u64,
    pub height: f64,
    pub tracks: Vec<Track>,
    pub error: Option<String>,
}

impl State {
    pub fn looks_like(&self, other: &Self) -> bool {
        let second = |state: &Self| (state.position as i64, state.cached as i64);
        let (position, cached, shown) = (self.position, self.cached, self.shown);
        second(self) == second(other) && *self == Self { position, cached, shown, ..other.clone() }
    }

    pub fn place(&self, speed: f64) -> f64 {
        if self.paused || self.waiting || self.seeking {
            return self.position;
        }
        let since = self.shown.map_or(0., |shown| shown.elapsed().as_secs_f64());
        self.position + since.min(0.25) * speed
    }
}

#[derive(Default)]
struct Sound {
    lost: bool,
    tries: u8,
    next: Option<Instant>,
}

impl Sound {
    fn goes_to(&mut self, output: Option<&[u8]>) {
        match output {
            Some(b"null") if !self.lost => {
                self.lost = true;
                self.next = Some(Instant::now() + SOUND_PAUSE);
            }
            Some(b"null") | None => {}
            Some(_) => *self = Self { lost: false, tries: SOUND_TRIES, next: None },
        }
    }

    fn devices_changed(&mut self) {
        if self.lost {
            self.tries = SOUND_TRIES;
            self.next = Some(Instant::now() + SOUND_PAUSE);
        }
    }

    fn wait(&self) -> Option<Duration> {
        let next = self.next.filter(|_| self.lost && self.tries > 0)?;
        Some(next.saturating_duration_since(Instant::now()))
    }

    fn tried(&mut self) {
        self.tries -= 1;
        self.next = Some(Instant::now() + SOUND_PAUSE);
    }
}

struct Shared {
    api: Api,
    handle: Handle,
    state: Mutex<State>,
    sound: Mutex<Sound>,
    frame: Mutex<Option<Arc<RenderImage>>>,
    picture: Mutex<Option<oneshot::Sender<Result<()>>>>,
    size: AtomicU64,
    stop: AtomicBool,
    redraw: Mutex<Option<bool>>,
    redraw_asked: Condvar,
    changed: Box<dyn Fn() + Send + Sync>,
}

unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

pub struct Mpv {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Mpv {
    pub fn start(fonts: &Path, changed: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let api = Api::load()?;
        let handle = unsafe {
            let handle = (api.create)();
            if handle.is_null() {
                bail!("mpv could not start.");
            }
            for (name, value) in [
                ("config", "no"),
                ("terminal", "no"),
                ("vo", "libmpv"),
                ("hwdec", "auto-copy"),
                ("idle", "yes"),
                ("keep-open", "yes"),
                ("ytdl", "no"),
                ("load-scripts", "no"),
                ("osc", "no"),
                ("osd-level", "0"),
                ("input-default-bindings", "no"),
                ("input-vo-keyboard", "no"),
                ("sub-auto", "no"),
                ("sub-fonts-dir", &fonts.to_string_lossy()),
                ("sws-fast", "yes"),
                ("sws-scaler", "bilinear"),
                ("zimg-scaler", "bilinear"),
                ("zimg-dither", "no"),
                ("audio-client-name", "Komado"),
                ("audio-fallback-to-null", "yes"),
                ("demuxer-max-bytes", "48MiB"),
                ("demuxer-max-back-bytes", "8MiB"),
                ("demuxer-lavf-o", "allowed_extensions=ALL,extension_picky=0,seg_max_retry=5"),
                (
                    "stream-lavf-o",
                    "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=4",
                ),
            ] {
                let (name, value) = (CString::new(name)?, CString::new(value)?);
                (api.set_option)(handle, name.as_ptr(), value.as_ptr());
            }
            if let Err(error) = api.check((api.initialize)(handle)) {
                (api.destroy)(handle);
                bail!("mpv could not start: {error}");
            }
            for (name, format) in [
                (c"time-pos", FORMAT_DOUBLE),
                (c"duration", FORMAT_DOUBLE),
                (c"demuxer-cache-time", FORMAT_DOUBLE),
                (c"pause", FORMAT_FLAG),
                (c"paused-for-cache", FORMAT_FLAG),
                (c"seeking", FORMAT_FLAG),
                (c"eof-reached", FORMAT_FLAG),
                (c"track-list", FORMAT_STRING),
                (c"height", FORMAT_DOUBLE),
                (c"current-ao", FORMAT_STRING),
                (c"audio-device-list", FORMAT_STRING),
            ] {
                (api.observe)(handle, 0, name.as_ptr(), format);
            }
            handle
        };
        let shared = Arc::new(Shared {
            api,
            handle,
            state: Mutex::default(),
            sound: Mutex::default(),
            frame: Mutex::default(),
            picture: Mutex::default(),
            size: AtomicU64::new(pack(1280, 720)),
            stop: AtomicBool::new(false),
            redraw: Mutex::new(None),
            redraw_asked: Condvar::new(),
            changed: Box::new(changed),
        });
        let (ready, started) = std::sync::mpsc::channel();
        let draw = {
            let shared = shared.clone();
            std::thread::Builder::new().name("mpv-draw".into()).spawn(move || shared.draw(ready))?
        };
        let events = {
            let shared = shared.clone();
            std::thread::Builder::new().name("mpv-events".into()).spawn(move || shared.events())?
        };
        let mpv = Self { shared, threads: vec![draw, events] };
        started.recv().context("mpv could not draw.")??;
        Ok(mpv)
    }

    pub fn open(&self, url: &str) {
        self.shared.state.lock().unwrap().error = None;
        self.command(&["loadfile", url, "replace"]);
    }

    pub fn send_headers(&self, headers: &HashMap<String, String>) {
        self.command(&["change-list", "http-header-fields", "clr", ""]);
        for (name, value) in headers {
            if !name.contains(['\r', '\n']) && !value.contains(['\r', '\n']) {
                self.command(&["change-list", "http-header-fields", "append", &format!("{name}: {value}")]);
            }
        }
    }

    pub fn forget(&self) {
        let mut state = self.shared.state.lock().unwrap();
        *state = State { loaded: state.loaded, ..State::default() };
    }

    pub fn command(&self, args: &[&str]) {
        if let Err(error) = self.send(0, args) {
            log::warn!("mpv refused {args:?}: {error}");
        }
    }

    pub fn save_picture(&self, path: &str) -> oneshot::Receiver<Result<()>> {
        let (tx, rx) = oneshot::channel();
        *self.shared.picture.lock().unwrap() = Some(tx);
        let sent = self.send(PICTURE, &["screenshot-to-file", path, "subtitles"]);
        if sent.is_err() {
            self.shared.pictured(sent);
        }
        rx
    }

    fn send(&self, id: u64, args: &[&str]) -> Result<()> {
        let args = args.iter().map(|arg| CString::new(*arg)).collect::<Result<Vec<_>, _>>()?;
        let mut pointers: Vec<_> = args.iter().map(|arg| arg.as_ptr()).collect();
        pointers.push(ptr::null());
        let sent = unsafe { (self.shared.api.command_async)(self.shared.handle, id, pointers.as_ptr()) };
        self.shared.api.check(sent)
    }

    pub fn set(&self, name: &str, value: &str) {
        if let Err(error) = self.try_set(name, value) {
            log::warn!("mpv refused {name}={value}: {error}");
        }
    }

    fn try_set(&self, name: &str, value: &str) -> Result<()> {
        let (name, value) = (CString::new(name)?, CString::new(value)?);
        let set = unsafe { (self.shared.api.set_property)(self.shared.handle, name.as_ptr(), value.as_ptr()) };
        self.shared.api.check(set)
    }

    pub fn state(&self) -> State {
        self.shared.state.lock().unwrap().clone()
    }

    pub fn frame(&self) -> Option<Arc<RenderImage>> {
        self.shared.frame.lock().unwrap().clone()
    }

    pub fn resize(&self, width: u32, height: u32) {
        let height = height.max(2);
        let own = self.shared.state.lock().unwrap().height as u32;
        let most = if own == 0 { MAX_HEIGHT } else { own.clamp(1080, MAX_HEIGHT) };
        let shrink = (most as f32 / height as f32).min(1.);
        let size = pack(((width as f32 * shrink) as u32).max(2), (height as f32 * shrink) as u32);
        if self.shared.size.swap(size, Ordering::Relaxed) != size {
            self.shared.ask_redraw(true);
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        let shared = self.shared.clone();
        let threads = std::mem::take(&mut self.threads);
        shared.stop.store(true, Ordering::Relaxed);
        shared.ask_redraw(false);
        unsafe { (shared.api.wakeup)(shared.handle) };
        std::thread::spawn(move || {
            for thread in threads {
                thread.join().ok();
            }
            unsafe { (shared.api.destroy)(shared.handle) };
        });
    }
}

fn pack(width: u32, height: u32) -> u64 {
    (width as u64) << 32 | height as u64
}

unsafe extern "C" fn on_update(shared: *mut c_void) {
    unsafe { &*shared.cast::<Shared>() }.ask_redraw(false);
}

impl Shared {
    fn ask_redraw(&self, forced: bool) {
        let mut asked = self.redraw.lock().unwrap();
        *asked = Some(asked.unwrap_or(false) | forced);
        self.redraw_asked.notify_one();
    }

    fn draw(&self, ready: std::sync::mpsc::Sender<Result<()>>) {
        let mut context: Handle = ptr::null_mut();
        let mut params = [
            Param { kind: RENDER_API_TYPE, data: c"sw".as_ptr() as *mut c_void },
            Param { kind: 0, data: ptr::null_mut() },
        ];
        let created = unsafe { (self.api.render_create)(&mut context, self.handle, params.as_mut_ptr()) };
        if let Err(error) = self.api.check(created) {
            ready.send(Err(error)).ok();
            return;
        }
        unsafe { (self.api.render_callback)(context, Some(on_update), self as *const Self as *mut c_void) };
        ready.send(Ok(())).ok();

        while !self.stop.load(Ordering::Relaxed) {
            let forced = {
                let asked = self.redraw.lock().unwrap();
                self.redraw_asked.wait_while(asked, |asked| asked.is_none()).unwrap().take() == Some(true)
            };
            let update = unsafe { (self.api.render_update)(context) };
            if (update & UPDATE_FRAME != 0 || forced)
                && let Some(frame) = self.draw_frame(context)
            {
                *self.frame.lock().unwrap() = Some(frame);
                (self.changed)();
            }
        }
        unsafe {
            (self.api.render_callback)(context, None, ptr::null_mut());
            (self.api.render_free)(context);
        }
    }

    fn draw_frame(&self, context: Handle) -> Option<Arc<RenderImage>> {
        let size = self.size.load(Ordering::Relaxed);
        let (width, height) = ((size >> 32) as u32, size as u32);
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let mut dimensions = [width as c_int, height as c_int];
        let mut stride = width as usize * 4;
        let mut params = [
            Param { kind: RENDER_SW_SIZE, data: dimensions.as_mut_ptr().cast() },
            Param { kind: RENDER_SW_FORMAT, data: c"bgr0".as_ptr() as *mut c_void },
            Param { kind: RENDER_SW_STRIDE, data: (&raw mut stride).cast() },
            Param { kind: RENDER_SW_POINTER, data: pixels.as_mut_ptr().cast() },
            Param { kind: 0, data: ptr::null_mut() },
        ];
        let drawn = unsafe { (self.api.render)(context, params.as_mut_ptr()) };
        if let Err(error) = self.api.check(drawn) {
            log::warn!("mpv could not draw a frame: {error}");
            return None;
        }
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        let image = RgbaImage::from_raw(width, height, pixels)?;
        Some(Arc::new(RenderImage::new(smallvec![Frame::new(image)])))
    }

    fn pictured(&self, done: Result<()>) {
        if let Some(asked) = self.picture.lock().unwrap().take() {
            asked.send(done).ok();
        }
    }

    fn events(&self) {
        while !self.stop.load(Ordering::Relaxed) {
            let wait = self.sound.lock().unwrap().wait();
            if wait.is_some_and(|wait| wait.is_zero()) {
                self.find_sound();
                continue;
            }
            let wait = wait.map_or(-1., |wait| wait.as_secs_f64());
            let event = unsafe { &*(self.api.wait_event)(self.handle, wait) };
            match event.id {
                EVENT_NONE => continue,
                EVENT_SHUTDOWN => break,
                EVENT_COMMAND_REPLY => {
                    let done = self.api.check(event.error);
                    if let Err(error) = &done {
                        log::warn!("mpv: {error}");
                    }
                    if event.userdata == PICTURE {
                        self.pictured(done);
                    }
                    continue;
                }
                EVENT_FILE_LOADED => {
                    let mut state = self.state.lock().unwrap();
                    state.loaded += 1;
                    state.error = None;
                }
                EVENT_END_FILE => {
                    let end = unsafe { &*event.data.cast::<EndFile>() };
                    if end.reason == END_FILE_ERROR {
                        let error = self.api.check(end.error).err().map(|error| error.to_string());
                        self.state.lock().unwrap().error = Some(error.unwrap_or_default());
                    }
                }
                EVENT_PROPERTY_CHANGE => self.property(unsafe { &*event.data.cast::<Property>() }),
                _ => continue,
            }
            (self.changed)();
        }
    }

    fn find_sound(&self) {
        self.sound.lock().unwrap().tried();
        let args = [c"ao-reload".as_ptr(), ptr::null()];
        let sent = unsafe { (self.api.command_async)(self.handle, 0, args.as_ptr()) };
        if let Err(error) = self.api.check(sent) {
            log::warn!("mpv could not look for a speaker: {error}");
        }
    }

    fn property(&self, property: &Property) {
        let (name, number, flag, text) = unsafe {
            let name = CStr::from_ptr(property.name).to_bytes();
            match property.format {
                FORMAT_NONE => (name, 0., false, None),
                FORMAT_DOUBLE => (name, *property.data.cast::<f64>(), false, None),
                FORMAT_FLAG => (name, 0., *property.data.cast::<c_int>() != 0, None),
                FORMAT_STRING => {
                    (name, 0., false, Some(CStr::from_ptr(*property.data.cast::<*const c_char>()).to_bytes()))
                }
                _ => return,
            }
        };
        match name {
            b"current-ao" => return self.sound.lock().unwrap().goes_to(text),
            b"audio-device-list" => return self.sound.lock().unwrap().devices_changed(),
            _ => {}
        }
        let mut state = self.state.lock().unwrap();
        match name {
            b"time-pos" if property.format != FORMAT_NONE => {
                (state.position, state.shown) = (number, Some(Instant::now()));
            }
            b"duration" => state.duration = number,
            b"demuxer-cache-time" => state.cached = number,
            b"height" => state.height = number,
            b"pause" => state.paused = flag,
            b"paused-for-cache" => state.waiting = flag,
            b"seeking" => state.seeking = flag,
            b"eof-reached" => state.ended = flag,
            b"track-list" => state.tracks = text.and_then(|t| serde_json::from_slice(t).ok()).unwrap_or_default(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let since = Instant::now();
        while !done() {
            assert!(since.elapsed() < Duration::from_secs(15), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn sound_comes_back_after_its_device_went() {
        if std::env::var_os("KOMADO_TEST_MPV").is_none() {
            return;
        }
        let mpv = Mpv::start(Path::new("."), || {}).unwrap();
        let plays = || !mpv.shared.sound.lock().unwrap().lost && mpv.shared.sound.lock().unwrap().tries > 0;
        let selected = || mpv.state().tracks.iter().any(|track| track.kind == "audio" && track.selected);
        mpv.set("ao", "pcm");
        mpv.set("ao-pcm-file", "/dev/null");
        mpv.open("av://lavfi:sine");
        wait_for("nothing plays", || plays() && selected());

        mpv.set("ao-pcm-file", "/nowhere/sound");
        mpv.command(&["ao-reload"]);
        wait_for("the lost device went unnoticed", || mpv.shared.sound.lock().unwrap().lost);
        assert!(selected());

        mpv.set("ao-pcm-file", "/dev/null");
        wait_for("the sound stayed away", plays);
        assert!(selected());
    }
}
