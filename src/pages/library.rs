use crate::app::{Route, Tab, go};
use crate::core::Core;
use crate::model::{Kind, Work};
use crate::pages::home::work_card;
use crate::ui::*;
use gpui::{prelude::*, *};

pub struct Library {
    works: Vec<Work>,
    kind: Option<Kind>,
}

impl Library {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut library = Self { works: Vec::new(), kind: None };
        library.refresh(cx);
        library
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.works = Core::get(cx).store.library().unwrap_or_default();
        cx.notify();
    }
}

impl Render for Library {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (left, right) = gutters(window);
        let (_, width, gap) = columns(window);
        let works: Vec<Work> =
            self.works.iter().filter(|work| self.kind.is_none_or(|kind| work.kind == kind)).cloned().collect();
        let filters = [("All", None), ("Anime", Some(Kind::Anime)), ("Manga", Some(Kind::Manga))];
        let cards: Vec<_> = works.iter().map(|work| work_card(work.key.clone(), work, width, window, cx)).collect();
        div()
            .id("library")
            .size_full()
            .overflow_y_scroll()
            .pl(left)
            .pr(right)
            .pt(safe_top(window) + px(44.))
            .pb(safe_bottom(window))
            .child(page_title("Library", window, cx))
            .when(!self.works.is_empty(), |el| {
                el.child(div().flex().gap(px(8.)).pt(px(20.)).children(filters.map(|(label, kind)| {
                    chip(label, label, self.kind == kind, cx).on_click(cx.listener(move |library, _, _, cx| {
                        library.kind = kind;
                        cx.notify();
                    }))
                })))
            })
            .map(|el| {
                if cards.is_empty() {
                    let text = "Add a series from its page to keep it here, with the episodes and chapters you are on.";
                    el.child(notice("bookmark", "Nothing saved yet", text, cx).pt(px(36.))).child(
                        div().flex().child(
                            button("find", "Find something", Some("search"), Tone::Quiet, cx)
                                .on_click(|_, window, cx| go(Route::Tab(Tab::Browse), window, cx)),
                        ),
                    )
                } else {
                    el.child(div().flex().flex_wrap().gap_x(gap).gap_y(px(26.)).pt(px(26.)).children(cards))
                }
            })
    }
}
