use super::*;

impl Player {
    fn peeked(&self, cx: &App) -> Option<Div> {
        let share = self.peek?;
        let colors = palette(cx);
        let seen = self.glimpse.as_ref().is_some_and(|glimpse| glimpse.read(cx).shows());
        let (all, wide) = (self.bar.get().size.width, px(if seen { 232. } else { 72. }));
        let left = (all * share - wide / 2.).min(all - wide).max(px(0.));
        let time = div()
            .relative()
            .px(px(10.))
            .py(px(4.))
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(framed(colors.surface, colors.line, 2.))
            .child(div().relative().child(clock(share as f64 * self.state.duration)));
        Some(
            div()
                .absolute()
                .bottom(px(40.))
                .left(left)
                .w(wide)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .children(self.glimpse.clone())
                .child(time),
        )
    }

    fn control(
        &self,
        id: &'static str,
        name: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        icon_button(id, name, label, cx).on_click(Self::then_keys(cx, on_click))
    }

    fn then_keys(
        cx: &Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |player, event: &ClickEvent, window, cx| {
            on_click(player, window, cx);
            if !event.is_keyboard() {
                window.focus(&player.focus, cx);
            }
        })
    }

    fn once(
        cx: &Context<Self>,
        on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |player, event: &ClickEvent, window, cx| {
            if event.click_count() < 2 {
                on_click(player, cx);
            }
            if !event.is_keyboard() {
                window.focus(&player.focus, cx);
            }
        })
    }

    pub(super) fn top(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .pt(safe_top(window) + px(14.))
            .pb(px(44.))
            .px(px(if compact(window) { 10. } else { 28. }))
            .bg(linear_gradient(
                180.,
                linear_color_stop(black().opacity(0.75), 0.),
                linear_color_stop(black().opacity(0.), 1.),
            ))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(icon_button("back", "arrow-left", "Back", cx).on_click(|_, window, cx| back(window, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .font_family(DISPLAY)
                            .text_size(px(28.))
                            .line_height(px(28.))
                            .truncate()
                            .child(self.work.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .truncate()
                            .text_color(colors.text.opacity(0.75))
                            .child(self.entry().label(self.work.kind)),
                    ),
            )
            .child(div().flex_1())
            .when(self.shared.is_some(), |el| {
                let ground = if self.chatting { colors.accent.opacity(0.3) } else { transparent_black() };
                el.child(
                    filled_icon_button("chat", "message", "Write to the others", ground, cx)
                        .on_click(cx.listener(|player, _, window, cx| player.open_chat(!player.chatting, window, cx))),
                )
            })
            .child(together::corner(cx))
    }

    pub(super) fn bottom(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let (at, total) = (self.dragged.unwrap_or(self.place()), self.state.duration);
        let player = cx.weak_entity();
        let fraction = if total > 0. { (at / total) as f32 } else { 0. };
        let beat = (10. / self.state.duration.max(100.)) as f32;
        let track = slider_from("seek", "Position", fraction, beat, false, cx, move |to, _, cx| {
            player
                .update(cx, |player, cx| {
                    let to = to as f64 * player.state.duration;
                    if player.dragged.is_none() {
                        return player.seek(to, cx);
                    }
                    player.dragged = Some(to);
                    player.show_controls(cx);
                })
                .ok();
        });
        let bar = self.bar.clone();
        let track = div()
            .id("over-seek")
            .relative()
            .flex_1()
            .child(canvas(move |bounds, _, _| bar.set(bounds), |_, _, _, _| {}).absolute().size_full())
            .child(track)
            .children(self.peeked(cx))
            .capture_any_mouse_down(cx.listener(|player, event: &MouseDownEvent, _, _| {
                if event.button == MouseButton::Left {
                    player.dragged = Some(player.place());
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::drop_at))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::drop_at))
            .on_mouse_move(cx.listener(|player, event: &MouseMoveEvent, _, cx| player.peek(event.position.x, cx)))
            .on_hover(cx.listener(|player, over, _, cx| {
                if !over {
                    player.peek = None;
                    cx.notify();
                }
            }));
        let player = cx.weak_entity();
        let volume = slider("volume", "Volume", if self.muted { 0. } else { self.volume }, cx, move |to, _, cx| {
            player.update(cx, |player, cx| player.set_volume(to, cx)).ok();
        });
        let (pause, pause_label) = if self.is_paused() { ("play", "Play") } else { ("pause", "Pause") };
        let speaker = if self.muted || self.volume == 0. { "volume-x" } else { "volume-2" };
        let beside = [false, true].map(|forward| self.has_beside(forward, cx));
        let time = |text: String| {
            div().flex_none().min_w(px(44.)).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(text)
        };
        let over = colors.text.opacity(0.15);
        let play = stepped(pressable(div().id("pause"), pause_label, cx), colors.accent, over)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(56.))
            .active(|s| s.opacity(0.7))
            .child(icon(pause, 24., colors.on_accent))
            .on_click(Self::then_keys(cx, |player, _, cx| player.toggle_pause(cx)));
        let previous = self
            .control("previous", "skip-back", "Previous episode", cx, |player, _, cx| player.open_beside(false, cx));
        let next =
            self.control("next", "skip-forward", "Next episode", cx, |player, _, cx| player.open_beside(true, cx));
        let or_gap = |there: bool, button: Stateful<Div>| {
            if there { button.into_any_element() } else { div().size(px(44.)).into_any_element() }
        };
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .pt(px(80.))
            .pb(px(16.))
            .px(px(if narrow { 12. } else { 32. }))
            .bg(linear_gradient(
                0.,
                linear_color_stop(black().opacity(0.88), 0.),
                linear_color_stop(black().opacity(0.), 1.),
            ))
            .text_color(colors.text)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(time(clock(at)))
                    .child(track)
                    .child(time(clock(total)).text_right().text_color(colors.muted)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .child(self.control("mute", speaker, "Mute", cx, |player, _, cx| player.toggle_mute(cx)))
                            .when(!narrow, |el| el.child(volume.w(px(96.)).mx(px(8.)))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(if narrow { 0. } else { 12. }))
                            .when(!narrow, |el| el.child(or_gap(beside[0], previous)))
                            .child(self.control("sooner", "rewind", "Back 10 seconds", cx, |player, _, cx| {
                                player.seek(player.place() - 10., cx)
                            }))
                            .child(play)
                            .child(self.control("later", "fast-forward", "Forward 10 seconds", cx, |player, _, cx| {
                                player.seek(player.place() + 10., cx)
                            }))
                            .when(!narrow, |el| el.child(or_gap(beside[1], next))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_end()
                            .when(!narrow, |el| {
                                el.child(self.control("shape", "expand", "Size of the picture", cx, |player, _, cx| {
                                    player.set_shape(player.shape.next(), cx)
                                }))
                                .child(self.control(
                                    "pop-out",
                                    "picture-in-picture",
                                    "Small window over the others",
                                    cx,
                                    |player, window, cx| player.change_window(window, cx),
                                ))
                            })
                            .child(self.control(
                                "options",
                                "settings",
                                "Quality, subtitles and speed",
                                cx,
                                |player, _, cx| {
                                    player.panel = !player.panel;
                                    player.show_controls(cx);
                                },
                            ))
                            .child(self.control("fullscreen", "maximize", "Full screen", cx, |_, window, _| {
                                window.toggle_fullscreen()
                            })),
                    ),
            )
    }

    pub(super) fn options(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let group = |title: &'static str, chips: Vec<Stateful<Div>>| {
            (chips.len() > 1).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(div().text_size(px(14.)).text_color(colors.muted).child(title))
                    .child(div().flex().flex_wrap().gap(px(8.)).children(chips))
            })
        };
        let named = |name: &str, ix: usize| {
            if name.trim().is_empty() { format!("Option {}", ix + 1) } else { name.to_owned() }
        };
        let hosters = self.stream.iter().flat_map(|stream| &stream.hosters).enumerate();
        let hosters = hosters.map(|(ix, hoster)| {
            chip(("hoster", ix), named(&hoster.name, ix), ix == self.hoster, cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| player.change_hoster(ix, cx)))
        });
        let videos = self.videos.iter().enumerate().map(|(ix, video)| {
            chip(("video", ix), named(&video.title, ix), ix == self.video, cx).on_click(Self::then_keys(
                cx,
                move |player, _, cx| {
                    player.keep_place();
                    player.moves = 0;
                    player.play(ix, cx);
                },
            ))
        });
        let speeds = SPEEDS.iter().enumerate().map(|(ix, speed)| {
            chip(("speed", ix), format!("{speed}×"), *speed == self.speed_now(), cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| player.set_speed(*speed, cx)))
        });
        let subtitles = self.tracks("sub", "sid", true, cx);
        let written = !subtitles.is_empty();
        let look = button("subtitle-look", "Style of subtitles", Some("subtitles"), Tone::Quiet, cx)
            .on_click(|_, window, cx| subtitles::edit(window, cx));
        let delay = self.subtitle_delay;
        let delays = [("Sooner", -0.5), ("In time", -delay), ("Later", 0.5)].into_iter().enumerate();
        let delays = delays.filter(|_| written).map(|(ix, (label, by))| {
            let label = if ix == 1 && delay != 0. { format!("{delay:+} s") } else { label.to_owned() };
            chip(("subtitle-delay", ix), label, ix == 1, cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| player.set_delay(player.subtitle_delay + by, cx)))
        });
        let shapes = [(Shape::Whole, "Whole"), (Shape::Filled, "Fill"), (Shape::Stretched, "Stretch")];
        let shapes = shapes.into_iter().enumerate().map(|(ix, (shape, label))| {
            chip(("shape", ix), label, shape == self.shape, cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| player.set_shape(shape, cx)))
        });
        let audio = self.tracks("audio", "aid", false, cx);
        div()
            .id("options")
            .absolute()
            .right(px(if compact(window) { 12. } else { 30. }))
            .bottom(px(148.))
            .w(px(360.))
            .max_w(relative(0.92))
            .max_h(relative(0.66))
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .occlude()
            .child(steer::area(Area::Open))
            .p(px(20.))
            .rounded(PANEL)
            .bg(colors.surface)
            .border_1()
            .border_color(colors.line)
            .flex()
            .flex_col()
            .gap(px(24.))
            .children(group("Server", hosters.collect()))
            .children(group("Quality", videos.collect()))
            .children(group("Subtitles", subtitles))
            .children(group("Subtitle timing", delays.collect()))
            .when(written, |el| el.child(look))
            .children(group("Audio", audio))
            .children(group("Speed", speeds.collect()))
            .children(group("Picture", shapes.collect()))
            .when(self.playing.is_some() && !self.guest, |el| {
                el.child(
                    button("elsewhere", "Open in another player", Some("external-link"), Tone::Quiet, cx)
                        .on_click(Self::then_keys(cx, |player, _, cx| player.open_elsewhere(cx))),
                )
            })
    }

    fn tracks(&self, kind: &'static str, property: &'static str, off: bool, cx: &Context<Self>) -> Vec<Stateful<Div>> {
        let tracks: Vec<&Track> = self.state.tracks.iter().filter(|track| track.kind == kind).collect();
        let none = (off && !tracks.is_empty()).then(|| {
            chip((kind, 0usize), "Off", tracks.iter().all(|track| !track.selected), cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| player.pick(kind, property, "no", "off", cx)))
        });
        let choices = tracks.iter().map(|track| {
            let (id, name) = (track.id, track.name());
            chip((kind, id as usize), name.clone(), track.selected, cx)
                .on_click(Self::then_keys(cx, move |player, _, cx| {
                    player.pick(kind, property, &id.to_string(), &name, cx)
                }))
        });
        none.into_iter().chain(choices).collect()
    }

    fn pick(&mut self, kind: &str, property: &str, id: &str, name: &str, cx: &mut Context<Self>) {
        self.set(property, id);
        self.picked[(kind == "audio") as usize] = true;
        keep_choice(&Core::get(cx), &self.work, kind, name);
        self.show_controls(cx);
    }

    pub(super) fn part(&self) -> Option<&Chapter> {
        let (at, duration) = (self.place(), self.state.duration);
        let own = &self.playing.as_ref()?.timestamps;
        let parts = if own.is_empty() { &self.parts } else { own };
        parts.iter().find(|part| part.is_at(at, duration))
    }

    pub(super) fn offer(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if self.next.is_some() {
            return None;
        }
        if let Some((from, _)) = self.undo.filter(|(_, at)| at.elapsed() < UNDO) {
            let undo = button("undo", "Undo the skip", Some("rotate-ccw"), Tone::Quiet, cx);
            return Some(undo.on_click(Self::once(cx, move |player, cx| {
                player.undo = None;
                player.seek(from, cx);
            })));
        }
        let part = self.part().filter(|_| Core::get(cx).store.setting("player.skip").as_deref() != Some("off"));
        if let Some((label, end)) = part.and_then(|part| Some((part.skip_label()?, part.end))) {
            let skip = button("skip", label, Some("skip-forward"), Tone::Primary, cx);
            return Some(skip.on_click(Self::once(cx, move |player, cx| player.seek(end, cx))));
        }
        let duration = self.state.duration;
        let near = duration > 300. && duration - self.place() < CREDITS;
        (near && !self.opening && self.has_beside(true, cx)).then(|| {
            button("skip-on", "Next episode", Some("skip-forward"), Tone::Primary, cx)
                .on_click(Self::once(cx, |player, cx| player.open_beside(true, cx)))
        })
    }

    pub(super) fn after(&self, cx: &mut Context<Self>) -> Option<Div> {
        let next = &self.entries[self.beside(true, cx)?];
        let label = next.label(self.work.kind);
        let (title, about) = match self.next.as_ref()? {
            Next::In(left) => {
                let aside = next.aside().map(|aside| format!("{aside}. ")).unwrap_or_default();
                (label, format!("{aside}Starts in {left}"))
            }
            Next::Asks => ("Still watching?".into(), format!("Next is {}.", label.to_lowercase())),
        };
        let colors = palette(cx);
        Some(
            panel(cx)
                .occlude()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .p(px(24.))
                .child(heading(title, cx))
                .child(div().text_size(px(14.)).text_color(colors.muted).child(about))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .pt(px(12.))
                        .child(
                            button("stay", "Stay here", None, Tone::Quiet, cx)
                                .on_click(Self::then_keys(cx, |player, _, cx| player.stay(cx))),
                        )
                        .child(button("play-next", "Play it", Some("play"), Tone::Primary, cx).on_click(
                            Self::then_keys(cx, |player, _, cx| {
                                player.alone = 0;
                                player.open_beside(true, cx);
                            }),
                        )),
                ),
        )
    }

    pub(super) fn small_controls(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (pause, label) = if self.is_paused() { ("play", "Play") } else { ("pause", "Pause") };
        let fraction = if self.state.duration > 0. { self.place() / self.state.duration } else { 0. };
        div()
            .absolute()
            .inset_0()
            .bg(black().opacity(0.45))
            .child(crate::app::handle(div().absolute().top_0().left_0().right_0().h(px(48.))))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .flex()
                    .child(self.control(
                        "pop-in",
                        "picture-in-picture",
                        "Back into Komado",
                        cx,
                        |player, window, cx| player.change_window(window, cx),
                    ))
                    .child(self.control("close", "x", "Close", cx, |_, window, _| window.remove_window())),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .top(px(48.))
                    .pb(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .child(self.control("sooner", "rewind", "Back 10 seconds", cx, |player, _, cx| {
                        player.seek(player.place() - 10., cx)
                    }))
                    .child(self.control("pause", pause, label, cx, |player, _, cx| player.toggle_pause(cx)))
                    .child(self.control("later", "fast-forward", "Forward 10 seconds", cx, |player, _, cx| {
                        player.seek(player.place() + 10., cx)
                    })),
            )
            .child(div().absolute().left_0().bottom_0().h(px(4.)).w(relative(fraction as f32)).bg(colors.accent))
    }
}

pub(super) fn dimmed(cx: &App) -> impl IntoElement {
    let color = palette(cx).bg;
    let slowly = Animation::new(Duration::from_millis(260));
    div().absolute().inset_0().with_animation("dimmed", slowly, move |el, t| el.bg(color.opacity(0.72 * t)))
}
