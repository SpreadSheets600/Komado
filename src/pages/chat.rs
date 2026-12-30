use crate::input::field::{FieldEvent, TextField};
use crate::look::pixel::{LARGE, chance, framed};
use crate::look::theme::palette;
use crate::look::ui::*;
use crate::pages::{browse::field, together::face_of};
use crate::party::{self, Line, Party, SIGNS, Said, name};
use gpui::{prelude::*, *};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

const STAYS: Duration = Duration::from_secs(7);
const RISES: Duration = Duration::from_millis(2600);
const UNREAD: Duration = Duration::from_millis(400);
const BUBBLES: usize = 4;
pub const WIDTH: Pixels = px(330.);
const SAYS: [&str; SIGNS.len()] = ["Send a heart", "Laugh", "Cry", "Be shocked", "This is fire", "Clap"];

static READ: AtomicUsize = AtomicUsize::new(0);

pub fn forget() {
    READ.store(0, Ordering::Relaxed);
}

pub fn read(party: &Party) {
    READ.fetch_max(party.lines(), Ordering::Relaxed);
}

pub fn unread(party: &Party) -> Vec<Said> {
    let mut new = party.chat(READ.load(Ordering::Relaxed));
    new.retain(|said| said.at.elapsed() > UNREAD);
    if let Some(last) = new.last() {
        READ.fetch_max(last.number, Ordering::Relaxed);
    }
    let me = party.me();
    new.retain(|said| said.from != me && said.text().is_some());
    new
}

fn recent(party: &Party) -> Vec<Said> {
    let lasts = |said: &Said| if said.text().is_some() { STAYS } else { RISES };
    party.chat(0).into_iter().filter(|said| said.at.elapsed() < lasts(said)).collect()
}

pub fn lively(party: &Party) -> usize {
    recent(party).len()
}

pub struct Chat {
    field: Entity<TextField>,
    scroll: ScrollHandle,
    seen: usize,
    _typed: Subscription,
}

impl Chat {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextField::new("Write to everybody", cx));
        let typed = cx.subscribe_in(&field, window, |chat: &mut Self, _, event, window, cx| {
            if matches!(event, FieldEvent::Submitted) {
                chat.send(window, cx);
            }
        });
        Self { field, scroll: ScrollHandle::new(), seen: 0, _typed: typed }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.field.focus_handle(cx), cx);
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(party) = party::get() else { return };
        party.write(Line::Text(self.field.read(cx).text().to_owned()));
        self.field.update(cx, |field, cx| field.set_text("", window, cx));
        cx.notify();
    }
}

fn line(said: &Said, before: Option<u8>, me: u8, cx: &App) -> Option<Div> {
    let colors = palette(cx);
    let text = said.text()?.to_owned();
    let new = before != Some(said.from);
    let who = if said.from == me { "You" } else { name(said.from) };
    let words = div()
        .flex_1()
        .min_w_0()
        .when(new, |el| {
            let ink = if said.from == me { colors.accent } else { colors.muted };
            el.child(div().text_size(px(12.5)).font_weight(FontWeight::BOLD).text_color(ink).child(who))
        })
        .child(div().text_size(px(15.)).line_height(px(21.)).child(text));
    let side = div().flex_none().w(px(30.)).when(new, |el| el.child(face_of(said.from, 30., cx)));
    Some(div().flex().flex_none().gap(px(10.)).when(new, |el| el.pt(px(10.))).child(side).child(words))
}

impl Render for Chat {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let Some(party) = party::get() else { return div() };
        let chat: Vec<Said> = party.chat(0).into_iter().filter(|said| said.text().is_some()).collect();
        read(&party);
        let last = chat.last().map_or(0, |said| said.number);
        if std::mem::replace(&mut self.seen, last) != last {
            self.scroll.scroll_to_bottom();
        }
        let me = party.me();
        let mut before = None;
        let lines: Vec<Div> = chat.iter().filter_map(|said| line(said, before.replace(said.from), me, cx)).collect();
        let empty = lines.is_empty().then(|| {
            div()
                .text_size(px(14.))
                .line_height(px(21.))
                .text_color(colors.muted)
                .child("What you write here is gone when the party ends. Nobody keeps it.")
        });
        let signs = SIGNS.iter().zip(SAYS).enumerate().map(|(ix, (sign, says))| {
            icon_button(("sign", ix), sign, says, cx).size(px(40.)).on_click(move |_, _, _| {
                if let Some(party) = party::get() {
                    party.write(Line::Sign(ix as u8));
                }
            })
        });
        let send = icon_button("send", "arrow-up", "Send", cx)
            .on_click(cx.listener(|chat, _, window, cx| chat.send(window, cx)));
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_color(colors.text)
            .child(
                div()
                    .id("lines")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .children(empty)
                    .children(lines),
            )
            .child(div().flex().flex_none().justify_between().children(signs))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .child(field("message", &self.field, cx).flex_1().min_w_0())
                    .child(send),
            )
    }
}

pub fn bubbles(party: &Party, cx: &App) -> Vec<AnyElement> {
    let colors = palette(cx);
    read(party);
    let texts: Vec<Said> = recent(party).into_iter().filter(|said| said.text().is_some()).collect();
    let skipped = texts.len().saturating_sub(BUBBLES);
    let shown = texts.into_iter().skip(skipped).filter_map(|said| {
        let text = said.text()?.to_owned();
        let bubble = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(10.))
            .max_w(px(420.))
            .py(px(8.))
            .pl(px(10.))
            .pr(px(16.))
            .child(framed(colors.surface.opacity(0.92), colors.line, LARGE))
            .child(face_of(said.from, 28., cx).relative())
            .child(div().relative().min_w_0().text_size(px(15.)).line_height(px(21.)).child(text));
        let enter = Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint());
        let moved =
            bubble.with_animation(("bubble", said.number), enter, |el, t| el.opacity(t).left(px(-14. * (1. - t))));
        Some(moved.into_any_element())
    });
    shown.collect()
}

pub fn signs(party: &Party, cx: &App) -> Vec<AnyElement> {
    let accent = palette(cx).accent;
    let shown = recent(party).into_iter().filter_map(|said| {
        let sign = icon(said.sign()?, 48., accent);
        let from = px(36. + chance(said.number, 3) * 150.);
        let rising = div().absolute().right(from).child(sign).with_animation(
            ("rising", said.number),
            Animation::new(RISES),
            |el, t| el.bottom(px(110. + (1. - (1. - t).powi(2)) * 260.)).opacity(((1. - t) * 3.).min(1.)),
        );
        Some(rising.into_any_element())
    });
    shown.collect()
}
