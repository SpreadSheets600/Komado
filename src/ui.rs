//! The parts every screen is built from.

use crate::art::{Art, ArtKey, Fit, Loaded, art};
use crate::model::Work;
use crate::theme::{MINCHO, Palette, palette, parse_hex};
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

pub const RADIUS: Pixels = px(6.);

/// Phones and narrow windows.
pub fn compact(window: &Window) -> bool {
    window.viewport_size().width < px(720.)
}

/// Space on the left and right of a page. Wide windows leave room for the rail on the left.
pub fn gutters(window: &Window) -> (Pixels, Pixels) {
    let safe = window.insets().safe_area;
    if compact(window) {
        (px(20.) + safe.left, px(20.) + safe.right)
    } else {
        (px(112.) + safe.left, px(48.) + safe.right)
    }
}

pub fn safe_top(window: &Window) -> Pixels {
    window.insets().safe_area.top
}

/// Room to leave under a page for the phone's navigation bar.
pub fn safe_bottom(window: &Window) -> Pixels {
    window.insets().effective().bottom + if compact(window) { px(96.) } else { px(48.) }
}

pub fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg().path(name).size(px(size)).flex_none().text_color(color)
}

/// A fade from `color` to nothing, in the direction of a CSS gradient angle.
pub fn scrim(angle: f32, color: Hsla, strength: f32) -> Div {
    div().absolute().inset_0().bg(linear_gradient(
        angle,
        linear_color_stop(color.opacity(strength), 0.),
        linear_color_stop(color.opacity(0.), 1.),
    ))
}

/// Makes an element a button: named, reachable by keyboard, with a ring while focused.
pub fn pressable(el: Stateful<Div>, label: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let accent = palette(cx).accent;
    el.role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .cursor_pointer()
        .border_2()
        .border_color(transparent_black())
        .focus_visible(move |s| s.border_color(accent))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Primary,
    Quiet,
}

pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    leading: Option<&'static str>,
    tone: Tone,
    cx: &App,
) -> Stateful<Div> {
    let colors = palette(cx);
    let label = label.into();
    let (bg, fg) = match tone {
        Tone::Primary => (colors.accent, colors.on_accent),
        Tone::Quiet => (colors.text.opacity(0.1), colors.text),
    };
    pressable(div().id(id), label.clone(), cx)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(9.))
        .h(px(44.))
        .px(px(18.))
        .rounded(RADIUS)
        .bg(bg)
        .hover(|s| s.bg(bg.blend(colors.text.opacity(0.14))))
        .active(|s| s.opacity(0.8))
        .text_color(fg)
        .text_size(px(15.))
        .font_weight(FontWeight::BOLD)
        .whitespace_nowrap()
        .children(leading.map(|name| icon(name, 17., fg)))
        .child(label)
}

pub fn icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let colors = palette(cx);
    pressable(div().id(id), label, cx)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(44.))
        .rounded(RADIUS)
        .hover(|s| s.bg(colors.text.opacity(0.1)))
        .active(|s| s.opacity(0.7))
        .child(icon(name, 20., colors.text))
}

/// One of a set of choices.
pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    let label = label.into();
    pressable(div().id(id), label.clone(), cx)
        .aria_selected(on)
        .flex()
        .flex_none()
        .items_center()
        .h(px(38.))
        .px(px(14.))
        .rounded(RADIUS)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .map(|el| {
            if on {
                el.bg(colors.accent).text_color(colors.on_accent)
            } else {
                el.bg(colors.text.opacity(0.07)).text_color(colors.text).hover(|s| s.bg(colors.text.opacity(0.13)))
            }
        })
        .child(label)
}

pub fn heading(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_size(px(20.)).font_weight(FontWeight::BOLD).text_color(palette(cx).text).child(text.into())
}

/// A page's own name, for the pages without artwork.
pub fn page_title(text: impl Into<SharedString>, window: &Window, cx: &App) -> Div {
    div()
        .font_family(MINCHO)
        .font_weight(FontWeight::BLACK)
        .text_size(px(if compact(window) { 34. } else { 48. }))
        .line_height(relative(1.15))
        .text_color(palette(cx).text)
        .child(text.into())
}

/// A series title over its artwork, smaller the longer it is.
pub fn series_title(title: &str, window: &Window, cx: &App) -> Div {
    let sizes = if compact(window) { [40., 34., 28., 24.] } else { [72., 56., 44., 34.] };
    let size = match title.chars().count() {
        0..=14 => sizes[0],
        15..=30 => sizes[1],
        31..=60 => sizes[2],
        _ => sizes[3],
    };
    div()
        .font_family(MINCHO)
        .font_weight(FontWeight::BLACK)
        .text_size(px(size))
        .line_height(relative(1.12))
        .line_clamp(3)
        .text_ellipsis()
        // The clamp cuts at the box, and the tails of letters hang below the last line.
        .pb(px(size * 0.14))
        .text_color(palette(cx).text)
        .child(title.to_owned())
}

/// The Japanese title, set vertically as on a spine or a film poster.
pub fn vertical(native: Option<&str>, size: f32, room: Pixels, color: Hsla) -> Option<Div> {
    let column = upright(native?)?;
    let size = size.min(room / px(1.16) / column.len() as f32);
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .font_family(MINCHO)
            .font_weight(FontWeight::BLACK)
            .text_size(px(size))
            .line_height(px(size * 1.16))
            .text_color(color)
            .children(column.into_iter().map(|c| div().child(c.to_string()))),
    )
}

/// The characters of a title that can stand in a column: only Japanese ones, and not too many.
fn upright(native: &str) -> Option<Vec<char>> {
    let column: Vec<char> = native
        .chars()
        .take_while(|c| !matches!(c, '～' | '~' | '（' | '(' | '-' | '－'))
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            'ー' | '―' | '─' => '｜',
            c => c,
        })
        .collect();
    let japanese = |c: &char| matches!(*c as u32, 0x3000..=0x30ff | 0x3400..=0x9fff | 0xff00..=0xffef);
    ((2..=14).contains(&column.len()) && column.iter().all(japanese)).then_some(column)
}

pub fn facts(work: &Work, cx: &App) -> Div {
    div()
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette(cx).text.opacity(0.82))
        .child(work.facts.join("  ·  "))
}

/// The colour of a title's own artwork.
pub fn tint(work: &Work) -> Option<Hsla> {
    work.color.as_deref().and_then(parse_hex)
}

fn fill(art: &Arc<Art>, fit: ObjectFit, radius: Pixels) -> Img {
    // Absolute, because in the flow an image is never shorter than its own proportions.
    img(art.slices[0].clone()).absolute().inset_0().size_full().object_fit(fit).rounded(radius)
}

/// An image filling its parent, fading in over a plain colour.
pub fn picture(key: Option<&ArtKey>, radius: Pixels, placeholder: Hsla, window: &mut Window, cx: &mut App) -> Div {
    let frame = div().relative().size_full().rounded(radius);
    let loaded: Option<Loaded> = key.and_then(|key| art(key, window, cx));
    match loaded {
        Some(Ok(art)) => frame.child(div().size_full().child(fill(&art, ObjectFit::Cover, radius)).with_animation(
            ElementId::Integer(art.slices[0].id.0 as u64),
            Animation::new(Duration::from_millis(320)).with_easing(ease_out_quint()),
            |el, t| el.opacity(t),
        )),
        _ => frame.bg(placeholder),
    }
}

/// Wide artwork for a title: its banner, or a haze made from its cover.
pub fn backdrop_key(work: &Work, window: &Window) -> Option<ArtKey> {
    match &work.banner {
        _ if compact(window) && work.cover.is_some() => ArtKey::cover(work, Fit::Wide),
        Some(banner) => Some(ArtKey::url(banner.clone(), Fit::Wide)),
        None => ArtKey::cover(work, Fit::Haze),
    }
}

pub fn backdrop(work: &Work, window: &mut Window, cx: &mut App) -> Div {
    let key = backdrop_key(work, window);
    let surface = palette(cx).surface;
    picture(key.as_ref(), px(0.), surface, window, cx)
}

pub fn bar(fraction: f32, colors: &Palette) -> Div {
    div()
        .h(px(3.))
        .w_full()
        .rounded_full()
        .bg(colors.text.opacity(0.25))
        .child(div().h_full().rounded_full().bg(colors.accent).w(relative(fraction.clamp(0., 1.))))
}

struct Grip(&'static str);

/// A track that can be pressed or dragged along, from 0 to 1.
pub fn slider(
    id: &'static str,
    label: &'static str,
    fraction: f32,
    cx: &App,
    on_move: impl Fn(f32, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let colors = palette(cx);
    let fraction = fraction.clamp(0., 1.);
    let on_move = Rc::new(on_move);
    let track = Rc::new(Cell::new(Bounds::default()));
    let at = |x: Pixels, track: Bounds<Pixels>| ((x - track.left()) / track.size.width.max(px(1.))).clamp(0., 1.);
    div()
        .id(id)
        .group("slider")
        .role(Role::Slider)
        .aria_label(label)
        .aria_numeric_value((fraction * 100.) as f64)
        .relative()
        .flex()
        .items_center()
        .h(px(32.))
        .cursor_pointer()
        .child(
            canvas(
                {
                    let track = track.clone();
                    move |bounds, _, _| track.set(bounds)
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .child(bar(fraction, &colors).group_hover("slider", |s| s.h(px(5.))))
        .child(div().absolute().left(relative(fraction)).ml(px(-7.)).size(px(14.)).rounded_full().bg(colors.accent))
        .on_mouse_down(MouseButton::Left, {
            let on_move = on_move.clone();
            move |event, window, cx| on_move(at(event.position.x, track.get()), window, cx)
        })
        .on_drag(Grip(id), |_, _, _, cx| cx.new(|_| EmptyView))
        .on_drag_move::<Grip>(move |event, window, cx| {
            if event.drag(cx).0 == id {
                on_move(at(event.event.position.x, event.bounds), window, cx);
            }
        })
}

/// The outline of a card under the pointer.
pub fn ring(accent: Hsla) -> BoxShadow {
    BoxShadow::new(px(0.), px(0.), accent).spread_radius(px(2.))
}

/// A cover with its title. `note` replaces the facts underneath.
pub fn card(
    id: impl Into<ElementId>,
    work: &Work,
    note: Option<String>,
    width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let colors = palette(cx);
    let own = tint(work).map_or(colors, Palette::new);
    let key = ArtKey::cover(work, Fit::Thumb);
    let ring = move |s: StyleRefinement| s.shadow(vec![ring(own.accent)]);
    let note = note.or_else(|| Some(work.facts.iter().take(2).cloned().collect::<Vec<_>>().join(" · ")));
    div()
        .id(id)
        .group("card")
        .role(Role::Button)
        .aria_label(work.title.clone())
        .tab_index(0)
        .cursor_pointer()
        .flex()
        .flex_col()
        .flex_none()
        .w(width)
        .rounded(RADIUS)
        .focus_visible(ring)
        .active(|s| s.opacity(0.8))
        .child(div().w(width).h(width * 1.45).rounded(RADIUS).bg(own.surface).group_hover("card", ring).child(picture(
            key.as_ref(),
            RADIUS,
            own.raised,
            window,
            cx,
        )))
        .child(
            div()
                .pt(px(10.))
                .text_size(px(14.))
                .line_height(px(19.))
                .font_weight(FontWeight::MEDIUM)
                .line_clamp(2)
                .text_ellipsis()
                .text_color(colors.text)
                .group_hover("card", move |s| s.text_color(own.accent))
                .child(work.title.clone()),
        )
        .children(
            note.filter(|note| !note.is_empty())
                .map(|note| div().pt(px(2.)).text_size(px(13.)).truncate().text_color(colors.muted).child(note)),
        )
}

pub fn card_width(window: &Window) -> Pixels {
    if compact(window) { px(124.) } else { px(172.) }
}

/// A row that scrolls sideways, under the rail and off the right edge.
pub fn shelf(
    id: &'static str,
    title: &'static str,
    handle: &ScrollHandle,
    items: Vec<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let (left, right) = gutters(window);
    let gap = if compact(window) { px(14.) } else { px(20.) };
    let arrows = (!compact(window) && handle.max_offset().x > px(1.)).then(|| {
        let step = window.viewport_size().width * 0.7;
        let arrow = |ix: usize, name: &'static str, label: &'static str, by: Pixels| {
            let handle = handle.clone();
            icon_button((id, ix), name, label, cx)
                .on_click(move |_, window, _| glide(handle.clone(), handle.offset().x + by, window))
        };
        div().flex().child(arrow(0, "chevron-left", "Scroll back", step)).child(arrow(
            1,
            "chevron-right",
            "Scroll forward",
            -step,
        ))
    });
    div()
        .flex()
        .flex_col()
        .w_full()
        .pt(px(28.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(44.))
                .pl(left)
                .pr(right)
                .child(heading(title, cx))
                .children(arrows),
        )
        .child(
            div()
                .id(id)
                .flex()
                .w_full()
                .gap(gap)
                .py(px(8.))
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(handle)
                .child(div().flex_none().w(left - gap))
                .children(items)
                .child(div().flex_none().w(right - gap)),
        )
}

fn glide(handle: ScrollHandle, to: Pixels, window: &mut Window) {
    let to = to.clamp(-handle.max_offset().x, px(0.));
    let at = handle.offset();
    let left = to - at.x;
    let done = left.abs() < px(1.);
    handle.set_offset(point(if done { to } else { at.x + left * 0.2 }, at.y));
    window.refresh();
    if !done {
        window.on_next_frame(move |window, _| glide(handle, to, window));
    }
}

/// Columns that fit across a page, and how wide each is.
pub fn columns(window: &Window) -> (usize, Pixels, Pixels) {
    let (left, right) = gutters(window);
    let (least, gap) = if compact(window) { (px(104.), px(12.)) } else { (px(164.), px(22.)) };
    let room = window.viewport_size().width - left - right;
    let count = (((room + gap) / (least + gap)).floor() as usize).max(1);
    (count, (room - gap * (count - 1) as f32) / count as f32, gap)
}

/// What a page says when it has nothing to show.
pub fn notice(name: &'static str, title: impl Into<SharedString>, body: impl Into<SharedString>, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(10.))
        .max_w(px(460.))
        .py(px(24.))
        .child(icon(name, 26., colors.accent))
        .child(heading(title, cx).pt(px(4.)))
        .child(div().text_size(px(15.)).line_height(px(24.)).text_color(colors.muted).child(body.into()))
}

/// Three bars that breathe while something loads.
pub fn loading(id: impl Into<ElementId>, cx: &App) -> impl IntoElement {
    let accent = palette(cx).accent;
    div()
        .flex()
        .gap(px(5.))
        .py(px(12.))
        .children((0..3).map(|ix| div().w(px(4.)).h(px(18. + 5. * (ix % 2) as f32)).rounded_full().bg(accent)))
        .with_animation(
            id,
            Animation::new(Duration::from_millis(1100)).repeat().with_easing(pulsating_between(0.25, 1.)),
            |el, t| el.opacity(t),
        )
}

/// "Just now", "3 h ago", "12 May"-like distances, both ways.
pub fn relative_time(seconds: i64) -> String {
    let size = seconds.abs();
    let span = match size {
        0..=59 => return "now".into(),
        60..=3599 => format!("{} min", size / 60),
        3600..=86_399 => format!("{} h", size / 3600),
        86_400..=2_591_999 => format!("{} d", size / 86_400),
        2_592_000..=31_535_999 => format!("{} mo", size / 2_592_000),
        _ => format!("{} y", size / 31_536_000),
    };
    if seconds > 0 { format!("in {span}") } else { format!("{span} ago") }
}

#[cfg(test)]
mod tests {
    use super::{relative_time, upright};

    #[test]
    fn only_japanese_titles_stand_upright() {
        assert_eq!(upright("葬送のフリーレン").unwrap().iter().collect::<String>(), "葬送のフリ｜レン");
        assert_eq!(upright("Re:ゼロから始める"), None);
        assert_eq!(upright("ABC"), None);
        assert_eq!(upright("とても長い題名なので縦書きにはできません"), None);
        assert_eq!(upright("推しの子 (第2期)").unwrap().len(), 4);
    }

    #[test]
    fn times_read_both_ways() {
        assert_eq!(relative_time(7_300), "in 2 h");
        assert_eq!(relative_time(-90), "1 min ago");
        assert_eq!(relative_time(20), "now");
    }
}
