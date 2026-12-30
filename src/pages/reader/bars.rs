use super::*;

pub fn chapters_menu(
    work: &Work,
    entries: &Arc<Vec<Entry>>,
    now: usize,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let order = story_order(entries);
    let here = order.iter().position(|ix| *ix == now).unwrap_or(0);
    let near: Vec<usize> = order.into_iter().skip(here.saturating_sub(4)).take(60).collect();
    let (work, entries) = (work.clone(), entries.clone());
    menu("Chapters", at, window, cx, move |_| {
        let item = |ix: &usize| {
            let entry = &entries[*ix];
            let label = if entry.name.is_empty() { entry.label(work.kind) } else { entry.name.clone() };
            let route = Route::Entry { work: work.clone(), entries: entries.clone(), ix: *ix, page: None };
            Item::choice(label, *ix == now, move |window, cx| swap(route.clone(), window, cx))
        };
        near.iter().map(item).collect()
    });
}

pub fn bookmarks_menu(
    work: &Work,
    entries: &Arc<Vec<Entry>>,
    at: Point<Pixels>,
    show: fn(Route, &Window, &mut App),
    window: &Window,
    cx: &mut App,
) {
    let marks = Core::get(cx).store.bookmarks(&work.key).unwrap_or_default();
    let (work, entries) = (work.clone(), entries.clone());
    menu("Bookmarks", at, window, cx, move |_| {
        let item = |mark: &Bookmark| {
            let ix = entries.iter().position(|entry| entry.key() == mark.entry)?;
            let place = format!("{}, page {}", mark.label, mark.page + 1);
            let label = if mark.note.is_empty() { place } else { format!("{place}: {}", mark.note) };
            let route = Route::Entry { work: work.clone(), entries: entries.clone(), ix, page: Some(mark.page) };
            Some(Item::new(label, "bookmark", move |window, cx| show(route.clone(), window, cx)))
        };
        marks.iter().filter_map(item).collect()
    });
}

fn shade(angle: f32, cx: &App) -> Background {
    let bg = palette(cx).bg;
    linear_gradient(angle, linear_color_stop(bg.opacity(0.98), 0.72), linear_color_stop(bg.opacity(0.), 1.))
}

fn bar_side(window: &Window) -> Pixels {
    if compact(window) { px(10.) } else { px(28.) }
}

pub fn top_bar(work: &Work, entry: &Entry, window: &Window, cx: &App) -> Div {
    let names = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .px(px(6.))
        .child(div().text_size(px(16.)).font_weight(FontWeight::BOLD).truncate().child(work.title.clone()))
        .child(div().text_size(px(13.)).truncate().text_color(palette(cx).muted).child(entry.label(work.kind)));
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .occlude()
        .pt(safe_top(window) + px(if has_titlebar(window) { 2. } else { 12. }))
        .pb(px(30.))
        .px(bar_side(window))
        .bg(shade(180., cx))
        .flex()
        .items_center()
        .gap(px(4.))
        .child(icon_button("back", "arrow-left", "Back", cx).on_click(|_, window, cx| back(window, cx)))
        .child(names)
}

pub fn bottom_bar(row: Div, window: &Window, cx: &App) -> Div {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .occlude()
        .pt(px(32.))
        .pb(window.insets().safe_area.bottom + px(14.))
        .px(bar_side(window))
        .bg(shade(0., cx))
        .flex()
        .justify_center()
        .child(row.flex().items_center().gap(px(4.)).w_full().max_w(px(900.)))
}

pub fn chapter_end(work: &Work, entries: &[Entry], ix: usize, cx: &App) -> Stateful<Div> {
    let label = match neighbour(entries, ix, true) {
        Some(next) => format!("Next: {}", entries[next].label(work.kind).to_lowercase()),
        None => "Back to the series".into(),
    };
    button("next", label, None, Tone::Primary, cx)
}
