use super::*;

impl Novel {
    pub(super) fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (_, ink) = self.look.paper.colors(&palette(cx));
        let size = self.look.size as f32;
        let column = div().w_full().max_w(px(self.look.width as f32));
        let content = match ix {
            0 => self.name(column, cx),
            ix if ix <= self.blocks.len() => {
                let found = self.found == Some(ix - 1);
                let side = || div().absolute().left(px(-14.)).top_0().bottom(px(size)).w(px(4.)).bg(palette(cx).accent);
                let side = found.then(side);
                self.block(ix - 1, column, window, cx).relative().children(side)
            }
            _ => {
                let end = chapter_end(&self.work, &self.entries, self.ix, cx).on_click(cx.listener(
                    |novel, _, window, cx| {
                        cx.stop_propagation();
                        novel.open_beside(true, window, cx);
                    },
                ));
                column.flex().justify_center().pt(px(70.)).pb(safe_bottom(window)).child(end)
            }
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(if compact(window) { 22. } else { 40. }))
            .font_family(if self.look.sans { SANS } else { READING })
            .text_size(px(size))
            .line_height(px(size * self.look.leading as f32 / 100.))
            .text_color(ink)
            .child(content)
            .into_any_element()
    }

    fn name(&self, column: Div, cx: &App) -> Div {
        let (_, ink) = self.look.paper.colors(&palette(cx));
        let entry = self.entry();
        let size = self.look.size as f32 * 1.75;
        let name = if entry.name.is_empty() { entry.label(self.work.kind) } else { entry.name.clone() };
        column
            .flex()
            .flex_col()
            .gap(px(10.))
            .pt(px(116.))
            .pb(px(self.look.size as f32 * 1.6))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(ink.opacity(0.6))
                    .child(self.work.title.clone()),
            )
            .child(div().text_size(px(size)).line_height(px(size * 1.25)).font_weight(FontWeight::BOLD).child(name))
            .child(div().mt(px(12.)).w(px(44.)).h(px(4.)).bg(ink.opacity(0.35)))
    }

    fn block(&self, ix: usize, column: Div, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (_, ink) = self.look.paper.colors(&palette(cx));
        let size = self.look.size as f32;
        let block = &self.blocks[ix];
        let column = column.pb(px(size));
        match block.kind {
            BlockKind::Text => column.child(self.words(ix, cx)),
            BlockKind::Heading => {
                let large = size * 1.3;
                column
                    .pt(px(size))
                    .text_size(px(large))
                    .line_height(px(large * 1.35))
                    .font_weight(FontWeight::BOLD)
                    .child(self.words(ix, cx))
            }
            BlockKind::Quote => {
                let bar = div().flex_none().w(px(4.)).bg(ink.opacity(0.3));
                let text = div().flex_1().min_w_0().text_color(ink.opacity(0.8)).child(self.words(ix, cx));
                column.flex().gap(px(16.)).child(bar).child(text)
            }
            BlockKind::Break => {
                let square = || div().size(px(6.)).bg(ink.opacity(0.5));
                column.flex().justify_center().gap(px(14.)).py(px(size)).children([square(), square(), square()])
            }
            BlockKind::Image => {
                let Some(key) = self.picture(block) else { return column };
                match art::art(&key, window, cx) {
                    Some(Ok(art)) => {
                        let shape = art.height as f32 / art.width as f32;
                        let room = window.viewport_size().width.min(px(self.look.width as f32)) - px(44.);
                        let width = room.min(px(art.width as f32));
                        column.flex().justify_center().child(div().w(width).h(width * shape).child(picture(
                            Some(&key),
                            RADIUS,
                            ink.opacity(0.08),
                            window,
                            cx,
                        )))
                    }
                    Some(Err(_)) => {
                        column.text_size(px(14.)).text_color(ink.opacity(0.6)).child("A picture did not load.")
                    }
                    None => column.child(div().w_full().h(px(280.)).rounded(RADIUS).bg(ink.opacity(0.08))),
                }
            }
        }
    }

    fn words(&self, ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let accent = palette(cx).accent;
        let ground = |color: Hsla| HighlightStyle { background_color: Some(color), ..Default::default() };
        let mut layers: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        for placed in self.marks.iter().filter(|placed| placed.block == ix) {
            let mark = &placed.mark;
            let color = (mark.color as usize).checked_sub(1).and_then(|at| MARKS.get(at)).map(|(_, color)| *color);
            let lined = color.is_none() || !mark.note.is_empty();
            let underline = UnderlineStyle { thickness: px(2.), color: Some(color.unwrap_or(accent)), wavy: false };
            let style = HighlightStyle {
                background_color: color.map(|color| color.opacity(0.35)),
                underline: lined.then_some(underline),
                ..Default::default()
            };
            layers.push((placed.range.clone(), style));
        }
        let aloud = self.aloud.is_some();
        let pointed = self.pointed.as_ref().filter(|(at, _)| aloud && *at == ix);
        layers.extend(pointed.map(|(_, range)| (range.clone(), ground(accent.opacity(0.14)))));
        let place = self.aloud.as_ref().and_then(|now| now.place.as_ref()).filter(|(at, _)| *at == ix);
        let said = place.map(|(_, range)| range.clone());
        layers.extend(said.clone().map(|range| (range, ground(accent.opacity(0.3)))));
        let text = styled(&self.blocks[ix], layers);
        let layout = text.layout().clone();
        let words = div().id(("words", ix)).min_w_0().child(text).on_aux_click(cx.listener({
            let layout = layout.clone();
            move |novel, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                let byte = layout.index_for_position(event.position()).unwrap_or_else(|near| near);
                novel.sentence_menu(ix, byte, event.position(), window, cx);
            }
        }));
        if !aloud {
            return words;
        }
        words
            .cursor_pointer()
            .on_mouse_move(cx.listener({
                let layout = layout.clone();
                move |novel, event: &MouseMoveEvent, _, cx| {
                    let byte = layout.index_for_position(event.position).ok();
                    let sentence =
                        byte.and_then(|byte| sentence_at(&novel.blocks.get(ix)?.text(), byte)).map(|range| (ix, range));
                    if novel.pointed != sentence {
                        novel.pointed = sentence;
                        cx.notify();
                    }
                }
            }))
            .on_hover(cx.listener(move |novel, on: &bool, _, cx| {
                if !on && novel.pointed.as_ref().is_some_and(|(at, _)| *at == ix) {
                    novel.pointed = None;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |novel, event: &ClickEvent, _, cx| {
                let Ok(byte) = layout.index_for_position(event.position()) else { return };
                if said.as_ref().is_some_and(|said| said.contains(&byte)) {
                    return;
                }
                let text = novel.blocks.get(ix).map(Block::text).unwrap_or_default();
                if let Some(sentence) = sentence_at(&text, byte) {
                    cx.stop_propagation();
                    aloud::go_to(ix, sentence);
                }
            }))
    }

    pub(super) fn picture(&self, block: &Block) -> Option<ArtKey> {
        let url = block.url.as_ref()?;
        if self.is_guest() {
            return Some(ArtKey::url(url.clone(), Fit::Page));
        }
        let origin = if url.starts_with("http") {
            let link = self.work.link.as_ref()?;
            let page = json!({ "index": 0, "url": "", "imageUrl": url });
            Origin::Source { pkg: link.pkg.clone().into(), source: link.source.clone().into(), page, cover: false }
        } else {
            Origin::File(std::path::PathBuf::from(url).into())
        };
        Some(ArtKey { origin, fit: Fit::Page })
    }

    pub(super) fn settings(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = &self.look;
        let colors = palette(cx);
        let levels = [(0, "Off"), (15, "A little"), (35, "Some"), (55, "A lot")];
        let smaller = filled_icon_button("smaller", "minus", "Smaller letters", colors.raised, cx)
            .on_click(cx.listener(|novel, _, _, cx| novel.resize(-1, cx)));
        let larger = filled_icon_button("larger", "plus", "Larger letters", colors.raised, cx)
            .on_click(cx.listener(|novel, _, _, cx| novel.resize(1, cx)));
        popover("novel-settings", window, cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_1().text_size(px(13.)).text_color(colors.muted).child("Size of the letters"))
                    .child(smaller)
                    .child(
                        div().w(px(30.)).text_center().font_weight(FontWeight::SEMIBOLD).child(look.size.to_string()),
                    )
                    .child(larger),
            )
            .child(choices(
                "Paper",
                &[(Paper::App, "The app's"), (Paper::Black, "Black"), (Paper::Sepia, "Sepia"), (Paper::White, "White")],
                look.paper,
                cx,
                cx.listener(|novel, paper, _, cx| novel.set_look(Look { paper: *paper, ..novel.look.clone() }, cx)),
            ))
            .child(choices(
                "Letters",
                &[(false, "Book"), (true, "Plain")],
                look.sans,
                cx,
                cx.listener(|novel, sans, _, cx| novel.set_look(Look { sans: *sans, ..novel.look.clone() }, cx)),
            ))
            .child(choices(
                "Space between lines",
                &[(140, "Small"), (165, "Medium"), (190, "Large"), (220, "Double")],
                look.leading,
                cx,
                cx.listener(|novel, leading, _, cx| {
                    novel.set_look(Look { leading: *leading, ..novel.look.clone() }, cx)
                }),
            ))
            .when(!compact(window), |el| {
                el.child(choices(
                    "Width",
                    &[(540, "Narrow"), (680, "Medium"), (860, "Wide"), (1200, "Widest")],
                    look.width,
                    cx,
                    cx.listener(|novel, width, _, cx| novel.set_look(Look { width: *width, ..novel.look.clone() }, cx)),
                ))
            })
            .child(choices(
                "Moving on by itself",
                &[(0, "Slow"), (1, "Normal"), (2, "Fast"), (3, "Faster")],
                look.pace,
                cx,
                cx.listener(|novel, pace, _, cx| novel.set_look(Look { pace: *pace, ..novel.look.clone() }, cx)),
            ))
            .child(choices(
                "Darker",
                &levels,
                look.dim,
                cx,
                cx.listener(|novel, dim, _, cx| novel.set_look(Look { dim: *dim, ..novel.look.clone() }, cx)),
            ))
            .child(choices(
                "Warmer",
                &levels,
                look.warm,
                cx,
                cx.listener(|novel, warm, _, cx| novel.set_look(Look { warm: *warm, ..novel.look.clone() }, cx)),
            ))
    }

    pub(super) fn fraction(&self) -> f32 {
        if self.done { 1. } else { self.at as f32 / self.blocks.len().max(1) as f32 }
    }

    pub(super) fn controls(&self, window: &mut Window, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let colors = palette(cx);
        let count = self.blocks.len();
        let novel = cx.weak_entity();
        let step = 1. / count.saturating_sub(1).clamp(1, 20) as f32;
        let track = slider_from("place", "Place in the chapter", self.fraction(), step, false, cx, move |to, _, cx| {
            novel
                .update(cx, |novel, cx| {
                    novel.go_to((to * count.saturating_sub(1) as f32).round() as usize, cx);
                    novel.hide_soon(cx);
                })
                .ok();
        });
        let beside = |id: &'static str, name: &'static str, label: &'static str, forward: bool| {
            icon_button(id, name, label, cx)
                .on_click(cx.listener(move |novel, _, window, cx| novel.open_beside(forward, window, cx)))
        };
        let own = || {
            let search = icon_button("find", "search", "Search and marks", cx)
                .on_click(cx.listener(|novel, _, window, cx| novel.find(window, cx)));
            let chapters = icon_button("chapters", "list", "Chapters", cx).on_click(cx.listener(
                |novel, event: &ClickEvent, window, cx| {
                    chapters_menu(&novel.work, &novel.entries, novel.ix, event.position(), window, cx)
                },
            ));
            [search, chapters]
        };
        let own = (!self.is_guest()).then(own);
        let top = top_bar(&self.work, self.entry(), window, cx).children(own.into_iter().flatten());
        let ground = if self.settings { colors.text.opacity(0.14) } else { transparent_black() };
        let ears = icon_button("listen", "headphones", "Read aloud", cx)
            .on_click(cx.listener(|novel, _, window, cx| novel.listen(window, cx)));
        let row = [
            beside("previous", "skip-back", "Previous chapter", false),
            track.flex_1().mx(px(8.)),
            div()
                .id("percent")
                .flex_none()
                .min_w(px(44.))
                .text_center()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(format!("{:.0}%", self.fraction() * 100.)),
            beside("following", "skip-forward", "Next chapter", true),
            ears,
            icon_button("auto", "arrow-down", "Move on by itself", cx)
                .on_click(cx.listener(|novel, _, window, cx| novel.toggle_auto(window, cx))),
            filled_icon_button("look", "type", "How the text looks", ground, cx).aria_expanded(self.settings).on_click(
                cx.listener(|novel, _, _, cx| {
                    novel.settings = !novel.settings;
                    novel.show_controls(true, cx);
                }),
            ),
        ];
        let row = match &self.aloud {
            Some(now) => div().children(listen::controls(now.paused, now.sleep, cx)),
            None if self.is_guest() => {
                div().children(row.into_iter().enumerate().filter(|(ix, _)| *ix != EARS).map(|(_, el)| el))
            }
            None => div().children(row),
        };
        [appear(top, "novel-top"), appear(bottom_bar(row, window, cx), "novel-bottom")]
    }
}

fn styled(block: &Block, layers: Vec<(Range<usize>, HighlightStyle)>) -> StyledText {
    let mut text = String::new();
    let mut marks = Vec::new();
    for run in &block.runs {
        let start = text.len();
        text.push_str(&run.text);
        if run.bold || run.italic {
            let style = HighlightStyle {
                font_weight: run.bold.then_some(FontWeight::BOLD),
                font_style: run.italic.then_some(FontStyle::Italic),
                ..Default::default()
            };
            marks.push((start..text.len(), style));
        }
    }
    let layers = layers.into_iter().filter_map(|(range, style)| {
        let end = range.start + text.get(range.clone())?.trim_end().len();
        Some((range.start..end, style))
    });
    let highlights: Vec<_> = combine_highlights(marks, layers).collect();
    StyledText::new(text).with_highlights(highlights)
}
