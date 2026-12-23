//! The look of everything: squares. Corners are cut in steps, what loads or ends falls apart into
//! squares, and a page without artwork has a picture made of them. `assets/pixels/draw.py` draws those.

use gpui::{prelude::*, *};
use image::{GrayImage, ImageFormat};
use std::{sync::OnceLock, time::Duration};

/// A step of a corner on buttons, and on larger things.
pub const STEP: f32 = 3.;
pub const LARGE: f32 = 4.;
/// The frame `pressable` leaves room for, which a fill goes under.
const FRAME: Pixels = px(2.);

/// A number from 0 to 1 that is always the same for a square.
fn chance(x: usize, y: usize) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) >> 8) as f32 / (1 << 24) as f32
}

fn painted(paint: impl FnOnce(Bounds<Pixels>, &mut Window) + 'static) -> Canvas<()> {
    canvas(|_, _, _| {}, move |bounds, _, window, _| paint(bounds, window)).absolute().inset_0().size_full()
}

fn square(at: Point<Pixels>, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(at + point(px(x), px(y)), size(px(width), px(height)))
}

/// A box with corners cut in two steps. In rows that do not overlap, for colours one sees through.
fn cut(bounds: Bounds<Pixels>, color: Hsla, step: f32, window: &mut Window) {
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if height < step * 5. || width < step * 5. {
        return window.paint_quad(fill(bounds, color));
    }
    let rows = [
        (0., step, step * 2.),
        (step, step, step),
        (step * 2., height - step * 4., 0.),
        (height - step * 2., step, step),
        (height - step, step, step * 2.),
    ];
    for (y, high, inset) in rows {
        window.paint_quad(fill(square(bounds.origin, inset, y, width - inset * 2., high), color));
    }
}

/// Fills its parent, with stepped corners.
pub fn block(color: Hsla, step: f32) -> impl IntoElement {
    painted(move |bounds, window| cut(bounds, color, step, window))
}

/// The same with a line around it.
pub fn framed(color: Hsla, line: Hsla, step: f32) -> impl IntoElement {
    painted(move |bounds, window| {
        cut(bounds, line, step, window);
        cut(bounds.inset(px(1.)), color, step, window);
    })
}

/// Gives something that is pressed stepped corners: `color`, and `over` it under the pointer. Comes
/// before what is inside.
pub fn stepped<E: Styled + ParentElement + InteractiveElement>(el: E, color: Hsla, over: Hsla) -> E {
    let layer = || div().absolute().inset(-FRAME);
    el.relative()
        .group("stepped")
        .when(color.a > 0., |el| el.child(layer().child(block(color, STEP))))
        .child(layer().opacity(0.).group_hover("stepped", |s| s.opacity(1.)).child(block(over, STEP)))
}

/// How many steps a side takes to get `across`.
pub fn steps(across: f32, step: f32) -> usize {
    (across / step).ceil().max(1.) as usize + 1
}

/// A shape that leans like the panels of a manga, its sides climbing in steps. Fills its parent.
pub fn leaning(color: Hsla, outline: Option<Hsla>, slant: f32) -> impl IntoElement {
    painted(move |bounds, window| {
        let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let step = if height < 40. { 2. } else { 4. };
        let across = height * slant;
        let steps = steps(across, step);
        let high = height / steps as f32;
        for row in 0..steps {
            let left = across * (1. - row as f32 / (steps - 1) as f32);
            let part = square(bounds.origin, left, row as f32 * high, width - across, high);
            if color.a > 0. {
                window.paint_quad(fill(part, color));
            }
            if let Some(outline) = outline {
                let thick = px(3.);
                let side = size(thick, part.size.height);
                window.paint_quad(fill(Bounds::new(part.origin, side), outline));
                window.paint_quad(fill(Bounds::new(point(part.right() - thick, part.top()), side), outline));
                let edge = size(part.size.width, thick);
                if row == 0 {
                    window.paint_quad(fill(Bounds::new(part.origin, edge), outline));
                }
                if row == steps - 1 {
                    let at = point(part.left(), part.bottom() - thick);
                    window.paint_quad(fill(Bounds::new(at, edge), outline));
                }
            }
        }
    })
}

/// Squares of one colour, from none at the top to all at the bottom: how pictures end.
pub fn dissolve(color: Hsla, cell: f32) -> impl IntoElement {
    painted(move |bounds, window| {
        let rows = (f32::from(bounds.size.height) / cell).ceil() as usize;
        let columns = (f32::from(bounds.size.width) / cell).ceil() as usize;
        for row in 0..rows {
            let share = ((row + 1) as f32 / rows as f32).powf(1.6);
            // Neighbours in one go.
            let mut from = None;
            for column in 0..=columns {
                let on = column < columns && chance(column, row) < share;
                if on {
                    from.get_or_insert(column);
                } else if let Some(start) = from.take() {
                    let wide = (column - start) as f32 * cell;
                    let part = square(bounds.origin, start as f32 * cell, row as f32 * cell, wide, cell);
                    window.paint_quad(fill(part.intersect(&bounds), color));
                }
            }
        }
    })
}

/// Squares over something that has just come, which go one after another. `t` is from 0 to 1.
pub fn veil(color: Hsla, t: f32) -> impl IntoElement {
    painted(move |bounds, window| {
        let width = f32::from(bounds.size.width);
        let cell = (width / 8.).clamp(8., 48.);
        for row in 0..(f32::from(bounds.size.height) / cell).ceil() as usize {
            for column in 0..(width / cell).ceil() as usize {
                if chance(column, row) >= t {
                    let part = square(bounds.origin, column as f32 * cell, row as f32 * cell, cell, cell);
                    window.paint_quad(fill(part.intersect(&bounds), color));
                }
            }
        }
    })
}

/// Squares that light up here and there, in the place of something on its way.
pub fn waiting(color: Hsla) -> impl IntoElement {
    div().absolute().inset_0().with_animation(
        "waiting",
        Animation::new(Duration::from_millis(1600)).repeat_synced().with_max_fps(10.),
        move |el, t| {
            el.child(painted(move |bounds, window| {
                let width = f32::from(bounds.size.width);
                let cell = (width / 7.).clamp(10., 40.);
                for row in 0..(f32::from(bounds.size.height) / cell).ceil() as usize {
                    for column in 0..(width / cell).ceil() as usize {
                        let light = ((t + chance(column, row)) * std::f32::consts::TAU).sin();
                        if light > 0.2 {
                            let part = square(bounds.origin, column as f32 * cell, row as f32 * cell, cell, cell);
                            window.paint_quad(fill(part.intersect(&bounds), color.opacity(light * 0.07)));
                        }
                    }
                }
            }))
        },
    )
}

/// How far something is, in blocks.
pub fn progress(fraction: f32, on: Hsla, off: Hsla, cell: f32) -> impl IntoElement {
    painted(move |bounds, window| {
        let gap = (cell / 3.).max(1.);
        let count = ((f32::from(bounds.size.width) + gap) / (cell + gap)).floor().max(1.);
        // They end where the parent does.
        let every = (f32::from(bounds.size.width) + gap) / count;
        // Something begun shows.
        let lit = if fraction > 0. { (fraction * count).round().max(1.) } else { 0. };
        for ix in 0..count as usize {
            let part = square(bounds.origin, ix as f32 * every, 0., every - gap, f32::from(bounds.size.height));
            window.paint_quad(fill(part, if (ix as f32) < lit { on } else { off }));
        }
    })
}

/// Eight squares around a middle, for something that takes a moment inside a row.
pub fn spinner(id: impl Into<ElementId>, color: Hsla) -> impl IntoElement {
    const AROUND: [(f32, f32); 8] = [(0., 0.), (1., 0.), (2., 0.), (2., 1.), (2., 2.), (1., 2.), (0., 2.), (0., 1.)];
    let turning = Animation::new(Duration::from_millis(800)).repeat().with_max_fps(12.);
    div().flex_none().relative().size(px(20.)).with_animation(id, turning, move |el, t| {
        el.child(painted(move |bounds, window| {
            let first = (t * 8.) as usize;
            for (ix, (x, y)) in AROUND.into_iter().enumerate() {
                let behind = (first + 8 - ix) % 8;
                let light = 1. - behind as f32 / 8.;
                let part = square(bounds.origin, 1. + x * 6.5, 1. + y * 6.5, 5., 5.);
                window.paint_quad(fill(part, color.opacity(light)));
            }
        }))
    })
}

#[derive(Clone, Copy)]
pub enum Scene {
    /// Shelves, and a cat among the books.
    Library,
    /// The moon over a town.
    Calendar,
    /// A train on its way.
    Activity,
    Downloads,
    /// A gate before a mountain.
    Browse,
    Extensions,
    Settings,
}

fn drawn(scene: Scene) -> &'static GrayImage {
    static DRAWN: [OnceLock<GrayImage>; 7] = [const { OnceLock::new() }; 7];
    let file: &[u8] = match scene {
        Scene::Library => include_bytes!("../assets/pixels/library.png"),
        Scene::Calendar => include_bytes!("../assets/pixels/calendar.png"),
        Scene::Activity => include_bytes!("../assets/pixels/activity.png"),
        Scene::Downloads => include_bytes!("../assets/pixels/downloads.png"),
        Scene::Browse => include_bytes!("../assets/pixels/browse.png"),
        Scene::Extensions => include_bytes!("../assets/pixels/extensions.png"),
        Scene::Settings => include_bytes!("../assets/pixels/settings.png"),
    };
    DRAWN[scene as usize]
        .get_or_init(|| image::load_from_memory_with_format(file, ImageFormat::Png).expect("our own file").into_luma8())
}

/// A picture in squares of `cell`, falling apart to the left and below. Light passes over it.
pub fn scene(scene: Scene, color: Hsla, cell: f32) -> impl IntoElement {
    let picture = drawn(scene);
    let (width, height) = (picture.width() as f32, picture.height() as f32);
    div().w(px(width * cell)).h(px(height * cell)).with_animation(
        ("scene", scene as usize),
        // It moves like an old game. More frames would only cost.
        Animation::new(Duration::from_secs(9)).repeat().with_max_fps(8.),
        move |el, t| {
            el.relative().child(painted(move |bounds, window| {
                let gap = (cell * 0.22).max(1.);
                for (x, y, shade) in picture.enumerate_pixels() {
                    let shade = shade.0[0] as f32 / 255.;
                    let (across, down) = (x as f32 / width, y as f32 / height);
                    let stays = (across * 2.2 - 0.15).min((1. - down) * 3.);
                    let own = chance(x as usize, y as usize);
                    if shade == 0. || own > stays {
                        continue;
                    }
                    // A band of light on its way from the left, and squares that twinkle by themselves.
                    let band = 1. - ((t * 2.6 - 0.8) - (across + down * 0.4)).abs() * 5.;
                    let twinkle = ((t * 9. + own * 7.) * std::f32::consts::TAU).sin() * 0.12;
                    let light = (0.5 + twinkle + band.max(0.) * 0.45) * shade;
                    let part = square(bounds.origin, x as f32 * cell, y as f32 * cell, cell - gap, cell - gap);
                    window.paint_quad(fill(part, color.opacity(light)));
                }
            }))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{Scene, chance, drawn};

    #[test]
    fn squares_go_evenly() {
        for share in [0.2, 0.5, 0.8] {
            let on = (0..40).flat_map(|x| (0..40).map(move |y| chance(x, y))).filter(|n| *n < share).count();
            assert!((on as f32 / 1600. - share).abs() < 0.05, "{on} of 1600 at {share}");
        }
    }

    #[test]
    fn every_scene_is_there() {
        use Scene::*;
        for scene in [Library, Calendar, Activity, Downloads, Browse, Extensions, Settings] {
            assert_eq!(drawn(scene).dimensions(), (72, 44));
        }
    }
}
