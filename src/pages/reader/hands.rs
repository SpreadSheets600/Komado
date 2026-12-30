use super::*;

impl Reader {
    fn scroll_strip(&mut self, distance: Pixels, cx: &mut Context<Self>) {
        self.list.scroll_by(distance);
        self.passed(cx);
        company::moved(self, cx);
        cx.notify();
    }

    pub(super) fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.strip() {
            if forward && self.list.is_scrolled_to_end() == Some(true) {
                return self.open_beside(true, window, cx);
            }
            let top = self.list.logical_scroll_top();
            if !forward && top.item_ix == 0 && top.offset_in_item <= px(0.) {
                return self.open_beside(false, window, cx);
            }
            let distance = window.viewport_size().height * 0.85;
            return self.scroll_strip(if forward { distance } else { -distance }, cx);
        }
        let shown = self.together(self.at);
        self.slide_in(forward);
        if self.between && forward {
            return self.open_beside(true, window, cx);
        }
        if self.between {
            self.between = false;
            company::moved(self, cx);
            return cx.notify();
        }
        if self.splits(self.at) && self.second != forward {
            self.second = forward;
            self.pan = point(if self.right_to_left { px(1e6) } else { px(0.) }, px(0.));
            return cx.notify();
        }
        if forward && *shown.end() + 1 >= self.pages.len() {
            self.show_between(cx);
        } else if forward {
            self.turn_to(*shown.end() + 1, cx);
        } else if *shown.start() == 0 {
            self.open_beside(false, window, cx);
        } else {
            self.turn_to(*shown.start() - 1, cx);
            self.second = true;
        }
    }

    pub(super) fn slide_in(&mut self, forward: bool) {
        self.from = if forward == self.right_to_left { -1. } else { 1. };
        self.turns += 1;
    }

    pub(super) fn show_between(&mut self, cx: &mut Context<Self>) {
        self.between = true;
        self.leaving = None;
        self.zoom = 1.;
        company::moved(self, cx);
        cx.notify();
    }

    pub(super) fn splits(&self, page: usize) -> bool {
        self.look.split && self.layout == Layout::Page && self.wide.contains(&page)
    }

    fn go_down(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let room = window.viewport_size().height;
        let below = (self.drawn.size.height - room).max(px(0.));
        let to = (self.pan.y + if down { room * 0.8 } else { room * -0.8 }).clamp(px(0.), below);
        if self.strip() || self.between || (to - self.pan.y).abs() < px(2.) {
            return self.step(down, window, cx);
        }
        self.pan.y = to;
        cx.notify();
    }

    pub(super) fn zoom_to(&mut self, zoom: f32, at: Point<Pixels>, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(if self.strip() { 0.4 } else { 1. }, MAX_ZOOM);
        let grown = zoom / self.zoom;
        let held = |at: Pixels, start: Pixels| (at - start) * grown - at;
        self.pan.x = held(at.x, self.drawn.left());
        if !self.strip() {
            self.pan.y = held(at.y, self.drawn.top());
        }
        self.zoom = zoom;
        if self.strip() {
            self.list.remeasure();
        }
        cx.notify();
    }

    pub(super) fn pinched(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.pull.spent = true;
        self.zoom_to(self.zoom * (1. + event.delta), event.position, cx);
    }

    pub(super) fn pulled(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let delta = event.delta.pixel_delta(px(24.));
        let touch = event.source == ScrollSource::Touch;
        let notch = matches!(event.delta, ScrollDelta::Lines(lines) if lines.x.abs().max(lines.y.abs()) >= 1.);
        let began = self.pull.begins(event.touch_phase == TouchPhase::Started, now);
        if self.pages.is_empty() || event.modifiers.secondary(cx) {
            return;
        }
        let room = window.viewport_size();
        self.pan.x -= delta.x;
        if self.strip() {
            let at_end = self.list.is_scrolled_to_end() == Some(true);
            if began {
                self.pull.from_end = at_end;
            }
            self.pull.far.y = if at_end && self.pull.from_end { self.pull.far.y - delta.y } else { px(0.) };
            let more = neighbour(&self.entries, self.ix, true).is_some();
            if more && self.pull.far.y > PAST_END && !std::mem::replace(&mut self.pull.spent, true) {
                self.open_beside(true, window, cx);
            }
            return cx.notify();
        }
        let larger = self.drawn.size.width > room.width + px(1.) || self.drawn.size.height > room.height + px(1.);
        let before = self.pan.y;
        self.pan.y = (self.pan.y - delta.y).clamp(px(0.), (self.drawn.size.height - room.height).max(px(0.)));
        cx.notify();
        if self.zoom > 1. {
            return;
        }
        if larger && self.pan.y != before {
            return self.pull.used(now);
        }
        if !self.pull.turns(delta, notch, now) {
            return;
        }
        let far = self.pull.far;
        let across = far.x.abs() > far.y.abs();
        if touch && !across {
            return;
        }
        let forward = if across { (far.x > px(0.)) == self.right_to_left } else { far.y < px(0.) };
        let beside = neighbour(&self.entries, self.ix, forward);
        let leaves = if forward {
            self.between && beside.is_none()
        } else {
            !self.between && *self.together(self.at).start() == 0
        };
        if !leaves || touch || self.leaving == Some(forward) && self.pull.rested {
            return self.step(forward, window, cx);
        }
        self.leaving = Some(forward);
        self.pull.rested = false;
        match beside {
            Some(ix) => {
                let next = self.entries[ix].label(self.work.kind).to_lowercase();
                say(format!("Scroll once more for {next}"), cx)
            }
            None if forward => say("That was the last chapter. Scroll once more to go back to the series", cx),
            None => {}
        }
    }

    pub(super) fn toggle_auto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auto.take().is_some() {
            return cx.notify();
        }
        self.settings = false;
        self.controls = false;
        self.auto = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(wait) = this.read_with(cx, |reader, _| match reader.layout {
                    Layout::Strip => Duration::from_millis(16),
                    _ => Duration::from_secs([20, 12, 7, 4][reader.look.pace.min(3) as usize]),
                }) else {
                    return;
                };
                cx.background_executor().timer(wait).await;
                let moved = this.update_in(cx, |reader, window, cx| {
                    if reader.pages.is_empty() || reader.settings || reader.company.is_peeking() {
                        return;
                    }
                    if !reader.strip() {
                        return reader.step(true, window, cx);
                    }
                    let pace = [40., 80., 140., 230.][reader.look.pace.min(3) as usize];
                    reader.scroll_strip(px(pace * 0.016), cx);
                    let more = !reader.is_guest() && neighbour(&reader.entries, reader.ix, true).is_some();
                    if !more && reader.list.is_scrolled_to_end() == Some(true) {
                        reader.auto = None;
                    }
                });
                if moved.is_err() {
                    return;
                }
            }
        }));
        cx.notify();
    }

    pub(super) fn hide_soon(&mut self, cx: &mut Context<Self>) {
        self.hiding = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            this.update(cx, |reader, cx| {
                reader.controls = reader.settings;
                cx.notify();
            })
            .ok();
        });
    }

    pub(super) fn show_controls(&mut self, on: bool, cx: &mut Context<Self>) {
        self.controls = on;
        self.settings &= on;
        if on {
            self.hide_soon(cx);
        }
        cx.notify();
    }

    pub(super) fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        if self.pages.is_empty() && !matches!(event.keystroke.key.as_str(), "n" | "p" | "f") {
            return;
        }
        let shown = self.together(self.at);
        if event.is_held && (*shown.start() == 0 || *shown.end() + 1 >= self.pages.len()) {
            return cx.stop_propagation();
        }
        let forward_is_left = self.right_to_left && !self.strip();
        let size = window.viewport_size();
        let middle = point(size.width / 2., size.height / 2.);
        match event.keystroke.key.as_str() {
            "left" => self.step(forward_is_left, window, cx),
            "right" => self.step(!forward_is_left, window, cx),
            "volumeup" | "volumedown" if Core::get(cx).store.setting("reader.volume").as_deref() != Some("turn") => {
                return;
            }
            "space" | "down" | "pagedown" | "volumedown" => self.go_down(true, window, cx),
            "up" | "pageup" | "volumeup" => self.go_down(false, window, cx),
            "home" => self.turn_to(0, cx),
            "end" => self.turn_to(self.pages.len() - 1, cx),
            "n" => self.open_beside(true, window, cx),
            "p" => self.open_beside(false, window, cx),
            "f" => window.toggle_fullscreen(),
            "a" => self.toggle_auto(window, cx),
            "b" if !self.is_guest() => self.toggle_bookmark(cx),
            "c" if self.company.is_shared() => {
                company::toggle_chat(self, window, cx);
            }
            "r" if self.company.is_shared() => company::peek(self, Held::Key, window, cx),
            "s" => {
                self.settings = !self.settings;
                self.show_controls(true, cx);
            }
            "enter" => {
                self.show_controls(true, cx);
                steer::go(Way::Next, window);
            }
            "=" | "+" => self.zoom_to(self.zoom * 1.2, middle, cx),
            "-" => self.zoom_to(self.zoom / 1.2, middle, cx),
            "0" => self.zoom_to(1., middle, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn tapped(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings {
            return self.show_controls(false, cx);
        }
        if self.auto.take().is_some() {
            return self.show_controls(true, cx);
        }
        let size = window.viewport_size();
        let (mut x, y) = (event.position().x / size.width, event.position().y / size.height);
        if (self.right_to_left && !self.strip()) != self.look.flip {
            x = 1. - x;
        }
        let turn =
            if self.pages.is_empty() || self.zoom > 1. { None } else { zone(self.look.taps, self.strip(), x, y) };
        match turn {
            Some(forward) => self.step(forward, window, cx),
            None if event.click_count() == 2 => {
                self.show_controls(false, cx);
                let zoom = if self.zoom == 1. { 2.2 } else { 1. };
                self.zoom_to(zoom, event.position(), cx);
            }
            None => self.show_controls(!self.controls, cx),
        }
    }
}
