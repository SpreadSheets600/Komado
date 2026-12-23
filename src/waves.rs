//! What is behind every page: slow waves in a few shades of the accent, in squares. The pointer leaves
//! a dent in them, a press a ring, and the picture of a page comes out of them.
//!
//! They are drawn away from the window's thread, into one picture as large as the page, and only while
//! someone is there to see them move.

use crate::pixel::{Scene, chance, drawn};
use crate::theme::Palette;
use gpui::{prelude::*, *};
use image::{Frame, RgbaImage};
use smallvec::smallvec;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The side of a square.
const CELL: f32 = 3.;
const SHADES: usize = 3;
/// Between two pictures: an old game's pace while they only drift, and more under a hand.
const DRIFT: Duration = Duration::from_millis(110);
const QUICK: Duration = Duration::from_millis(45);
/// Without a hand on anything for this long, nothing moves any more.
const REST: Duration = Duration::from_secs(45);
/// How long the dent of the pointer and a ring last.
const DENT: f32 = 0.9;
const RING: f32 = 1.1;
/// How far the pointer's dent goes.
const REACH: f32 = 190.;
/// The first pictures are made of large squares.
const COMING: f32 = 0.7;

/// Whether the window is the one in use, and when something was last done in it.
static PRESENT: Mutex<Option<(bool, Instant)>> = Mutex::new(None);

/// Whether someone is there. What moves by itself asks first.
pub fn awake() -> bool {
    PRESENT.lock().unwrap().is_none_or(|(active, touched)| active && touched.elapsed() < REST)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Motion {
    Moving,
    Still,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub colors: Palette,
    /// The picture of the page, and how far down it starts.
    pub scene: Option<(Scene, Pixels)>,
    /// The size of a wave.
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
    /// How far the waves have come, in seconds.
    time: f32,
    stepped: Instant,
    began: Option<Instant>,
    active: bool,
    trail: Vec<(Point<Pixels>, Instant)>,
    rings: Vec<(Point<Pixels>, Instant)>,
    /// Something is to be drawn even at rest.
    stale: bool,
    going: bool,
}

impl Waves {
    pub fn new() -> Self {
        let now = Instant::now();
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
            trail: Vec::new(),
            rings: Vec::new(),
            stale: true,
            going: false,
        }
    }

    /// What they look like from now on. None takes them away.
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

    /// Whether the window is the one in use.
    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        self.active = active;
        self.touch(cx);
    }

    /// Someone did something.
    fn touch(&mut self, cx: &mut Context<Self>) {
        *PRESENT.lock().unwrap() = Some((self.active, Instant::now()));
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

    /// The next picture and how long it stays, or nothing when the last one can.
    fn next(&mut self) -> Option<(Duration, Sketch)> {
        let now = Instant::now();
        let since = |at: Instant| (now - at).as_secs_f32();
        self.trail.retain(|(_, at)| since(*at) < DENT);
        self.rings.retain(|(_, at)| since(*at) < RING);
        let moving = self.look.is_some_and(|look| look.motion == Motion::Moving) && awake();
        let coming = 1. - since(*self.began.get_or_insert(now)) / COMING;
        let quick = !self.trail.is_empty() || !self.rings.is_empty() || coming > 0. || since(self.changed) < 0.6;
        let look = self.look.filter(|_| self.stale || moving);
        let (Some(look), true) = (look, self.room.width > px(0.) && self.room.height > px(0.)) else {
            self.going = false;
            return None;
        };
        // One more once the colour has arrived and the squares are small.
        self.stale = coming > 0. || since(self.changed) < 0.6;
        if moving {
            self.time += since(self.stepped).min(0.2);
        }
        self.stepped = now;
        // Dense screens get a square of the screen's dots for each of ours, which nobody can tell.
        let dot = if self.scale >= 2. { self.scale.floor() } else { 1. };
        let dots = (CELL * self.scale / dot).round().max(1.);
        let cell = dots * dot / self.scale;
        let place = |at: Point<Pixels>| (f32::from(at.x) / cell, f32::from(at.y) / cell);
        let shades = |colors: [Hsla; SHADES]| colors.map(bytes);
        let grain = if look.motion == Motion::Still { 0. } else { coming.max(0.) * 4. };
        let sketch = Sketch {
            columns: (f32::from(self.room.width) / cell).ceil() as usize,
            rows: (f32::from(self.room.height) / cell).ceil() as usize,
            dots: dots as usize,
            cell,
            wide: look.wide / cell,
            time: self.time,
            grain: 1 << grain.ceil() as u32,
            waves: shades(look.colors.waves()),
            lights: shades(look.colors.lights()),
            scene: look.scene.map(|(scene, top)| {
                let each = if self.room.width < px(560.) { 2 } else { 3 };
                (scene, each, (f32::from(top) / cell).round() as usize)
            }),
            dents: self.trail.iter().map(|(at, from)| (place(*at), 1. - since(*from) / DENT)).collect(),
            rings: self.rings.iter().map(|(at, from)| (place(*at), since(*from) / RING)).collect(),
        };
        Some((if quick { QUICK } else { DRIFT }, sketch))
    }

    fn pointed(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let far = |last: &(Point<Pixels>, Instant)| (last.0 - at).magnitude() > 14.;
        if self.look.is_some_and(|look| look.motion == Motion::Moving) && self.trail.last().is_none_or(far) {
            self.trail.push((at, Instant::now()));
            if self.trail.len() > 16 {
                self.trail.remove(0);
            }
        }
        self.touch(cx);
    }

    fn pressed(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.look.is_some_and(|look| look.motion == Motion::Moving) {
            self.rings.push((at, Instant::now()));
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
            move |bounds, _, window, cx| {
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
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        seen.update(cx, |waves, cx| waves.pressed(event.position - bounds.origin, cx));
                    }
                });
                window.on_mouse_event(move |_: &ScrollWheelEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        waves.update(cx, |waves, cx| waves.touch(cx));
                    }
                });
            },
        )
        .size_full()
    }
}

/// As GPUI has the dots of a picture: blue first.
fn bytes(color: Hsla) -> [u8; 4] {
    let color = Rgba::from(color);
    [color.b, color.g, color.r, 1.].map(|part| (part * 255.).round() as u8)
}

/// All that a picture is drawn from. Lengths and places are in squares.
struct Sketch {
    columns: usize,
    rows: usize,
    /// Dots of the picture along a square, and how long that is on screen.
    dots: usize,
    cell: f32,
    wide: f32,
    time: f32,
    /// How many squares are one, along each side.
    grain: usize,
    waves: [[u8; 4]; SHADES],
    lights: [[u8; 4]; SHADES],
    /// The picture, how many of our squares one of its own takes, and where it starts.
    scene: Option<(Scene, usize, usize)>,
    /// Where they are, and how deep they still are, from 1 to 0.
    dents: Vec<((f32, f32), f32)>,
    /// Where they started, and how old they are, from 0 to 1.
    rings: Vec<((f32, f32), f32)>,
}

/// Which of two shades a square between them gets, by its place: the thresholds of ordered dithering.
const ORDER: [[f32; 8]; 8] = {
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
        let line = self.columns * self.dots * 4;
        let mut dots = Vec::with_capacity(line * self.rows * self.dots);
        for row in 0..self.rows {
            let start = dots.len();
            let from = row / self.grain * self.grain * self.columns;
            for column in 0..self.columns {
                let color = match shades[from + column / self.grain * self.grain] {
                    0 => [0; 4],
                    shade if shade > SHADES => self.lights[shade - SHADES - 1],
                    shade => self.waves[shade - 1],
                };
                for _ in 0..self.dots {
                    dots.extend_from_slice(&color);
                }
            }
            for _ in 1..self.dots {
                dots.extend_from_within(start..start + line);
            }
        }
        let (width, height) = (self.columns * self.dots, self.rows * self.dots);
        let image = RgbaImage::from_raw(width as u32, height as u32, dots).expect("as many dots as it is large");
        Arc::new(RenderImage::new(smallvec![Frame::new(image)]))
    }

    /// The shade of every square: 0 is none, then those of the waves, then those of the picture.
    fn shades(&self) -> Vec<usize> {
        // The waves are smooth: a few places of them are enough, and what is between them follows.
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
                let mut height = between(left) * (1. - down) + between(left + across) * down;
                for ((x, y), age) in &self.rings {
                    let far = (column as f32 - x).hypot(row as f32 - y) - age * 700. / self.cell;
                    height += (1. - far.abs() * self.cell / 30.).max(0.) * (1. - age) * 0.7;
                }
                let order = ORDER[row % 8][column % 8];
                let shade = |height: f32| ((height * SHADES as f32 + order).max(0.) as usize).min(SHADES);
                shades.push(match self.light(column, row, height) {
                    Some(light) => shade(light).max(1) + SHADES,
                    None => shade(height),
                });
            }
        }
        shades
    }

    /// How high the waves are at a place, mostly from 0 to 1.
    fn height(&self, x: f32, y: f32) -> f32 {
        let t = self.time * 0.05;
        let (across, down) = (x / self.wide, y / self.wide);
        let push = folds(across - t, down - t * 0.6);
        let dents = self.dents.iter().map(|((from_x, from_y), depth)| {
            let near = 1. - (x - from_x).hypot(y - from_y) * self.cell / REACH;
            if near > 0. { near * near * (3. - 2. * near) * depth } else { 0. }
        });
        (folds(across + push, down + push) - 0.22) / 0.73 - dents.fold(0., f32::max) * 0.7
    }

    /// How bright the page's picture is at a square, where it is.
    fn light(&self, column: usize, row: usize, height: f32) -> Option<f32> {
        let (scene, each, top) = self.scene?;
        let picture = drawn(scene);
        let (width, high) = (picture.width() as usize, picture.height() as usize);
        let (x, y) = ((column + width * each).checked_sub(self.columns)?, row.checked_sub(top)?);
        // Its squares stand apart.
        if y >= high * each || x % each == each - 1 || y % each == each - 1 {
            return None;
        }
        let (x, y) = (x / each, y / each);
        let shade = picture.get_pixel(x as u32, y as u32).0[0] as f32 / 255.;
        // It falls apart to the left and below.
        let stays = (x as f32 / width as f32 * 2.2 - 0.15).min((1. - y as f32 / high as f32) * 3.);
        (shade > 0. && chance(x, y) <= stays).then_some((0.45 + height * 0.5) * shade)
    }
}

/// Noise over noise a third as wide and high. Where one crosses its middle there is a fold.
fn folds(mut x: f32, mut y: f32) -> f32 {
    let (mut sum, mut high) = (0., 1.);
    for _ in 0..3 {
        sum += noise(x, y).abs() * high;
        (x, y, high) = (x * 3., y * 3., high * 0.3);
    }
    sum
}

/// Smooth, and always the same at a place. From -1 to 1, more or less.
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

#[cfg(test)]
mod tests {
    use super::{ORDER, SHADES, Sketch};
    use crate::pixel::Scene;

    fn sketch() -> Sketch {
        Sketch {
            columns: 300,
            rows: 200,
            dots: 3,
            cell: 3.,
            wide: 370.,
            time: 40.,
            grain: 1,
            waves: [[1; 4]; SHADES],
            lights: [[2; 4]; SHADES],
            scene: None,
            dents: Vec::new(),
            rings: Vec::new(),
        }
    }

    #[test]
    fn every_threshold_is_there_once() {
        let mut all: Vec<u32> = ORDER.iter().flatten().map(|own| (own * 64.) as u32).collect();
        all.sort_unstable();
        assert_eq!(all, (0..64).collect::<Vec<_>>());
    }

    #[test]
    fn waves_are_light_and_dark() {
        let share = |shades: &[usize], own: usize| {
            shades.iter().filter(|shade| **shade == own).count() as f32 / shades.len() as f32
        };
        let shades = sketch().shades();
        for own in 0..=SHADES {
            assert!(share(&shades, own) > 0.01, "shade {own}: {}", share(&shades, own));
        }
        assert!(share(&shades, 0) > 0.2 && share(&shades, 0) < 0.8);

        // The pointer takes away from them, a ring adds to them, and pictures have shades of their own.
        let lit = |sketch: Sketch| sketch.shades().iter().sum::<usize>();
        let calm = lit(sketch());
        assert!(lit(Sketch { dents: vec![((150., 100.), 1.)], ..sketch() }) < calm);
        assert!(lit(Sketch { rings: vec![((150., 100.), 0.2)], ..sketch() }) > calm);
        let with = Sketch { scene: Some((Scene::Library, 3, 10)), ..sketch() }.shades();
        assert!(with.iter().any(|shade| *shade > SHADES));
    }

    #[test]
    fn a_picture_is_as_large_as_its_squares() {
        for grain in [1, 4, 16] {
            let image = Sketch { grain, ..sketch() }.draw();
            assert_eq!((image.size(0).width.0, image.size(0).height.0), (900, 600));
        }
    }
}
