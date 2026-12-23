//! What appears over the pages: menus, small forms, and a line that says something happened.

use crate::app;
use crate::input::{FieldEvent, TextField};
use crate::pages::browse::field;
use crate::pixel::{LARGE, framed};
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::{rc::Rc, time::Duration};

type Act = Rc<dyn Fn(&mut Window, &mut App)>;
type Items = Rc<dyn Fn(&App) -> Vec<Item>>;
type Submit = Rc<dyn Fn(Vec<String>, &mut Window, &mut App)>;

/// A line of a menu.
pub struct Item {
    label: SharedString,
    icon: &'static str,
    on: bool,
    /// The menu stays open, for choosing several.
    stays: bool,
    act: Act,
}

impl Item {
    pub fn new(
        label: impl Into<SharedString>,
        icon: &'static str,
        act: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { label: label.into(), icon, on: false, stays: false, act: Rc::new(act) }
    }

    /// One of several choices.
    pub fn choice(label: impl Into<SharedString>, on: bool, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { on, ..Self::new(label, "", act) }
    }

    /// Something that is on or off.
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
    /// A view of its own, in the middle of a window and along the bottom of a phone.
    Dialog(AnyView),
}

pub struct Overlay {
    focus: FocusHandle,
    layer: Option<Layer>,
    /// Counts what was opened, so each plays its entrance.
    visit: usize,
    said: Option<SharedString>,
    silence: Task<()>,
}

/// Opens a menu beside the pointer, or along the bottom of a phone. `items` is asked again whenever it
/// is drawn, so what is on stays right.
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

/// Opens a view over the page.
pub fn dialog(view: impl Into<AnyView>, window: &Window, cx: &mut App) {
    let layer = Layer::Dialog(view.into());
    app::with_overlay(window, cx, move |overlay, window, cx| overlay.open(layer, window, cx));
}

pub fn close(window: &Window, cx: &mut App) {
    app::with_overlay(window, cx, |overlay, window, cx| {
        overlay.close(window, cx);
    });
}

/// A box to type into: its placeholder, what it starts with, and whether to hide it.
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

/// Asks for a few lines of text.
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

/// Says something at the foot of the window for a moment.
pub fn say(text: impl Into<SharedString>, cx: &mut App) {
    let text = text.into();
    app::with_overlay_later(cx, move |overlay, cx| {
        overlay.said = Some(text);
        overlay.silence = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(3600)).await;
            this.update(cx, |overlay, cx| {
                overlay.said = None;
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    });
}

impl Overlay {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { focus: cx.focus_handle(), layer: None, visit: 0, said: None, silence: Task::ready(()) }
    }

    fn open(&mut self, layer: Layer, window: &mut Window, cx: &mut Context<Self>) {
        self.layer = Some(layer);
        self.visit += 1;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// True when there was something to close.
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
        // Deferred: it may open another.
        window.defer(cx, move |window, cx| submit(texts, window, cx));
    }

    fn menu(&self, menu: &Menu, narrow: bool, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let items = (menu.items)(cx).into_iter().enumerate().map(|(ix, item)| {
            let Item { label, icon: name, on, stays, act } = item;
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
        let surface = |body: Div| {
            div()
                .occlude()
                .relative()
                .flex()
                .flex_col()
                .shadow(vec![BoxShadow::new(px(0.), px(12.), colors.shadow).blur_radius(px(40.))])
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
                        surface(body).w_full().max_w(px(760.)).max_h(room * 0.92),
                        if sheet { 40. } else { -10. },
                    ))
                    .into_any_element(),
                Layer::Menu(_) if sheet => div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .child(moved(
                        surface(body).max_h(room * 0.75).px(px(10.)).pt(px(10.)).pb(insets.bottom + px(14.)),
                        40.,
                    ))
                    .into_any_element(),
                Layer::Menu(menu) => anchored()
                    .position(menu.at)
                    .snap_to_window_with_margin(px(12.))
                    .child(moved(surface(body).w(px(270.)).max_h(room * 0.6).p(px(6.)), -6.))
                    .into_any_element(),
                Layer::Form(_) => div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(insets.top + (room - insets.bottom) * 0.16)
                    .flex()
                    .justify_center()
                    .px(px(16.))
                    .child(moved(surface(body).w_full().max_w(px(440.)).p(px(12.)), -10.))
                    .into_any_element(),
            };
            div().absolute().inset_0().child(shade).child(placed)
        });
        let said = self.said.clone().map(|text| {
            div()
                .absolute()
                .left_0()
                .right_0()
                // Over the bar for choosing and the controls of what is read or watched.
                .bottom(safe_bottom(window) + px(56.))
                .flex()
                .justify_center()
                .px(px(20.))
                .child(
                    surface(div().child(text.clone()))
                        .id("said")
                        .role(Role::Status)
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
