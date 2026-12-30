use super::*;

impl Root {
    pub(super) fn fold(&mut self, cx: &mut Context<Self>) {
        self.folded = !self.folded;
        self.peek = Peek::Away;
        FOLDED.store(self.folded, Ordering::Relaxed);
        if let Err(error) = Core::get(cx).store.set_setting("look.folded", if self.folded { "1" } else { "0" }) {
            log::error!("remembering the sidebar: {error}");
        }
        cx.refresh_windows();
    }

    fn peek(&mut self, out: bool, cx: &mut Context<Self>) {
        self.peek = if out { Peek::Out } else { Peek::Leaving };
        self.leaving = if out {
            Task::ready(())
        } else {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                this.update(cx, |root, cx| {
                    root.peek = Peek::Away;
                    cx.notify();
                })
                .ok();
            })
        };
        cx.notify();
    }

    fn place(&self, (tab, label, name): Place, cx: &App) -> Stateful<Div> {
        Self::row(label, name, self.tab == tab, cx).on_click(move |_, window, cx| go(Route::Tab(tab), window, cx))
    }

    fn row(label: &'static str, name: &'static str, on: bool, cx: &App) -> Stateful<Div> {
        let colors = palette(cx);
        let over = if on { transparent_black() } else { colors.text.opacity(0.06) };
        stepped(pressable(div().id(label), label, cx), transparent_black(), over)
            .aria_selected(on)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(42.))
            .px(px(10.))
            .text_size(px(14.))
            .whitespace_nowrap()
            .font_weight(if on { FontWeight::BOLD } else { FontWeight::MEDIUM })
            .text_color(if on { colors.text } else { colors.muted })
            .hover(|s| s.text_color(colors.text))
            .active(|s| s.opacity(0.7))
            .child(icon(name, 24., if on { colors.accent } else { colors.muted }))
            .child(label)
    }

    pub(super) fn sidebar(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let safe = window.insets().safe_area;
        let search = stepped(pressable(div().id("search"), "Search", cx), colors.raised, colors.text.opacity(0.06))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(42.))
            .px(px(10.))
            .text_size(px(14.))
            .text_color(colors.muted)
            .child(icon("search", 24., colors.muted))
            .child(div().flex_1().child("Search"))
            .child(
                div()
                    .px(px(8.))
                    .bg(colors.line)
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .whitespace_nowrap()
                    .child(if cfg!(target_os = "macos") { "⌘F" } else { "Ctrl F" }),
            )
            .on_click(|_, window, cx| search(window, cx));
        let label = if self.folded { "Keep the sidebar" } else { "Hide the sidebar" };
        let toggle = icon_button("fold", "panel-left", label, cx)
            .size(px(38.))
            .flex_none()
            .on_click(cx.listener(|root, _, _, cx| root.fold(cx)));
        let groups: [&[Place]; 3] = [&TABS, &KEEPING, &RUNNING];
        let mut top = 0.;
        let mut at = None;
        for (ix, group) in groups.iter().enumerate() {
            for place in *group {
                if place.0 == self.tab {
                    at = Some(top);
                }
                top += PLACE;
            }
            top += GROUP + if ix == 0 { PLACE * 2. } else { 0. };
        }
        let mark = at.map(|at| {
            let ground = block(colors.accent.opacity(0.16), STEP);
            div().absolute().left_0().right_0().h(px(42.)).child(ground).with_spring(
                "mark",
                SpringAnimation::new(SNAPPY).to(at),
                |el, at| el.top(px(at)),
            )
        });
        let places = div().relative().flex().flex_col().gap(px(GROUP)).children(mark).children(
            groups.into_iter().enumerate().map(|(ix, group)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(PLACE - 42.))
                    .pb(px(PLACE - 42.))
                    .children(group.iter().map(|place| self.place(*place, cx)))
                    .when(ix == 0, |el| {
                        el.child(
                            Self::row("Surprise me", "dice", false, cx)
                                .on_click(|_, window, cx| pages::surprise::open(window, cx)),
                        )
                        .child(
                            Self::row("Together", "users", false, cx)
                                .on_click(|_, window, cx| pages::together::open(None, window, cx)),
                        )
                    })
            }),
        );
        let name =
            div().flex().flex_1().items_center().h_full().child(icon("komado", 24., colors.accent).ml(px(9.))).child(
                div()
                    .flex_1()
                    .pl(px(12.))
                    .font_family(DISPLAY)
                    .text_size(px(30.))
                    .line_height(px(30.))
                    .whitespace_nowrap()
                    .text_color(colors.text)
                    .child("Komado"),
            );
        let name = if has_titlebar(window) { handle(name) } else { name };
        let name = div().flex().flex_none().items_center().h(px(62.)).pl(px(5.)).child(toggle).child(name);
        div()
            .id("sidebar")
            .flex_none()
            .w(SIDEBAR)
            .h_full()
            .pt(safe.top + px(4.))
            .px(px(12.))
            .pb(px(16.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .bg(colors.surface)
            .child(steer::area(Area::Open))
            .border_r_1()
            .border_color(colors.line)
            .child(name)
            .child(search)
            .child(div().flex_none().h(px(18.)))
            .child(places)
    }

    pub(super) fn edge(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let out = self.peek == Peek::Out;
        let sidebar = (self.peek != Peek::Away).then(|| {
            let shadow = BoxShadow::new(px(8.), px(0.), colors.shadow).blur_radius(px(32.));
            let sidebar = self.sidebar(window, cx).shadow(vec![shadow]);
            div().absolute().top_0().h_full().child(sidebar).with_spring(
                "peek",
                SpringAnimation::new(SNAPPY).to(if out { 1f32 } else { 0. }).from(0.),
                |el, t| el.left((SIDEBAR + px(40.)) * (t.min(1.) - 1.)),
            )
        });
        let grip = div().absolute().left(px(3.)).top(relative(0.5)).mt(px(-13.)).flex().flex_col().gap(px(4.));
        let grip = grip.children((0..3).map(|_| div().size(px(4.)).bg(colors.text.opacity(0.3))));
        div()
            .id("edge")
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(if out { SIDEBAR + px(28.) } else { px(20.) })
            .child(grip)
            .occlude()
            .children(sidebar)
            .when(self.peek == Peek::Away, |el| el.on_click(cx.listener(|root, _, _, cx| root.fold(cx))))
            .on_hover(cx.listener(|root, over, _, cx| root.peek(*over, cx)))
    }

    pub(super) fn titlebar(&self, immersive: bool, narrow: bool, window: &Window, cx: &App) -> impl IntoElement {
        const CONTROL: Pixels = px(46.);
        let colors = palette(cx);
        let beside = if immersive || narrow || self.folded { px(0.) } else { SIDEBAR };
        let control = |label: &'static str, name: &'static str, area: WindowControlArea, act: fn(&mut Window)| {
            let closes = matches!(area, WindowControlArea::Close);
            div()
                .id(label)
                .role(Role::Button)
                .aria_label(label)
                .flex()
                .items_center()
                .justify_center()
                .w(CONTROL)
                .h_full()
                .window_control_area(area)
                .hover(move |s| s.bg(if closes { VERMILION } else { colors.text.opacity(0.12) }))
                .child(icon(name, 24., colors.text))
                .when(cfg!(not(target_os = "windows")), |el| el.on_click(move |_, window, _| act(window)))
        };
        let hides = immersive && !matches!(self.stack.last(), Some(Page::Welcome(_)));
        let grow = if window.is_maximized() { "Restore" } else { "Maximise" };
        let shown = div()
            .id("titlebar")
            .relative()
            .size_full()
            .flex()
            .when(hides, |el| el.opacity(0.).hover(|s| s.opacity(1.)))
            .child(scrim(180., colors.bg, 0.8))
            .child(handle(div().relative().flex_1().h_full()))
            .child(control("Minimise", "minus", WindowControlArea::Min, |window| window.minimize_window()))
            .child(control(grow, "square", WindowControlArea::Max, |window| window.zoom_window()))
            .child(control("Close", "x", WindowControlArea::Close, |window| window.remove_window()));
        let shield = div().absolute().top_0().right_0().h_full().w(CONTROL * 3.).occlude();
        div().absolute().top_0().left(beside).right_0().h(TITLEBAR).child(shield).child(shown)
    }

    pub(super) fn bar(&self, window: &Window, cx: &App) -> impl IntoElement {
        const HEIGHT: Pixels = px(62.);
        const NAMED: Pixels = px(108.);
        const SEARCH: Tab = Tab::Browse;
        let colors = palette(cx);
        let safe = window.insets().safe_area;
        let room = window.viewport_size().width - safe.left - safe.right - NAMED - HEIGHT - px(48.);
        let bare = (room / (TABS.len() - 1) as f32).clamp(px(35.), px(58.));
        let float = |el: Div| {
            el.relative()
                .h(HEIGHT)
                .shadow(vec![BoxShadow::new(px(0.), px(8.), colors.shadow).blur_radius(px(28.))])
                .child(framed(colors.surface, colors.line, LARGE))
        };
        let tabs = TABS.iter().enumerate().map(|(ix, place)| {
            let (tab, label, name) = *place;
            let on = self.tab == tab;
            let ground = if on { colors.accent } else { transparent_black() };
            stepped(pressable(div().id(label), label, cx), ground, transparent_black())
                .aria_selected(on)
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .h_full()
                .active(|s| s.opacity(0.8))
                .text_size(px(14.))
                .font_weight(FontWeight::BOLD)
                .text_color(colors.on_accent)
                .child(icon(name, 24., if on { colors.on_accent } else { colors.muted }))
                .when(on, |el| el.child(label))
                .on_click(move |_, window, cx| go(Route::Tab(tab), window, cx))
                .with_spring(("tab", ix), SpringAnimation::new(SNAPPY).to(if on { 1f32 } else { 0. }), move |el, t| {
                    let t = t.clamp(0., 1.);
                    el.w(bare + (NAMED - bare) * t)
                })
        });
        let searching = self.tab == SEARCH;
        let search = pressable(div().id("search"), "Search", cx);
        let search = stepped(search, if searching { colors.accent } else { transparent_black() }, transparent_black());
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .block_mouse_except_scroll()
            .child(steer::area(Area::Fixed))
            .pt(px(32.))
            .pb(safe.bottom.max(px(6.)) + px(8.))
            .child(scrim(0., colors.bg, 0.94))
            .child(
                div()
                    .relative()
                    .flex()
                    .justify_center()
                    .gap(px(8.))
                    .child(float(div().flex().p(px(4.))).children(tabs))
                    .child(
                        float(div().w(HEIGHT).p(px(4.))).child(
                            search
                                .aria_selected(searching)
                                .flex()
                                .items_center()
                                .justify_center()
                                .size_full()
                                .active(|s| s.opacity(0.8))
                                .child(icon("search", 24., if searching { colors.on_accent } else { colors.text }))
                                .on_click(|_, window, cx| go(Route::Tab(SEARCH), window, cx)),
                        ),
                    ),
            )
    }
}

pub fn handle(el: Div) -> Div {
    let el = el.window_control_area(WindowControlArea::Drag);
    if cfg!(target_os = "windows") {
        return el;
    }
    el.on_mouse_down(MouseButton::Left, |event, window, _| match event.click_count {
        2 => window.titlebar_double_click(),
        _ => window.start_window_move(),
    })
}
