use crate::app;
use gpui::{prelude::*, *};
use std::{cell::RefCell, collections::HashMap};

const MARGIN: Pixels = px(88.);
const BESIDE: Pixels = px(40.);
const STEPS: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    Next,
    Previous,
    Up,
    Down,
    Left,
    Right,
}

impl Way {
    fn of(key: &str) -> Option<Self> {
        Some(match key {
            "up" => Self::Up,
            "down" => Self::Down,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => return None,
        })
    }

    fn along(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Open,
    Fixed,
    Over,
}

struct Part {
    area: Area,
    bounds: Bounds<Pixels>,
}

#[derive(Clone, Copy)]
struct Mark {
    bounds: Bounds<Pixels>,
    part: usize,
}

struct Wish {
    window: AnyWindowHandle,
    way: Way,
    again: bool,
}

type Place = (usize, usize);

#[derive(Default)]
struct Board {
    wish: Option<Wish>,
    parts: Vec<Part>,
    marks: Vec<Mark>,
    place: Place,
    left_at: HashMap<Place, Bounds<Pixels>>,
    glide: usize,
}

thread_local! {
    static BOARD: RefCell<Board> = RefCell::default();
}

fn with<R>(f: impl FnOnce(&mut Board) -> R) -> R {
    BOARD.with_borrow_mut(f)
}

pub fn at(tab: usize, depth: usize) {
    with(|board| {
        if depth > board.place.1 {
            board.left_at.remove(&(tab, depth));
        }
        board.place = (tab, depth);
    });
}

fn on_paint(record: impl FnOnce(&mut Board, Bounds<Pixels>, &Window) + 'static) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            with(|board| {
                if board.wish.as_ref().is_some_and(|wish| wish.window == window.window_handle()) {
                    record(board, bounds, window);
                }
            })
        },
    )
    .absolute()
    .inset_0()
}

pub fn mark() -> impl IntoElement {
    on_paint(|board, bounds, _| {
        let part = board.parts.len().saturating_sub(1);
        board.marks.push(Mark { bounds, part });
    })
}

pub fn area(area: Area) -> impl IntoElement {
    on_paint(move |board, bounds, window| {
        let bounds = if area == Area::Over { bounds } else { window.content_mask().bounds };
        board.parts.push(Part { area, bounds });
    })
}

pub fn painted() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, cx| {
            let handle = window.window_handle();
            let done = with(|board| {
                let wish = board.wish.take_if(|wish| wish.window == handle)?;
                Some((wish, std::mem::take(&mut board.parts), std::mem::take(&mut board.marks)))
            });
            if let Some((wish, parts, marks)) = done {
                window.defer(cx, move |window, cx| arrive(wish, &parts, &marks, window, cx));
            }
        },
    )
    .absolute()
    .size_0()
}

pub fn key(event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    if let Some(way) = Way::of(&event.keystroke.key)
        && !event.keystroke.modifiers.modified()
    {
        cx.stop_propagation();
        go(way, window);
    }
}

pub fn go(way: Way, window: &mut Window) {
    with(|board| board.glide += 1);
    ask(Wish { window: window.window_handle(), way, again: false }, window);
}

fn ask(wish: Wish, window: &mut Window) {
    with(|board| {
        board.wish = Some(wish);
        board.parts.clear();
        board.marks.clear();
    });
    window.refresh();
}

fn stops(most: usize, window: &mut Window, cx: &mut App) -> Vec<FocusHandle> {
    let mut stops = Vec::<FocusHandle>::new();
    window.blur(cx);
    while stops.len() <= most {
        window.focus_next(cx);
        match window.focused(cx) {
            Some(stop) if stops.first() != Some(&stop) => stops.push(stop),
            _ => break,
        }
    }
    stops
}

fn arrive(wish: Wish, parts: &[Part], marks: &[Mark], window: &mut Window, cx: &mut App) {
    let before = window.focused(cx);
    let stops = stops(marks.len(), window, cx);
    match &before {
        Some(before) => window.focus(before, cx),
        None => window.blur(cx),
    }
    if stops.len() != marks.len() || parts.is_empty() {
        return if wish.way == Way::Previous { window.focus_prev(cx) } else { window.focus_next(cx) };
    }
    let over = parts.iter().rposition(|part| part.area == Area::Over);
    let usable: Vec<usize> = (0..marks.len()).filter(|ix| over.is_none_or(|over| marks[*ix].part >= over)).collect();
    let now = before.and_then(|before| stops.iter().position(|stop| *stop == before));
    let now = now.filter(|now| usable.contains(now));
    let left_at = with(|board| board.left_at.get(&board.place).copied()).filter(|_| over.is_none());
    let to = match (now, wish.way) {
        (Some(now), Way::Next) => usable.iter().find(|ix| **ix > now).or(usable.first()).copied(),
        (Some(now), Way::Previous) => usable.iter().rfind(|ix| **ix < now).or(usable.last()).copied(),
        (None, Way::Next) => usable.first().copied(),
        (None, Way::Previous) => usable.last().copied(),
        (None, _) => first(left_at, parts, marks, &usable),
        (Some(now), way) => match beside(now, way, parts, marks, &usable) {
            None if !way.along() && !wish.again && parts[marks[now].part].area != Area::Fixed => {
                let area = parts[marks[now].part].bounds;
                let by = if way == Way::Down { -0.5 } else { 0.5 };
                let wish = Wish { again: true, ..wish };
                let by = point(px(0.), area.size.height * by);
                return scroll(vec![(area.center(), by)], cx.reduce_motion(), Some(wish), window);
            }
            None => elsewhere(now, way, parts, marks, &usable),
            found => found,
        },
    };
    let Some(to) = to else {
        if now.is_some() {
            app::leave_controls(window, cx);
        }
        return;
    };
    window.focus(&stops[to], cx);
    let mark = marks[to];
    if over.is_none() {
        with(|board| board.left_at.insert(board.place, mark.bounds));
    }
    let part = &parts[mark.part];
    if part.area != Area::Fixed {
        scroll(reveal(mark.bounds, part.bounds), cx.reduce_motion(), None, window);
    }
}

fn first(left_at: Option<Bounds<Pixels>>, parts: &[Part], marks: &[Mark], usable: &[usize]) -> Option<usize> {
    let seen = |ix: &usize| {
        let mark = &marks[*ix];
        parts[mark.part].bounds.contains(&mark.bounds.center())
    };
    let page = parts.iter().rposition(|part| part.area == Area::Open);
    let in_page = |ix: &usize| Some(marks[*ix].part) == page;
    let near = |ix: &usize| {
        let mark = &marks[*ix];
        let part = &parts[mark.part];
        let down = if part.area == Area::Over { 0. } else { 0.4 };
        let start = part.bounds.origin + point(px(0.), part.bounds.size.height * down);
        let from = left_at.map_or(start, |left| left.center());
        (mark.bounds.center() - from).magnitude()
    };
    let nearest = |among: &mut dyn Iterator<Item = usize>| among.min_by(|a, b| near(a).total_cmp(&near(b)));
    nearest(&mut usable.iter().copied().filter(|ix| seen(ix) && in_page(ix)))
        .or_else(|| nearest(&mut usable.iter().copied().filter(seen)))
        .or(usable.first().copied())
}

fn beside(now: usize, way: Way, parts: &[Part], marks: &[Mark], usable: &[usize]) -> Option<usize> {
    let from = marks[now];
    let same = usable.iter().filter(|ix| marks[**ix].part == from.part);
    let inside = parts[from.part].bounds;
    let around = same.filter(|ix| {
        let bounds = marks[**ix].bounds;
        way.along() || (bounds.right() > inside.left() && bounds.left() < inside.right())
    });
    nearest(from.bounds, way, way.along(), around.map(|ix| (*ix, marks[*ix].bounds)))
}

fn elsewhere(now: usize, way: Way, parts: &[Part], marks: &[Mark], usable: &[usize]) -> Option<usize> {
    let from = marks[now];
    let others = usable.iter().filter(|ix| {
        let mark = marks[**ix];
        mark.part != from.part && parts[mark.part].bounds.contains(&mark.bounds.center())
    });
    nearest(from.bounds, way, !way.along(), others.map(|ix| (*ix, marks[*ix].bounds)))
}

fn nearest(
    from: Bounds<Pixels>,
    way: Way,
    level: bool,
    among: impl Iterator<Item = (usize, Bounds<Pixels>)>,
) -> Option<usize> {
    let seen = |bounds: Bounds<Pixels>| {
        let (x, y) = ((bounds.left(), bounds.right()), (bounds.top(), bounds.bottom()));
        let ((near, far), across) = if way.along() { (x, y) } else { (y, x) };
        let turned = matches!(way, Way::Up | Way::Left);
        let (near, far) = if turned { (-far, -near) } else { (near, far) };
        [near, far, across.0, across.1].map(f32::from)
    };
    let [near, far, low, high] = seen(from);
    let scores = among.filter_map(|(ix, bounds)| {
        let [to_near, _, to_low, to_high] = seen(bounds);
        let gap = (to_low - high).max(low - to_high);
        if to_near < (near + far) / 2. || (level && gap >= 0.) {
            return None;
        }
        let aside = ((to_low + to_high) - (low + high)).abs() / 2.;
        Some((ix, (to_near - far).max(0.) + gap.max(0.) * 2.5 + aside * 0.15))
    });
    scores.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(ix, _)| ix)
}

fn reveal(mark: Bounds<Pixels>, area: Bounds<Pixels>) -> Vec<(Point<Pixels>, Point<Pixels>)> {
    let shift = |start: Pixels, end: Pixels, from: Pixels, to: Pixels| {
        if start < from || end - start > to - from {
            from - start
        } else if end > to {
            to - end
        } else {
            px(0.)
        }
    };
    let margin = MARGIN.min(area.size.height * 0.15);
    let down = shift(mark.top(), mark.bottom(), area.top() + margin, area.bottom() - margin);
    let across = shift(mark.left(), mark.right(), area.left() + BESIDE, area.right() - BESIDE);
    let row = (mark.center().y + down).clamp(area.top(), area.bottom());
    [(area.center(), point(px(0.), down)), (point(area.center().x, row), point(across, px(0.)))]
        .into_iter()
        .filter(|(_, by)| by.magnitude() > 1.)
        .collect()
}

pub fn lift(mark: Bounds<Pixels>, room: Bounds<Pixels>, window: &mut Window, cx: &App) {
    let up = (room.bottom() - MARGIN - mark.bottom()).min(px(0.));
    scroll(vec![(room.center(), point(px(0.), up))], cx.reduce_motion(), None, window);
}

fn scroll(moves: Vec<(Point<Pixels>, Point<Pixels>)>, still: bool, then: Option<Wish>, window: &mut Window) {
    let glide = with(|board| {
        board.glide += 1;
        board.glide
    });
    follow(glide, moves, 0, if still { 1 } else { STEPS }, then, window);
}

fn follow(
    glide: usize,
    mut moves: Vec<(Point<Pixels>, Point<Pixels>)>,
    step: usize,
    steps: usize,
    then: Option<Wish>,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        if with(|board| board.glide != glide) {
            return;
        }
        let Some((position, by)) = moves.first().copied() else {
            if let Some(wish) = then {
                ask(wish, window);
            }
            return;
        };
        let done = |step: usize| 1. - (1. - step as f32 / steps as f32).powi(3);
        let delta = by * (done(step + 1) - done(step));
        let event = ScrollEvent { position, delta: ScrollDelta::Pixels(delta), ..Default::default() };
        window.dispatch_event(PlatformInput::Scroll(event), cx);
        let step = if step + 1 < steps { step + 1 } else { 0 };
        if step == 0 {
            moves.remove(0);
        }
        follow(glide, moves, step, steps, then, window);
    });
}

#[cfg(test)]
mod tests {
    use super::{Way, nearest};
    use gpui::{Bounds, Pixels, point, px, size};

    fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    fn towards(from: usize, way: Way, all: &[Bounds<Pixels>]) -> Option<usize> {
        let others = all.iter().copied().enumerate().filter(|(ix, _)| *ix != from);
        nearest(all[from], way, way.along(), others)
    }

    #[test]
    fn arrows_go_where_they_point() {
        let grid: Vec<_> = (0..6).map(|ix| at((ix % 3) as f32 * 120., (ix / 3) as f32 * 200., 100., 180.)).collect();
        assert_eq!(towards(0, Way::Right, &grid), Some(1));
        assert_eq!(towards(1, Way::Down, &grid), Some(4));
        assert_eq!(towards(5, Way::Up, &grid), Some(2));
        assert_eq!(towards(4, Way::Left, &grid), Some(3));
        assert_eq!(towards(2, Way::Right, &grid), None);
        assert_eq!(towards(3, Way::Left, &grid), None);
    }

    #[test]
    fn a_row_leads_to_the_button_in_it_and_past_it() {
        let list = [at(0., 0., 400., 60.), at(350., 10., 40., 40.), at(0., 70., 400., 60.)];
        assert_eq!(towards(0, Way::Right, &list), Some(1));
        assert_eq!(towards(0, Way::Down, &list), Some(2));
        assert_eq!(towards(1, Way::Down, &list), Some(2));
    }
}
