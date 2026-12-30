use crate::look::waves::{ORDER, cell};
use gpui::{prelude::*, *};
use std::{
    collections::BTreeMap,
    f32::consts::TAU,
    sync::{Arc, Mutex},
    time::Duration,
};

pub const STEP: f32 = 3.;
pub const LARGE: f32 = 4.;
const FRAME: Pixels = px(2.);
const ACROSS: usize = 96;

pub fn chance(x: usize, y: usize) -> f32 {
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

pub fn block(color: Hsla, step: f32) -> impl IntoElement {
    painted(move |bounds, window| cut(bounds, color, step, window))
}

pub fn framed(color: Hsla, line: Hsla, step: f32) -> impl IntoElement {
    painted(move |bounds, window| {
        cut(bounds, line, step, window);
        cut(bounds.inset(px(1.)), color, step, window);
    })
}

pub fn stepped(el: Stateful<Div>, color: Hsla, over: Hsla) -> Stateful<Div> {
    let layer = || div().absolute().inset(-FRAME);
    el.relative()
        .group("stepped")
        .when(color.a > 0., |el| el.child(layer().child(block(color, STEP))))
        .child(layer().opacity(0.).group_hover("stepped", |s| s.opacity(1.)).child(block(over, STEP)))
}

pub fn steps(across: f32, step: f32) -> usize {
    (across / step).ceil().max(1.) as usize + 1
}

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

pub fn dissolve(color: Hsla) -> impl IntoElement {
    dithered(color, true)
}

pub fn settle(color: Hsla) -> impl IntoElement {
    dithered(color, false)
}

fn dithered(color: Hsla, falls: bool) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
        let cell = cell(window.scale_factor());
        let rows = (f32::from(bounds.size.height) / cell).ceil().max(1.) as usize;
        let rows = rows.next_multiple_of(16);
        let tile = size(px(ACROSS as f32 * cell), px(rows as f32 * cell));
        let top = if falls { bounds.bottom() - tile.height } else { bounds.top() };
        let (name, drawing) = drawing(falls, rows);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for ix in 0..(bounds.size.width / tile.width).ceil() as usize {
                let part = Bounds::new(point(bounds.left() + tile.width * ix as f32, top), tile);
                let drawn = window.paint_svg(
                    part,
                    name.clone(),
                    Some(drawing.as_bytes()),
                    TransformationMatrix::unit(),
                    color,
                    cx,
                );
                if let Err(error) = drawn {
                    log::error!("drawing the edge of a picture: {error}");
                }
            }
        });
    };
    canvas(|_, _, _| {}, paint).absolute().inset_0().size_full()
}

fn drawing(falls: bool, rows: usize) -> (SharedString, Arc<str>) {
    static DRAWN: Mutex<BTreeMap<(bool, usize), Arc<str>>> = Mutex::new(BTreeMap::new());
    let name = format!("dither-{falls}-{rows}").into();
    let mut drawn = DRAWN.lock().unwrap();
    (name, drawn.entry((falls, rows)).or_insert_with(|| dots(falls, rows).into()).clone())
}

fn dots(falls: bool, rows: usize) -> String {
    let mut path = String::new();
    for row in 0..rows {
        let down = if falls { row + 1 } else { rows - row } as f32 / rows as f32;
        let on = |column: usize| {
            let across = column as f32 / ACROSS as f32 * TAU;
            let waves = (across + down * 5.).sin() * 0.5 + (across * 2. - down * 7.).sin() * 0.5;
            (down + waves * (0.14 + down * 0.4) * (1. - down)).max(0.).powf(1.5) > ORDER[row % 8][column % 8]
        };
        for column in (0..ACROSS).filter(|column| on(*column)) {
            path += &format!("M{column} {row}h1v1h-1z");
        }
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{ACROSS}\" height=\"{rows}\" \
         shape-rendering=\"crispEdges\"><path d=\"{path}\"/></svg>"
    )
}

pub fn dawn(color: Hsla, cell: f32) -> impl IntoElement {
    painted(move |bounds, window| {
        let columns = (f32::from(bounds.size.width) / cell).ceil() as usize;
        for row in 0..(f32::from(bounds.size.height) / cell).ceil() as usize {
            for column in 0..columns {
                if (column as f32 / columns as f32 - 0.4) * 5. > ORDER[row % 8][column % 8] {
                    let part = square(bounds.origin, column as f32 * cell, row as f32 * cell, cell, cell);
                    window.paint_quad(fill(part.intersect(&bounds), color));
                }
            }
        }
    })
}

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
                        let light = ((t + chance(column, row)) * TAU).sin();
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

pub fn exchange(moving: bool, on: Hsla, off: Hsla) -> impl IntoElement {
    const CELL: f32 = 3.;
    const COLUMNS: usize = 28;
    const EVERY: usize = 7;
    let lanes = move |step: usize| {
        painted(move |bounds, window| {
            for lane in 0..2 {
                for row in 0..5 {
                    for column in 0..COLUMNS {
                        let back = 2 - 2usize.abs_diff(row);
                        let at = (column + EVERY * 2 - back + EVERY - step % EVERY) % EVERY;
                        if at > 1 {
                            continue;
                        }
                        let far = if lane == 0 { column } else { COLUMNS - 1 - column };
                        let color = if moving { on } else { off };
                        let part = square(bounds.origin, far as f32 * CELL, (row + lane * 8) as f32 * CELL, CELL, CELL);
                        window.paint_quad(fill(part, color));
                    }
                }
            }
        })
    };
    let room = div().relative().flex_none().w(px(COLUMNS as f32 * CELL)).h(px(13. * CELL));
    if !moving {
        return room.child(lanes(0)).into_any_element();
    }
    let going = Animation::new(Duration::from_millis(700)).repeat().with_max_fps(10.);
    room.with_animation("exchange", going, move |el, t| el.child(lanes((t * EVERY as f32) as usize))).into_any_element()
}

pub fn progress(fraction: f32, on: Hsla, off: Hsla, cell: f32) -> impl IntoElement {
    painted(move |bounds, window| {
        let gap = (cell / 3.).max(1.);
        let count = ((f32::from(bounds.size.width) + gap) / (cell + gap)).floor().max(1.);
        let every = (f32::from(bounds.size.width) + gap) / count;
        let lit = if fraction > 0. { (fraction * count).round().max(1.) } else { 0. };
        for ix in 0..count as usize {
            let part = square(bounds.origin, ix as f32 * every, 0., every - gap, f32::from(bounds.size.height));
            window.paint_quad(fill(part, if (ix as f32) < lit { on } else { off }));
        }
    })
}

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
