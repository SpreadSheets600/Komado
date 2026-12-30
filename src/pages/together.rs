use crate::app;
use crate::core::Core;
use crate::input::field::{FieldEvent, TextField};
use crate::look::mascot::{Pose, cat};
use crate::look::overlay::{self, dialog, say};
use crate::look::pixel::{LARGE, STEP, block, framed};
use crate::look::theme::{DISPLAY, palette};
use crate::look::ui::*;
use crate::pages::{
    browse::field,
    chat::{self, Chat},
    give,
    listen::float,
};
use crate::party::{self, Member, Party, Stage, name};
use gpui::{prelude::*, *};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const LOOK: Duration = Duration::from_millis(90);
const FACES: [&str; party::NAMES.len()] = ["cat", "fox", "owl", "bear", "frog", "duck", "rabbit", "crab"];

pub fn open(code: Option<String>, window: &Window, cx: &mut App) {
    app::with_overlay(window, cx, move |_, window, cx| {
        let view = cx.new(|cx| {
            let field = cx.new(|cx| TextField::new("7KQ2-M9XT", cx));
            if let Some(code) = code {
                field.update(cx, |field, cx| field.set_text(code, window, cx));
            }
            let typed = cx.subscribe_in(&field, window, |page: &mut Together, _, event, _, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    page.join(cx);
                }
            });
            Together { field, chat: cx.new(|cx| Chat::new(window, cx)), wrong: None, _typed: typed }
        });
        dialog(view, window, cx);
    });
}

pub fn start(code: Option<String>, cx: &mut App) {
    if let Err(error) = party::start(&Core::get(cx), code) {
        return say(error.to_string(), cx);
    }
    follow(cx);
}

pub fn join(code: &str, cx: &mut App) -> anyhow::Result<()> {
    party::join(&Core::get(cx), code)?;
    follow(cx);
    Ok(())
}

pub fn toggle_mic(cx: &mut App) {
    if let Some(party) = party::get() {
        party.mute(!party.is_muted());
        app::heard(cx);
    }
}

fn follow(cx: &mut App) {
    static FOLLOWS: AtomicBool = AtomicBool::new(false);
    if FOLLOWS.swap(true, Ordering::Relaxed) {
        return;
    }
    cx.spawn(async move |cx| {
        let mut before = None;
        let (mut code, mut seen, mut opened, mut read) = (String::new(), 0, None, None);
        #[cfg(target_os = "android")]
        let mut service = crate::system::android::Together::default();
        loop {
            let party = party::get();
            let speaks: Vec<bool> = party
                .iter()
                .flat_map(|party| party.members().into_iter().map(|member| party.speaks(member.id)))
                .collect();
            let now = Some((party::version(), speaks));
            if before != now {
                before = now;
                cx.update(app::heard);
            }
            if let Some(trouble) = party::trouble() {
                cx.update(|cx| say(trouble, cx));
            }
            #[cfg(target_os = "android")]
            service.tell(party.as_deref());
            let Some(party) = party else {
                if read.is_some() {
                    cx.update(app::read_along);
                }
                FOLLOWS.store(false, Ordering::Relaxed);
                return;
            };
            if code != party.code {
                (code, seen, opened) = (party.code.clone(), 0, None);
                chat::forget();
            }
            for said in chat::unread(&party) {
                let text = format!("{}: {}", name(said.from), said.text().unwrap_or_default());
                cx.update(|cx| say(text, cx));
            }
            for text in party.news(&mut seen) {
                cx.update(|cx| say(text, cx));
            }
            let show = party.show_number();
            if show != opened {
                opened = show;
                if show.is_some() && !party.hosts {
                    cx.update(app::watch);
                }
            }
            let book = party.book_number().map(|number| (party.code.clone(), number));
            if book != read {
                read = book;
                if !party.hosts {
                    cx.update(app::read_along);
                }
            }
            cx.background_executor().timer(LOOK).await;
        }
    })
    .detach();
}

pub fn face_of(id: u8, size: f32, cx: &App) -> Div {
    let colors = palette(cx);
    drawn(id, size, colors.raised, colors.text)
}

pub fn face(member: &Member, speaks: bool, size: f32, cx: &App) -> Div {
    let colors = palette(cx);
    let (ground, sign) = if speaks { (colors.accent, colors.on_accent) } else { (colors.raised, colors.text) };
    drawn(member.id, size, ground, sign).when(member.muted, |el| {
        el.child(div().absolute().right(px(-3.)).bottom(px(-3.)).p(px(2.)).bg(colors.bg).child(icon(
            "mic-off",
            12.,
            colors.muted,
        )))
    })
}

fn drawn(id: u8, size: f32, ground: Hsla, sign: Hsla) -> Div {
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .child(block(ground, STEP))
        .child(icon(FACES[usize::from(id) % FACES.len()], 24., sign))
}

fn faces(party: &Party, size: f32, most: usize, cx: &App) -> Div {
    let members = party.members();
    let more = members.len().saturating_sub(most);
    let shown = members.iter().take(most).map(|member| face(member, party.speaks(member.id), size, cx));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .children(shown)
        .when(more > 0, |el| el.child(div().text_size(px(13.)).child(format!("+{more}"))))
}

pub fn mic(party: &Party, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    let (sign, label, ground) = if party.is_muted() {
        ("mic-off", "Let them hear you", colors.accent.opacity(0.3))
    } else {
        ("mic", "Mute yourself", colors.text.opacity(0.14))
    };
    filled_icon_button("mic", sign, label, ground, cx).on_click(|_, _, cx| toggle_mic(cx))
}

pub fn corner(cx: &App) -> Div {
    let row = div().flex().flex_none().items_center().gap(px(10.));
    let more = icon_button("party", "users", "Together", cx).on_click(|_, window, cx| open(None, window, cx));
    match party::get().filter(|party| party.stage() != Stage::Opening) {
        Some(party) => row.child(faces(&party, 34., 4, cx)).child(mic(&party, cx)).child(more),
        None => row.child(more),
    }
}

pub fn strip(window: &Window, cx: &App) -> Option<Div> {
    let party = party::get()?;
    let colors = palette(cx);
    let members = party.members().len();
    let shown = party.show().map(|show| (show.title, "Back to the picture"));
    let open_now = shown.or_else(|| Some((party.book()?.title, "Back to the pages")));
    let (title, about) = match (party.stage(), open_now) {
        (Stage::Opening, _) if party.hosts => ("Opening the party".to_owned(), "A moment".to_owned()),
        (Stage::Opening, _) => ("Looking for the party".to_owned(), party.code.clone()),
        (Stage::Lost, _) => ("The connection is gone".to_owned(), "Trying again".to_owned()),
        (Stage::On, Some((title, about))) => (title, about.to_owned()),
        (Stage::On, None) if members < 2 => ("Nobody is here yet".to_owned(), format!("Your code is {}", party.code)),
        (Stage::On, None) if party.hosts => (format!("{members} together"), "Open an episode or a chapter".to_owned()),
        (Stage::On, None) => (format!("{members} together"), format!("{} chooses what opens", name(0))),
    };
    let plays = !party.hosts && party.show_number().is_some();
    let reads = !party.hosts && party.book_number().is_some();
    let words = pressable(div().id("together"), format!("{title}. {about}"), cx)
        .flex_1()
        .min_w_0()
        .child(div().text_size(px(14.)).line_height(px(19.)).font_weight(FontWeight::BOLD).truncate().child(title))
        .child(div().text_size(px(12.5)).line_height(px(17.)).truncate().text_color(colors.muted).child(about))
        .on_click(move |_, window, cx| match (plays, reads) {
            (true, _) => app::watch(cx),
            (_, true) => app::read_along(cx),
            _ => open(None, window, cx),
        });
    Some(
        float(window, cx)
            .child(if members == 0 {
                div().child(icon("users", 24., colors.accent))
            } else {
                faces(&party, 32., 3, cx)
            })
            .child(words)
            .child(mic(&party, cx))
            .child(
                icon_button("party", "ellipsis-vertical", "About the party", cx)
                    .on_click(|_, window, cx| open(None, window, cx)),
            ),
    )
}

struct Together {
    field: Entity<TextField>,
    chat: Entity<Chat>,
    wrong: Option<String>,
    _typed: Subscription,
}

impl Together {
    fn join(&mut self, cx: &mut Context<Self>) {
        let code = self.field.read(cx).text().to_owned();
        self.wrong = join(&code, cx).err().map(|error| error.to_string());
        cx.notify();
    }

    fn door(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let words = |text: String| div().text_size(px(15.)).line_height(px(23.)).text_color(colors.muted).child(text);
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(cat(Pose::Play, 112.))
            .child(title("Together"))
            .child(words(
                "Watch the same picture at the same moment, or read the same pages, and hear each other. No account and no name, only a code."
                    .into(),
            ))
            .child(
                div().flex().child(
                    button("start-party", "Start a party", Some("users"), Tone::Primary, cx)
                        .on_click(|_, _, cx| start(None, cx)),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .pt(px(18.))
                    .border_t_1()
                    .border_color(colors.line)
                    .child(words("Or enter the code a friend gave you".into()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(field("hash", &self.field, cx).flex_1().min_w_0())
                            .child(
                                button("join-party", "Join", None, Tone::Quiet, cx)
                                    .on_click(cx.listener(|page, _, _, cx| page.join(cx))),
                            ),
                    )
                    .children(self.wrong.clone().map(words)),
            )
    }

    fn room(&self, party: &Arc<Party>, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let words = |text: String| div().text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(text);
        let code = party.code.clone();
        let give = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            give(party::invitation(&code), "Copied. Send it to your friends.", cx);
        };
        let (label, sign) = if cfg!(target_os = "android") { ("Send it", "link") } else { ("Copy", "link") };
        let ticket = div()
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .py(px(12.))
            .pl(px(18.))
            .pr(px(12.))
            .child(framed(colors.raised, colors.line, LARGE))
            .child(
                div()
                    .relative()
                    .font_family(DISPLAY)
                    .text_size(px(44.))
                    .line_height(px(48.))
                    .whitespace_nowrap()
                    .text_color(colors.accent)
                    .child(party.code.clone()),
            )
            .child(div().relative().child(button("give", label, Some(sign), Tone::Quiet, cx).on_click(give)));
        let me = party.me();
        let people = party.members().into_iter().map(|member| {
            let mut about = Vec::new();
            if member.id == me {
                about.push("You");
            }
            if member.id == 0 {
                about.push("Chooses what opens");
            }
            if member.muted {
                about.push("Muted");
            }
            if member.far {
                about.push("Through a relay, so the picture may take longer");
            }
            div().flex().items_center().gap(px(14.)).child(face(&member, party.speaks(member.id), 42., cx)).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(name(member.id)))
                    .when(!about.is_empty(), |el| el.child(words(about.join(" · ")))),
            )
        });
        let hint = match party.stage() {
            Stage::Opening if party.hosts => "Opening the party.",
            Stage::Opening => "Looking for the party. This can take a few seconds.",
            Stage::Lost => "The connection is gone. Trying again.",
            Stage::On if party.hosts => {
                "Give them the code, then open an episode or a chapter. Everybody can pause it, move in it and turn its pages."
            }
            Stage::On => "What is chosen opens by itself. Everybody can pause it, move in it and turn its pages.",
        };
        let waits = (party.stage() != Stage::On).then(|| spinner("party-waits", cx));
        let leave =
            button("leave-party", if party.hosts { "End it" } else { "Leave" }, Some("log-out"), Tone::Quiet, cx)
                .on_click(|_, window, cx| {
                    party::leave();
                    overlay::close(window, cx);
                });
        let close =
            button("close-party", "Done", None, Tone::Primary, cx).on_click(|_, window, cx| overlay::close(window, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(title(if party.hosts { "Your party" } else { "The party" }))
            .child(ticket)
            .child(
                div().flex().items_center().gap(px(10.)).children(waits).child(words(hint.into()).flex_1().min_w_0()),
            )
            .child(div().flex().flex_col().gap(px(12.)).children(people))
            .when(party.members().len() > 1, |el| {
                el.child(div().h(px(290.)).pt(px(16.)).border_t_1().border_color(colors.line).child(self.chat.clone()))
            })
            .child(words("Headphones keep the film out of your microphone.".into()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(mic(party, cx))
                    .child(div().flex_1())
                    .child(leave)
                    .child(close),
            )
    }
}

fn title(text: &'static str) -> Div {
    div().font_family(DISPLAY).text_size(px(38.)).line_height(px(42.)).child(text)
}

impl Render for Together {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bottom = if compact(window) { window.insets().effective().bottom } else { px(0.) };
        let body = match party::get() {
            Some(party) => self.room(&party, cx),
            None => self.door(cx),
        };
        div()
            .id("together-page")
            .min_h_0()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .p(px(24.))
            .pb(px(24.) + bottom)
            .text_color(palette(cx).text)
            .child(body)
    }
}
