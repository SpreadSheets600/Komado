//! The parts every screen is built from.

use crate::art::{Art, ArtKey, Fit, soonest};
use crate::mascot::{Pose, cat};
use crate::model::Work;
use crate::pixel::{self, LARGE, STEP, block, framed, stepped};
use crate::theme::{DISPLAY, Palette, Theme, palette, palette_of, parse_hex};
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

/// Pictures have nearly square corners, small ones and large ones. What is pressed or holds other things
/// has corners cut in steps instead, see `pixel`.
pub const SMALL: Pixels = px(2.);
pub const RADIUS: Pixels = px(4.);
pub const PANEL: Pixels = px(6.);
/// Buttons and fields beside each other are all as high, and as high as a finger needs.
pub const CONTROL: Pixels = px(44.);
/// Pages are in the middle of the window, and no wider than this. Those of lines are narrower, for long
/// ones are hard to follow.
const WIDE: Pixels = px(1440.);
const COLUMN: Pixels = px(1020.);
/// The navigation beside the page in wide windows.
pub const SIDEBAR: Pixels = px(228.);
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
    let alone = compact(window) || FOLDED.load(Ordering::Relaxed);
    window.viewport_size().width - if alone { px(0.) } else { SIDEBAR }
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
    around(WIDE, window)
}

/// The same for pages of lines.
pub fn column(window: &Window) -> (Pixels, Pixels) {
    around(COLUMN, window)
}

fn around(most: Pixels, window: &Window) -> (Pixels, Pixels) {
    let safe = window.insets().safe_area;
    let side = if compact(window) { px(16.) } else { ((page_width(window) - most) / 2.).max(px(36.)) };
    (side + safe.left, side + safe.right)
}

pub fn safe_top(window: &Window) -> Pixels {
    window.insets().safe_area.top + if has_titlebar(window) { TITLEBAR } else { px(0.) }
}

/// Room to leave under a page for the phone's navigation bar.
pub fn safe_bottom(window: &Window) -> Pixels {
    window.insets().effective().bottom + if compact(window) { px(100.) } else { px(48.) }
}

/// Drawn on a grid of twelve, which is sharp at 12 and 24 px.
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
    // It stands on an edge of its own colour, and goes down on it.
    let edge = div().absolute().left(px(-2.)).right(px(-2.)).top(px(1.)).bottom(px(-5.));
    let edge = edge.child(block(bg.blend(colors.bg.opacity(0.45)), STEP));
    let el = pressable(div().id(id), label.clone(), cx).relative().child(edge);
    stepped(el, bg, bg.blend(colors.text.opacity(0.12)))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(CONTROL)
        .px(px(16.))
        .active(|s| s.top(px(2.)))
        .text_color(fg)
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .children(leading.map(|name| icon(name, 24., fg).ml(px(-4.))))
        .child(label)
}

pub fn icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    filled_icon_button(id, name, label, transparent_black(), cx)
}

/// The same on a ground of its own, beside other buttons or over a picture.
pub fn filled_icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
    ground: Hsla,
    cx: &App,
) -> Stateful<Div> {
    let colors = palette(cx);
    stepped(pressable(div().id(id), label, cx), ground, colors.text.opacity(0.1))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(44.))
        .active(|s| s.opacity(0.7))
        .child(icon(name, 24., colors.text))
}

/// One of a set of choices.
pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    chip_on(id, label, on, colors.raised, cx)
}

fn chip_on(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    ground: Hsla,
    cx: &App,
) -> Stateful<Div> {
    let colors = palette(cx);
    let label = label.into();
    let (ground, over) = if on { (colors.accent, transparent_black()) } else { (ground, colors.text.opacity(0.08)) };
    stepped(pressable(div().id(id), label.clone(), cx), ground, over)
        .aria_selected(on)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .h(px(36.))
        .px(px(14.))
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .text_color(if on { colors.on_accent } else { colors.text })
        .child(label)
}

/// A small way out of a section, such as "See all".
pub fn outlined(id: impl Into<ElementId>, label: &'static str, cx: &App) -> Stateful<Div> {
    chip_on(id, label, false, palette(cx).text.opacity(0.06), cx).text_size(px(13.))
}

/// One choice out of a few, side by side.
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
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .text_color(if on { colors.on_accent } else { colors.muted })
            .hover(|s| s.text_color(if on { colors.on_accent } else { colors.text }))
            .child(*label)
            .on_click(move |_, window, cx| on_pick(&value, window, cx))
    });
    // One block that slides to what is chosen.
    let pill = at.map(|at| {
        div().absolute().top_0().h_full().w(relative(share)).child(block(colors.accent, STEP)).with_spring(
            (id, choices.len()),
            SpringAnimation::new(SNAPPY).to(at as f32).with_epsilon(0.002),
            move |el, at| el.left(relative(at * share)),
        )
    });
    div()
        .flex()
        .flex_none()
        .items_center()
        .relative()
        // With its buttons as high as a control.
        .p(px(4.))
        .child(framed(colors.raised, colors.line, STEP))
        // A grid, for its columns are all as wide as the widest.
        .child(div().relative().w_full().grid().grid_cols(choices.len() as u16).children(pill).children(buttons))
}

/// Something that is on or off: a square that jumps from one side to the other.
pub fn switch(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, cx: &App) -> Stateful<Div> {
    const KNOB: f32 = 18.;
    let colors = palette(cx);
    let ground = if on { colors.accent } else { colors.raised };
    let line = if on { colors.accent } else { colors.muted };
    let knob = div()
        .absolute()
        .top(px(5.))
        .size(px(KNOB))
        .child(block(if on { colors.on_accent } else { colors.muted }, STEP));
    pressable(div().id(id), label, cx)
        .role(Role::Switch)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .relative()
        .flex_none()
        .w(px(56.))
        .h(px(32.))
        .child(framed(ground, line, STEP))
        .child(knob.with_spring("knob", SpringAnimation::new(SNAPPY).to(if on { 1f32 } else { 0. }), |el, t| {
            el.left(px(5. + 24. * t))
        }))
}

/// A short fact in a box of its own.
pub fn fact(text: &str, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .relative()
        .h(px(28.))
        .px(px(12.))
        .child(block(colors.text.opacity(0.1), STEP))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.text.opacity(0.78))
        // Only scores are percentages.
        .when(text.ends_with('%'), |el| el.child(icon("star", 12., colors.accent)))
        .child(text.to_owned())
}

/// A shape cut like a panel, filling its parent: its sides lean.
pub fn leaning(color: Hsla, outline: Option<Hsla>) -> impl IntoElement {
    pixel::leaning(color, outline, SLANT)
}

/// A few words on a leaning label of the accent, above a title.
pub fn label(text: impl Into<SharedString>, cx: &App) -> Div {
    let colors = palette(cx);
    div().flex().child(
        div().relative().h(px(24.)).px(px(16.)).flex().items_center().child(leaning(colors.accent, None)).child(
            div()
                .relative()
                .font_family(DISPLAY)
                .text_size(px(18.))
                .line_height(px(24.))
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
        .text_size(px(28.))
        .line_height(px(30.))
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
                        .text_size(px(if compact(window) { 42. } else { 58. }))
                        .line_height(relative(1.))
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
        .line_height(relative(0.92))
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
    div().relative().p(px(18.)).child(framed(colors.surface, colors.line, LARGE))
}

/// Stands over the foot of a page while several things are chosen on it.
pub fn choosing_bar(text: String, acts: Div, window: &Window, cx: &App) -> Div {
    let colors = palette(cx);
    let narrow = compact(window);
    let text = div().flex_1().min_w_0().truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(text);
    let bar = div()
        .relative()
        .occlude()
        .flex()
        .items_center()
        .gap(px(if narrow { 4. } else { 24. }))
        .pl(px(16.))
        .pr(px(6.))
        .h(px(58.))
        .when(narrow, |el| el.w_full())
        .shadow(vec![lift(&colors)])
        .child(framed(colors.surface, colors.line, LARGE))
        .child(text)
        .child(acts.flex_none());
    let bottom = safe_bottom(window) - px(if narrow { 6. } else { 16. });
    div().absolute().left_0().right_0().bottom(bottom).flex().justify_center().px(px(12.)).child(bar)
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
    let (loaded, new) = key.map_or((None, false), |key| soonest(key, window, cx));
    match loaded {
        // One that was waited for comes out from behind squares.
        Some(Ok(art)) => {
            let veil = new.then(|| {
                div().absolute().inset_0().with_animation(
                    ElementId::Integer(art.slices[0].id.0 as u64),
                    Animation::new(Duration::from_millis(320)),
                    move |el, t| if t < 1. { el.child(pixel::veil(placeholder, t)) } else { el },
                )
            });
            frame.overflow_hidden().child(filling(&art, ObjectFit::Cover, radius)).children(veil)
        }
        None if key.is_some() => frame.bg(placeholder).overflow_hidden().child(pixel::waiting(light)),
        _ => frame.bg(placeholder),
    }
}

/// What stands where a title has no cover.
pub fn no_cover(work: &Work, size: f32, cx: &App) -> Option<Div> {
    let mark = || icon(work.kind.icon(), size, palette(cx).muted.opacity(0.5));
    work.cover.is_none().then(|| div().absolute().inset_0().flex().items_center().justify_center().child(mark()))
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

/// Under a picture that ends in squares, `top` down: what is behind the page starts in squares too.
pub fn settling(top: Pixels, narrow: bool, colors: &Palette) -> Div {
    let squares = pixel::settle(colors.bg, if narrow { 8. } else { 12. });
    div().absolute().left_0().right_0().top(top).h(px(if narrow { 72. } else { 132. })).child(squares)
}

pub fn bar(fraction: f32, colors: &Palette) -> Div {
    div().relative().h(px(4.)).w_full().child(pixel::progress(fraction, colors.accent, colors.text.opacity(0.22), 6.))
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
        .child(bar(fraction, &colors).group_hover("slider", |s| s.h(px(6.))))
        .child(div().absolute().left(relative(fraction)).ml(px(-7.)).size(px(14.)).child(block(colors.accent, 2.)))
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
        .restrict_scroll_to_axis()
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
    let large = f32::from(width) * window.scale_factor() > 240.;
    let key = ArtKey::cover(work, if large { Fit::Cover } else { Fit::Thumb });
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
                    .text_size(px(19.))
                    .line_height(px(22.))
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
        .child(block(own.accent, STEP))
        .child(icon(work.kind.icon(), 24., own.on_accent));
    let cover = div()
        .relative()
        .size_full()
        .rounded(RADIUS)
        .bg(own.surface)
        .child(picture(key.as_ref(), RADIUS, own.raised, window, cx))
        .children(no_cover(work, 48., cx))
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
        // A ring would fill what is behind the title.
        .w(width + px(4.))
        .m(px(-2.))
        .border_2()
        .border_color(transparent_black())
        .rounded(RADIUS)
        .focus_visible(move |s| s.border_color(own.accent))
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

/// How wide covers are, of the size chosen for them.
pub fn card_width(window: &Window, cx: &App) -> Pixels {
    cx.global::<Theme>().covers * if compact(window) { px(118.) } else { px(168.) }
}

/// Makes a row scroll sideways. The page it is on stays where it is meanwhile.
pub fn sideways(row: Stateful<Div>) -> Stateful<Div> {
    row.overflow_x_scroll().restrict_scroll_to_axis().on_scroll(|event, _, cx| {
        let by = event.delta.pixel_delta(px(20.));
        if by.x.abs() > by.y.abs() {
            cx.stop_propagation();
        }
    })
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
            filled_icon_button((id.clone(), ix), name, label, colors.raised, cx)
                .size(px(36.))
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
                .map(sideways)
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
pub fn columns(window: &Window, cx: &App) -> (usize, Pixels, Pixels) {
    let (left, right) = gutters(window);
    let (least, gap) = if compact(window) { (px(104.), px(12.)) } else { (px(150.), px(16.)) };
    let least = least * cx.global::<Theme>().covers;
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
        .child(cat(pose, 192.))
        .child(
            div()
                .pt(px(8.))
                .font_family(DISPLAY)
                .text_size(px(30.))
                .line_height(px(32.))
                .text_center()
                .child(title.into()),
        )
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
    const HIGH: f32 = 16.;
    let accent = palette(cx).accent;
    let bars = div().flex().items_end().gap(px(3.)).h(px(HIGH)).with_animation(
        id,
        Animation::new(Duration::from_millis(1680)).repeat(),
        move |el, t| {
            el.children([(2., 0.), (3., 0.3), (4., 0.6), (3., 0.8)].map(|(often, from)| {
                let up = ((t * often + from) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                div().w(px(4.)).h(px((HIGH * (0.25 + 0.75 * up) / 4.).round() * 4.)).bg(accent)
            }))
        },
    );
    div().w_full().flex().flex_col().items_center().gap(px(4.)).py(px(20.)).child(cat(Pose::Play, 192.)).child(
        div().flex().items_center().gap(px(10.)).font_family(DISPLAY).text_size(px(24.)).child("Loading").child(bars),
    )
}

/// For something that takes a moment inside a row.
pub fn spinner(id: impl Into<ElementId>, cx: &App) -> impl IntoElement {
    pixel::spinner(id, palette(cx).accent)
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
