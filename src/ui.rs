//! The parts every screen is built from.

use crate::art::{Art, ArtKey, Fit, Loaded, art};
use crate::mascot::{Pose, cat};
use crate::model::Work;
use crate::theme::{DISPLAY, Palette, palette, palette_of, parse_hex};
use gpui::{prelude::*, *};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Corners grow with what they are on: small pictures in a row, covers, and panels holding other
/// things. Whatever is pressed or typed in is round at its ends instead.
pub const SMALL: Pixels = px(8.);
pub const RADIUS: Pixels = px(12.);
pub const PANEL: Pixels = px(20.);
/// Buttons and fields beside each other are all as high, and as high as a finger needs.
pub const CONTROL: Pixels = px(44.);
/// Lines get hard to follow beyond this. It fills a page of a 1440 px window.
pub const COLUMN: Pixels = px(1140.);
/// The navigation beside the page in wide windows, and what is left of it when it is folded.
pub const SIDEBAR: Pixels = px(228.);
pub const RAIL: Pixels = px(66.);
/// Whether it is folded. Everything that measures a page asks.
pub static FOLDED: AtomicBool = AtomicBool::new(false);
/// The strip with the window's own buttons, over the top of every page.
pub const TITLEBAR: Pixels = px(36.);
/// How far things that are cut like a manga's panels lean, across for each pixel down.
pub const SLANT: f32 = 0.2;
/// Quick, and settles without swinging.
pub const SNAPPY: SpringConfig = SpringConfig::new(420., 36., 1.);

/// Phones and narrow windows.
pub fn compact(window: &Window) -> bool {
    window.viewport_size().width < px(820.)
}

/// How wide a page is next to the sidebar.
pub fn page_width(window: &Window) -> Pixels {
    let sidebar = if FOLDED.load(Ordering::Relaxed) { RAIL } else { SIDEBAR };
    window.viewport_size().width - if compact(window) { px(0.) } else { sidebar }
}

/// Whether there is room for two of what a phone shows one of.
pub fn two_abreast(window: &Window) -> bool {
    page_width(window) >= px(960.)
}

/// Whether the window asks for our title bar whatever the system does.
pub fn wants_own_frame() -> bool {
    static ASKED: LazyLock<bool> = LazyLock::new(|| std::env::var("KOMADO_FRAME").is_ok_and(|frame| frame == "own"));
    cfg!(target_os = "windows") || *ASKED
}

/// Whether the title bar is ours to draw: on Windows, and on desktops that leave it to apps.
pub fn has_titlebar(window: &Window) -> bool {
    let left_to_us = cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. });
    (wants_own_frame() || left_to_us) && !window.is_fullscreen()
}

/// Space on the left and right of a page.
pub fn gutters(window: &Window) -> (Pixels, Pixels) {
    let safe = window.insets().safe_area;
    if compact(window) { (px(16.) + safe.left, px(16.) + safe.right) } else { (px(36.), px(36.) + safe.right) }
}

pub fn safe_top(window: &Window) -> Pixels {
    window.insets().safe_area.top + if has_titlebar(window) { TITLEBAR } else { px(0.) }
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
        .h(CONTROL)
        .px(px(16.))
        .rounded_full()
        .bg(bg)
        .when(tone == Tone::Primary, |el| {
            el.shadow(vec![BoxShadow::new(px(0.), px(6.), colors.accent.opacity(0.26)).blur_radius(px(16.))])
        })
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
        .gap(px(8.))
        .h(px(36.))
        .px(px(16.))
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
    chip(id, label, false, cx).bg(colors.bg).border_1().border_color(colors.line).text_size(px(13.))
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
    let at = choices.iter().position(|(value, _)| *value == chosen);
    let share = 1. / choices.len().max(1) as f32;
    let buttons = choices.iter().enumerate().map(|(ix, (value, label))| {
        let (value, on_pick) = (*value, on_pick.clone());
        let on = value == chosen;
        pressable(div().id((id, ix)), *label, cx)
            .aria_selected(on)
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .h(px(36.))
            .px(px(16.))
            .rounded_full()
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .text_color(if on { colors.on_accent } else { colors.muted })
            .when(!on, |el| el.hover(|s| s.text_color(colors.text)))
            .child(*label)
            .on_click(move |_, window, cx| on_pick(&value, window, cx))
    });
    // One pill that slides to what is chosen.
    let pill = at.map(|at| {
        div().absolute().top_0().h_full().w(relative(share)).rounded_full().bg(colors.accent).with_spring(
            (id, choices.len()),
            SpringAnimation::new(SNAPPY).to(at as f32).with_epsilon(0.002),
            move |el, at| el.left(relative(at * share)),
        )
    });
    div()
        .flex()
        .flex_none()
        .items_center()
        // With its buttons as high as a control.
        .p(px(3.))
        .rounded_full()
        .bg(colors.raised)
        .border_1()
        .border_color(colors.line)
        // A grid, for its columns are all as wide as the widest.
        .child(div().relative().w_full().grid().grid_cols(choices.len() as u16).children(pill).children(buttons))
}

/// A short fact in a pill of its own.
pub fn fact(text: &str, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .h(px(28.))
        .px(px(12.))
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

/// A shape cut like a panel, filling its parent: its sides lean.
pub fn leaning(color: Hsla, outline: Option<Hsla>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let lean = bounds.size.height * SLANT;
            let corners = [
                point(bounds.left() + lean, bounds.top()),
                bounds.top_right(),
                point(bounds.right() - lean, bounds.bottom()),
                bounds.bottom_left(),
            ];
            let mut paint = |mut shape: PathBuilder, color: Hsla| {
                shape.add_polygon(&corners, true);
                if let Ok(shape) = shape.build() {
                    window.paint_path(shape, color);
                }
            };
            if color.a > 0. {
                paint(PathBuilder::fill(), color);
            }
            if let Some(outline) = outline {
                paint(PathBuilder::stroke(px(2.5)), outline);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

/// How a screen of dots changes over the area it fills.
#[derive(Clone, Copy)]
pub enum Dots {
    /// From nothing at the top to solid at the bottom.
    Down,
    /// Largest in the top right corner.
    Corner,
}

/// Dots of one colour, as manga are shaded with. Fills its parent.
pub fn halftone(color: Hsla, step: f32, way: Dots) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let rows = (height / step * 2.).ceil() as usize;
            for row in 0..=rows {
                let y = row as f32 * step / 2.;
                let shift = if row % 2 == 0 { 0. } else { step / 2. };
                for column in 0..=(width / step).ceil() as usize {
                    let x = column as f32 * step + shift;
                    let size = match way {
                        Dots::Down => (y / height).powf(1.3) * 1.5,
                        Dots::Corner => (1. - ((width - x) / width).hypot(y / height)).max(0.) * 0.72,
                    } * step;
                    if size < 0.7 {
                        continue;
                    }
                    let dot = Bounds::centered_at(bounds.origin + point(px(x), px(y)), gpui::size(px(size), px(size)));
                    window.paint_quad(fill(dot, color).corner_radii(px(size / 2.)));
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

/// A few words on a leaning label of the accent, above a title.
pub fn label(text: impl Into<SharedString>, cx: &App) -> Div {
    let colors = palette(cx);
    div().flex().child(
        div().relative().h(px(24.)).px(px(16.)).flex().items_center().child(leaning(colors.accent, None)).child(
            div()
                .relative()
                .font_family(DISPLAY)
                .text_size(px(12.))
                .whitespace_nowrap()
                .text_color(colors.on_accent)
                .child(text.into()),
        ),
    )
}

pub fn heading(text: impl Into<SharedString>, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .font_family(DISPLAY)
        .text_size(px(18.))
        .line_height(px(26.))
        .text_color(colors.text)
        .child(div().relative().flex_none().w(px(9.)).h(px(18.)).child(leaning(colors.accent, None)))
        .child(text.into())
}

/// A page's own name and a line about it, for the pages without artwork. `actions` end its line.
pub fn page_title(
    text: impl Into<SharedString>,
    about: Option<impl Into<SharedString>>,
    actions: Option<AnyElement>,
    window: &Window,
    cx: &App,
) -> Div {
    let colors = palette(cx);
    div()
        .w_full()
        .pt(safe_top(window) + px(if compact(window) { 16. } else { 32. }))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(CONTROL)
                .child(
                    div()
                        .font_family(DISPLAY)
                        .text_size(px(if compact(window) { 27. } else { 36. }))
                        .child(text.into()),
                )
                .children(actions),
        )
        .children(about.map(|about| {
            let about = div().max_w(px(720.)).text_size(px(14.)).line_height(px(21.)).child(about.into());
            div().pt(px(4.)).text_color(colors.muted).child(about)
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
        .max_w(px(820.))
        .font_family(DISPLAY)
        .text_size(px(size))
        .line_height(relative(1.14))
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

fn filling(art: &Arc<Art>, fit: ObjectFit, radius: Pixels) -> Img {
    // Absolute, because in the flow an image is never shorter than its own proportions.
    img(art.slices[0].clone()).absolute().inset_0().size_full().object_fit(fit).rounded(radius)
}

/// An image filling its parent, fading in over a plain colour.
pub fn picture(key: Option<&ArtKey>, radius: Pixels, placeholder: Hsla, window: &mut Window, cx: &mut App) -> Div {
    let frame = div().relative().size_full().rounded(radius);
    let light = palette(cx).text;
    let loaded: Option<Loaded> = key.and_then(|key| art(key, window, cx));
    match loaded {
        Some(Ok(art)) => frame.child(div().size_full().child(filling(&art, ObjectFit::Cover, radius)).with_animation(
            ElementId::Integer(art.slices[0].id.0 as u64),
            Animation::new(Duration::from_millis(320)).with_easing(ease_out_quint()),
            |el, t| el.opacity(t),
        )),
        None if key.is_some() => frame.bg(placeholder).overflow_hidden().child(shimmer(light)),
        _ => frame.bg(placeholder),
    }
}

/// Light passing over something that is on its way.
fn shimmer(color: Hsla) -> impl IntoElement {
    let half = |angle: f32| {
        let (from, to) = (linear_color_stop(color.opacity(0.), 0.), linear_color_stop(color.opacity(0.07), 1.));
        div().flex_1().h_full().bg(linear_gradient(angle, from, to))
    };
    div().absolute().top_0().h_full().w(relative(0.8)).flex().child(half(90.)).child(half(270.)).with_animation(
        "shimmer",
        Animation::new(Duration::from_millis(1500)).repeat_synced().with_max_fps(30.),
        |el, t| el.left(relative(t * 2.2 - 0.9)),
    )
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
        chip((title, ix), *label, value == now, cx).on_click(move |_, window, cx| on_pick(&value, window, cx))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().text_size(px(13.)).text_color(palette(cx).muted).child(title))
        .child(div().flex().flex_wrap().gap(px(8.)).children(chips))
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
        .rounded(PANEL)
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

/// Comes up into its place, a little after those before it.
pub fn rise(el: impl IntoElement, id: impl Into<ElementId>, ix: usize) -> impl IntoElement {
    const EACH: f32 = 45.;
    const TIME: f32 = 460.;
    let wait = EACH * ix.min(9) as f32;
    let whole = wait + TIME;
    div().relative().flex_none().child(el).with_animation(
        id,
        Animation::new(Duration::from_millis(whole as u64)),
        move |el, t| {
            let left = 1. - ((t * whole - wait) / TIME).clamp(0., 1.);
            el.opacity(1. - left.powi(3)).top(px(18. * left.powi(4)))
        },
    )
}

/// The outline of a card under the pointer.
pub fn ring(accent: Hsla) -> BoxShadow {
    BoxShadow::new(px(0.), px(0.), accent).spread_radius(px(2.))
}

/// A cover with its title. `note` replaces the facts underneath, `badge` counts something on it.
pub fn card(
    id: impl Into<ElementId>,
    work: &Work,
    note: Option<String>,
    badge: Option<usize>,
    width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let colors = palette(cx);
    let own = palette_of(tint(work), cx);
    let key = ArtKey::cover(work, Fit::Thumb);
    let note = note.or_else(|| Some(work.facts.iter().take(2).cloned().collect::<Vec<_>>().join(" · ")));
    let id = id.into();
    // Several shelves can have the same title.
    let hovered = window.use_keyed_state((id.clone(), format!("hover-{}", work.key)), cx, |_, _| false);
    let on = *hovered.read(cx);
    let badge = badge.map(|count| {
        div()
            .absolute()
            .top(px(8.))
            .left(px(6.))
            .h(px(22.))
            .min_w(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .child(leaning(colors.accent, None))
            .child(
                div()
                    .relative()
                    .font_family(DISPLAY)
                    .text_size(px(12.))
                    .text_color(colors.on_accent)
                    .child(count.to_string()),
            )
    });
    let open = div()
        .absolute()
        .right(px(10.))
        .size(px(38.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(own.accent)
        .child(icon(work.kind.icon(), 17., own.on_accent));
    let cover = div()
        .relative()
        .size_full()
        .rounded(RADIUS)
        .bg(own.surface)
        .child(picture(key.as_ref(), RADIUS, own.raised, window, cx))
        .children(badge)
        .with_spring("lift", SpringAnimation::new(SNAPPY).to(if on { 1f32 } else { 0. }), move |el, t| {
            let t = t.clamp(0., 1.2);
            el.top(px(-7. * t))
                .shadow(vec![
                    BoxShadow::new(px(0.), px(0.), own.accent.opacity(t.min(1.))).spread_radius(px(2.)),
                    BoxShadow::new(px(0.), px(8. * t), own.accent.opacity(0.35 * t.min(1.))).blur_radius(px(18.)),
                ])
                .when(t > 0.01, |el| {
                    el.child(scrim(0., own.bg, 0.75 * t.min(1.)).top(relative(0.55)).rounded_b(RADIUS))
                        .child(open.bottom(px(2. + 8. * t)).opacity(t.min(1.)))
                })
        });
    div()
        .id(id)
        .on_hover(move |on, _, cx| {
            hovered.update(cx, |hovered, cx| {
                *hovered = *on;
                cx.notify();
            })
        })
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
        .focus_visible(move |s| s.shadow(vec![ring(own.accent)]))
        .active(|s| s.opacity(0.8))
        .child(div().w(width).h(width * 1.5).child(cover))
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
    if compact(window) { px(118.) } else { px(168.) }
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
    let colors = palette(cx);
    let (left, right) = gutters(window);
    let gap = if compact(window) { px(12.) } else { px(16.) };
    let arrows = (!compact(window) && handle.max_offset().x > px(1.)).then(|| {
        let step = page_width(window) * 0.7;
        let arrow = |ix: usize, name: &'static str, label: &'static str, by: Pixels| {
            let handle = handle.clone();
            icon_button((id.clone(), ix), name, label, cx)
                .size(px(36.))
                .bg(colors.bg)
                .border_1()
                .border_color(colors.line)
                .on_click(move |_, window, _| glide(handle.clone(), handle.offset().x + by, window))
        };
        div().flex().gap(px(8.)).child(arrow(0, "chevron-left", "Scroll back", step)).child(arrow(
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
        .pt(px(32.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(44.))
                .pl(left)
                .pr(right)
                .child(heading(title, cx))
                .child(div().flex().items_center().gap(px(8.)).children(more).children(arrows)),
        )
        .child(
            div()
                .id(id)
                .flex()
                .w_full()
                .gap(gap)
                .py(px(12.))
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(handle)
                .child(div().flex_none().w(left - gap))
                .children(items.into_iter().enumerate().map(|(ix, item)| rise(item, ("rise", ix), ix)))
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
    let (least, gap) = if compact(window) { (px(104.), px(12.)) } else { (px(150.), px(16.)) };
    let room = page_width(window) - left - right;
    let count = (((room + gap) / (least + gap)).floor() as usize).max(1);
    (count, (room - gap * (count - 1) as f32) / count as f32, gap)
}

/// What a page says when it has nothing to show, and what the cat makes of it.
pub fn notice(pose: Pose, title: impl Into<SharedString>, body: impl Into<SharedString>, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .py(px(20.))
        .child(cat(pose, 168.))
        .child(div().pt(px(8.)).font_family(DISPLAY).text_size(px(20.)).text_center().child(title.into()))
        .child(
            div()
                .max_w(px(440.))
                .pb(px(12.))
                .text_size(px(15.))
                .line_height(px(23.))
                .text_center()
                .text_color(colors.muted)
                .child(body.into()),
        )
}

/// The cat plays in the middle of where something will be, and the bars go with the music.
pub fn loading(id: impl Into<ElementId>, cx: &App) -> Div {
    const HIGH: f32 = 14.;
    let accent = palette(cx).accent;
    let bars = div().flex().items_end().gap(px(3.)).h(px(HIGH)).with_animation(
        id,
        Animation::new(Duration::from_millis(1680)).repeat(),
        move |el, t| {
            el.children([(2., 0.), (3., 0.3), (4., 0.6), (3., 0.8)].map(|(often, from)| {
                let up = ((t * often + from) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                div().w(px(3.)).h(px(HIGH * (0.25 + 0.75 * up))).rounded_full().bg(accent)
            }))
        },
    );
    div().w_full().flex().flex_col().items_center().gap(px(4.)).py(px(20.)).child(cat(Pose::Play, 184.)).child(
        div().flex().items_center().gap(px(10.)).font_family(DISPLAY).text_size(px(16.)).child("Loading").child(bars),
    )
}

/// For something that takes a moment inside a row.
pub fn spinner(id: impl Into<ElementId>, cx: &App) -> impl IntoElement {
    let turning = Animation::new(Duration::from_millis(900)).repeat();
    icon("loader-circle", 20., palette(cx).accent)
        .with_animation(id, turning, |el, t| el.with_transformation(Transformation::rotate(percentage(t))))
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
