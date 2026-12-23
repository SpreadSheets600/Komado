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
        let kinds = [(None, "All"), (Some(Kind::Manga), "Comics"), (Some(Kind::Anime), "Shows")];
        let about = match self.works.len() {
            0 => None,
            1 => Some("1 title".to_owned()),
            count => Some(format!("{count} titles")),
        };
        let cards: Vec<_> = works.iter().map(|work| work_card(work.key.clone(), work, width, window, cx)).collect();
        div()
            .id("library")
            .size_full()
            .overflow_y_scroll()
            .pl(left)
            .pr(right)
            .pb(safe_bottom(window))
            .child(page_title("Library", about, window, cx))
            .when(!self.works.is_empty(), |el| {
                el.child(div().flex().pt(px(18.)).child(segmented(
                    "kind",
                    &kinds,
                    self.kind,
                    cx,
                    cx.listener(|library, kind, _, cx| {
                        library.kind = *kind;
                        cx.notify();
                    }),
                )))
            })
            .map(|el| {
                if cards.is_empty() {
                    let text = "Add a series from its page to keep it here, with the episodes and chapters you are on.";
                    el.child(notice("bookmark", "Nothing saved yet", text, cx).pt(px(28.))).child(
                        div().flex().child(
                            button("find", "Find something", Some("search"), Tone::Quiet, cx)
                                .on_click(|_, window, cx| go(Route::Tab(Tab::Browse), window, cx)),
                        ),
                    )
                } else {
                    el.child(div().flex().flex_wrap().gap_x(gap).gap_y(px(26.)).pt(px(22.)).children(cards))
                }
            })
    }
}
