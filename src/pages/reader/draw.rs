use super::*;

impl Reader {
    fn page(&mut self, key: ArtKey, ix: usize, width: Pixels, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let blank = div().w(width).h(width / USUAL_RATIO).flex().items_center().justify_center().bg(colors.surface);
        match art::art(&key, window, cx) {
            Some(Ok(art)) => stack(&art, width, self.look.grey),
            Some(Err(error)) => blank.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .p(px(20.))
                    .child(div().text_color(colors.muted).child(format!("Page {} did not load. {error}", ix + 1)))
                    .child(button(("page-again", ix), "Try again", Some("refresh-cw"), Tone::Quiet, cx).on_click(
                        cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            art::retry(&key, cx);
                            cx.notify();
                        }),
                    )),
            ),
            None => blank.child(loading(("page-loading", ix), cx)),
        }
    }

    fn decide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let near: Vec<ArtKey> = self.pages.iter().skip(self.at).take(LOOKED_AT).cloned().collect();
        let tall = near.iter().any(|key| {
            let art = art::art(key, window, cx).and_then(Result::ok);
            art.is_some_and(|art| art.height as f32 > art.width as f32 * STRIP_RATIO)
        });
        if tall {
            self.undecided = false;
            self.layout = Layout::Strip;
            self.ahead = None;
            self.turn_to(self.at, cx);
            window.request_animation_frame();
        }
    }

    pub(super) fn strip_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let room = window.viewport_size().width;
        let at = self.parts.iter().rposition(|part| part.base <= row).unwrap_or(0);
        let part = &self.parts[at];
        let (chapter, ix) = (part.ix, row - part.base);
        if let Some(key) = part.pages.get(ix).cloned() {
            let width = match self.look.width {
                0 => room.min(px(860.)),
                percent => room * (percent as f32 / 100.),
            };
            let width = width * self.zoom;
            let over = (width - room).max(px(0.));
            self.pan.x = self.pan.x.clamp(px(0.), over);
            let left = if over > px(0.) { -self.pan.x } else { (room - width) / 2. };
            self.drawn = Bounds::new(point(left, px(0.)), size(width, px(0.)));
            let page = self.page(key, ix, width, window, cx).flex_none();
            return div()
                .w_full()
                .overflow_hidden()
                .flex()
                .pl(left.max(px(0.)))
                .when(ix > 0, |el| el.pt(px(self.look.gap as f32)))
                .child(page.ml(left.min(px(0.))))
                .into_any_element();
        }
        let last = at + 1 == self.parts.len();
        div()
            .w_full()
            .h(window.viewport_size().height * CROSSING)
            .child(self.crossing(chapter, last, cx))
            .into_any_element()
    }

    fn crossing(&self, chapter: usize, asks: bool, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let next = neighbour(&self.entries, chapter, true);
        let quiet = |text: String| div().text_size(px(14.)).text_color(colors.muted).child(text);
        let label = |ix: usize| self.entries[ix].label(self.work.kind);
        let title = next.map_or("That was the last chapter".into(), |next| format!("{} starts", label(next)));
        let act = if next.is_some() { "Read on" } else { "Back to the series" };
        let text = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .child(quiet(format!("End of {}", label(chapter).to_lowercase())))
            .child(heading(title, cx))
            .children(next.and_then(|next| gap(&self.entries, chapter, next)).map(quiet));
        div().size_full().p(px(20.)).flex().items_center().justify_center().child(
            panel(cx).px(px(30.)).py(px(24.)).flex().flex_col().items_center().gap(px(20.)).child(text).when(
                asks,
                |el| {
                    el.child(button("next", act, None, Tone::Primary, cx).on_click(cx.listener(
                        |reader, _, window, cx| {
                            cx.stop_propagation();
                            reader.open_beside(true, window, cx);
                        },
                    )))
                },
            ),
        )
    }

    pub(super) fn paged(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.undecided {
            self.decide(window, cx);
        }
        if self.between {
            self.drawn = Bounds::default();
            let page = self.crossing(self.ix, true, cx);
            return self.turning(page);
        }
        let room = window.viewport_size();
        let mut shown: Vec<usize> = self.together(self.at).collect();
        let mut shapes = Vec::new();
        let mut own = None;
        for ix in &shown {
            shapes.push(match art::art(&self.pages[*ix], window, cx) {
                Some(Ok(art)) => {
                    if art.width > art.height && self.wide.insert(*ix) && self.layout == Layout::Spread {
                        window.request_animation_frame();
                    }
                    own.get_or_insert(px(art.height as f32 / window.scale_factor()));
                    art.width as f32 / art.height as f32
                }
                _ => USUAL_RATIO,
            });
        }
        if self.right_to_left {
            shown.reverse();
            shapes.reverse();
        }
        let split = self.splits(self.at);
        let shape = shapes.iter().sum::<f32>() / if split { 2. } else { 1. };
        let whole = room.height.min(room.width / shape);
        let height = match self.look.size {
            Size::Screen => whole,
            Size::Width => room.width / shape,
            Size::Height => room.height,
            Size::Own => own.unwrap_or(whole),
        } * self.zoom;
        let width = height * shape;
        let place = |room: Pixels, size: Pixels, pan: &mut Pixels| {
            *pan = (*pan).clamp(px(0.), (size - room).max(px(0.)));
            if size > room { -*pan } else { (room - size) / 2. }
        };
        let left = place(room.width, width, &mut self.pan.x);
        let top = place(room.height, height, &mut self.pan.y);
        self.drawn = Bounds::new(point(left, top), size(width, height));
        let pages: Vec<_> = shown
            .iter()
            .zip(&shapes)
            .map(|(ix, shape)| {
                let key = self.pages[*ix].clone();
                self.page(key, *ix, height * *shape, window, cx).flex_none().h(height)
            })
            .collect();
        let away = if split && self.second != self.right_to_left { -width } else { px(0.) };
        let page = div().size_full().overflow_hidden().child(
            div()
                .absolute()
                .left(left)
                .top(top)
                .w(width)
                .h(height)
                .overflow_hidden()
                .child(div().absolute().left(away).top_0().flex().children(pages)),
        );
        self.turning(page)
    }

    fn turning(&self, page: Div) -> AnyElement {
        let from = self.from;
        page.relative()
            .with_animation(
                ("turn", self.turns),
                Animation::new(Duration::from_millis(if self.turns == 0 { 1 } else { 220 }))
                    .with_easing(ease_out_quint()),
                move |el, t| el.left(px(from * 70. * (1. - t))).opacity(0.3 + 0.7 * t),
            )
            .into_any_element()
    }
}

fn stack(art: &Art, width: Pixels, grey: bool) -> Div {
    let scale = width / px(art.width as f32);
    div().flex().flex_col().w(width).h(px(art.height as f32 * scale)).children(art.slices.iter().map(|slice| {
        img(slice.clone())
            .w(width)
            .h(px(slice.size(0).height.0 as f32 * scale))
            .object_fit(ObjectFit::Fill)
            .grayscale(grey)
    }))
}
