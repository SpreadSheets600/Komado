use super::*;

impl Reader {
    fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        self.layout = layout;
        self.undecided = false;
        self.zoom = 1.;
        if self.strip() && self.part + 1 == self.parts.len() {
            self.ahead = None;
        }
        self.keep("layout", layout.name(), cx);
        self.turn_to(self.at, cx);
    }

    fn set_direction(&mut self, right_to_left: bool, cx: &mut Context<Self>) {
        self.right_to_left = right_to_left;
        self.keep("direction", if right_to_left { "rtl" } else { "ltr" }, cx);
        cx.notify();
    }

    pub(super) fn keep(&self, name: &str, value: &str, cx: &App) {
        if self.is_guest() {
            return;
        }
        if let Err(error) = Core::get(cx).store.set_setting(&format!("reader.{name}:{}", self.work.key), value) {
            log::error!("saving how {} is read: {error}", self.work.title);
        }
    }

    fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        if (look.trim, look.invert) != (self.look.trim, self.look.invert) {
            (self.look.trim, self.look.invert) = (look.trim, look.invert);
            let fit = self.fit();
            let parts = self.parts.iter_mut().flat_map(|part| &mut part.pages);
            self.pages.iter_mut().chain(parts).for_each(|page| page.fit = fit);
        }
        self.look = look;
        let text = json!(self.look).to_string();
        if self.own {
            self.keep("look", &text, cx);
        } else if let Err(error) = Core::get(cx).store.set_setting("reader.look", &text) {
            log::error!("saving how pages look: {error}");
        }
        self.list.remeasure();
        cx.notify();
    }

    pub(super) fn set_own(&mut self, own: bool, cx: &mut Context<Self>) {
        self.own = own;
        let look = self.look.clone();
        if own {
            return self.set_look(look, cx);
        }
        self.keep("look", "", cx);
        let shared = Core::get(cx).store.setting("reader.look").and_then(|text| serde_json::from_str(&text).ok());
        self.set_look(shared.unwrap_or(look), cx);
    }

    fn choices<T: Copy + PartialEq + 'static>(
        &self,
        title: &'static str,
        choices: &[(T, &'static str)],
        now: T,
        cx: &mut Context<Self>,
        choose: fn(&mut Self, T, &mut Context<Self>),
    ) -> Div {
        ui::choices(title, choices, now, cx, cx.listener(move |reader, value, _, cx| choose(reader, *value, cx)))
    }

    pub(super) fn settings(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = &self.look;
        let onoff = [(false, "Off"), (true, "On")];
        let strip = self.strip();
        let levels = [(0, "Off"), (15, "A little"), (35, "Some"), (55, "A lot")];
        popover("reader-settings", window, cx)
            .child(self.choices(
                "Layout",
                &[(Layout::Page, "One page"), (Layout::Spread, "Two pages"), (Layout::Strip, "Long strip")],
                self.layout,
                cx,
                Self::set_layout,
            ))
            .when(!strip, |el| {
                el.child(self.choices(
                    "Direction",
                    &[(true, "Right to left"), (false, "Left to right")],
                    self.right_to_left,
                    cx,
                    Self::set_direction,
                ))
                .child(self.choices(
                    "Size",
                    &[
                        (Size::Screen, "Whole page"),
                        (Size::Width, "Fill width"),
                        (Size::Height, "Fill height"),
                        (Size::Own, "Original"),
                    ],
                    look.size,
                    cx,
                    |reader, size, cx| reader.set_look(Look { size, ..reader.look.clone() }, cx),
                ))
            })
            .when(strip, |el| {
                el.child(self.choices(
                    "Width",
                    &[(0, "Automatic"), (40, "40%"), (60, "60%"), (80, "80%"), (100, "100%")],
                    look.width,
                    cx,
                    |reader, width, cx| reader.set_look(Look { width, ..reader.look.clone() }, cx),
                ))
                .child(self.choices(
                    "Space between pages",
                    &[(0, "None"), (8, "Small"), (24, "Medium"), (60, "Large")],
                    look.gap,
                    cx,
                    |reader, gap, cx| reader.set_look(Look { gap, ..reader.look.clone() }, cx),
                ))
            })
            .child(self.choices(
                "Tapping",
                &[(Taps::Sides, "Sides"), (Taps::Corner, "L shape"), (Taps::Wide, "Kindle"), (Taps::Off, "Off")],
                look.taps,
                cx,
                |reader, taps, cx| reader.set_look(Look { taps, ..reader.look.clone() }, cx),
            ))
            .when(look.taps != Taps::Off, |el| {
                el.child(self.choices("Sides swapped", &onoff, look.flip, cx, |reader, flip, cx| {
                    reader.set_look(Look { flip, ..reader.look.clone() }, cx)
                }))
            })
            .child(self.choices(
                "Moving on by itself",
                &[(0, "Slow"), (1, "Normal"), (2, "Fast"), (3, "Faster")],
                look.pace,
                cx,
                |reader, pace, cx| reader.set_look(Look { pace, ..reader.look.clone() }, cx),
            ))
            .child(self.choices(
                "Around the page",
                &[
                    (Backdrop::App, "Dark"),
                    (Backdrop::Black, "Black"),
                    (Backdrop::Grey, "Grey"),
                    (Backdrop::White, "White"),
                ],
                look.backdrop,
                cx,
                |reader, backdrop, cx| reader.set_look(Look { backdrop, ..reader.look.clone() }, cx),
            ))
            .child(self.choices("Darker", &levels, look.dim, cx, |reader, dim, cx| {
                reader.set_look(Look { dim, ..reader.look.clone() }, cx)
            }))
            .child(self.choices("Warmer", &levels, look.warm, cx, |reader, warm, cx| {
                reader.set_look(Look { warm, ..reader.look.clone() }, cx)
            }))
            .child(self.choices("Cut off empty borders", &onoff, look.trim, cx, |reader, trim, cx| {
                reader.set_look(Look { trim, ..reader.look.clone() }, cx)
            }))
            .when(self.layout == Layout::Page, |el| {
                el.child(self.choices("Wide pages", &[(false, "Whole"), (true, "In halves")], look.split, cx, {
                    |reader, split, cx| reader.set_look(Look { split, ..reader.look.clone() }, cx)
                }))
            })
            .child(self.choices("Black and white", &onoff, look.grey, cx, |reader, grey, cx| {
                reader.set_look(Look { grey, ..reader.look.clone() }, cx)
            }))
            .child(self.choices("White pages in black", &onoff, look.invert, cx, |reader, invert, cx| {
                reader.set_look(Look { invert, ..reader.look.clone() }, cx)
            }))
            .child(self.choices(
                "These settings are for",
                &[(false, "Everything"), (true, "Only this series")],
                self.own,
                cx,
                Self::set_own,
            ))
    }

    pub(super) fn controls(&self, window: &mut Window, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let colors = palette(cx);
        let count = self.pages.len();
        let backwards = self.right_to_left && !self.strip();
        let fraction = if count > 1 { self.at as f32 / (count - 1) as f32 } else { 1. };
        let step = 1. / count.saturating_sub(1).clamp(1, 20) as f32;
        let reader = cx.weak_entity();
        let track = slider_from("page", "Page", fraction, step, backwards, cx, move |to, _, cx| {
            reader
                .update(cx, |reader, cx| {
                    reader.turn_to((to * (count.max(1) - 1) as f32).round() as usize, cx);
                    reader.hide_soon(cx);
                })
                .ok();
        });
        let beside = |id: &'static str, name: &'static str, label: &'static str, forward: bool| {
            icon_button(id, name, label, cx)
                .on_click(cx.listener(move |reader, _, window, cx| reader.open_beside(forward, window, cx)))
        };
        let shown = self.together(self.at);
        let place = match (shown.start() + 1, shown.end() + 1) {
            (first, last) if first == last || self.strip() => format!("{first} / {count}"),
            (first, last) => format!("{first}-{last} / {count}"),
        };
        let marked = self.bookmark().is_some();
        let (mark, label) =
            if marked { ("bookmark-check", "Remove the bookmark") } else { ("bookmark", "Bookmark this page") };
        let top = top_bar(&self.work, self.entry(), window, cx)
            .when(count > 0 && !self.is_guest(), |el| {
                el.child(
                    icon_button("bookmark", mark, label, cx)
                        .on_click(cx.listener(|reader, _, _, cx| reader.toggle_bookmark(cx))),
                )
            })
            .when(!self.is_guest(), |el| {
                el.child(icon_button("chapters", "list", "Chapters", cx).on_click(cx.listener(
                    |reader, event: &ClickEvent, window, cx| {
                        chapters_menu(&reader.work, &reader.entries, reader.ix, event.position(), window, cx)
                    },
                )))
            })
            .when(!cfg!(target_os = "android"), |el| {
                el.child(
                    icon_button("full", "maximize", "Full screen", cx)
                        .on_click(|_, window, _| window.toggle_fullscreen()),
                )
            });
        let ground = if self.settings { colors.text.opacity(0.14) } else { transparent_black() };
        let row = div()
            .child(beside("previous", "skip-back", "Previous chapter", false))
            .child(track.flex_1().mx(px(8.)))
            .child(
                div()
                    .flex_none()
                    .min_w(px(52.))
                    .text_center()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .when(count > 0, |el| el.child(place)),
            )
            .child(beside("following", "skip-forward", "Next chapter", true))
            .child(
                icon_button("auto", "play", "Move on by itself", cx)
                    .on_click(cx.listener(|reader, _, window, cx| reader.toggle_auto(window, cx))),
            )
            .child(
                filled_icon_button("look", "sliders-horizontal", "How pages look", ground, cx)
                    .aria_expanded(self.settings)
                    .on_click(cx.listener(|reader, _, _, cx| {
                        reader.settings = !reader.settings;
                        reader.show_controls(true, cx);
                    })),
            );
        [appear(top, "reader-top"), appear(bottom_bar(row, window, cx), "reader-bottom")]
    }
}
