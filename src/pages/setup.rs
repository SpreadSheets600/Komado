use crate::app::{Route, Tab, go, refresh};
use crate::core::Core;
use crate::look::mascot::{Pose, cat};
use crate::look::overlay::{self, dialog, say};
use crate::look::theme::{DISPLAY, palette};
use crate::look::ui::*;
use crate::sources::extensions::{self, Package, Repo};
use crate::sources::setup::{self, Offer, Setup};
use anyhow::Result;
use gpui::{prelude::*, *};

enum State {
    Looks,
    Asks(Offer),
    Adds(usize, usize),
    Ended(Vec<String>),
}

struct Shared {
    state: State,
    adult: usize,
    _looks: Task<()>,
}

pub fn open(found: Result<Setup>, window: &Window, cx: &mut App) {
    let setup = match found {
        Ok(setup) => setup,
        Err(error) => return say(error.to_string(), cx),
    };
    let view = cx.new(|cx| {
        let core = Core::get(cx);
        let looks = cx.spawn(async move |this, cx| {
            let mut offer = setup::look(&core, &setup.repos, &setup.extensions).await;
            let all = offer.packages.len();
            if !core.flag("adult") {
                offer.packages.retain(|package| !package.adult);
            }
            this.update(cx, |page: &mut Shared, cx| {
                page.adult = all - offer.packages.len();
                page.state = State::Asks(offer);
                cx.notify();
            })
            .ok();
        });
        Shared { state: State::Looks, adult: 0, _looks: looks }
    });
    dialog(view, window, cx);
}

impl Shared {
    fn add(&mut self, cx: &mut Context<Self>) {
        let State::Asks(offer) = &mut self.state else { return };
        let offer = std::mem::take(offer);
        let all = offer.packages.len();
        self.state = State::Adds(0, all);
        cx.notify();
        let core = Core::get(cx);
        let own = extensions::in_order(&core).unwrap_or_default().into_iter().map(|extension| extension.package.pkg);
        let order: Vec<_> = own.chain(offer.packages.iter().map(|package| package.pkg.clone())).collect();
        cx.spawn(async move |this, cx| {
            let told = |done| {
                let show = |page: &mut Self, cx: &mut Context<Self>| {
                    page.state = State::Adds(done, all);
                    cx.notify();
                };
                this.update(&mut cx.clone(), show).ok();
            };
            let mut troubles = setup::add(&core, &offer, told).await;
            if let Err(error) = extensions::put_first(&core, order) {
                troubles.push(error.to_string());
            }
            cx.update(|cx| {
                refresh(cx);
                let failed = troubles.len();
                let show = |page: &mut Self, cx: &mut Context<Self>| {
                    page.state = State::Ended(troubles);
                    cx.notify();
                };
                if this.update(cx, show).is_err() {
                    let text = match failed {
                        0 => "The setup is here. See Extensions.".to_owned(),
                        _ => format!("The setup is here, except {failed}. See Extensions."),
                    };
                    say(text, cx);
                }
            });
        })
        .detach();
    }

    fn asks(&self, offer: &Offer, cx: &mut Context<Self>) -> Div {
        let body = div().flex().flex_col().gap(px(18.));
        let adult = (self.adult > 0).then(|| {
            let what = setup::count(self.adult, "extension", "extensions");
            words(format!("{what} for adults left out. The settings can allow them."), cx)
        });
        let troubles = troubles(&offer.troubles, cx);
        if offer.repos.is_empty() && offer.packages.is_empty() {
            let text = if offer.troubles.is_empty() { "You have all of it already." } else { "Nothing in it is new." };
            return body.child(title("A setup for you")).child(words(text, cx)).children(adult).children(troubles);
        }
        let label = format!("Add {}", setup::named(offer.repos.len(), offer.packages.len()));
        body.child(title("A setup for you"))
            .child(words("Extensions are programs. Add these only if you trust who made and sent them.", cx))
            .children((!offer.repos.is_empty()).then(|| {
                let rows = offer.repos.iter().map(|repo: &Repo| line("folder", &repo.name, repo.url.clone(), cx));
                div().flex().flex_col().gap(px(10.)).children(rows)
            }))
            .children((!offer.packages.is_empty()).then(|| {
                let rows = offer.packages.iter().map(|package: &Package| {
                    let about = format!("{} · {}", package.kind.shelf(), package.lang.to_uppercase());
                    line("puzzle", &package.name, about, cx)
                });
                div().flex().flex_col().gap(px(10.)).children(rows)
            }))
            .children(adult)
            .children(troubles)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(10.))
                    .child(
                        button("leave-setup", "Not now", None, Tone::Quiet, cx)
                            .on_click(|_, window, cx| overlay::close(window, cx)),
                    )
                    .child(
                        button("add-setup", label, None, Tone::Primary, cx)
                            .on_click(cx.listener(|page, _, _, cx| page.add(cx))),
                    ),
            )
    }
}

fn title(text: &'static str) -> Div {
    div().font_family(DISPLAY).text_size(px(38.)).line_height(px(42.)).child(text)
}

fn words(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_size(px(15.)).line_height(px(23.)).text_color(palette(cx).muted).child(text.into())
}

fn line(sign: &'static str, name: &str, about: String, cx: &App) -> Div {
    let colors = palette(cx);
    div().flex().items_center().gap(px(12.)).child(icon(sign, 24., colors.muted)).child(
        div()
            .flex_1()
            .min_w_0()
            .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(name.to_owned()))
            .child(div().text_size(px(13.)).truncate().text_color(colors.muted).child(about)),
    )
}

fn troubles(all: &[String], cx: &App) -> Option<Div> {
    let colors = palette(cx);
    let row = |text: &String| {
        div()
            .flex()
            .gap(px(12.))
            .child(icon("triangle-alert", 24., colors.accent))
            .child(div().flex_1().min_w_0().text_size(px(14.)).line_height(px(21.)).child(text.clone()))
    };
    (!all.is_empty()).then(|| div().flex().flex_col().gap(px(10.)).children(all.iter().map(row)))
}

impl Render for Shared {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let bottom = if compact(window) { window.insets().effective().bottom } else { px(0.) };
        let page = || div().flex().flex_col().gap(px(18.));
        let waits = |text: &'static str| {
            div().flex().items_center().gap(px(12.)).child(spinner("setup-waits", cx)).child(words(text, cx))
        };
        let body = match &self.state {
            State::Looks => page().child(title("A setup for you")).child(waits("Looking at what is in it.")),
            State::Asks(offer) => self.asks(offer, cx),
            State::Adds(done, all) => page()
                .child(title("Adding it"))
                .child(waits("This goes on when you close it."))
                .child(bar(*done as f32 / (*all).max(1) as f32, &colors))
                .child(words(format!("{done} of {all}"), cx)),
            State::Ended(failed) => page()
                .child(cat(Pose::Play, 112.))
                .child(title(if failed.is_empty() { "It is all here" } else { "Some of it is here" }))
                .children(troubles(failed, cx))
                .child(div().flex().justify_end().child(
                    button("see-setup", "See them", None, Tone::Primary, cx).on_click(|_, window, cx| {
                        overlay::close(window, cx);
                        go(Route::Tab(Tab::Extensions), window, cx);
                    }),
                )),
        };
        div()
            .id("setup-page")
            .min_h_0()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .p(px(24.))
            .pb(px(24.) + bottom)
            .text_color(colors.text)
            .child(body)
    }
}
