use crate::app;
use crate::core::Core;
use crate::input::field::{FieldEvent, TextField};
use crate::input::steer::{self, Area};
use crate::look::pixel::{LARGE, framed};
use crate::look::theme::palette;
use crate::look::ui::*;
use crate::pages::browse::field;
use anyhow::Result;
use gpui::{prelude::*, *};
use std::{rc::Rc, time::Duration};

type Act = Rc<dyn Fn(&mut Window, &mut App)>;
type Items = Rc<dyn Fn(&App) -> Vec<Item>>;
type Submit = Rc<dyn Fn(Vec<String>, &mut Window, &mut App)>;
type Back = Box<dyn FnOnce(&Core) -> Result<()>>;
type After = Box<dyn FnOnce(&Core) + Send>;
type Proposal = (&'static str, Box<dyn FnOnce(&mut Window, &mut App)>);

const SAID: Duration = Duration::from_millis(3600);
const OFFERED: Duration = Duration::from_secs(8);
const PROPOSED: Duration = Duration::from_secs(20);

struct Said {
    text: SharedString,
    back: Option<Back>,
    after: Option<After>,
    proposal: Option<Proposal>,
}

pub struct Item {
    label: SharedString,
    icon: &'static str,
    swatch: Option<Hsla>,
    on: bool,
    stays: bool,
    act: Act,
}

impl Item {
    pub fn new(
        label: impl Into<SharedString>,
        icon: &'static str,
        act: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { label: label.into(), icon, swatch: None, on: false, stays: false, act: Rc::new(act) }
    }

    pub fn choice(label: impl Into<SharedString>, on: bool, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { on, ..Self::new(label, "", act) }
    }

    pub fn color(
        label: impl Into<SharedString>,
        color: Hsla,
        on: bool,
        act: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { swatch: Some(color), ..Self::choice(label, on, act) }
    }

    pub fn toggle(label: impl Into<SharedString>, on: bool, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { stays: true, ..Self::choice(label, on, act) }
    }
}

struct Menu {
    title: SharedString,
    at: Point<Pixels>,
    items: Items,
}

struct Form {
    title: SharedString,
    about: SharedString,
    fields: Vec<Entity<TextField>>,
    action: SharedString,
    submit: Submit,
    _typed: Vec<Subscription>,
}

enum Layer {
    Menu(Menu),
    Form(Form),
    Dialog(AnyView),
}

pub struct Overlay {
    focus: FocusHandle,
    layer: Option<Layer>,
    visit: usize,
    said: Option<Said>,
    silence: Task<()>,
}

pub fn menu(
    title: impl Into<SharedString>,
    at: Point<Pixels>,
    window: &Window,
    cx: &mut App,
    items: impl Fn(&App) -> Vec<Item> + 'static,
) {
    let layer = Layer::Menu(Menu { title: title.into(), at, items: Rc::new(items) });
    app::with_overlay(window, cx, move |overlay, window, cx| overlay.open(layer, window, cx));
}

pub fn dialog(view: impl Into<AnyView>, window: &Window, cx: &mut App) {
    let layer = Layer::Dialog(view.into());
    app::with_overlay(window, cx, move |overlay, window, cx| overlay.open(layer, window, cx));
}

pub fn close(window: &Window, cx: &mut App) {
    app::with_overlay(window, cx, |overlay, window, cx| {
        overlay.close(window, cx);
    });
}

pub struct Ask {
    pub hint: &'static str,
    pub text: String,
    pub secret: bool,
}

impl Ask {
    pub fn new(hint: &'static str) -> Self {
        Self { hint, text: String::new(), secret: false }
    }
}

pub fn form(
    title: impl Into<SharedString>,
    about: impl Into<SharedString>,
    asks: Vec<Ask>,
    action: impl Into<SharedString>,
    window: &Window,
    cx: &mut App,
    submit: impl Fn(Vec<String>, &mut Window, &mut App) + 'static,
) {
    let (title, about, action) = (title.into(), about.into(), action.into());
    app::with_overlay(window, cx, move |overlay, window, cx| {
        let fields: Vec<_> = asks
            .into_iter()
            .map(|ask| {
                cx.new(|cx| {
                    let mut field = TextField::new(ask.hint, cx);
                    field.secret = ask.secret;
                    field.set_text(ask.text, window, cx);
                    field
                })
            })
            .collect();
        let typed = fields.iter().map(|field| {
            cx.subscribe_in(field, window, |overlay: &mut Overlay, _, event, window, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    overlay.submit(window, cx);
                }
            })
        });
        let form = Form { title, about, action, submit: Rc::new(submit), _typed: typed.collect(), fields };
        let first = form.fields.first().map(|field| field.focus_handle(cx));
        overlay.open(Layer::Form(form), window, cx);
        if let Some(first) = first {
            window.focus(&first, cx);
        }
    });
}

pub fn say(text: impl Into<SharedString>, cx: &mut App) {
    let text = text.into();
    app::with_overlay_later(cx, move |overlay, cx| {
        overlay.tell(Said { text, back: None, after: None, proposal: None }, SAID, cx)
    });
}

pub fn propose(
    text: impl Into<SharedString>,
    label: &'static str,
    act: impl FnOnce(&mut Window, &mut App) + 'static,
    cx: &mut App,
) {
    let said = Said { text: text.into(), back: None, after: None, proposal: Some((label, Box::new(act))) };
    app::with_overlay_later(cx, move |overlay, cx| overlay.tell(said, PROPOSED, cx));
}

pub fn offer(
    text: impl Into<SharedString>,
    back: impl FnOnce(&Core) -> Result<()> + 'static,
    after: impl FnOnce(&Core) + Send + 'static,
    cx: &mut App,
) {
    let said = Said { text: text.into(), back: Some(Box::new(back)), after: Some(Box::new(after)), proposal: None };
    app::with_overlay_later(cx, move |overlay, cx| overlay.tell(said, OFFERED, cx));
}

impl Overlay {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.on_app_quit(|overlay: &mut Self, cx| {
            if let Some(after) = overlay.said.take().and_then(|said| said.after) {
                after(&Core::get(cx));
            }
            async {}
        })
        .detach();
        Self { focus: cx.focus_handle(), layer: None, visit: 0, said: None, silence: Task::ready(()) }
    }

    fn tell(&mut self, said: Said, during: Duration, cx: &mut Context<Self>) {
        self.fall_silent(cx);
        self.said = Some(said);
        self.silence = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(during).await;
            this.update(cx, |overlay, cx| overlay.fall_silent(cx)).ok();
        });
    }

    fn fall_silent(&mut self, cx: &mut Context<Self>) {
        if let Some(after) = self.said.take().and_then(|said| said.after) {
            let core = Core::get(cx);
            blocking::unblock(move || after(&core)).detach();
        }
        cx.notify();
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(back) = self.said.as_mut().and_then(|said| said.back.take()) else { return };
        self.said = None;
        match back(&Core::get(cx)) {
            Ok(()) => say("Put back as it was.", cx),
            Err(error) => say(format!("It could not be put back. {error}"), cx),
        }
        app::refresh(cx);
        cx.notify();
    }

    fn accept(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some((_, act)) = self.said.take().and_then(|said| said.proposal) {
            window.defer(cx, act);
        }
        cx.notify();
    }

    fn open(&mut self, layer: Layer, window: &mut Window, cx: &mut Context<Self>) {
        self.layer = Some(layer);
        self.visit += 1;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn close(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.layer.take().is_none() {
            return false;
        }
        app::refocus(window, cx);
        cx.notify();
        true
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Layer::Form(form)) = &self.layer else { return };
        let texts = form.fields.iter().map(|field| field.read(cx).text().trim().to_owned()).collect();
        let submit = form.submit.clone();
        self.close(window, cx);
        window.defer(cx, move |window, cx| submit(texts, window, cx));
    }

    fn menu(&self, menu: &Menu, narrow: bool, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let items = (menu.items)(cx).into_iter().enumerate().map(|(ix, item)| {
            let Item { label, icon: name, swatch, on, stays, act } = item;
            pressable(div().id(("item", ix)), label.clone(), cx)
                .aria_selected(on)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(12.))
                .h(px(if narrow { 50. } else { 42. }))
                .px(px(12.))
                .rounded(RADIUS)
                .hover(|s| s.bg(colors.raised))
                .active(|s| s.opacity(0.7))
                .text_size(px(15.))
                .font_weight(FontWeight::MEDIUM)
                .when(!name.is_empty(), |el| el.child(icon(name, 24., colors.muted)))
                .children(swatch.map(|color| div().flex_none().m(px(3.)).size(px(18.)).bg(color)))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .when(on, |el| el.child(icon("check", 24., colors.accent)))
                .on_click(cx.listener(move |overlay, _, window, cx| {
                    if !stays {
                        overlay.close(window, cx);
                    }
                    let act = act.clone();
                    window.defer(cx, move |window, cx| act(window, cx));
                    cx.notify();
                }))
        });
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .px(px(16.))
                    .pt(px(8.))
                    .pb(px(8.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .text_color(colors.muted)
                    .child(menu.title.clone()),
            )
            .child(div().id("items").flex().flex_col().overflow_y_scroll().restrict_scroll_to_axis().children(items))
    }

    fn form(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(10.))
            .child(heading(form.title.clone(), cx))
            .when(!form.about.is_empty(), |el| {
                el.child(
                    div().text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(form.about.clone()),
                )
            })
            .children(form.fields.iter().map(|entry| field("pencil", entry, cx)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .pt(px(4.))
                    .child(button("cancel", "Cancel", None, Tone::Quiet, cx).on_click(cx.listener(
                        |overlay, _, window, cx| {
                            overlay.close(window, cx);
                        },
                    )))
                    .child(
                        button("submit", form.action.clone(), None, Tone::Primary, cx)
                            .on_click(cx.listener(|overlay, _, window, cx| overlay.submit(window, cx))),
                    ),
            )
    }
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let narrow = compact(window);
        let insets = window.insets().effective();
        let surface = |area: Area, body: Div| {
            div()
                .occlude()
                .relative()
                .flex()
                .flex_col()
                .shadow(vec![BoxShadow::new(px(0.), px(12.), colors.shadow).blur_radius(px(40.))])
                .child(steer::area(area))
                .child(framed(colors.surface, colors.line, LARGE))
                .child(body)
        };
        let enter = Animation::new(Duration::from_millis(200)).with_easing(ease_out_quint());
        let layer = self.layer.as_ref().map(|layer| {
            let (body, sheet) = match layer {
                Layer::Menu(menu) => (self.menu(menu, narrow, cx), narrow),
                Layer::Form(form) => (self.form(form, cx), false),
                Layer::Dialog(view) => (div().flex().flex_col().min_h_0().child(view.clone()), narrow),
            };
            let room = window.viewport_size().height;
            let shade = div()
                .id("shade")
                .absolute()
                .inset_0()
                .occlude()
                .when(sheet || !matches!(layer, Layer::Menu(_)), |el| el.bg(black().opacity(0.55)))
                .on_click(cx.listener(|overlay, _, window, cx| {
                    overlay.close(window, cx);
                }))
                .on_aux_click(cx.listener(|overlay, _, window, cx| {
                    overlay.close(window, cx);
                }));
            let moved = |el: Div, by: f32| {
                el.with_animation(("overlay", self.visit), enter.clone(), move |el, t| {
                    el.opacity(t).top(px(by * (1. - t)))
                })
            };
            let placed = match layer {
                Layer::Dialog(_) => div()
                    .absolute()
                    .inset_0()
                    .pt(insets.top)
                    .flex()
                    .justify_center()
                    .map(|el| if sheet { el.items_end() } else { el.items_center().p(px(24.)) })
                    .child(moved(
                        surface(Area::Over, body).w_full().max_w(px(760.)).max_h(room * 0.92),
                        if sheet { 40. } else { -10. },
                    ))
                    .into_any_element(),
                Layer::Menu(_) if sheet => div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .child(moved(
                        surface(Area::Over, body)
                            .max_h(room * 0.75)
                            .px(px(10.))
                            .pt(px(10.))
                            .pb(insets.bottom + px(14.)),
                        40.,
                    ))
                    .into_any_element(),
                Layer::Menu(menu) => anchored()
                    .position(menu.at)
                    .snap_to_window_with_margin(px(12.))
                    .child(moved(surface(Area::Over, body).w(px(270.)).max_h(room * 0.6).p(px(6.)), -6.))
                    .into_any_element(),
                Layer::Form(_) => div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(insets.top + (room - insets.bottom) * 0.16)
                    .flex()
                    .justify_center()
                    .px(px(16.))
                    .child(moved(surface(Area::Over, body).w_full().max_w(px(440.)).p(px(12.)), -10.))
                    .into_any_element(),
            };
            div().absolute().inset_0().child(shade).child(placed)
        });
        let said = self.said.as_ref().map(|said| {
            let text = said.text.clone();
            let undo = said.back.is_some().then(|| {
                button("undo", "Undo", None, Tone::Quiet, cx)
                    .on_click(cx.listener(|overlay, _, _, cx| overlay.undo(cx)))
            });
            let accept = said.proposal.as_ref().map(|(label, _)| {
                button("accept", *label, None, Tone::Primary, cx)
                    .on_click(cx.listener(|overlay, _, window, cx| overlay.accept(window, cx)))
            });
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(safe_bottom(window) + px(56.))
                .flex()
                .justify_center()
                .px(px(20.))
                .child(
                    surface(
                        Area::Fixed,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .child(div().flex_1().min_w_0().child(text.clone()))
                            .children(undo)
                            .children(accept),
                    )
                    .id("said")
                    .role(Role::Status)
                    .min_w_0()
                    .max_w(px(520.))
                    .px(px(20.))
                    .py(px(12.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM),
                )
                .with_animation(ElementId::Name(text), enter.clone(), |el, t| el.opacity(t))
        });
        div()
            .id("overlay")
            .track_focus(&self.focus)
            .absolute()
            .when(layer.is_some() || said.is_some(), |el| el.inset_0())
            .text_color(colors.text)
            .children(layer)
            .children(said)
    }
}
