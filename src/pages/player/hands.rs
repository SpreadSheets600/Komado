use super::*;

impl Player {
    pub(super) fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        match self.party() {
            Some(party) if self.is_paused() => party.act(Act::Play),
            Some(party) => party.act(Act::Pause(self.state.place(self.follower.speed()))),
            None => self.set("pause", if self.state.paused { "no" } else { "yes" }),
        }
        self.save(cx);
        self.show_controls(cx);
    }

    pub(super) fn seek(&mut self, to: f64, cx: &mut Context<Self>) {
        if self.state.duration <= 0. {
            return;
        }
        let to = to.clamp(0., self.state.duration);
        self.sought = Some((to, Instant::now()));
        self.stay(cx);
        if let Some(party) = self.party() {
            party.act(Act::Seek(to));
        } else if let Some(mpv) = &self.mpv {
            mpv.command(&["seek", &format!("{to:.2}"), "absolute"]);
        }
        self.show_controls(cx);
    }

    pub(super) fn drop_at(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(to) = self.dragged.take() {
            self.seek(to, cx);
        }
    }

    pub(super) fn peek(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let bar = self.bar.get();
        let share = ((x - bar.left()) / bar.size.width.max(px(1.))).clamp(0., 1.);
        let at = share as f64 * self.state.duration;
        self.peek = (self.state.duration > 0.).then_some(share);
        if self.glimpse.is_none()
            && !self.guest
            && !self.opening
            && let Some(video) = self.playing.clone()
        {
            let core = Core::get(cx);
            let fonts = folder(&core).unwrap_or_else(|_| core.data.clone());
            self.glimpse = Some(cx.new(|cx| Glimpse::new(video, fonts, at, cx)));
        }
        if let Some(glimpse) = &self.glimpse {
            glimpse.update(cx, |glimpse, _| glimpse.look(at));
        }
        cx.notify();
    }

    pub(super) fn set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.volume = volume.clamp(0., 1.);
        self.set("volume", &format!("{:.0}", self.volume * 100.));
        if self.muted {
            self.toggle_mute(cx);
        }
        Core::get(cx).store.set_setting("volume", &format!("{:.2}", self.volume)).ok();
        self.show_controls(cx);
    }

    pub(super) fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.muted = !self.muted;
        self.set("mute", if self.muted { "yes" } else { "no" });
        self.show_controls(cx);
    }

    pub(super) fn set_delay(&mut self, seconds: f64, cx: &mut Context<Self>) {
        self.subtitle_delay = (seconds * 10.).round() / 10.;
        self.set("sub-delay", &self.subtitle_delay.to_string());
        let core = Core::get(cx);
        core.store.set_setting(&format!("player.delay:{}", self.work.key), &self.subtitle_delay.to_string()).ok();
        self.show_controls(cx);
    }

    pub(super) fn set_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        if let Some(party) = self.party() {
            party.act(Act::Speed(speed));
            return self.show_controls(cx);
        }
        self.speed = speed;
        self.set("speed", &speed.to_string());
        keep_choice(&Core::get(cx), &self.work, "speed", &speed.to_string());
        self.show_controls(cx);
    }

    pub(super) fn speed_now(&self) -> f64 {
        self.party().map_or(self.speed, |party| party.scene().speed)
    }

    fn change_speed(&mut self, up: bool, cx: &mut Context<Self>) {
        let mut speeds = SPEEDS.into_iter();
        let now = self.speed_now();
        let next = if up { speeds.find(|speed| *speed > now) } else { speeds.rev().find(|speed| *speed < now) };
        if let Some(speed) = next {
            self.set_speed(speed, cx);
            say(format!("{speed}×"), cx);
        }
    }

    pub(super) fn hold(&mut self, cx: &mut Context<Self>) {
        self.was_held = false;
        if self.state.paused || self.opening || self.shared.is_some() {
            return;
        }
        self.holding = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(450)).await;
            this.update(cx, |player, cx| {
                (player.held, player.was_held) = (true, true);
                player.set("speed", &(player.speed * 2.).to_string());
                cx.notify();
            })
            .ok();
        });
    }

    pub(super) fn let_go(&mut self, cx: &mut Context<Self>) {
        self.holding = Task::ready(());
        if std::mem::take(&mut self.held) {
            self.set("speed", &self.speed.to_string());
            cx.notify();
        }
    }

    fn save_picture(&mut self, cx: &mut Context<Self>) {
        let Some(mpv) = &self.mpv else { return };
        let name = format!("{} {} {}", self.work.title, self.entry().label(self.work.kind), clock(self.state.position));
        let name: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        match pictures() {
            Ok(folder) => {
                let saved = mpv.save_picture(&folder.join(format!("{name}.png")).to_string_lossy());
                cx.spawn(async move |_, cx| {
                    let told = match saved.await {
                        Ok(Ok(())) => format!("Saved to {}.", folder.display()),
                        Ok(Err(error)) => format!("The picture was not saved. {error}"),
                        Err(_) => return,
                    };
                    cx.update(|cx| say(told, cx));
                })
                .detach();
            }
            Err(error) => say(format!("The picture was not saved. {error}"), cx),
        }
    }

    pub(super) fn set_shape(&mut self, shape: Shape, cx: &mut Context<Self>) {
        self.shape = shape;
        self.set("panscan", if shape == Shape::Filled { "1" } else { "0" });
        self.set("keepaspect", if shape == Shape::Stretched { "no" } else { "yes" });
        cx.notify();
    }

    pub(super) fn touched(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.pointer, event.position) != event.position {
            (self.alone, self.pointer_hidden) = (0, false);
            self.show_controls(cx);
        }
    }

    pub(super) fn show_controls(&mut self, cx: &mut Context<Self>) {
        self.controls = true;
        self.lift(cx);
        cx.notify();
        self.hiding = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(2800)).await;
                let stay = this.update(cx, |player, cx| {
                    player.controls =
                        player.is_paused() || player.panel || player.frame.is_none() || player.dragged.is_some();
                    if !player.controls {
                        player.peek = None;
                        player.lift(cx);
                        cx.notify();
                    }
                    player.controls
                });
                if !stay.unwrap_or(false) {
                    return;
                }
            }
        });
    }

    pub(super) fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        self.alone = 0;
        let at = self.place();
        match event.keystroke.key.as_str() {
            "space" | "k" | "enter" => self.toggle_pause(cx),
            "left" => self.seek(at - step(&Core::get(cx)), cx),
            "right" => self.seek(at + step(&Core::get(cx)), cx),
            "j" | "pageup" => self.seek(at - 10., cx),
            "l" | "pagedown" => self.seek(at + 10., cx),
            "up" => self.set_volume(self.volume + 0.05, cx),
            "down" => self.set_volume(self.volume - 0.05, cx),
            "m" => self.toggle_mute(cx),
            "f" => window.toggle_fullscreen(),
            "z" => self.set_delay(self.subtitle_delay - 0.1, cx),
            "x" => self.set_delay(self.subtitle_delay + 0.1, cx),
            "n" => self.open_beside(true, cx),
            "p" => self.open_beside(false, cx),
            "[" => self.change_speed(false, cx),
            "]" => self.change_speed(true, cx),
            "s" => self.save_picture(cx),
            "i" => self.change_window(window, cx),
            "v" if self.shared.is_some() => together::toggle_mic(cx),
            "c" if self.shared.is_some() => self.open_chat(true, window, cx),
            "," | "." if self.state.paused && self.shared.is_none() => {
                let step = if event.keystroke.key == "," { "frame-back-step" } else { "frame-step" };
                self.mpv.iter().for_each(|mpv| mpv.command(&[step]));
            }
            key => match key.parse::<u8>() {
                Ok(tenth) if tenth < 10 => self.seek(self.state.duration * tenth as f64 / 10., cx),
                _ => return,
            },
        }
        cx.stop_propagation();
    }

    pub(super) fn open_chat(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.chatting = open;
        if open {
            self.chat.update(cx, |chat, cx| chat.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub(super) fn change_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = false;
        if self.small { pop_in(cx.entity(), window, cx) } else { pop_out(window, cx) }
    }

    pub(super) fn open_elsewhere(&mut self, cx: &mut Context<Self>) {
        let Some(video) = &self.playing else { return };
        let here = PathBuf::from(&video.url);
        let path = if here.is_file() {
            here
        } else {
            let title = format!("{} · {}", self.work.title, self.entry().label(self.work.kind));
            let path = Core::get(cx).data.join("playing.m3u");
            if let Err(error) = std::fs::write(&path, playlist(video, &title)) {
                return say(error.to_string(), cx);
            }
            path
        };
        self.set("pause", "yes");
        cx.open_with_system(&path);
    }
}
