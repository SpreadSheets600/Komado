use crate::look::pixel::chance;
use crate::look::theme::Palette;
use gpui::{prelude::*, *};
use image::{Frame, RgbaImage};
use smallvec::smallvec;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const CELL: f32 = 3.;
const DOTS: usize = 2;
const SHADES: usize = 3;
const DRIFT: Duration = Duration::from_millis(200);
const QUICK: Duration = Duration::from_millis(45);
const REST: Duration = Duration::from_secs(30);
const DENT: f32 = 0.9;
const REACH: f32 = 190.;
const COMING: f32 = 0.7;

static PRESENT: Mutex<Option<(bool, Instant)>> = Mutex::new(None);

pub fn cell(scale: f32) -> f32 {
    (CELL * scale).round().max(1.) / scale
}

pub fn awake() -> bool {
    PRESENT.lock().unwrap().is_none_or(|(active, touched)| active && touched.elapsed() < REST)
}

pub fn seen() -> bool {
    PRESENT.lock().unwrap().is_none_or(|(active, _)| active)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Motion {
    Moving,
    Still,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub colors: Palette,
    pub wide: f32,
    pub motion: Motion,
}

struct Picture {
    image: Arc<RenderImage>,
    size: Size<Pixels>,
}

pub struct Waves {
    look: Option<Look>,
    changed: Instant,
    room: Size<Pixels>,
    scale: f32,
    picture: Option<Picture>,
    time: f32,
    stepped: Instant,
    began: Option<Instant>,
    active: bool,
    pointer: Option<Point<Pixels>>,
    trail: Vec<(Point<Pixels>, Instant)>,
    stale: bool,
    going: bool,
}

impl Waves {
    pub fn new() -> Self {
        let now = Instant::now();
        *PRESENT.lock().unwrap() = Some((true, now));
        Self {
            look: None,
            changed: now,
            room: Size::default(),
            scale: 1.,
            picture: None,
            time: 40.,
            stepped: now,
            began: None,
            active: true,
            pointer: None,
            trail: Vec::new(),
            stale: true,
            going: false,
        }
    }

    pub fn set(&mut self, look: Option<Look>, cx: &mut Context<Self>) {
        if self.look == look {
            return;
        }
        self.look = look;
        (self.changed, self.stale) = (Instant::now(), true);
        if look.is_none()
            && let Some(old) = self.picture.take()
        {
            cx.drop_image(old.image, None);
        }
        self.go_on(cx);
    }

    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        self.active = active;
        self.touch(cx);
    }

    fn touch(&mut self, cx: &mut Context<Self>) {
        let slept = !awake();
        *PRESENT.lock().unwrap() = Some((self.active, Instant::now()));
        if slept && awake() {
            cx.refresh_windows();
        }
        self.go_on(cx);
    }

    fn fit(&mut self, room: Size<Pixels>, scale: f32, cx: &mut Context<Self>) {
        if self.room != room || self.scale != scale {
            (self.room, self.scale, self.stale) = (room, scale, true);
            self.go_on(cx);
        }
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        if self.going || self.look.is_none() {
            return;
        }
        self.going = true;
        self.stepped = Instant::now();
        cx.spawn(async move |this, cx| {
            while let Ok(Some((wait, sketch))) = this.update(cx, |waves, _| waves.next()) {
                let size = sketch.size();
                let image = cx.background_executor().spawn(async move { sketch.draw() }).await;
                let shown = this.update(cx, |waves, cx| {
                    let new = waves.look.is_some().then_some(Picture { image, size });
                    if let Some(old) = std::mem::replace(&mut waves.picture, new) {
                        cx.drop_image(old.image, None);
                    }
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
                cx.background_executor().timer(wait).await;
            }
        })
        .detach();
    }

    fn next(&mut self) -> Option<(Duration, Sketch)> {
        let now = Instant::now();
        let since = |at: Instant| (now - at).as_secs_f32();
        self.trail.retain(|(_, at)| since(*at) < DENT);
        let moving = self.look.is_some_and(|look| look.motion == Motion::Moving) && awake();
        let coming = 1. - since(*self.began.get_or_insert(now)) / COMING;
        let quick = !self.trail.is_empty() || coming > 0. || since(self.changed) < 0.6;
        let look = self.look.filter(|_| self.stale || moving);
        let (Some(look), true) = (look, self.room.width > px(0.) && self.room.height > px(0.)) else {
            self.going = false;
            return None;
        };
        self.stale = coming > 0. || since(self.changed) < 0.6;
        if moving {
            self.time += since(self.stepped).min(0.2);
        }
        self.stepped = now;
        let cell = cell(self.scale);
        let place = |at: Point<Pixels>| (f32::from(at.x) / cell, f32::from(at.y) / cell);
        let grain = if look.motion == Motion::Still { 0. } else { coming.max(0.) * 4. };
        let sketch = Sketch {
            columns: (f32::from(self.room.width) / cell).ceil() as usize,
            rows: (f32::from(self.room.height) / cell).ceil() as usize,
            cell,
            wide: look.wide / cell,
            time: self.time,
            grain: 1 << grain.ceil() as u32,
            shades: look.colors.waves().map(bytes),
            dents: self.trail.iter().map(|(at, from)| (place(*at), 1. - since(*from) / DENT)).collect(),
        };
        Some((if quick { QUICK } else { DRIFT }, sketch))
    }

    fn pointed(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.pointer.replace(at) == Some(at) {
            return;
        }
        let far = |last: &(Point<Pixels>, Instant)| (last.0 - at).magnitude() > 14.;
        if self.look.is_some_and(|look| look.motion == Motion::Moving) && self.trail.last().is_none_or(far) {
            self.trail.push((at, Instant::now()));
            if self.trail.len() > 16 {
                self.trail.remove(0);
            }
        }
        self.touch(cx);
    }
}

impl Render for Waves {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (own, waves) = (cx.entity(), cx.entity());
        let picture = self.picture.as_ref().map(|picture| (picture.image.clone(), picture.size));
        canvas(
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                own.update(cx, |waves, cx| waves.fit(bounds.size, scale, cx));
            },
            move |bounds, _, window, _| {
                if let Some((image, size)) = picture {
                    let whole = Bounds::new(bounds.origin, size);
                    if let Err(error) = window.paint_image(bounds, whole, Corners::default(), image, 0, false) {
                        log::error!("drawing the waves: {error}");
                    }
                }
                let seen = waves.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        seen.update(cx, |waves, cx| waves.pointed(event.position - bounds.origin, cx));
                    }
                });
                let seen = waves.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        seen.update(cx, |waves, cx| waves.touch(cx));
                    }
                });
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        waves.update(cx, |waves, cx| waves.touch(cx));
                    }
                });
            },
        )
        .size_full()
    }
}

fn bytes(color: Hsla) -> [u8; 4] {
    let color = Rgba::from(color);
    [color.b, color.g, color.r, 1.].map(|part| (part * 255.).round() as u8)
}

struct Sketch {
    columns: usize,
    rows: usize,
    cell: f32,
    wide: f32,
    time: f32,
    grain: usize,
    shades: [[u8; 4]; SHADES],
    dents: Vec<((f32, f32), f32)>,
}

pub const ORDER: [[f32; 8]; 8] = {
    let mut order = [[0.; 8]; 8];
    let mut y = 0;
    while y < 8 {
        let mut x = 0;
        while x < 8 {
            let (mut at, mut bit) = (0, 0);
            while bit < 3 {
                let (a, b) = ((x >> bit) & 1, (y >> bit) & 1);
                at |= (((a ^ b) << 1) | b) << (2 * (2 - bit));
                bit += 1;
            }
            order[y][x] = (at as f32 + 0.5) / 64.;
            x += 1;
        }
        y += 1;
    }
    order
};

impl Sketch {
    fn size(&self) -> Size<Pixels> {
        size(px(self.columns as f32 * self.cell), px(self.rows as f32 * self.cell))
    }

    fn draw(&self) -> Arc<RenderImage> {
        let shades = self.shades();
        let [b, g, r, _] = self.shades[0];
        let line = self.columns * DOTS * 4;
        let mut dots = Vec::with_capacity(line * self.rows * DOTS);
        for row in 0..self.rows {
            let start = dots.len();
            let from = row / self.grain * self.grain * self.columns;
            for column in 0..self.columns {
                let color = match shades[from + column / self.grain * self.grain] {
                    0 => [b, g, r, 0],
                    shade => self.shades[shade - 1],
                };
                for _ in 0..DOTS {
                    dots.extend_from_slice(&color);
                }
            }
            for _ in 1..DOTS {
                dots.extend_from_within(start..start + line);
            }
        }
        let (width, height) = (self.columns * DOTS, self.rows * DOTS);
        let image = RgbaImage::from_raw(width as u32, height as u32, dots).expect("as many dots as it is large");
        Arc::new(RenderImage::new(smallvec![Frame::new(image)]))
    }

    fn shades(&self) -> Vec<usize> {
        const APART: usize = 4;
        let across = self.columns / APART + 2;
        let places: Vec<f32> = (0..(self.rows / APART + 2) * across)
            .map(|ix| self.height((ix % across * APART) as f32, (ix / across * APART) as f32))
            .collect();
        let mut shades = Vec::with_capacity(self.columns * self.rows);
        for row in 0..self.rows {
            let down = (row % APART) as f32 / APART as f32;
            let above = row / APART * across;
            for column in 0..self.columns {
                let (left, part) = (above + column / APART, (column % APART) as f32 / APART as f32);
                let between = |left: usize| places[left] + (places[left + 1] - places[left]) * part;
                let height = between(left) * (1. - down) + between(left + across) * down;
                let order = ORDER[row % 8][column % 8];
                shades.push(((height * SHADES as f32 + order).max(0.) as usize).min(SHADES));
            }
        }
        shades
    }

    fn height(&self, x: f32, y: f32) -> f32 {
        let t = self.time * 0.02;
        let (across, down) = (x / self.wide, y / self.wide);
        let push = folds(across - t, down - t * 0.6);
        let dents = self.dents.iter().map(|((from_x, from_y), depth)| {
            let near = 1. - (x - from_x).hypot(y - from_y) * self.cell / REACH;
            if near > 0. { near * near * (3. - 2. * near) * depth } else { 0. }
        });
        (folds(across + push, down + push) - 0.12) / 0.42 - dents.fold(0., f32::max) * 0.7
    }
}

fn folds(mut x: f32, mut y: f32) -> f32 {
    let (mut sum, mut high) = (0., 1.);
    for _ in 0..3 {
        sum += noise(x, y).abs() * high;
        (x, y, high) = (x * 3., y * 3., high * 0.3);
    }
    sum
}

fn noise(x: f32, y: f32) -> f32 {
    const AROUND: [(f32, f32); 8] = {
        const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
        [(1., 0.), (D, D), (0., 1.), (-D, D), (-1., 0.), (-D, -D), (0., -1.), (D, -D)]
    };
    let (left, top) = (x.floor(), y.floor());
    let (across, down) = (x - left, y - top);
    let corner = |dx: f32, dy: f32| {
        let own = chance((left + dx) as i32 as usize, (top + dy) as i32 as usize);
        let (gx, gy) = AROUND[(own * 8.) as usize & 7];
        gx * (across - dx) + gy * (down - dy)
    };
    let ease = |t: f32| t * t * t * (t * (t * 6. - 15.) + 10.);
    let (u, v) = (ease(across), ease(down));
    let above = corner(0., 0.) + (corner(1., 0.) - corner(0., 0.)) * u;
    let below = corner(0., 1.) + (corner(1., 1.) - corner(0., 1.)) * u;
    (above + (below - above) * v) * 1.5
}
