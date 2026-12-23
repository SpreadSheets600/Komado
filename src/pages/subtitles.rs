//! How subtitles look: a few lines on a picture that is bright and dark, and all that can be changed.

use crate::core::Core;
use crate::overlay::{self, Ask, Item, dialog, form, menu, say};
use crate::pixel::{LARGE, STEP, block, dawn, framed};
use crate::subtitles::{self, COLORS, EDGE_COLORS, EDGES, Edge, FONTS, GROUNDS, HIGHEST, SIZES, Style};
use crate::theme::{Palette, palette, parse_hex};
use crate::ui::*;
use gpui::{prelude::*, *};

/// Opens them over the page.
pub fn edit(window: &Window, cx: &mut App) {
    let view = cx.new(|cx| Look { added: subtitles::added(&Core::get(cx)), scroll: ScrollHandle::new() });
    dialog(view, window, cx);
}

/// From here on they look like this, in what plays now too.
fn keep(style: Style, cx: &mut App) {
    if let Err(error) = style.keep(&Core::get(cx)) {
        say(error.to_string(), cx);
    }
    cx.set_global(style);
    cx.refresh_windows();
}

fn change(cx: &mut App, change: impl FnOnce(&mut Style)) {
    let mut style = cx.global::<Style>().clone();
    change(&mut style);
    keep(style, cx);
}

/// Two lines as they would be over a video, which has light and dark in it.
pub fn sample(high: Pixels, cx: &App) -> Div {
    subtitles::show(cx);
    let style = cx.global::<Style>();
    let colors = palette(cx);
    let [night, .., glow] = colors.waves();
    let size = f32::from(high) * 0.085 * style.size;
    let lines = ["We said we would meet again", "when the last train had gone."];
    div()
        .relative()
        .h(high)
        .w_full()
        .overflow_hidden()
        .bg(night)
        .child(dawn(glow, 6.))
        .child(div().absolute().top_0().bottom_0().right_0().w(relative(0.6)).child(dawn(colors.text, 6.)))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(high * (0.06 + style.height as f32 / 100.))
                .flex()
                .flex_col()
                .items_center()
                .children(lines.map(|text| line(text, style, size))),
        )
}

/// Letters with an edge: the same ones around them, in its colour.
fn line(text: &'static str, style: &Style, size: f32) -> Div {
    let color = |hex: &str| parse_hex(hex).unwrap_or(white());
    let far = match style.edge {
        Edge::None => 0.,
        Edge::Outline | Edge::Shadow => (size * 0.06).max(1.),
        Edge::Thick => (size * 0.1).max(1.6),
    };
    let around: &[(f32, f32)] = match style.edge {
        Edge::None => &[],
        Edge::Shadow => &[(1., 1.)],
        _ => &[(1., 0.), (-1., 0.), (0., 1.), (0., -1.), (0.7, 0.7), (-0.7, 0.7), (0.7, -0.7), (-0.7, -0.7)],
    };
    let edge = if style.edge == Edge::Shadow { black().opacity(0.75) } else { color(&style.edge_color) };
    let behind = around
        .iter()
        .map(|(x, y)| div().absolute().left(px(size * 0.35 + x * far)).top(px(y * far)).text_color(edge).child(text));
    div()
        .relative()
        .flex_none()
        .whitespace_nowrap()
        .px(px(size * 0.35))
        .when(style.ground > 0, |el| el.bg(black().opacity(style.ground as f32 / 100.)))
        .when(!style.font.is_empty(), |el| el.font_family(style.font.clone()))
        .font_weight(if style.bold { FontWeight::BOLD } else { FontWeight::MEDIUM })
        .when(style.italic, |el| el.italic())
        .text_size(px(size))
        .line_height(px(size * 1.3))
        .children(behind)
        .child(div().relative().text_color(color(&style.color)).child(text))
}

struct Look {
    /// The families someone brought.
    added: Vec<String>,
    scroll: ScrollHandle,
}

/// One of the things to change.
fn part(title: &'static str, cx: &App) -> Div {
    let title = div().text_size(px(13.)).text_color(palette(cx).muted).child(title);
    div().flex().flex_col().gap(px(8.)).child(title)
}

fn swatches(
    id: &'static str,
    all: &'static [(&'static str, &'static str)],
    now: &str,
    cx: &App,
    set: fn(&mut Style, String),
) -> Div {
    let colors = palette(cx);
    let own = !all.iter().any(|(hex, _)| *hex == now);
    let kept = now.to_owned();
    let shown = all.iter().enumerate().map(|(ix, (hex, name))| {
        swatch((id, ix), name, parse_hex(hex).unwrap_or(white()), *hex == now, &colors, cx)
            .on_click(move |_, _, cx| change(cx, |style| set(style, hex.to_string())))
    });
    div().flex().flex_wrap().items_center().gap(px(6.)).children(shown).child(
        chip((id, all.len()), if own { now.to_owned() } else { "Another".into() }, own, cx).on_click(
            move |_, window, cx| {
                let ask = vec![Ask { text: kept.clone(), ..Ask::new("#ffcc00") }];
                form("A colour of your own", "As six letters and digits, like #ffcc00.", ask, "Use it", window, cx, {
                    move |texts, window, cx| {
                        let hex = format!("#{}", texts[0].trim_start_matches('#').to_lowercase());
                        match parse_hex(&hex) {
                            Some(_) => change(cx, |style| set(style, hex)),
                            None => say("That is not a colour. It looks like #ffcc00.", cx),
                        }
                        edit(window, cx);
                    }
                })
            },
        ),
    )
}

/// A colour to pick, framed so that it shows on any ground.
fn swatch(
    id: impl Into<ElementId>,
    name: &'static str,
    color: Hsla,
    on: bool,
    colors: &Palette,
    cx: &App,
) -> Stateful<Div> {
    let mark = if color.l > 0.5 { black() } else { white() };
    pressable(div().id(id), name, cx)
        .aria_selected(on)
        .size(px(36.))
        .flex_none()
        .p(px(3.))
        .active(|s| s.opacity(0.7))
        .child(
            div()
                .relative()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(framed(color, colors.muted, STEP))
                .when(on, |el| el.child(icon("check", 24., mark))),
        )
}

impl Look {
    fn fonts(&self, now: &str, cx: &mut Context<Self>) -> Div {
        let ours = FONTS.map(|(family, name)| (family.to_owned(), name.to_owned()));
        let mut all: Vec<_> =
            ours.into_iter().chain(self.added.iter().map(|family| (family.clone(), family.clone()))).collect();
        if !all.iter().any(|(family, _)| family == now) {
            all.push((now.to_owned(), now.to_owned()));
        }
        let chips = all.into_iter().enumerate().map(|(ix, (family, name))| {
            chip(("font", ix), name, family == now, cx)
                .when(!family.is_empty(), |el| el.font_family(family.clone()))
                .on_click(move |_, _, cx| change(cx, |style| style.font = family.clone()))
        });
        let chips: Vec<_> = chips.collect();
        let more = chip("more-fonts", "From this computer", false, cx).on_click(|event, window, cx| {
            let mut names = cx.text_system().all_font_names();
            // Those of the system's own insides start with a dot, or lie on their side with an @.
            names.retain(|name| !name.starts_with(['.', '@']));
            names.sort_by_key(|name| name.to_lowercase());
            names.dedup();
            menu("Fonts", event.position(), window, cx, move |cx| {
                let now = cx.global::<Style>().font.clone();
                let items = names.iter().map(|name| {
                    let (on, family) = (*name == now, name.clone());
                    Item::choice(name.clone(), on, move |window, cx| {
                        change(cx, |style| style.font = family.clone());
                        edit(window, cx);
                    })
                });
                items.collect()
            });
        });
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .children(chips)
            // Android tells apps of a handful, under other names than their own.
            .when(!cfg!(target_os = "android"), |el| el.child(more))
            .child(chip("font-file", "From a file", false, cx).on_click(cx.listener(|look, _, _, cx| look.bring(cx))))
    }

    /// Takes in a font from a file.
    fn bring(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use this font".into()),
        };
        let chosen = cx.prompt_for_paths(options);
        let core = Core::get(cx);
        cx.spawn(async move |look, cx| {
            let path = match chosen.await {
                Ok(Ok(Some(mut paths))) if !paths.is_empty() => paths.swap_remove(0),
                Ok(Err(error)) => return cx.update(|cx| say(error.to_string(), cx)),
                _ => return,
            };
            let own = core.clone();
            let found = blocking::unblock(move || subtitles::add(&own, &path)).await;
            cx.update(|cx| match found {
                Ok((family, bytes)) => {
                    if let Err(error) = cx.text_system().add_fonts(vec![bytes.into()]) {
                        log::error!("loading {family}: {error}");
                    }
                    change(cx, |style| style.font = family);
                    look.update(cx, |look, _| look.added = subtitles::added(&core)).ok();
                }
                Err(error) => say(error.to_string(), cx),
            });
        })
        .detach();
    }
}

impl Render for Look {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let style = cx.global::<Style>().clone();
        let narrow = compact(window);
        let amount = |title: &'static str, id: &'static str, said: String, at: f32, set: fn(&mut Style, f32)| {
            let named = div()
                .flex()
                .justify_between()
                .text_size(px(13.))
                .text_color(colors.muted)
                .child(title)
                .child(div().text_color(colors.text).child(said));
            div()
                .flex()
                .flex_col()
                .child(named)
                .child(slider(id, title, at, cx, move |at, _, cx| change(cx, |style| set(style, at))))
        };
        let (least, most) = SIZES;
        let size = amount(
            "Size",
            "subtitle-size",
            format!("{:.0} %", style.size * 100.),
            (style.size - least) / (most - least),
            |style, at| {
                let (least, most) = SIZES;
                // In steps of five percent.
                style.size = ((least + at * (most - least)) * 20.).round() / 20.;
            },
        );
        let height = amount(
            "Height",
            "subtitle-height",
            if style.height == 0 { "At the bottom".into() } else { format!("{} % up", style.height) },
            style.height as f32 / HIGHEST as f32,
            |style, at| style.height = (at * HIGHEST as f32).round() as u8,
        );
        let letters = div()
            .flex()
            .gap(px(8.))
            .child(
                chip("bold", "Bold", style.bold, cx).on_click(|_, _, cx| change(cx, |style| style.bold = !style.bold)),
            )
            .child(
                chip("italic", "Italic", style.italic, cx)
                    .on_click(|_, _, cx| change(cx, |style| style.italic = !style.italic)),
            );
        let pair = || div().flex().gap(px(if narrow { 20. } else { 32. })).when(narrow, |el| el.flex_col());
        let half = |el: Div| if narrow { el } else { el.flex_1().min_w_0() };
        let all = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(
                div().flex_1().min_w_0().child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("Change every subtitle")).child(
                    div().text_size(px(13.)).line_height(px(19.)).text_color(colors.muted).child(
                        "Many come with a look their makers gave them, for songs and signs. This replaces it with yours.",
                    ),
                ),
            )
            .child(
                switch("every-subtitle", "Change every subtitle", style.all, cx)
                    .on_click(|_, _, cx| change(cx, |style| style.all = !style.all)),
            );
        let body = div()
            .id("subtitle-look")
            .flex()
            .flex_col()
            .gap(px(20.))
            .p(px(20.))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(part("Font", cx).child(self.fonts(&style.font, cx)))
            .child(pair().child(half(size)).child(half(height)))
            .child(pair().child(half(part("Letters", cx).child(letters))).child(half(
                part("Colour", cx).child(swatches("color", &COLORS, &style.color, cx, |style, hex| style.color = hex)),
            )))
            .child(
                pair()
                    .child(half(part("Edge", cx).child(div().flex().child(segmented(
                        "edge",
                        &EDGES,
                        style.edge,
                        cx,
                        |edge, _, cx| change(cx, |style| style.edge = *edge),
                    )))))
                    .when(matches!(style.edge, Edge::Outline | Edge::Thick), |el| {
                        el.child(half(part("Colour of the edge", cx).child(swatches(
                            "edge-color",
                            &EDGE_COLORS,
                            &style.edge_color,
                            cx,
                            |style, hex| style.edge_color = hex,
                        ))))
                    }),
            )
            .child(part("Box behind them", cx).child(div().flex().child(segmented(
                "ground",
                &GROUNDS,
                style.ground,
                cx,
                |ground, _, cx| change(cx, |style| style.ground = *ground),
            ))))
            .child(all);
        let foot = div()
            .flex()
            .justify_end()
            .gap(px(10.))
            .px(px(20.))
            .pt(px(8.))
            .pb(px(20.) + if narrow { window.insets().effective().bottom } else { px(0.) })
            .child(
                button("usual", "Back to the usual", Some("rotate-ccw"), Tone::Quiet, cx)
                    .on_click(|_, _, cx| keep(Style::default(), cx)),
            )
            .child(
                button("done", "Done", Some("check"), Tone::Primary, cx)
                    .on_click(|_, window, cx| overlay::close(window, cx)),
            );
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .text_color(colors.text)
            .child(
                div()
                    .flex_none()
                    .relative()
                    .p(px(LARGE))
                    .child(block(colors.line, LARGE))
                    .child(sample(px(if narrow { 170. } else { 230. }), cx)),
            )
            .child(body)
            .child(foot)
    }
}
