//! The parts every screen is built from.

use crate::art::{Art, ArtKey, Fit, Loaded, art};
use crate::model::Work;
use crate::theme::{DISPLAY, Palette, palette, palette_of, parse_hex};
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

/// Corners of covers and pictures.
pub const RADIUS: Pixels = px(10.);
/// Corners of panels holding other things.
pub const PANEL: Pixels = px(16.);
/// The navigation beside the page in wide windows.
pub const SIDEBAR: Pixels = px(228.);

/// Phones and narrow windows.
pub fn compact(window: &Window) -> bool {
    window.viewport_size().width < px(820.)
}

/// How wide a page is next to the sidebar.
pub fn page_width(window: &Window) -> Pixels {
    window.viewport_size().width - if compact(window) { px(0.) } else { SIDEBAR }
}

/// Space on the left and right of a page.
pub fn gutters(window: &Window) -> (Pixels, Pixels) {
    let safe = window.insets().safe_area;
    if compact(window) { (px(18.) + safe.left, px(18.) + safe.right) } else { (px(36.), px(36.) + safe.right) }
}

pub fn safe_top(window: &Window) -> Pixels {
    window.insets().safe_area.top
}

/// Room to leave under a page for the phone's navigation bar.
pub fn safe_bottom(window: &Window) -> Pixels {
    window.insets().effective().bottom + if compact(window) { px(100.) } else { px(48.) }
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
        Tone::Quiet => (colors.raised, colors.text),
    };
    pressable(div().id(id), label.clone(), cx)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(px(44.))
        .px(px(18.))
        .rounded_full()
        .bg(bg)
        .hover(|s| s.bg(bg.blend(colors.text.opacity(0.1))))
        .active(|s| s.opacity(0.8))
        .text_color(fg)
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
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
        .rounded_full()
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
        .gap(px(7.))
        .h(px(38.))
        .px(px(14.))
        .rounded_full()
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .map(|el| {
            if on {
                el.bg(colors.accent).text_color(colors.on_accent)
            } else {
                el.bg(colors.raised).text_color(colors.text).hover(|s| s.bg(colors.line))
            }
        })
        .child(label)
}

/// A small way out of a section, such as "See all".
pub fn outlined(id: impl Into<ElementId>, label: &'static str, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    chip(id, label, false, cx).h(px(34.)).bg(colors.bg).border_1().border_color(colors.line).text_size(px(13.))
}

/// One choice out of a few, in a single pill.
pub fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    choices: &[(T, &'static str)],
    chosen: T,
    cx: &App,
    on_pick: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> Div {
    let colors = palette(cx);
    let on_pick = Rc::new(on_pick);
    div().flex().flex_none().p(px(3.)).rounded_full().bg(colors.raised).border_1().border_color(colors.line).children(
        choices.iter().enumerate().map(|(ix, (value, label))| {
            let (value, on_pick) = (*value, on_pick.clone());
            let on = value == chosen;
            pressable(div().id((id, ix)), *label, cx)
                .aria_selected(on)
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .h(px(36.))
                .px(px(18.))
                .rounded_full()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .text_color(if on { colors.text } else { colors.muted })
                .when(on, |el| el.bg(colors.text.opacity(0.13)))
                .hover(|s| s.text_color(colors.text))
                .child(*label)
                .on_click(move |_, window, cx| on_pick(&value, window, cx))
        }),
    )
}

/// A short fact in a pill of its own.
pub fn fact(text: &str, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.))
        .h(px(28.))
        .px(px(11.))
        .rounded_full()
        .border_1()
        .border_color(colors.text.opacity(0.07))
        .bg(colors.text.opacity(0.07))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.text.opacity(0.78))
        // Only scores are percentages.
        .when(text.ends_with('%'), |el| el.child(icon("star", 12., colors.accent)))
        .child(text.to_owned())
}

/// A small line above a title, in spaced capitals.
pub fn kicker(text: &str, cx: &App) -> Div {
    div()
        .flex()
        .gap(px(1.5))
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(palette(cx).text.opacity(0.72))
        // GPUI has no letter spacing.
        .children(text.to_uppercase().chars().map(|c| match c {
            ' ' => div().w(px(3.)),
            c => div().child(c.to_string()),
        }))
}

pub fn heading(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .font_family(DISPLAY)
        .text_size(px(20.))
        .line_height(px(26.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette(cx).text)
        .child(text.into())
}

/// A page's own name and a line about it, for the pages without artwork.
pub fn page_title(
    text: impl Into<SharedString>,
    about: Option<impl Into<SharedString>>,
    window: &Window,
    cx: &App,
) -> Div {
    let colors = palette(cx);
    div()
        .pt(safe_top(window) + px(if compact(window) { 22. } else { 36. }))
        .child(
            div()
                .font_family(DISPLAY)
                .font_weight(FontWeight::BOLD)
                .text_size(px(if compact(window) { 28. } else { 34. }))
                .line_height(relative(1.25))
                .child(text.into()),
        )
        .children(about.map(|about| {
            div().pt(px(2.)).text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(about.into())
        }))
}

/// A series title, smaller the longer it is.
pub fn series_title(title: &str, sizes: [f32; 3], cx: &App) -> Div {
    let size = match title.chars().count() {
        0..=18 => sizes[0],
        19..=44 => sizes[1],
        _ => sizes[2],
    };
    div()
        .font_family(DISPLAY)
        .font_weight(FontWeight::BOLD)
        .text_size(px(size))
        .line_height(relative(1.12))
        .line_clamp(3)
        .text_ellipsis()
        // The clamp cuts at the box, and the tails of letters hang below the last line.
        .pb(px(size * 0.12))
        .text_color(palette(cx).text)
        .child(title.to_owned())
}

/// A box for things that belong together.
pub fn panel(cx: &App) -> Div {
    let colors = palette(cx);
    div().rounded(PANEL).bg(colors.surface).border_1().border_color(colors.line).p(px(16.))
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

/// A picture lifted off the page.
pub fn lift(colors: &Palette) -> BoxShadow {
    BoxShadow::new(px(0.), px(14.), colors.shadow).blur_radius(px(36.))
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

/// A row of choices under a title, in the settings of a reader.
pub fn choices<T: Copy + PartialEq + 'static>(
    title: &'static str,
    choices: &[(T, &'static str)],
    now: T,
    cx: &App,
    on_pick: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> Div {
    let on_pick = Rc::new(on_pick);
    let chips = choices.iter().enumerate().map(|(ix, (value, label))| {
        let (value, on_pick) = (*value, on_pick.clone());
        chip((title, ix), *label, value == now, cx)
            .h(px(34.))
            .on_click(move |_, window, cx| on_pick(&value, window, cx))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .child(div().text_size(px(13.)).text_color(palette(cx).muted).child(title))
        .child(div().flex().flex_wrap().gap(px(7.)).children(chips))
}

/// The settings of a reader, over its bottom bar.
pub fn popover(id: &'static str, window: &Window, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    let safe = window.insets().safe_area;
    div()
        .id(id)
        .absolute()
        .map(|el| {
            if compact(window) {
                el.left(px(10.)).right(px(10.)).bottom(safe.bottom + px(84.)).max_h(relative(0.62))
            } else {
                el.right(px(28.)).bottom(px(92.)).w(px(410.)).max_h(relative(0.76))
            }
        })
        .overflow_y_scroll()
        .occlude()
        .p(px(20.))
        .rounded(px(22.))
        .bg(colors.surface)
        .border_1()
        .border_color(colors.line)
        .shadow(vec![lift(&colors)])
        .flex()
        .flex_col()
        .gap(px(20.))
}

/// Fades in when it is first drawn.
pub fn appear(el: Div, id: &'static str) -> AnyElement {
    el.with_animation(id, Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()), |el, t| {
        el.opacity(t)
    })
    .into_any_element()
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
    let own = palette_of(tint(work), cx);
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
        .child(div().w(width).h(width * 1.5).rounded(RADIUS).bg(own.surface).group_hover("card", ring).child(picture(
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
                .font_weight(FontWeight::SEMIBOLD)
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
    if compact(window) { px(116.) } else { px(158.) }
}

/// A row that scrolls sideways, to the edges of the page. `more` leads to the rest of it.
pub fn shelf(
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    more: Option<Stateful<Div>>,
    handle: &ScrollHandle,
    items: Vec<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let id = id.into();
    let (left, right) = gutters(window);
    let gap = if compact(window) { px(14.) } else { px(18.) };
    let arrows = (!compact(window) && handle.max_offset().x > px(1.)).then(|| {
        let step = page_width(window) * 0.7;
        let arrow = |ix: usize, name: &'static str, label: &'static str, by: Pixels| {
            let handle = handle.clone();
            icon_button((id.clone(), ix), name, label, cx)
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
                .child(div().flex().items_center().gap(px(6.)).children(more).children(arrows)),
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
    let (least, gap) = if compact(window) { (px(104.), px(14.)) } else { (px(150.), px(18.)) };
    let room = page_width(window) - left - right;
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
        .gap(px(8.))
        .max_w(px(460.))
        .py(px(20.))
        .child(div().flex().items_center().justify_center().size(px(48.)).rounded_full().bg(colors.raised).child(icon(
            name,
            21.,
            colors.accent,
        )))
        .child(heading(title, cx).pt(px(6.)))
        .child(div().pb(px(6.)).text_size(px(15.)).line_height(px(23.)).text_color(colors.muted).child(body.into()))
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
    use super::relative_time;

    #[test]
    fn times_read_both_ways() {
        assert_eq!(relative_time(7_300), "in 2 h");
        assert_eq!(relative_time(-90), "1 min ago");
        assert_eq!(relative_time(20), "now");
    }
}
