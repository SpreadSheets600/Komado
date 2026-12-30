use crate::app::{self, Route, go};
use crate::core::Core;
use crate::library::model::{Entry, Work};
use crate::look::mascot::{Pose, cat};
use crate::look::overlay::{self, Item, dialog, menu, say};
use crate::look::pixel::{LARGE, framed};
use crate::look::theme::{DISPLAY, palette};
use crate::look::ui::*;
use crate::read::aloud::{self, Sleep};
use crate::read::voice::{self, Model, SPEEDS};
use gpui::{prelude::*, *};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const LOOK: Duration = Duration::from_millis(120);

pub fn listen(work: Work, entries: Arc<Vec<Entry>>, ix: usize, from: (usize, usize), window: &Window, cx: &mut App) {
    let core = Core::get(cx);
    let lang = aloud::spoken_in(&core, &work);
    let model = Model::reader(&core, &lang);
    if model.is_here(&core) {
        aloud::start(core, work, entries, ix, from);
        return follow(cx);
    }
    let view = cx.new(|_| Fetching {
        asked: Some((work, entries, ix, from)),
        model,
        offers: Model::for_language(&lang),
        state: State::Asks,
    });
    dialog(view, window, cx);
}

pub fn get(model: Model, window: &Window, cx: &mut App) {
    let view = cx.new(|_| Fetching { asked: None, model, offers: vec![model], state: State::Asks });
    dialog(view, window, cx);
}

pub fn hear_sample(cx: &mut App) {
    let core = Core::get(cx);
    cx.spawn(async move |cx| {
        if let Err(error) = blocking::unblock(move || aloud::sample(&core)).await {
            cx.update(|cx| say(error.to_string(), cx));
        }
    })
    .detach();
}

pub fn follow(cx: &mut App) {
    static FOLLOWED: AtomicBool = AtomicBool::new(false);
    if FOLLOWED.swap(true, Ordering::Relaxed) {
        return;
    }
    cx.spawn(async move |cx| {
        let mut seen = None;
        loop {
            let (on, version) = (aloud::is_on(), aloud::version());
            if seen.replace(version) != Some(version) {
                cx.update(app::heard);
            }
            if let Some(trouble) = aloud::trouble() {
                cx.update(|cx| say(trouble, cx));
            }
            if !on {
                FOLLOWED.store(false, Ordering::Relaxed);
                return;
            }
            cx.background_executor().timer(LOOK).await;
        }
    })
    .detach();
}

enum State {
    Asks,
    Gets(f32),
    Failed(String),
}

type Asked = (Work, Arc<Vec<Entry>>, usize, (usize, usize));

struct Fetching {
    asked: Option<Asked>,
    model: Model,
    offers: Vec<Model>,
    state: State,
}

impl Fetching {
    fn fetch(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.state = State::Gets(0.);
        cx.notify();
        let (core, model) = (Core::get(cx), self.model);
        let chooses = self.asked.is_none() || self.offers.len() > 1;
        let handle = window.window_handle();
        let (told, mut hears) = futures::channel::mpsc::unbounded();
        let fetching = blocking::unblock(move || {
            if !model.is_here(&core) {
                model.fetch(&core, |done| {
                    told.unbounded_send(done).ok();
                })?;
            }
            if chooses {
                core.store.set_setting(voice::MODEL, model.key())?;
            }
            Ok::<_, anyhow::Error>(())
        });
        cx.spawn(async move |this, cx| {
            while let Some(done) = futures::StreamExt::next(&mut hears).await {
                this.update(cx, |page, cx| {
                    page.state = State::Gets(done);
                    cx.notify();
                })
                .ok();
            }
            let fetched = fetching.await;
            this.update(cx, |page, cx| match fetched {
                Ok(()) => {
                    let asked = page.asked.clone();
                    handle
                        .update(cx, |_, window, cx| {
                            overlay::close(window, cx);
                            if let Some((work, entries, ix, from)) = asked {
                                listen(work, entries, ix, from, window, cx);
                            }
                            cx.refresh_windows();
                        })
                        .ok();
                }
                Err(error) => {
                    page.state = State::Failed(error.to_string());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

impl Render for Fetching {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let narrow = compact(window);
        let size = self.model.size() / 1_000_000;
        let words = |text: String| div().text_size(px(15.)).line_height(px(23.)).text_color(colors.muted).child(text);
        let cancel =
            button("cancel", "Not now", None, Tone::Quiet, cx).on_click(|_, window, cx| overlay::close(window, cx));
        let get = |label: &'static str| {
            button("get-voice", label, Some("download"), Tone::Primary, cx)
                .on_click(cx.listener(|page, _, window, cx| page.fetch(window, cx)))
        };
        let asks = !matches!(self.state, State::Gets(_)) && self.offers.len() > 1;
        let offers = asks.then(|| {
            div().flex().flex_col().gap(px(10.)).children(self.offers.iter().enumerate().map(|(ix, model)| {
                let (model, on) = (*model, *model == self.model);
                let about = div().text_size(px(13.5)).line_height(px(20.)).text_color(colors.muted);
                let name = format!("{}, {} MB", model.name(), model.size() / 1_000_000);
                let line = if on { colors.accent } else { colors.line };
                pressable(div().id(("model", ix)), name.clone(), cx)
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(px(14.))
                    .child(framed(colors.raised, line, LARGE))
                    .child(div().relative().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(name))
                    .child(about.relative().child(model.about()))
                    .on_click(cx.listener(move |page, _, _, cx| {
                        page.model = model;
                        page.state = State::Asks;
                        cx.notify();
                    }))
            }))
        });
        let below = match &self.state {
            State::Asks => div().flex().justify_end().gap(px(10.)).child(cancel).child(get("Get the voice")),
            State::Gets(done) => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(words(format!("{:.0} of {size} MB", done * size as f32)))
                .child(bar(*done, &colors)),
            State::Failed(error) => div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(words(error.clone()))
                .child(div().flex().justify_end().gap(px(10.)).child(cancel).child(get("Try again"))),
        };
        let bottom = if narrow { window.insets().effective().bottom } else { px(0.) };
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .p(px(24.))
            .pb(px(24.) + bottom)
            .text_color(colors.text)
            .child(cat(Pose::Play, 112.))
            .child(div().font_family(DISPLAY).text_size(px(38.)).line_height(px(42.)).child("Komado reads to you"))
            .children(offers)
            .child(words(format!(
                "The voice is downloaded once, {size} MB. After that it works without a connection: it speaks on this device, and what you read stays here."
            )))
            .child(below)
    }
}

fn choose(
    key: &'static str,
    title: &'static str,
    choices: &'static [(&str, &str)],
    usual: &'static str,
    at: Point<Pixels>,
    window: &Window,
    cx: &mut App,
) {
    menu(title, at, window, cx, move |cx| {
        let now = Core::get(cx).store.setting(key);
        let items = choices.iter().map(|(value, label)| {
            let on = now.as_deref().unwrap_or(usual) == *value;
            Item::choice(*label, on, move |_, cx| {
                if let Err(error) = Core::get(cx).store.set_setting(key, value) {
                    return say(error.to_string(), cx);
                }
                aloud::again();
            })
        });
        items.collect()
    });
}

fn sleep_menu(at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu("Stop reading", at, window, cx, |_| {
        let now = aloud::now().map_or(Sleep::No, |now| now.sleep);
        let mut items = vec![
            Item::choice("When I say so", now == Sleep::No, |_, _| aloud::sleep(Sleep::No)),
            Item::choice("After this chapter", now == Sleep::Chapter, |_, _| aloud::sleep(Sleep::Chapter)),
        ];
        items.extend([15, 30, 45, 60].map(|minutes| {
            let left = match now {
                Sleep::At(when) => when.saturating_duration_since(Instant::now()).as_secs().div_ceil(60),
                _ => 0,
            };
            let on = left > 0 && left <= minutes && left + 15 > minutes;
            Item::choice(format!("In {minutes} minutes"), on, move |_, _| {
                aloud::sleep(Sleep::At(Instant::now() + Duration::from_secs(minutes * 60)))
            })
        }));
        items
    });
}

pub fn controls(paused: bool, sleep: Sleep, cx: &App) -> [AnyElement; 7] {
    let colors = palette(cx);
    let speed = Core::get(cx).store.setting(voice::SPEED).unwrap_or_else(|| "1".into());
    let sleepy = if sleep == Sleep::No { transparent_black() } else { colors.accent.opacity(0.3) };
    [
        icon_button("sooner", "rewind", "The sentence before", cx)
            .on_click(|_, _, _| aloud::skip(false))
            .into_any_element(),
        playing(paused, cx).into_any_element(),
        icon_button("later", "fast-forward", "The next sentence", cx)
            .on_click(|_, _, _| aloud::skip(true))
            .into_any_element(),
        div().flex_1().into_any_element(),
        chip("speed", format!("{speed}×"), false, cx)
            .aria_label("Speed")
            .on_click(|event, window, cx| choose(voice::SPEED, "Speed", SPEEDS, "1", event.position(), window, cx))
            .into_any_element(),
        icon_button("who", "user", "Who reads", cx)
            .on_click(|event, window, cx| {
                let core = Core::get(cx);
                let lang = aloud::now().map_or_else(|| "en".to_owned(), |now| aloud::spoken_in(&core, &now.work));
                let model = Model::reader(&core, &lang);
                let people = model.people();
                choose(model.who(), "Who reads", people, people[0].0, event.position(), window, cx)
            })
            .into_any_element(),
        div()
            .flex()
            .child(
                filled_icon_button("sleep", "clock", "When to stop", sleepy, cx)
                    .on_click(|event, window, cx| sleep_menu(event.position(), window, cx)),
            )
            .child(icon_button("silence", "x", "Stop reading aloud", cx).on_click(|_, _, _| aloud::stop()))
            .into_any_element(),
    ]
}

fn playing(paused: bool, cx: &App) -> Stateful<Div> {
    let (name, label) = if paused { ("play", "Go on reading") } else { ("pause", "Pause") };
    filled_icon_button("aloud", name, label, palette(cx).text.opacity(0.14), cx).on_click(|_, _, _| aloud::toggle())
}

pub fn strip(window: &Window, cx: &App) -> Option<Div> {
    let now = aloud::now()?;
    let colors = palette(cx);
    let entry = now.entries[now.ix].label(now.work.kind);
    let title = now.work.title.clone();
    let open = {
        let now = now.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            let (work, entries, ix) = (now.work.clone(), now.entries.clone(), now.ix);
            go(Route::Entry { work, entries, ix, page: None }, window, cx)
        }
    };
    let words = pressable(div().id("reading"), format!("Back to {title}"), cx)
        .flex_1()
        .min_w_0()
        .child(div().text_size(px(14.)).line_height(px(19.)).font_weight(FontWeight::BOLD).truncate().child(title))
        .child(div().text_size(px(12.5)).line_height(px(17.)).truncate().text_color(colors.muted).child(entry))
        .on_click(open);
    Some(
        float(window, cx)
            .child(icon("headphones", 24., colors.accent))
            .child(words)
            .child(playing(now.paused, cx))
            .child(icon_button("silence", "x", "Stop reading aloud", cx).on_click(|_, _, _| aloud::stop())),
    )
}

pub fn float(window: &Window, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .occlude()
        .relative()
        .flex()
        .items_center()
        .gap(px(10.))
        .h(STRIP)
        .w_full()
        .when(!compact(window), |el| el.w(px(400.)))
        .pl(px(16.))
        .pr(px(8.))
        .shadow(vec![BoxShadow::new(px(0.), px(8.), colors.shadow).blur_radius(px(28.))])
        .child(framed(colors.surface, colors.line, LARGE))
}
