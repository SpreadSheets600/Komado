use crate::look::pixel::framed;
use crate::look::theme::palette;
use crate::watch::mpv::Mpv;
use crate::watch::video::Video;
use futures::StreamExt;
use futures::channel::mpsc::channel;
use gpui::{prelude::*, *};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(6);
const ONE_LOOK: Duration = Duration::from_secs(2);
const APART: f64 = 1.;
const WIDE: u32 = 448;
const HIGH: u32 = 252;

pub struct Glimpse {
    mpv: Option<Mpv>,
    picture: Option<Arc<RenderImage>>,
    last: Option<ImageId>,
    wanted: f64,
    asked: f64,
    busy: Option<Instant>,
    opened: Instant,
    blind: bool,
    _work: Task<()>,
    _closed: Subscription,
}

impl Glimpse {
    pub fn new(video: Video, fonts: PathBuf, at: f64, cx: &mut Context<Self>) -> Self {
        let (tx, mut rx) = channel::<()>(1);
        let tx = Mutex::new(tx);
        let start = blocking::unblock(move || {
            let mpv = Mpv::start(&fonts, move || {
                tx.lock().unwrap().try_send(()).ok();
            })?;
            for (name, value) in [
                ("aid", "no"),
                ("sid", "no"),
                ("pause", "yes"),
                ("hwdec", "no"),
                ("hr-seek", "no"),
                ("cache", "no"),
                ("demuxer-readahead-secs", "0"),
                ("hls-bitrate", "min"),
                ("vd-lavc-threads", "2"),
                ("vd-lavc-skiploopfilter", "all"),
                ("start", &format!("{at:.1}")),
            ] {
                mpv.set(name, value);
            }
            mpv.resize(WIDE, HIGH);
            mpv.send_headers(&video.headers);
            mpv.open(&video.url);
            anyhow::Ok(mpv)
        });
        let work = cx.spawn(async move |this, cx| {
            match start.await {
                Ok(mpv) => {
                    this.update(cx, |glimpse, _| glimpse.mpv = Some(mpv)).ok();
                }
                Err(error) => {
                    log::warn!("no pictures while seeking: {error}");
                    this.update(cx, |glimpse, _| glimpse.blind = true).ok();
                    return;
                }
            }
            while rx.next().await.is_some() {
                if this.update(cx, Self::tick).is_err() {
                    return;
                }
            }
        });
        let now = Instant::now();
        Self {
            mpv: None,
            picture: None,
            last: None,
            wanted: at,
            asked: at,
            busy: Some(now),
            opened: now,
            blind: false,
            _work: work,
            _closed: cx.on_release(|glimpse, cx| {
                if let Some(picture) = glimpse.picture.take() {
                    cx.drop_image(picture, None);
                }
            }),
        }
    }

    pub fn shows(&self) -> bool {
        self.picture.is_some() && !self.blind
    }

    fn give_up(&mut self) {
        self.blind = true;
        self.mpv = None;
    }

    pub fn look(&mut self, at: f64) {
        self.wanted = at;
        if self.picture.is_none() {
            if self.opened.elapsed() > PATIENCE {
                self.give_up();
            }
            return;
        }
        self.ask();
    }

    fn ask(&mut self) {
        let Some(mpv) = &self.mpv else { return };
        let waiting = self.busy.is_some_and(|since| since.elapsed() < ONE_LOOK);
        if waiting || (self.wanted - self.asked).abs() < APART {
            return;
        }
        self.asked = self.wanted;
        self.busy = Some(Instant::now());
        mpv.command(&["seek", &format!("{:.1}", self.asked), "absolute+keyframes"]);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let Some(mpv) = &self.mpv else { return };
        let (state, frame) = (mpv.state(), mpv.frame());
        if state.error.is_some() {
            return self.give_up();
        }
        if state.loaded == 0 {
            self.last = frame.map(|frame| frame.id);
            return;
        }
        let Some(frame) = frame.filter(|frame| self.last != Some(frame.id)) else { return };
        self.last = Some(frame.id);
        if let Some(old) = self.picture.replace(frame) {
            cx.drop_image(old, None);
        }
        self.busy = None;
        self.ask();
        cx.notify();
    }
}

impl Render for Glimpse {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let picture = self.picture.clone().filter(|_| !self.blind);
        div().w_full().children(picture.map(|picture| {
            div()
                .relative()
                .w_full()
                .aspect_ratio(16. / 9.)
                .p(px(4.))
                .child(framed(colors.surface, colors.line, 2.))
                .child(img(picture).relative().size_full().object_fit(ObjectFit::Contain))
        }))
    }
}
