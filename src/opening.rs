//! What Komado opens with: the cat falls into place square by square, the name follows, and both
//! give way to the app.

use crate::mascot::portrait;
use crate::pixel::{self, chance};
use crate::theme::{DISPLAY, Palette};
use gpui::{prelude::*, *};
use std::time::Duration;

pub const TIME: Duration = Duration::from_millis(1700);
/// When the cat sits, the name is written, and the app comes out.
const SAT: f32 = 0.5;
const WRITTEN: f32 = 0.72;
const OVER: f32 = 0.8;
const NAME: &str = "Komado";

pub fn opening(colors: Palette) -> impl IntoElement {
    div().absolute().inset_0().with_animation("opening", Animation::new(TIME), move |el, t| {
        let leaving = ((t - OVER) / (1. - OVER)).clamp(0., 1.);
        let written = ((t - SAT) / (WRITTEN - SAT)).clamp(0., 1.) * NAME.len() as f32;
        let letters = NAME.char_indices().map(|(ix, letter)| {
            let shown = ix as f32 + 0.5 < written;
            div().opacity(if shown { 1. } else { 0. }).child(letter.to_string())
        });
        let name = div().flex().font_family(DISPLAY).text_size(px(72.)).line_height(px(72.)).children(letters);
        let both = div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .opacity(1. - (leaving * 2.5).min(1.))
            .child(div().relative().size(px(256.)).child(falling(t / SAT)))
            .child(name.text_color(colors.text));
        let ground = if leaving > 0. { el.child(pixel::veil(colors.bg, leaving)) } else { el.bg(colors.bg) };
        ground.child(both)
    })
}

/// The cat, its squares on their way down until `t` is 1. The lowest are there first.
fn falling(t: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let cat = portrait();
            let cell = bounds.size.width / cat.width() as f32;
            for (x, y, color) in cat.enumerate_pixels() {
                let [r, g, b, a] = color.0;
                let above = 1. - y as f32 / cat.height() as f32;
                let since = (t * 1.6 - above * 0.7 - chance(x as usize, y as usize) * 0.35) / 0.55;
                if a == 0 || since <= 0. {
                    continue;
                }
                let left = (1. - since.min(1.)).powi(3);
                let at = point(cell * x as f32, cell * y as f32 - px(left * 280.));
                let color = Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: 1. - left };
                window.paint_quad(fill(Bounds::new(bounds.origin + at, size(cell, cell)), color));
            }
        },
    )
    .size_full()
}
