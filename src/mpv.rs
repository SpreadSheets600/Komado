//! libmpv, found and loaded when a video is first played.
//!
//! mpv draws into memory on a thread of its own and each finished frame is handed to GPUI as an
//! image.
// shortcut: frames go through main memory, share a GPU texture instead if 4K video stutters.

use anyhow::{Context as _, Result, anyhow, bail};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use libloading::Library;
use serde::Deserialize;
use smallvec::smallvec;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    path::Path,
    ptr,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
};

const NAMES: &[&str] = if cfg!(windows) {
    &["libmpv-2.dll", "mpv-2.dll"]
} else if cfg!(target_os = "macos") {
    &["libmpv.2.dylib", "/opt/homebrew/lib/libmpv.2.dylib", "/usr/local/lib/libmpv.2.dylib"]
} else {
    &["libmpv.so.2", "libmpv.so"]
};

/// Frames larger than this are scaled up by the GPU instead.
const MAX_HEIGHT: u32 = 1440;

// client.h and render.h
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
                // SAFETY: the names and types are those of libmpv's client API, version 2.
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
        // SAFETY: loading libmpv runs only its own start-up code.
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
        // SAFETY: always a static string.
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

#[derive(Clone, Debug, Default)]
pub struct State {
    pub position: f64,
    pub duration: f64,
    /// How far ahead is downloaded, in seconds from the start.
    pub cached: f64,
    pub paused: bool,
    pub waiting: bool,
    pub ended: bool,
    /// Counts files opened, so tracks are added once to each.
    pub loaded: u64,
    /// Lines of the picture as it was made, 0 until that is known.
    pub height: f64,
    pub tracks: Vec<Track>,
    pub error: Option<String>,
}

struct Shared {
    api: Api,
    handle: Handle,
    state: Mutex<State>,
    frame: Mutex<Option<Arc<RenderImage>>>,
    /// Width and height to draw at, packed so they change together.
    size: AtomicU64,
    stop: AtomicBool,
    /// Asked for since the last frame, and whether it is drawn even if mpv has nothing new. What comes while a
    /// frame is being drawn waits here: forgetting it costs the next frame.
    redraw: Mutex<Option<bool>>,
    redraw_asked: Condvar,
    changed: Box<dyn Fn() + Send + Sync>,
}

// SAFETY: libmpv's client API may be called from any thread. The render context, which may not,
// stays on the drawing thread.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

pub struct Mpv {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Mpv {
    /// `changed` is called from mpv's threads whenever there is a new frame or state.
    /// Fonts for subtitles are looked for in the folder `fonts` too.
    pub fn start(fonts: &Path, changed: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let api = Api::load()?;
        // SAFETY: called as documented: options before mpv_initialize, observers after.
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
                // Scaling is left to the GPU as far as it goes. What mpv still does is not worth more.
                ("sws-fast", "yes"),
                ("sws-scaler", "bilinear"),
                ("zimg-scaler", "bilinear"),
                ("zimg-dither", "no"),
                ("audio-client-name", "Komado"),
                // Minutes of a stream, without holding hundreds of megabytes of it.
                ("demuxer-max-bytes", "80MiB"),
                ("demuxer-max-back-bytes", "16MiB"),
                // Some sites name pieces of video as pictures, and downloads have keys beside them.
                ("demuxer-lavf-o", "allowed_extensions=ALL,extension_picky=0"),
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
            ] {
                (api.observe)(handle, 0, name.as_ptr(), format);
            }
            handle
        };
        let shared = Arc::new(Shared {
            api,
            handle,
            state: Mutex::default(),
            frame: Mutex::default(),
            size: AtomicU64::new(pack(1280, 720)),
            stop: AtomicBool::new(false),
            redraw: Mutex::new(None),
            redraw_asked: Condvar::new(),
            changed: Box::new(changed),
        });
        // mpv shows nothing for files opened before the drawing side exists.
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
        // Otherwise the last file's failure reads as this one's until mpv gets to it.
        self.shared.state.lock().unwrap().error = None;
        self.command(&["loadfile", url, "replace"]);
    }

    /// What is known of the last file is not about the next.
    pub fn forget(&self) {
        let mut state = self.shared.state.lock().unwrap();
        *state = State { loaded: state.loaded, ..State::default() };
    }

    pub fn command(&self, args: &[&str]) {
        let Ok(args) = args.iter().map(|arg| CString::new(*arg)).collect::<Result<Vec<_>, _>>() else {
            return log::warn!("a command to mpv had a zero byte in it");
        };
        let mut pointers: Vec<_> = args.iter().map(|arg| arg.as_ptr()).collect();
        pointers.push(ptr::null());
        // SAFETY: a null-terminated array of strings, which mpv copies before returning.
        let sent = unsafe { (self.shared.api.command_async)(self.shared.handle, 0, pointers.as_ptr()) };
        if let Err(error) = self.shared.api.check(sent) {
            log::warn!("mpv refused {args:?}: {error}");
        }
    }

    pub fn set(&self, name: &str, value: &str) {
        if let Err(error) = self.try_set(name, value) {
            log::warn!("mpv refused {name}={value}: {error}");
        }
    }

    fn try_set(&self, name: &str, value: &str) -> Result<()> {
        let (name, value) = (CString::new(name)?, CString::new(value)?);
        // SAFETY: both strings outlive the call.
        let set = unsafe { (self.shared.api.set_property)(self.shared.handle, name.as_ptr(), value.as_ptr()) };
        self.shared.api.check(set)
    }

    pub fn state(&self) -> State {
        self.shared.state.lock().unwrap().clone()
    }

    pub fn frame(&self) -> Option<Arc<RenderImage>> {
        self.shared.frame.lock().unwrap().clone()
    }

    /// The size frames are drawn at, in device pixels.
    pub fn resize(&self, width: u32, height: u32) {
        let height = height.max(2);
        // Drawing more lines than the video has only costs time. Subtitles want some more than a small one has.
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
        // SAFETY: may be called from any thread.
        unsafe { (shared.api.wakeup)(shared.handle) };
        // Closing a network stream can take a while.
        std::thread::spawn(move || {
            for thread in threads {
                thread.join().ok();
            }
            // SAFETY: both threads are done with the handle, and the render context is freed.
            unsafe { (shared.api.destroy)(shared.handle) };
        });
    }
}

fn pack(width: u32, height: u32) -> u64 {
    (width as u64) << 32 | height as u64
}

unsafe extern "C" fn on_update(shared: *mut c_void) {
    // SAFETY: points at the Shared that the drawing thread keeps alive until it clears this callback.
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
        // SAFETY: the parameter list ends with a zero, and `self` outlives this thread.
        let created = unsafe { (self.api.render_create)(&mut context, self.handle, params.as_mut_ptr()) };
        if let Err(error) = self.api.check(created) {
            ready.send(Err(error)).ok();
            return;
        }
        // SAFETY: cleared below, before `self` can go away.
        unsafe { (self.api.render_callback)(context, Some(on_update), self as *const Self as *mut c_void) };
        ready.send(Ok(())).ok();

        while !self.stop.load(Ordering::Relaxed) {
            let forced = {
                let asked = self.redraw.lock().unwrap();
                self.redraw_asked.wait_while(asked, |asked| asked.is_none()).unwrap().take() == Some(true)
            };
            // SAFETY: the context is only used on this thread.
            let update = unsafe { (self.api.render_update)(context) };
            if (update & UPDATE_FRAME != 0 || forced)
                && let Some(frame) = self.draw_frame(context)
            {
                *self.frame.lock().unwrap() = Some(frame);
                (self.changed)();
            }
        }
        // SAFETY: freed on the thread that made it, before the handle is destroyed.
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
        // SAFETY: the buffer holds `height` rows of `stride` bytes.
        let drawn = unsafe { (self.api.render)(context, params.as_mut_ptr()) };
        if let Err(error) = self.api.check(drawn) {
            log::warn!("mpv could not draw a frame: {error}");
            return None;
        }
        // The fourth byte is padding to mpv and opacity to GPUI.
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        let image = RgbaImage::from_raw(width, height, pixels)?;
        Some(Arc::new(RenderImage::new(smallvec![Frame::new(image)])))
    }

    fn events(&self) {
        while !self.stop.load(Ordering::Relaxed) {
            // SAFETY: the event stays valid until the next call, and only this thread calls it.
            let event = unsafe { &*(self.api.wait_event)(self.handle, -1.) };
            match event.id {
                EVENT_NONE => continue,
                EVENT_SHUTDOWN => break,
                EVENT_COMMAND_REPLY => {
                    if let Err(error) = self.api.check(event.error) {
                        log::warn!("mpv: {error}");
                    }
                    continue;
                }
                EVENT_FILE_LOADED => {
                    let mut state = self.state.lock().unwrap();
                    state.loaded += 1;
                    state.error = None;
                }
                EVENT_END_FILE => {
                    // SAFETY: END_FILE events carry this struct.
                    let end = unsafe { &*event.data.cast::<EndFile>() };
                    if end.reason == END_FILE_ERROR {
                        let error = self.api.check(end.error).err().map(|error| error.to_string());
                        self.state.lock().unwrap().error = Some(error.unwrap_or_default());
                    }
                }
                // SAFETY: PROPERTY_CHANGE events carry this struct.
                EVENT_PROPERTY_CHANGE => self.property(unsafe { &*event.data.cast::<Property>() }),
                _ => continue,
            }
            (self.changed)();
        }
    }

    fn property(&self, property: &Property) {
        // SAFETY: the data is of the format it says, and valid until the next event.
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
        let mut state = self.state.lock().unwrap();
        match name {
            // Unknown while a file opens. The last one known is better than 0.
            b"time-pos" if property.format != FORMAT_NONE => state.position = number,
            b"duration" => state.duration = number,
            b"demuxer-cache-time" => state.cached = number,
            b"height" => state.height = number,
            b"pause" => state.paused = flag,
            b"paused-for-cache" | b"seeking" => state.waiting = flag,
            b"eof-reached" => state.ended = flag,
            b"track-list" => state.tracks = text.and_then(|t| serde_json::from_slice(t).ok()).unwrap_or_default(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subtitles::Style;
    use std::time::{Duration, Instant};

    /// Plays mpv's own test picture through the real library, on machines that have it.
    #[test]
    fn draws_frames() {
        if std::env::var_os("KOMADO_TEST_MPV").is_none() {
            return;
        }
        let mpv = Mpv::start(Path::new("."), || {}).unwrap();
        for style in [Style::default(), Style { ground: 70, all: true, height: 9, ..Style::default() }] {
            // Versions before 0.39 choose the border by the colour behind it.
            for (name, value) in style.options().into_iter().filter(|(name, _)| *name != "sub-border-style") {
                mpv.try_set(name, &value).unwrap_or_else(|error| panic!("{name}={value}: {error}"));
            }
        }
        mpv.resize(320, 180);
        mpv.set("ao", "null");
        let start = Instant::now();
        mpv.open("/no/such/video");
        while mpv.state().error.is_none() {
            assert!(start.elapsed() < Duration::from_secs(20), "a missing file is an error");
            std::thread::sleep(Duration::from_millis(30));
        }
        mpv.open("av://lavfi:testsrc=duration=5:size=640x360:rate=30");
        assert_eq!(mpv.state().error, None);
        let bright = || {
            let frame = mpv.frame()?;
            let bytes = frame.as_bytes(0)?;
            (frame.size(0).width.0 == 320)
                .then_some(bytes.as_chunks::<4>().0.iter().filter(|p| p[0] > 100 || p[1] > 100).count())
        };
        while bright().unwrap_or(0) < 1000 || mpv.state().position < 0.3 {
            assert!(start.elapsed() < Duration::from_secs(20), "no picture: {:?}", mpv.state());
            std::thread::sleep(Duration::from_millis(30));
        }
        let mut frames = std::collections::HashSet::new();
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(2) {
            frames.extend(mpv.frame().map(|frame| frame.id));
            std::thread::sleep(Duration::from_millis(3));
        }
        assert!(frames.len() > 40, "{} of 60 frames were drawn in two seconds", frames.len());
        let state = mpv.state();
        // A generated picture has no length of its own: mpv reports what it has read so far.
        assert!(state.duration >= state.position, "{state:?}");
        assert_eq!(state.tracks[0].kind, "video");
    }
}
