use crate::app::{self, Route};
use crate::art::Origin;
use crate::core::Core;
use crate::model::{Block, BlockKind, Entry, Work, neighbour};
use crate::overlay::say;
use crate::pages::{
    chat::{self, Chat},
    together::{face, mic},
};
use crate::party::{self, Act, Book, Contents, Party, name, read_text};
use crate::pixel::{LARGE, block};
use crate::theme::palette;
use crate::ui::*;
use anyhow::{Context as _, Result};
use gpui::{prelude::*, *};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const BORROWED: &str = "party:";
const THROTTLE: Duration = Duration::from_millis(120);
const FRAME: Duration = Duration::from_millis(16);
const EASES: Duration = Duration::from_millis(1200);
const CLOSE: f32 = 0.004;
const FAR: f32 = 1.5;
const LONGEST: u64 = 20_000_000;

#[derive(Default)]
pub struct Company {
    borrowed: Option<u64>,
    book: Option<u64>,
    chapter: String,
    seen: u32,
    alone: bool,
    leads: bool,
    overruled: bool,
    applying: bool,
    telling: Option<Task<()>>,
    easing: Option<(f32, Instant, Task<()>)>,
    chat: Option<Entity<Chat>>,
}

impl Company {
    pub fn of(work: &Work) -> Self {
        let borrowed = work.key.strip_prefix(BORROWED).and_then(|number| number.parse().ok());
        Self { borrowed, book: borrowed, ..Self::default() }
    }

    pub fn is_guest(&self) -> bool {
        self.borrowed.is_some()
    }

    pub fn is_shared(&self) -> bool {
        self.book.is_some()
    }

    fn party(&self) -> Option<Arc<Party>> {
        party::get().filter(|party| self.book.is_some() && party.book_number() == self.book)
    }

    pub fn received(&self) -> Option<Result<Book>> {
        self.borrowed?;
        Some(self.party().and_then(|party| party.book()).context("The others read something else by now."))
    }
}

pub trait Shared: Render + Sized {
    fn company(&self) -> &Company;
    fn company_mut(&mut self) -> &mut Company;
    fn keys(&self) -> &FocusHandle;
    fn chapter(&self) -> Option<String>;
    fn spot(&self) -> f32;
    fn go(&mut self, spot: f32, cx: &mut Context<Self>);
    fn flows(&self) -> bool;
    fn lend(&self) -> (Book, Contents);
    fn called(&self, spot: f32) -> String;
}

pub fn borrow(book: &Book) -> Route {
    let entry = |url: &str| Entry { url: url.into(), name: book.label.clone(), ..Entry::numbered(-1.) };
    let mut entries = vec![entry("now")];
    if book.next {
        entries.insert(0, Entry { name: "The next chapter".into(), ..entry("next") });
    }
    if book.previous {
        entries.push(Entry { name: "The chapter before".into(), ..entry("previous") });
    }
    let work = Work {
        kind: book.kind,
        title: book.title.clone(),
        anilist: None,
        ..Work::unknown(format!("{BORROWED}{}", book.number), 0)
    };
    Route::Entry { work, entries: Arc::new(entries), ix: usize::from(book.next), page: None }
}

pub fn lent(work: &Work, entries: &[Entry], ix: usize) -> Book {
    Book {
        number: 0,
        kind: work.kind,
        title: work.title.clone(),
        label: entries[ix].label(work.kind),
        previous: neighbour(entries, ix, false).is_some(),
        next: neighbour(entries, ix, true).is_some(),
        strip: false,
        right_to_left: false,
        pages: Vec::new(),
    }
}

pub async fn borrowed_text(core: &Core, book: Book) -> Result<Vec<Block>> {
    let (core, url) = (core.clone(), book.pages.into_iter().next().context("This chapter has no text.")?);
    let mut blocks = blocking::unblock(move || read_text(&core.get(&url, LONGEST)?)).await?;
    let party = party::get().context("The party is over.")?;
    for block in blocks.iter_mut().filter(|block| block.kind == BlockKind::Image) {
        block.url = block.url.take().map(|name| party.lent(&name));
    }
    Ok(blocks)
}

pub fn borrowed_pages(book: Book) -> Vec<Origin> {
    book.pages.into_iter().map(|page| Origin::Url(page.into())).collect()
}

pub fn share<P: Shared>(page: &mut P, cx: &mut App) {
    if page.company().is_guest() {
        return;
    }
    let Some(party) = party::get().filter(|party| party.hosts && party.show_number().is_none()) else {
        page.company_mut().book = None;
        return;
    };
    let Some(chapter) = page.chapter() else { return };
    if page.company().party().is_some() && page.company().chapter == chapter {
        return;
    }
    let (book, contents) = page.lend();
    match party.open_book(book, contents, page.spot()) {
        Ok(number) => {
            let company = page.company_mut();
            (company.book, company.chapter, company.seen) = (Some(number), chapter, 0);
            (company.telling, company.easing, company.leads, company.overruled) = (None, None, false, false);
        }
        Err(error) => say(error.to_string(), cx),
    }
}

pub fn opened<P: Shared>(page: &mut P, cx: &mut Context<P>) {
    share(page, cx);
    let Some(party) = page.company().party().filter(|party| !party.hosts) else { return };
    let turn = party.turn();
    page.company_mut().seen = turn.count;
    apply(page, turn.at, cx);
}

pub fn heard<P: Shared>(page: &mut P, cx: &mut Context<P>) {
    share(page, cx);
    if page.chapter().is_none() {
        return;
    }
    let Some(party) = page.company().party() else { return };
    let (turn, me) = (party.turn(), party.me());
    let company = page.company_mut();
    if company.book != Some(turn.book) || company.seen == turn.count {
        return;
    }
    company.seen = turn.count;
    if turn.who != me {
        company.overruled = true;
    }
    if company.overruled && !company.alone && !company.leads {
        ease(page, turn.at, cx);
    }
}

pub fn wish<P: Shared>(page: &P) -> Option<bool> {
    page.chapter()?;
    let party = page.company().party().filter(|party| party.hosts)?;
    party.wishes().into_iter().find_map(|act| match act {
        Act::Next => Some(true),
        Act::Previous => Some(false),
        _ => None,
    })
}

pub fn ask<P: Shared>(page: &P, forward: bool, cx: &mut App) {
    if let Some((party, book)) = page.company().party().zip(page.company().borrowed) {
        party.ask_beside(book, forward);
        say(if forward { "On to the next chapter" } else { "Back to the chapter before" }, cx);
    }
}

pub fn quietly<P: Shared>(page: &mut P, act: impl FnOnce(&mut P)) {
    let before = std::mem::replace(&mut page.company_mut().applying, true);
    act(page);
    page.company_mut().applying = before;
}

pub fn moved<P: Shared>(page: &mut P, cx: &mut Context<P>) {
    tell(page, true, cx);
}

fn tell<P: Shared>(page: &mut P, leads: bool, cx: &mut Context<P>) {
    let company = page.company_mut();
    if company.book.is_none() || company.applying {
        return;
    }
    if leads {
        company.easing = None;
        company.leads |= !company.alone;
    }
    if company.telling.is_some() {
        return;
    }
    company.telling = Some(cx.spawn(async move |this, cx| {
        cx.background_executor().timer(THROTTLE).await;
        this.update(cx, |page, _| {
            let spot = page.spot();
            let company = page.company_mut();
            company.telling = None;
            let leads = std::mem::take(&mut company.leads);
            company.overruled &= !leads;
            if let Some((party, book)) = company.party().zip(company.book) {
                party.read_at(book, spot, leads);
            }
        })
        .ok();
    }));
}

fn apply<P: Shared>(page: &mut P, spot: f32, cx: &mut Context<P>) {
    quietly(page, |page| page.go(spot, cx));
    tell(page, false, cx);
    cx.notify();
}

fn ease<P: Shared>(page: &mut P, to: f32, cx: &mut Context<P>) {
    if !page.flows() || cx.reduce_motion() || (to - page.spot()).abs() > FAR {
        page.company_mut().easing = None;
        return apply(page, to, cx);
    }
    let until = Instant::now() + EASES;
    if let Some(easing) = &mut page.company_mut().easing {
        (easing.0, easing.1) = (to, until);
        return;
    }
    let task = cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(FRAME).await;
            let goes_on = this.update(cx, |page, cx| {
                let Some((to, until, _)) = page.company().easing else { return false };
                let left = to - page.spot();
                let there = left.abs() < CLOSE || Instant::now() > until;
                apply(page, if there { to } else { to - left * 0.75 }, cx);
                if there {
                    page.company_mut().easing = None;
                }
                !there
            });
            if !matches!(goes_on, Ok(true)) {
                return;
            }
        }
    });
    page.company_mut().easing = Some((to, until, task));
}

fn toggle_alone<P: Shared>(page: &mut P, cx: &mut Context<P>) {
    let company = page.company_mut();
    company.alone = !company.alone;
    company.leads = false;
    if !company.alone
        && let Some(party) = company.party()
    {
        company.easing = None;
        apply(page, party.turn().at, cx);
    }
    cx.notify();
}

pub fn closed(company: &Company, cx: &mut App) {
    if company.is_shared() && !company.is_guest() {
        app::stop_reading(cx);
    }
}

pub fn toggle_chat<P: Shared>(page: &mut P, window: &mut Window, cx: &mut Context<P>) -> bool {
    if page.company_mut().chat.take().is_some() {
        window.focus(page.keys(), cx);
    } else if page.company().is_shared() {
        let chat = cx.new(|cx| Chat::new(window, cx));
        chat.update(cx, |chat, cx| chat.focus(window, cx));
        page.company_mut().chat = Some(chat);
    } else {
        return false;
    }
    cx.notify();
    true
}

pub fn close_chat<P: Shared>(page: &mut P, window: &mut Window, cx: &mut Context<P>) {
    if page.company().chat.is_none() || !toggle_chat(page, window, cx) {
        cx.propagate();
    }
}

pub fn bar<P: Shared>(page: &P, window: &Window, cx: &mut Context<P>) -> Option<Div> {
    let company = page.company();
    let party = company.party()?;
    let colors = palette(cx);
    let (members, places) = (party.members(), party.places());
    let faces = places.into_iter().filter_map(|(who, spot)| {
        let member = members.iter().find(|member| member.id == who)?;
        let place = page.called(spot);
        Some(
            div()
                .id(("reads", usize::from(who)))
                .aria_label(format!("{}, {place}", name(who)))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .child(face(member, party.speaks(who), 32., cx))
                .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(place)),
        )
    });
    let (label, sign) = if company.alone { ("Follow", "users") } else { ("Following", "check") };
    let follow = button("follow", label, Some(sign), Tone::Quiet, cx)
        .aria_selected(!company.alone)
        .on_click(cx.listener(|page, _, _, cx| toggle_alone(page, cx)));
    let ground = if company.chat.is_some() { colors.accent.opacity(0.3) } else { transparent_black() };
    let write = filled_icon_button("chat", "message", "Write to the others", ground, cx).on_click(cx.listener(
        |page, _, window, cx| {
            toggle_chat(page, window, cx);
        },
    ));
    let held = div()
        .relative()
        .occlude()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .px(px(14.))
        .py(px(10.))
        .child(block(colors.surface, LARGE))
        .children(faces)
        .child(div().flex().flex_none().items_center().gap(px(6.)).child(follow).child(mic(&party, cx)).child(write));
    Some(
        div()
            .absolute()
            .top(safe_top(window) + px(if has_titlebar(window) { 60. } else { 70. }))
            .left_0()
            .right_0()
            .px(px(10.))
            .flex()
            .justify_center()
            .child(held),
    )
}

pub fn said<P: Shared>(page: &P, controls: bool, window: &Window, cx: &mut Context<P>) -> Vec<AnyElement> {
    let company = page.company();
    let Some(party) = company.party() else { return Vec::new() };
    let mut layers = chat::signs(&party, cx);
    let colors = palette(cx);
    let narrow = compact(window);
    let Some(chat) = company.chat.clone() else {
        let low = px(if controls { 110. } else { 36. });
        let left = px(if narrow { 12. } else { 32. });
        let bubbles = chat::bubbles(&party, cx);
        let column = div().absolute().left(left).bottom(low).flex().flex_col().items_start().gap(px(8.));
        layers.push(column.children(bubbles).into_any_element());
        return layers;
    };
    let close = icon_button("close-chat", "x", "Close the chat", cx).on_click(cx.listener(|page, _, window, cx| {
        toggle_chat(page, window, cx);
    }));
    let head = div().flex().flex_none().items_center().justify_between().py(px(8.));
    let panel = div()
        .absolute()
        .right_0()
        .bottom_0()
        .occlude()
        .flex()
        .flex_col()
        .when(narrow, |el| el.w_full().h(relative(0.5)).pb(window.insets().effective().bottom + px(10.)))
        .when(!narrow, |el| el.w(chat::WIDTH).h_full().pt(safe_top(window)).pb(px(12.)))
        .px(px(14.))
        .bg(colors.surface)
        .text_color(colors.text)
        .child(head.child(heading("Chat", cx)).child(close))
        .child(div().flex_1().min_h_0().child(chat));
    layers.push(panel.into_any_element());
    layers
}

pub fn spot_in(list: &ListState, base: usize) -> f32 {
    let top = list.logical_scroll_top();
    let tall = list.bounds_for_item(top.item_ix).map_or(px(0.), |row| row.size.height);
    let into = if tall > px(0.) { (top.offset_in_item / tall).clamp(0., 0.999) } else { 0. };
    top.item_ix.saturating_sub(base) as f32 + into
}

pub fn scroll_to_spot(list: &ListState, base: usize, spot: f32) {
    let item_ix = (base + spot as usize).min(list.item_count().saturating_sub(1));
    let tall = list.bounds_for_item(item_ix).map_or(px(0.), |row| row.size.height);
    list.scroll_to(ListOffset { item_ix, offset_in_item: tall * spot.fract() });
}
