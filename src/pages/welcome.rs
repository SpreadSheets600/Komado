use crate::app::{Route, Tab, go};
use crate::art::{ArtKey, Fit};
use crate::core::Core;
use crate::pages::{
    home::Home,
    keeping::bring_in,
    settings::{language, look},
};
use crate::theme::{DISPLAY, palette};
use crate::ui::*;
use gpui::{prelude::*, *};

/// Nothing was added, and this was not left before.
pub fn is_new(core: &Core) -> bool {
    core.store.setting("welcomed").is_none()
        && core.store.extensions().is_ok_and(|extensions| extensions.is_empty())
        && core.store.library().is_ok_and(|library| library.is_empty())
}

/// The first screen of someone new: how the app looks, and where its titles come from.
pub struct Welcome {
    home: Entity<Home>,
    _loaded: Subscription,
}

impl Welcome {
    pub fn new(home: Entity<Home>, cx: &mut Context<Self>) -> Self {
        Self { _loaded: cx.observe(&home, |_, _, cx| cx.notify()), home }
    }

    /// Columns of covers, each a little further down than the one before.
    fn wall(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let covers = self.home.read(cx).covers();
        let view = window.viewport_size();
        let narrow = compact(window);
        let width = if narrow { px(112.) } else { px(168.) };
        let gap = px(14.);
        let rows = (view.height / (width * 1.5 + gap)).ceil() as usize + 1;
        let columns = if narrow { (view.width / width).ceil() as usize } else { 4 };
        let surface = palette(cx).surface;
        let columns = (0..columns).map(|column| {
            let covers = covers.iter().skip(column * rows).take(rows);
            let covers: Vec<_> = covers
                .map(|work| {
                    let key = ArtKey::cover(work, Fit::Thumb);
                    div().w(width).h(width * 1.5).child(picture(key.as_ref(), RADIUS, surface, window, cx))
                })
                .collect();
            let above = width * [-0.9, -0.25, -0.6, -0.1][column % 4];
            div().flex().flex_col().flex_none().gap(gap).mt(above).children(covers)
        });
        let columns: Vec<_> = columns.collect();
        div().absolute().top_0().right_0().bottom_0().overflow_hidden().flex().gap(gap).children(columns)
    }
}

/// Leaves for good.
fn leave(tab: Tab, window: &Window, cx: &mut App) {
    if let Err(error) = Core::get(cx).store.set_setting("welcomed", "1") {
        log::error!("leaving the first screen: {error}");
    }
    go(Route::Tab(tab), window, cx);
}

impl Render for Welcome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let narrow = compact(window);
        let wall = self.wall(window, cx);
        let safe = window.insets().effective();
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(px(10.))
            .pt(px(6.))
            .child(
                button("extensions", "Add extensions", Some("puzzle"), Tone::Primary, cx)
                    .on_click(|_, window, cx| leave(Tab::Extensions, window, cx)),
            )
            .child(button("backup", "Bring in a backup", Some("folder-open"), Tone::Quiet, cx).on_click(
                |_, window, cx| {
                    leave(Tab::Library, window, cx);
                    bring_in(cx);
                },
            ))
            .child(
                button("look-around", "Look around first", None, Tone::Quiet, cx)
                    .on_click(|_, window, cx| leave(Tab::Home, window, cx)),
            );
        let about = "Titles and artwork are here already. What you watch and read comes from extensions, which you add from repositories other people keep: those for Mihon, Aniyomi, Mangayomi and LNReader all work.";
        div()
            .relative()
            .size_full()
            .child(wall.opacity(if narrow { 0.5 } else { 0.9 }))
            .when(narrow, |el| el.child(scrim(0., colors.bg, 1.)).child(scrim(0., colors.bg, 1.).top(relative(0.12))))
            .when(!narrow, |el| {
                // Past the text, where the covers start.
                el.child(scrim(90., colors.bg, 1.).left(relative(0.4)).right(relative(0.1)))
                    .child(div().absolute().top_0().left_0().bottom_0().w(relative(0.4)).bg(colors.bg))
            })
            .child(
                div().id("welcome").relative().size_full().overflow_y_scroll().child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .w_full()
                        .max_w(px(620.))
                        .px(px(if narrow { 18. } else { 48. }))
                        .pt(safe.top + px(if narrow { 120. } else { 56. }))
                        .pb(safe.bottom + px(32.))
                        .child(icon("komado", 44., colors.accent))
                        .child(
                            div()
                                .font_family(DISPLAY)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(if narrow { 34. } else { 46. }))
                                .line_height(relative(1.08))
                                .child("Shows, comics and novels in one place"),
                        )
                        .child(
                            div()
                                .pb(px(8.))
                                .text_size(px(16.))
                                .line_height(px(25.))
                                .text_color(colors.text.opacity(0.75))
                                .child(about),
                        )
                        .child(look(cx))
                        .child(language(cx))
                        .child(actions),
                ),
            )
    }
}
