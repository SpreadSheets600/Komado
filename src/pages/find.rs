use crate::aloud;
use crate::app::{Route, go};
use crate::core::Core;
use crate::downloads::{self, State};
use crate::input::{FieldEvent, TextField};
use crate::marks::{Mark, texts};
use crate::model::{Entry, Kind, Work, story_order};
use crate::overlay::{self, dialog, say};
use crate::pages::browse::field;
use crate::pages::novel::Novel;
use crate::pixel::{LARGE, framed};
use crate::search::{self, Chapter, Hit, Meaning};
use crate::theme::{MARKS, palette};
use crate::ui::*;
use anyhow::Result;
use gpui::{prelude::*, *};
use std::{collections::HashSet, ops::Range, sync::Arc, time::Duration};

const TYPING: Duration = Duration::from_millis(140);
const NEAR: usize = 200;

pub struct Here {
    pub novel: WeakEntity<Novel>,
    pub ix: usize,
    pub texts: Vec<String>,
}

struct Learned {
    model: Meaning,
    from: usize,
    rows: Vec<Vec<Vec<f32>>>,
}

enum Offer {
    No,
    Asks,
    Gets(f32),
    Failed(String),
}

struct Find {
    work: Work,
    entries: Arc<Vec<Entry>>,
    novel: Option<WeakEntity<Novel>>,
    ix: usize,
    field: Entity<TextField>,
    marks: Vec<Mark>,
    chapters: Option<Arc<Vec<Chapter>>>,
    learned: Option<Arc<Learned>>,
    offer: Offer,
    asked: String,
    looked: String,
    exact: Vec<Hit>,
    alike: Vec<Hit>,
    searching: Task<()>,
    _typed: Subscription,
}

pub fn open(work: Work, entries: Arc<Vec<Entry>>, here: Option<Here>, window: &Window, cx: &mut App) {
    let core = Core::get(cx);
    let view = cx.new(|cx| {
        let field = cx.new(|cx| TextField::new("Words, or what it was about", cx));
        let typed = cx.subscribe_in(&field, window, |page: &mut Find, field, event, window, cx| match event {
            FieldEvent::Changed => {
                page.asked = field.read(cx).text().trim().to_owned();
                page.search(cx);
            }
            FieldEvent::Submitted => {
                if let Some((ix, block)) = page.exact.first().or(page.alike.first()).map(|hit| (hit.ix, hit.block)) {
                    page.show(ix, block, window, cx);
                }
            }
        });
        let english = aloud::spoken_in(&core, &work).starts_with("en");
        let (novel, ix, texts) = match here {
            Some(here) => (Some(here.novel), here.ix, Some(here.texts)),
            None => (None, 0, None),
        };
        let mut page = Find {
            marks: core.store.marks(&work.key).unwrap_or_default(),
            work,
            entries,
            novel,
            ix,
            field,
            chapters: None,
            learned: None,
            offer: if english && !search::is_here(&core) { Offer::Asks } else { Offer::No },
            asked: String::new(),
            looked: String::new(),
            exact: Vec::new(),
            alike: Vec::new(),
            searching: Task::ready(()),
            _typed: typed,
        };
        page.read(texts, english, cx);
        page
    });
    let focus = view.read(cx).field.focus_handle(cx);
    dialog(view, window, cx);
    if cfg!(not(target_os = "android")) {
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
    }
}

fn chapters(core: &Core, work: &Work, entries: &[Entry], here: Option<(usize, Vec<String>)>) -> Vec<Chapter> {
    let kept = core.store.downloads_of(&work.key).unwrap_or_default();
    let done = kept.iter().filter(|download| download.state == State::Done);
    let done: HashSet<String> = done.map(|download| download.entry.key()).collect();
    let read = |ix: usize| match &here {
        Some((now, own)) if *now == ix => Some(own.clone()),
        _ if done.contains(&entries[ix].key()) => {
            downloads::text(core, work, &entries[ix]).map(|blocks| texts(&blocks))
        }
        _ => None,
    };
    story_order(entries).into_iter().filter_map(|ix| Some(Chapter::new(ix, read(ix)?))).collect()
}

fn learn(core: &Core, chapters: &[Chapter], ix: usize) -> Result<Learned> {
    let model = Meaning::open(core)?;
    let at = chapters.iter().position(|chapter| chapter.ix == ix).unwrap_or(0);
    let from = at.saturating_sub(NEAR);
    let to = (at + NEAR).min(chapters.len());
    Ok(Learned { rows: model.all(&chapters[from..to]), model, from })
}

impl Find {
    fn read(&mut self, texts: Option<Vec<String>>, english: bool, cx: &mut Context<Self>) {
        let (core, work, entries, ix) = (Core::get(cx), self.work.clone(), self.entries.clone(), self.ix);
        cx.spawn(async move |this, cx| {
            let reading = {
                let core = core.clone();
                blocking::unblock(move || Arc::new(chapters(&core, &work, &entries, texts.map(|texts| (ix, texts)))))
            };
            let chapters = reading.await;
            let ready = this.update(cx, |page, cx| {
                page.chapters = Some(chapters);
                page.search(cx);
                english && search::is_here(&core)
            });
            if ready.unwrap_or(false) {
                this.update(cx, |page, cx| page.learn(cx)).ok();
            }
        })
        .detach();
    }

    fn learn(&mut self, cx: &mut Context<Self>) {
        let Some(chapters) = self.chapters.clone() else { return };
        let (core, ix) = (Core::get(cx), self.ix);
        cx.spawn(async move |this, cx| {
            let learned = blocking::unblock(move || learn(&core, &chapters, ix)).await;
            this.update(cx, |page, cx| {
                match learned {
                    Ok(learned) => page.learned = Some(Arc::new(learned)),
                    Err(error) => page.offer = Offer::Failed(error.to_string()),
                }
                page.search(cx);
            })
            .ok();
        })
        .detach();
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        self.offer = Offer::Gets(0.);
        cx.notify();
        let core = Core::get(cx);
        let (told, mut hears) = futures::channel::mpsc::unbounded();
        let fetching = blocking::unblock(move || {
            search::fetch(&core, |done| {
                told.unbounded_send(done).ok();
            })
        });
        cx.spawn(async move |this, cx| {
            while let Some(done) = futures::StreamExt::next(&mut hears).await {
                this.update(cx, |page, cx| {
                    page.offer = Offer::Gets(done);
                    cx.notify();
                })
                .ok();
            }
            let fetched = fetching.await;
            this.update(cx, |page, cx| {
                match fetched {
                    Ok(()) => {
                        page.offer = Offer::No;
                        page.learn(cx);
                    }
                    Err(error) => page.offer = Offer::Failed(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let (asked, chapters) = (self.asked.clone(), self.chapters.clone());
        let Some(chapters) = chapters.filter(|_| !asked.is_empty()) else {
            self.exact.clear();
            self.alike.clear();
            self.searching = Task::ready(());
            return;
        };
        let learned = self.learned.clone();
        self.searching = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING).await;
            let looked = asked.clone();
            let looking = blocking::unblock(move || {
                let exact = search::words(&chapters, &asked);
                let mut alike = Vec::new();
                if let Some(learned) = learned {
                    let near = &chapters[learned.from..learned.from + learned.rows.len()];
                    alike = search::alike(near, &learned.rows, &learned.model.of(&asked));
                    alike.retain(|hit| !exact.iter().any(|other| (other.ix, other.block) == (hit.ix, hit.block)));
                }
                (exact, alike)
            });
            let (exact, alike) = looking.await;
            this.update(cx, |page, cx| {
                page.looked = looked;
                page.exact = exact;
                page.alike = alike;
                cx.notify();
            })
            .ok();
        });
    }

    fn show(&mut self, ix: usize, block: usize, window: &mut Window, cx: &mut Context<Self>) {
        overlay::close(window, cx);
        let open = self.novel.as_ref().and_then(|novel| novel.upgrade()).filter(|novel| novel.read(cx).ix() == ix);
        match open {
            Some(novel) => novel.update(cx, |novel, cx| novel.seek(block, cx)),
            None => {
                let (work, entries) = (self.work.clone(), self.entries.clone());
                go(Route::Entry { work, entries, ix, page: Some(block) }, window, cx);
            }
        }
    }

    fn show_mark(&mut self, mark: &Mark, window: &mut Window, cx: &mut Context<Self>) {
        match self.entries.iter().position(|entry| entry.key() == mark.entry) {
            Some(ix) => self.show(ix, mark.block, window, cx),
            None => say("The source of this novel does not list this chapter.", cx),
        }
    }

    fn remove(&mut self, mark: &Mark, cx: &mut Context<Self>) {
        if let Err(error) = Core::get(cx).store.remove_mark(&self.work.key, mark) {
            say(format!("The mark is still there. {error}"), cx);
        }
        self.marks = Core::get(cx).store.marks(&self.work.key).unwrap_or_default();
        if let Some(novel) = self.novel.as_ref().and_then(|novel| novel.upgrade()) {
            novel.update(cx, |novel, cx| novel.place_marks(cx));
        }
        cx.notify();
    }

    fn mark(&self, ix: usize, mark: &Mark, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let color =
            (mark.color as usize).checked_sub(1).and_then(|at| MARKS.get(at)).map_or(colors.accent, |(_, c)| *c);
        let (shown, removed) = (mark.clone(), mark.clone());
        let words = div().line_clamp(3).text_ellipsis().child(mark.words.clone());
        let note = (!mark.note.is_empty())
            .then(|| div().text_size(px(14.)).line_height(px(20.)).text_color(colors.muted).child(mark.note.clone()));
        let body = line(("mark", ix), &mark.label, &colors, cx)
            .child(words)
            .children(note)
            .on_click(cx.listener(move |page, _, window, cx| page.show_mark(&shown, window, cx)));
        let remove = icon_button(("remove-mark", ix), "trash-2", "Take the mark away", cx)
            .on_click(cx.listener(move |page, _, _, cx| page.remove(&removed, cx)));
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_none().w(px(6.)).h(px(44.)).bg(color))
            .child(body.flex_1())
            .child(remove)
    }

    fn hit(&self, id: &'static str, at: usize, hit: &Hit, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let (ix, block) = (hit.ix, hit.block);
        let text = format!("{}{}{}", hit.before, hit.words, hit.after);
        let found: Range<usize> = hit.before.len()..hit.before.len() + hit.words.len();
        let style = HighlightStyle { background_color: Some(colors.accent.opacity(0.35)), ..Default::default() };
        let words = StyledText::new(text).with_highlights((!found.is_empty()).then_some((found, style)));
        line((id, at), &self.entries[ix].label(Kind::Novel), &colors, cx)
            .child(div().line_clamp(3).text_ellipsis().child(words))
            .on_click(cx.listener(move |page, _, window, cx| page.show(ix, block, window, cx)))
    }

    fn offer(&self, cx: &mut Context<Self>) -> Option<Div> {
        let colors = palette(cx);
        let size = search::size() / 1_000_000;
        let words = |text: String| {
            div().flex_1().min_w(px(200.)).text_size(px(14.)).line_height(px(20.)).text_color(colors.muted).child(text)
        };
        let get = |label: &'static str| {
            button("get-meaning", label, Some("download"), Tone::Quiet, cx)
                .on_click(cx.listener(|page, _, _, cx| page.fetch(cx)))
        };
        let row = div().relative().flex().flex_wrap().items_center().gap(px(12.));
        let body = match &self.offer {
            Offer::No => return None,
            Offer::Asks => row
                .child(words(format!(
                    "Komado can also find passages by what they are about. It needs {size} MB once, works on this device, and only knows English."
                )))
                .child(get("Get it")),
            Offer::Gets(done) => {
                row.child(words(format!("{:.0} of {size} MB", done * size as f32))).child(bar(*done, &colors))
            }
            Offer::Failed(error) => row.child(words(error.clone())).child(get("Try again")),
        };
        Some(div().relative().p(px(16.)).child(framed(colors.raised, colors.line, LARGE)).child(body))
    }
}

fn line(id: impl Into<ElementId>, chapter: &str, colors: &crate::theme::Palette, cx: &App) -> Stateful<Div> {
    let raised = colors.raised;
    pressable(div().id(id), chapter.to_owned(), cx)
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .px(px(10.))
        .py(px(8.))
        .rounded(RADIUS)
        .hover(move |s| s.bg(raised))
        .text_size(px(15.))
        .line_height(px(22.))
        .child(
            div().text_size(px(13.)).line_height(px(18.)).truncate().text_color(colors.muted).child(chapter.to_owned()),
        )
}

impl Render for Find {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let bottom = if compact(window) { window.insets().effective().bottom } else { px(0.) };
        let about = |text: String| div().text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(text);
        let title =
            |text: &'static str| div().pt(px(8.)).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(text);
        let mut body = Vec::new();
        if self.asked.is_empty() {
            body.push(title("Marks").into_any_element());
            if self.marks.is_empty() {
                let empty = "Nothing is marked yet. Hold a sentence, or right-click it, to mark it.";
                body.push(about(empty.into()).into_any_element());
            }
            let marks = self.marks.clone();
            body.extend(marks.iter().enumerate().map(|(ix, mark)| self.mark(ix, mark, cx).into_any_element()));
        } else if let Some(chapters) = &self.chapters {
            let place = match (self.novel.is_some(), chapters.len()) {
                (true, 1) => "Searches this chapter. Downloaded chapters are searched too.".into(),
                (_, 0) => "Only downloaded chapters can be searched, and there is none yet.".into(),
                (_, 1) => "Searches one downloaded chapter.".into(),
                (_, count) => format!("Searches {count} chapters: those on this device."),
            };
            body.push(about(place).into_any_element());
            if self.exact.is_empty() && self.looked == self.asked && !chapters.is_empty() {
                body.push(title("No sentence has these words").into_any_element());
            }
            let (exact, alike) = (std::mem::take(&mut self.exact), std::mem::take(&mut self.alike));
            body.extend(exact.iter().enumerate().map(|(ix, hit)| self.hit("hit", ix, hit, cx).into_any_element()));
            if !alike.is_empty() {
                body.push(title("About the same").into_any_element());
            }
            body.extend(alike.iter().enumerate().map(|(ix, hit)| self.hit("alike", ix, hit, cx).into_any_element()));
            (self.exact, self.alike) = (exact, alike);
        } else {
            body.push(loading("finding", cx).into_any_element());
        }
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(px(14.))
            .p(px(20.))
            .pb(px(0.))
            .text_color(colors.text)
            .child(heading("Search and marks", cx))
            .child(field("search", &self.field, cx))
            .child(
                div()
                    .id("found")
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .min_h(px(180.))
                    .pb(px(20.) + bottom)
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .children(body)
                    .children(self.offer(cx)),
            )
    }
}
