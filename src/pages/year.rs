use crate::app::{Route, go};
use crate::core::Core;
use crate::library::model::Work;
use crate::library::year::{self, COVERS, MONTHS, Year};
use crate::look::art::{self, ArtKey, Fit};
use crate::look::overlay::say;
use crate::look::theme::{DISPLAY, palette};
use crate::look::ui::*;
use anyhow::Result;
use gpui::{prelude::*, *};

const GAP: f32 = 2.;

pub fn figures(year: &Year, window: &Window, cx: &App) -> Div {
    let colors = palette(cx);
    let high = px(if compact(window) { 56. } else { 72. });
    div().flex().flex_wrap().gap_x(px(36.)).gap_y(px(12.)).children(year.figures().into_iter().map(|(count, what)| {
        div()
            .child(div().font_family(DISPLAY).text_size(high).line_height(relative(0.9)).child(count))
            .child(div().text_size(px(14.)).text_color(colors.muted).child(what))
    }))
}

pub fn days(year: &Year, window: &Window, cx: &App) -> Div {
    let (left, right) = column(window);
    let room = f32::from(page_width(window) - left - right);
    let halves: &[(usize, usize)] = if compact(window) { &[(0, 6), (6, 12)] } else { &[(0, 12)] };
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .children(halves.iter().map(|(from, until)| months(year, *from, *until, room, cx)))
}

fn months(year: &Year, from: usize, until: usize, room: f32, cx: &App) -> Div {
    let colors = palette(cx);
    let first = year.starts(from);
    let last = if until == 12 { year.days.len() } else { year.starts(until) };
    let offset = (year.weekday + first) % 7;
    let weeks = (offset + last - first).div_ceil(7);
    let cell = ((room + GAP) / weeks as f32).floor().min(16.);
    let counts = year.days[first..last].to_vec();
    let named = (from..until).map(|month| {
        let week = (offset + year.starts(month) - first).div_ceil(7);
        let name = div().absolute().left(px(week as f32 * cell)).child(&MONTHS[month][..3]);
        name.text_size(px(12.)).line_height(px(16.)).text_color(colors.muted)
    });
    let squares = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            for (day, count) in counts.iter().enumerate() {
                let place = offset + day;
                let at = point(px((place / 7) as f32 * cell), px((place % 7) as f32 * cell));
                let square = Bounds::new(bounds.origin + at, size(px(cell - GAP), px(cell - GAP)));
                let color = colors.raised.blend(colors.accent.opacity(year::shade(*count)));
                window.paint_quad(fill(square, color));
            }
        },
    );
    div()
        .child(squares.block().w(px(weeks as f32 * cell)).h(px(7. * cell)))
        .child(div().relative().h(px(16.)).mt(px(4.)).children(named))
}

pub fn titles(year: &Year, window: &mut Window, cx: &mut App) -> Div {
    let (left, right) = column(window);
    let (across, gap) = if compact(window) { (3, px(12.)) } else { (6, px(16.)) };
    let width = (page_width(window) - left - right - gap * (across - 1) as f32) / across as f32;
    let cards = year.titles.iter().take(6).enumerate().map(|(ix, (work, count))| {
        let target = work.clone();
        card(("title", ix), work, Some(year::things(work.kind, *count)), None, width, window, cx)
            .on_click(move |_, window, cx| go(Route::Title { work: target.clone(), resume: false }, window, cx))
    });
    let cards: Vec<_> = cards.collect();
    div().flex().flex_wrap().gap_x(gap).gap_y(px(20.)).children(cards)
}

pub fn save(year: &Year, cx: &mut App) {
    let (core, colors, renderer) = (Core::get(cx), palette(cx), cx.svg_renderer());
    let kept = |work: &Work| {
        [Fit::Cover, Fit::Thumb].iter().filter_map(|fit| Some(art::file(&core, &ArtKey::cover(work, *fit)?))).collect()
    };
    let covers: Vec<Vec<_>> = year.titles.iter().take(COVERS).map(|(work, _)| kept(work)).collect();
    let year = year.clone();
    cx.spawn(async move |cx| {
        let saved = blocking::unblock(move || -> Result<String> {
            let picture = year::picture(&year, &covers, &colors, &renderer)?;
            let name = format!("Komado {}.png", year.number);
            #[cfg(target_os = "android")]
            {
                let path = core.art.with_file_name("year.png");
                std::fs::write(&path, picture)?;
                crate::system::android::save_picture(&path, &name)?;
                Ok("Saved to your pictures.".into())
            }
            #[cfg(not(target_os = "android"))]
            {
                let folder = crate::pages::pictures()?;
                std::fs::write(folder.join(name), picture)?;
                Ok(format!("Saved to {}.", folder.display()))
            }
        })
        .await;
        let text = saved.unwrap_or_else(|error| format!("The picture was not saved. {error}"));
        cx.update(|cx| say(text, cx));
    })
    .detach();
}
