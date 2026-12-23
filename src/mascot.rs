//! The cat at the keyboard: it plays while something loads, sleeps where there is nothing, and
//! looks up when something went wrong. `assets/mascot/draw.py` draws it, in squares.

use crate::waves;
use gpui::{prelude::*, *};
use image::{Frame, ImageFormat, RgbaImage, imageops::crop_imm};
use smallvec::smallvec;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, OnceLock},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pose {
    Play,
    Wait,
    Sleep,
    Worry,
}

/// The strip of a pose's frames, and how long each is shown, in milliseconds.
fn strip(pose: Pose) -> (&'static [u8], u64) {
    match pose {
        Pose::Play => (include_bytes!("../assets/mascot/play.png"), 70),
        Pose::Wait => (include_bytes!("../assets/mascot/wait.png"), 200),
        Pose::Sleep => (include_bytes!("../assets/mascot/sleep.png"), 200),
        Pose::Worry => (include_bytes!("../assets/mascot/worry.png"), 100),
    }
}

/// The frames as they are drawn: a dot a square.
fn frames(pose: Pose) -> &'static [RgbaImage] {
    static FRAMES: [OnceLock<Vec<RgbaImage>>; 4] = [const { OnceLock::new() }; 4];
    FRAMES[pose as usize].get_or_init(|| {
        let strip = image::load_from_memory_with_format(strip(pose).0, ImageFormat::Png).expect("our own file");
        let strip = strip.into_rgba8();
        let size = strip.height();
        (0..strip.width() / size).map(|ix| crop_imm(&strip, ix * size, 0, size, size).to_image()).collect()
    })
}

/// The cat with its paws on the keys.
pub fn portrait() -> &'static RgbaImage {
    &frames(Pose::Wait)[0]
}

/// A frame with squares of `dots` of the screen's, for GPUI would blur the edges of larger ones.
fn sharp(pose: Pose, ix: usize, dots: u32) -> Arc<RenderImage> {
    type Drawn = HashMap<(Pose, usize, u32), Arc<RenderImage>>;
    static DRAWN: LazyLock<Mutex<Drawn>> = LazyLock::new(Mutex::default);
    let draw = || {
        let frame = &frames(pose)[ix];
        let large = RgbaImage::from_fn(frame.width() * dots, frame.height() * dots, |x, y| {
            let [r, g, b, a] = frame.get_pixel(x / dots, y / dots).0;
            // GPUI wants blue first.
            [b, g, r, a].into()
        });
        Arc::new(RenderImage::new(smallvec![Frame::new(large)]))
    };
    DRAWN.lock().unwrap().entry((pose, ix, dots)).or_insert_with(draw).clone()
}

/// `size` is best a multiple of the 64 squares it is made of. It holds still when nobody is there, unless it
/// plays for something on its way.
pub fn cat(pose: Pose, size: f32) -> impl IntoElement {
    let count = frames(pose).len();
    let frame = move |ix| {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let squares = portrait().width() as f32;
                let dots = (size * window.scale_factor() / squares).round().max(1.);
                let image = sharp(pose, ix, dots as u32);
                if let Err(error) = window.paint_image(bounds, bounds, Corners::default(), image, 0, false) {
                    log::error!("drawing the cat: {error}");
                }
            },
        )
        .size_full()
    };
    let room = div().id("cat").size(px(size)).flex_none();
    if pose != Pose::Play && !waves::awake() {
        return room.child(frame(0)).into_any_element();
    }
    let time = Duration::from_millis(strip(pose).1 * count as u64);
    room.with_animation(("cat", pose as usize), Animation::new(time).repeat().with_steps(count), move |el, t| {
        el.child(frame((t * count as f32).round() as usize % count))
    })
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Pose, frames};

    #[test]
    fn every_pose_moves() {
        for pose in [Pose::Play, Pose::Wait, Pose::Sleep, Pose::Worry] {
            assert!(frames(pose).len() >= 12);
            assert_eq!(frames(pose)[0].dimensions(), (64, 64));
        }
    }
}
