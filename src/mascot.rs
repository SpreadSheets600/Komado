//! Koma, the girl with the headphones: she runs while something loads, sleeps where there is
//! nothing, and worries when something went wrong. `assets/mascot/draw.py` draws her.

use gpui::{prelude::*, *};
use image::{Delay, Frame, ImageFormat, imageops::crop_imm};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy)]
pub enum Pose {
    Run,
    Read,
    Sleep,
    Worry,
}

/// The strip of a pose's frames, and how long each is shown, in milliseconds.
fn strip(pose: Pose) -> (&'static [u8], u32) {
    match pose {
        Pose::Run => (include_bytes!("../assets/mascot/run.png"), 55),
        Pose::Read => (include_bytes!("../assets/mascot/read.png"), 260),
        Pose::Sleep => (include_bytes!("../assets/mascot/sleep.png"), 190),
        Pose::Worry => (include_bytes!("../assets/mascot/worry.png"), 110),
    }
}

fn frames(pose: Pose) -> Arc<RenderImage> {
    static FRAMES: [OnceLock<Arc<RenderImage>>; 4] = [const { OnceLock::new() }; 4];
    let read = || {
        let (file, delay) = strip(pose);
        let mut strip = image::load_from_memory_with_format(file, ImageFormat::Png).expect("our own file").into_rgba8();
        // GPUI wants blue first.
        for pixel in strip.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let size = strip.height();
        let frame = |ix| {
            let picture = crop_imm(&strip, ix * size, 0, size, size).to_image();
            Frame::from_parts(picture, 0, 0, Delay::from_numer_denom_ms(delay, 1))
        };
        Arc::new(RenderImage::new((0..strip.width() / size).map(frame).collect::<Vec<_>>()))
    };
    FRAMES[pose as usize].get_or_init(read).clone()
}

pub fn koma(pose: Pose, size: f32) -> impl IntoElement {
    img(frames(pose)).id("koma").size(px(size)).flex_none()
}

#[cfg(test)]
mod tests {
    use super::{Pose, frames};

    #[test]
    fn every_pose_moves() {
        for pose in [Pose::Run, Pose::Read, Pose::Sleep, Pose::Worry] {
            assert!(frames(pose).frame_count() >= 12);
        }
    }
}
