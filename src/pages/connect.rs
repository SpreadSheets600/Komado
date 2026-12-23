//! Signing in to a site that wants an app or a token made there first, step by step.

use crate::app::refresh;
use crate::core::Core;
use crate::input::TextField;
use crate::overlay::{self, dialog, say};
use crate::pages::{browse::field, tracking::welcome};
use crate::pixel::{STEP, block, framed};
use crate::theme::{DISPLAY, palette};
use crate::trackers::{self, Account, Service, Way};
use crate::ui::*;
use anyhow::Result;
use gpui::{prelude::*, *};

/// Opens it for a site whose way in is the browser or a token.
pub fn open(service: Service, window: &Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let blank = |hint: &'static str, secret: bool, cx: &mut Context<Connect>| {
            cx.new(|cx| {
                let mut field = TextField::new(hint, cx);
                field.secret = secret;
                field
            })
        };
        Connect {
            service,
            known: Core::get(cx).store.setting(&client(service)).filter(|id| !id.is_empty()),
            id: blank("Its ID", false, cx),
            secret: blank("Its secret", true, cx),
            token: blank("Token", true, cx),
            state: State::Asks,
        }
    });
    dialog(view, window, cx);
}

/// The setting with the number of the app someone registered.
fn client(service: Service) -> String {
    format!("client.{}", service.name())
}

/// Goes to the site in the browser, and waits for the answer it sends back.
pub fn visit(service: Service, client: String, secret: String, cx: &App) -> Task<Result<Account>> {
    let core = Core::get(cx);
    cx.spawn(async move |cx| {
        let visit = blocking::unblock(move || trackers::visit(service, &client, &secret)).await?;
        cx.update(|cx| cx.open_url(&visit.url));
        blocking::unblock(move || trackers::finish(&core, visit)).await
    })
}

enum State {
    Asks,
    /// Someone is in their browser, or the site is.
    Waits(&'static str),
    Failed(String),
}

struct Connect {
    service: Service,
    /// The number given the last time.
    known: Option<String>,
    id: Entity<TextField>,
    secret: Entity<TextField>,
    token: Entity<TextField>,
    state: State,
}

impl Connect {
    fn fail(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.state = State::Failed(text.into());
        cx.notify();
    }

    /// Waits for the account, whether or not this is still open by then.
    fn follow(&mut self, text: &'static str, window: &Window, cx: &mut Context<Self>, account: Task<Result<Account>>) {
        self.state = State::Waits(text);
        cx.notify();
        let (service, handle) = (self.service, window.window_handle());
        cx.spawn(async move |this, cx| {
            let found = account.await;
            cx.update(|cx| {
                match found {
                    Ok(account) => {
                        if this.upgrade().is_some() {
                            handle.update(cx, |_, window, cx| overlay::close(window, cx)).ok();
                        }
                        welcome(service)(account, cx);
                    }
                    Err(error) => {
                        let text = error.to_string();
                        if this.update(cx, |connect, cx| connect.fail(text.clone(), cx)).is_err() {
                            say(text, cx);
                        }
                    }
                }
                refresh(cx);
            });
        })
        .detach();
    }

    /// Goes to the browser with the number of the app made there.
    fn browse(&mut self, window: &Window, cx: &mut Context<Self>) {
        let typed = |field: &Entity<TextField>, cx: &App| field.read(cx).text().trim().to_owned();
        let id = Some(typed(&self.id, cx)).filter(|id| !id.is_empty()).or_else(|| self.known.clone());
        let secret = typed(&self.secret, cx);
        let Some(id) = id else {
            return self.fail("Its ID is still missing. The site shows it once the app is made.", cx);
        };
        if let Err(error) = Core::get(cx).store.set_setting(&client(self.service), &id) {
            return self.fail(error.to_string(), cx);
        }
        let account = visit(self.service, id, secret, cx);
        self.follow("Agree in your browser. This goes on by itself.", window, cx, account);
    }

    fn take_token(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (service, token) = (self.service, self.token.read(cx).text().trim().to_owned());
        if token.is_empty() {
            return self.fail("The token is still missing.", cx);
        }
        let core = Core::get(cx);
        let account = cx.background_spawn(blocking::unblock(move || trackers::use_token(&core, service, &token)));
        self.follow("Asking whose it is.", window, cx, account);
    }

    /// The address the site sends people back to, ready to be copied.
    fn address(&self, cx: &App) -> Div {
        let colors = palette(cx);
        let copy = chip("copy", "Copy", false, cx).on_click(|_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(trackers::RETURN.into()));
            say("Copied.", cx);
        });
        let text = div().flex_1().min_w_0().truncate().text_size(px(15.)).child(trackers::RETURN);
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(48.))
            .pl(px(14.))
            .pr(px(6.))
            .child(framed(colors.bg, colors.line, STEP))
            .child(text)
            .child(copy)
    }
}

/// One thing to do, with its number.
fn step(number: usize, title: &'static str, text: &'static str, what: Option<AnyElement>, cx: &App) -> Div {
    let colors = palette(cx);
    let number = div()
        .relative()
        .flex_none()
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .child(block(colors.accent, STEP))
        .child(
            div()
                .relative()
                .font_family(DISPLAY)
                .text_size(px(24.))
                .line_height(px(32.))
                .text_color(colors.on_accent)
                .child(number.to_string()),
        );
    let about =
        (!text.is_empty()).then(|| div().text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(text));
    div().flex().gap(px(16.)).child(number).child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_size(px(16.)).line_height(px(32.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .children(about)
            .children(what.map(|what| div().pt(px(6.)).child(what))),
    )
}

impl Render for Connect {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let narrow = compact(window);
        let service = self.service;
        let to_site = |page: &'static str| {
            button("site", format!("Open {}", service.name()), Some("external-link"), Tone::Quiet, cx)
                .on_click(move |_, _, cx| cx.open_url(page))
        };
        let steps = match service.way() {
            Way::Token(page) => vec![
                step(1, "Make a token on the site", "", Some(div().flex().child(to_site(page)).into_any_element()), cx),
                step(2, "Paste it here", "", Some(field("key", &self.token, cx).into_any_element()), cx),
            ],
            way => {
                let secret = way == Way::Browser { secret: true };
                let id = match &self.known {
                    Some(_) => "It is still known from the last time. Type another only if you made a new one.",
                    None if secret => "The site shows both once the app is made.",
                    None => "A number, which the site shows once the app is made.",
                };
                let fields = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(field("hash", &self.id, cx))
                    .when(secret, |el| el.child(field("key", &self.secret, cx)));
                vec![
                    step(
                        1,
                        "Make an app on the site",
                        "Sites want to know who asks. Any name will do, and nobody but you sees it.",
                        Some(div().flex().child(to_site(service.register())).into_any_element()),
                        cx,
                    ),
                    step(2, "Give it this redirect address", "", Some(self.address(cx).into_any_element()), cx),
                    step(3, "Enter its ID", id, Some(fields.into_any_element()), cx),
                ]
            }
        };
        let by_token = matches!(service.way(), Way::Token(_));
        // AniList takes one in the place of all this.
        let or = (service == Service::AniList).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .pt(px(20.))
                .border_t_1()
                .border_color(colors.line)
                .child(div().text_size(px(14.)).text_color(colors.muted).child("Or paste a token you have already"))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(field("key", &self.token, cx).flex_1().min_w_0())
                        .child(
                            button("use-token", "Use it", None, Tone::Quiet, cx)
                                .on_click(cx.listener(|connect, _, window, cx| connect.take_token(window, cx))),
                        ),
                )
        });
        let said = match &self.state {
            State::Asks => None,
            State::Waits(text) => Some((spinner("waits", cx).into_any_element(), text.to_string())),
            State::Failed(text) => Some((icon("triangle-alert", 24., colors.accent).into_any_element(), text.clone())),
        };
        let said = said.map(|(sign, text)| {
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(10.))
                .text_size(px(14.))
                .line_height(px(20.))
                .child(sign)
                .child(div().flex_1().min_w_0().child(text))
        });
        let go = button("go", "Connect", Some("link"), Tone::Primary, cx).on_click(cx.listener(
            move |connect, _, window, cx| {
                if by_token { connect.take_token(window, cx) } else { connect.browse(window, cx) }
            },
        ));
        let cancel =
            button("cancel", "Cancel", None, Tone::Quiet, cx).on_click(|_, window, cx| overlay::close(window, cx));
        let bottom = if narrow { window.insets().effective().bottom } else { px(0.) };
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .text_color(colors.text)
            .child(
                div()
                    .flex_none()
                    .px(px(24.))
                    .pt(px(20.))
                    .font_family(DISPLAY)
                    .text_size(px(38.))
                    .line_height(px(42.))
                    .child(format!("Connect {}", service.name())),
            )
            .child(
                div()
                    .id("steps")
                    .min_h_0()
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .px(px(24.))
                    .py(px(20.))
                    .children(steps)
                    .children(or),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .when(narrow, |el| el.flex_col())
                    .when(!narrow, |el| el.items_center())
                    .gap(px(14.))
                    .px(px(24.))
                    .pt(px(8.))
                    .pb(px(24.) + bottom)
                    .children(said)
                    .child(div().flex().gap(px(10.)).justify_end().ml_auto().child(cancel).child(go)),
            )
    }
}
