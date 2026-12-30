use crate::library::model::{Kind, Progress, Work};
use crate::lists::anilist::civil;
use crate::look::pixel::chance;
use crate::look::theme::{DISPLAY, Palette, SANS};
use anyhow::{Context as _, Result};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use gpui::{DevicePixels, Hsla, Rgba, SvgRenderer, SvgSize, SvgTextFont, size};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Cursor;
use std::path::{Path, PathBuf};

const DAY: i64 = 86_400;
const STARTS: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WIDE: i32 = 1080;
const HIGH: i32 = 1350;
const COVER: (u32, u32) = (213, 304);
pub const COVERS: usize = 4;

#[derive(Clone, Default)]
pub struct Year {
    pub number: i64,
    pub watched: f64,
    pub episodes: usize,
    pub chapters: usize,
    pub novels: usize,
    pub days: Vec<usize>,
    pub weekday: usize,
    pub titles: Vec<(Work, usize)>,
}

impl Year {
    fn new(number: i64, first: i64) -> Self {
        let days = if leaps(number) { 366 } else { 365 };
        Self { number, days: vec![0; days], weekday: (first + 3).rem_euclid(7) as usize, ..Self::default() }
    }

    pub fn starts(&self, month: usize) -> usize {
        starts(self.number, month) as usize
    }

    pub fn date(&self, day: usize) -> String {
        let month = (0..12).rev().find(|month| self.starts(*month) <= day).unwrap_or(0);
        format!("{} {}", day - self.starts(month) + 1, MONTHS[month])
    }

    pub fn busiest(&self) -> Option<(usize, usize)> {
        let most = self.days.iter().copied().max().filter(|most| *most > 0)?;
        Some((self.days.iter().position(|count| *count == most)?, most))
    }

    pub fn longest_run(&self) -> Option<(usize, usize)> {
        let mut best = (0, 0);
        let mut from = 0;
        for (day, count) in self.days.iter().enumerate() {
            if *count == 0 {
                from = day + 1;
            } else if day + 1 - from > best.1 {
                best = (from, day + 1 - from);
            }
        }
        (best.1 > 0).then_some(best)
    }

    pub fn figures(&self) -> Vec<(String, &'static str)> {
        let hours = (self.watched / 3600.).round() as usize;
        let minutes = (self.watched / 60.).round() as usize;
        let watched = if hours > 0 { (hours, "hour", "hours") } else { (minutes, "minute", "minutes") };
        [
            watched,
            (self.episodes, "episode", "episodes"),
            (self.chapters, "manga chapter", "manga chapters"),
            (self.novels, "novel chapter", "novel chapters"),
        ]
        .into_iter()
        .filter(|(count, ..)| *count > 0)
        .map(|(count, one, many)| (grouped(count), if count == 1 { one } else { many }))
        .collect()
    }

    pub fn sentences(&self) -> Vec<String> {
        let busiest = self.busiest().map(|(day, count)| {
            let things = if count == 1 { "episode or chapter" } else { "episodes and chapters" };
            format!("Busiest day: {}, with {count} {things}", self.date(day))
        });
        let run = self.longest_run().filter(|(_, days)| *days > 1).map(|(from, days)| {
            format!("Longest run: {days} days, from {} to {}", self.date(from), self.date(from + days - 1))
        });
        busiest.into_iter().chain(run).collect()
    }
}

fn leaps(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn starts(year: i64, month: usize) -> i64 {
    STARTS[month] + i64::from(month > 1 && leaps(year))
}

pub fn shade(count: usize) -> f32 {
    match count {
        0 => 0.,
        1 => 0.35,
        2..=3 => 0.55,
        4..=7 => 0.78,
        _ => 1.,
    }
}

fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn things(kind: Kind, count: usize) -> String {
    let one = if kind == Kind::Anime { "episode" } else { "chapter" };
    format!("{} {one}{}", grouped(count), if count == 1 { "" } else { "s" })
}

pub fn years(history: Vec<(Work, Progress, i64)>, offset: i64) -> Vec<Year> {
    let mut years: Vec<Year> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    for (work, progress, at) in history {
        let at = at + offset;
        let (number, month, date) = civil(at);
        let day = starts(number, month as usize - 1) + date - 1;
        if years.last().is_none_or(|year| year.number != number) {
            years.push(Year::new(number, at.div_euclid(DAY) - day));
            places.clear();
        }
        let year = years.last_mut().expect("one was just added");
        year.days[day as usize] += 1;
        if work.kind == Kind::Anime {
            year.watched += if progress.done { progress.total } else { progress.position };
        }
        if !progress.done {
            continue;
        }
        match work.kind {
            Kind::Anime => year.episodes += 1,
            Kind::Manga => year.chapters += 1,
            Kind::Novel => year.novels += 1,
        }
        let place = *places.entry(work.key.clone()).or_insert(year.titles.len());
        if place == year.titles.len() {
            year.titles.push((work, 0));
        }
        year.titles[place].1 += 1;
    }
    for year in &mut years {
        year.titles.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    }
    years
}

fn hex(color: Hsla) -> String {
    let Rgba { r, g, b, .. } = color.into();
    let [r, g, b] = [r, g, b].map(|part| (part * 255.).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn embedded(path: &Path) -> Result<String> {
    let picture = image::ImageReader::open(path)?.with_guessed_format()?.decode()?;
    let picture = picture.resize_to_fill(COVER.0 * 2, COVER.1 * 2, image::imageops::FilterType::Triangle).to_rgb8();
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, image::ImageFormat::Jpeg)?;
    Ok(BASE64_STANDARD.encode(bytes.into_inner()))
}

fn shortened(text: &str, most: f32, font: &SvgTextFont, renderer: &SvgRenderer) -> Result<String> {
    if renderer.measure_text_width(text, font)? <= most {
        return Ok(text.to_owned());
    }
    let mut kept: Vec<char> = text.chars().take(40).collect();
    loop {
        kept.pop();
        let short = format!("{}…", kept.iter().collect::<String>().trim_end());
        if kept.is_empty() || renderer.measure_text_width(&short, font)? <= most {
            return Ok(short);
        }
    }
}

pub fn picture(year: &Year, covers: &[Vec<PathBuf>], colors: &Palette, renderer: &SvgRenderer) -> Result<Vec<u8>> {
    let (text, muted, accent) = (hex(colors.text), hex(colors.muted), hex(colors.accent));
    let (bg, raised) = (hex(colors.bg), hex(colors.raised));
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDE}" height="{HIGH}" viewBox="0 0 {WIDE} {HIGH}"><rect width="{WIDE}" height="{HIGH}" fill="{bg}"/>"#
    );
    let mut write = |x: f32, y: f32, high: f32, family: &str, color: &str, words: &str| {
        let words = plain(words);
        write!(
            svg,
            r#"<text x="{x}" y="{y}" font-family="'{family}'" font-size="{high}" font-weight="600" fill="{color}">{words}</text>"#
        )
    };
    write(72., 128., 60., DISPLAY, &text, "My year in Komado")?;
    write(64., 356., 320., DISPLAY, &accent, &year.number.to_string())?;
    for (ix, (count, what)) in year.figures().iter().enumerate() {
        let x = 72. + ix as f32 * 236.;
        write(x, 470., 100., DISPLAY, &text, count)?;
        write(x, 508., 27., SANS, &muted, what)?;
    }
    for (month, name) in MONTHS.iter().enumerate() {
        let week = (year.weekday + year.starts(month)).div_ceil(7);
        write(72. + week as f32 * 17.4, 712., 22., SANS, &muted, &name[..3])?;
    }
    for (ix, sentence) in year.sentences().iter().enumerate() {
        write(72., 772. + ix as f32 * 42., 29., SANS, &text, sentence)?;
    }
    let font = SvgTextFont { family: SANS, size: 25., weight: "600", style: "normal" };
    let titles = || year.titles.iter().take(COVERS).enumerate().map(|(ix, title)| (72. + ix as f32 * 241., title));
    for (x, (work, count)) in titles() {
        write(x, 1206., 25., SANS, &text, &shortened(&work.title, COVER.0 as f32, &font, renderer)?)?;
        write(x, 1238., 23., SANS, &muted, &things(work.kind, *count))?;
    }
    for (day, count) in year.days.iter().enumerate() {
        let place = year.weekday + day;
        let (x, y) = (72. + (place / 7) as f32 * 17.4, 560. + (place % 7) as f32 * 17.4);
        let color = hex(colors.raised.blend(colors.accent.opacity(shade(*count))));
        write!(svg, r#"<rect x="{x}" y="{y}" width="14" height="14" fill="{color}"/>"#)?;
    }
    let (wide, high) = COVER;
    for ((x, _), cover) in titles().zip(covers) {
        let y = 866;
        write!(svg, r#"<rect x="{x}" y="{y}" width="{wide}" height="{high}" fill="{raised}"/>"#)?;
        if let Some(cover) = cover.iter().find_map(|path| embedded(path).ok()) {
            write!(
                svg,
                r#"<image x="{x}" y="{y}" width="{wide}" height="{high}" href="data:image/jpeg;base64,{cover}"/>"#
            )?;
        }
    }
    for row in 0..5 {
        for column in 0..60 {
            if chance(column, row) * 6. < row as f32 + 0.5 {
                let color = hex(colors.bg.blend(colors.accent.opacity(0.2 + row as f32 * 0.15)));
                let (x, y) = (column * 18, HIGH as usize - 90 + row * 18);
                write!(svg, r#"<rect x="{x}" y="{y}" width="18" height="18" fill="{color}"/>"#)?;
            }
        }
    }
    svg.push_str("</svg>");
    let drawn = renderer.parse_svg(svg.as_bytes())?;
    let drawn = renderer.render_parsed(&drawn, SvgSize::ExactSize(size(DevicePixels(WIDE), DevicePixels(HIGH))))?;
    let mut pixels = drawn.as_bytes(0).context("nothing was drawn")?.to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let pixels =
        image::RgbaImage::from_raw(WIDE as u32, HIGH as u32, pixels).context("the picture has another size")?;
    let mut bytes = Cursor::new(Vec::new());
    pixels.write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

#[cfg(test)]
mod tests {
    use super::years;
    use crate::library::model::{Progress, Work};

    #[test]
    fn the_last_day_of_a_leap_year_is_counted_where_it_belongs() {
        let work = Work::unknown("al:1".into(), 1);
        let watched = |done| Progress { position: 600., total: 1200., done, ..Progress::default() };
        let new_year = 1_735_689_600;
        let history = [(true, new_year), (true, new_year - 1), (false, new_year - 86_400), (true, new_year - 86_401)];
        let history = history.map(|(done, at)| (work.clone(), watched(done), at)).to_vec();
        let years = years(history, 0);
        assert_eq!([years[0].number, years[1].number], [2025, 2024]);
        assert_eq!((years[0].days[0], years[0].days.len(), years[0].weekday), (1, 365, 2));
        assert_eq!((years[1].days[365], years[1].days.len(), years[1].weekday), (2, 366, 0));
        assert_eq!(years[1].longest_run(), Some((364, 2)));
        assert_eq!((years[1].episodes, years[1].watched), (2, 3000.));
        assert_eq!(years[1].date(365), "31 December");
        assert_eq!(years[1].date(59), "29 February");
    }
}
