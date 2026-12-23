//! Where someone is with a title, all of it in one dialog: the library, AniList, and the other sites.

use crate::anilist::civil;
use crate::anilist_sync::{self, Date, Rest};
use crate::app::{refresh, renew};
use crate::art::{ArtKey, Fit};
use crate::core::Core;
use crate::input::{FieldEvent, TextField};
use crate::model::{Entry, Kind, Work};
use crate::overlay::{self, Ask, form, say};
use crate::pages::{browse::field, tracking::tracking_menu};
use crate::pixel;
use crate::store::{Own, now};
use crate::theme::{DISPLAY, palette, palette_of};
use crate::trackers::{self, Mark, Service, Status, Track};
use crate::ui::*;
use anyhow::{Result, anyhow, ensure};
use gpui::{prelude::*, *};
use std::collections::HashSet;

/// Opens it for a title, in the library or not.
pub fn edit(work: Work, window: &mut Window, cx: &mut App) {
    // The one already kept knows its source.
    let known = Core::get(cx).store.work(&work.key).ok().flatten();
    let view = cx.new(|cx| Editor::new(known.unwrap_or(work), window, cx));
    overlay::dialog(view, window, cx);
}

/// What is typed in, in the order of `Editor::fields`.
#[derive(Clone, Copy)]
enum Blank {
    Progress,
    Volumes,
    Repeat,
    Started,
    Finished,
    Notes,
    List,
}

struct Editor {
    work: Work,
    /// None while the title is on no list.
    status: Option<Status>,
    score: f32,
    total: u32,
    private: bool,
    fields: [Entity<TextField>; 7],
    /// The lists someone made, and whether it is in them.
    lists: Vec<(i64, String, bool)>,
    /// The title on AniList, and what is there. None before that is known, or without an account.
    there: Option<(Track, Option<Mark>, Rest)>,
    signed_in: bool,
    loading: bool,
    saving: bool,
    /// Pressing it once more removes the title.
    sure: bool,
    error: Option<String>,
    scroll: ScrollHandle,
    _typed: Subscription,
}

impl Editor {
    fn new(work: Work, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let core = Core::get(cx);
        let store = &core.store;
        let names = Status::ALL.map(|status| status.name(work.kind));
        let of = store.categories_of(&work.key).unwrap_or_default();
        let categories = store.categories().unwrap_or_default();
        let on = |name: &str| categories.iter().any(|(id, known)| known == name && of.contains(id));
        let kept = store.in_library(&work.key).unwrap_or_default();
        let own = Status::ALL.into_iter().find(|status| on(status.name(work.kind)));
        let tracks = store.tracks(&work.key).unwrap_or_default();
        let mark = tracks.into_iter().find(|track| track.service == Service::AniList).and_then(|track| track.mark);
        let progress = anilist_sync::highest(&store.progress(&work.key).unwrap_or_default());
        let mut make = |hint: &'static str| cx.new(|cx| TextField::new(hint, cx));
        let fields = ["0", "0", "0", "Year-month-day", "Year-month-day", "Only you see these", "Name of a new list"]
            .map(&mut make);
        let typed = cx.subscribe_in(&fields[Blank::List as usize], window, |editor, _, event, window, cx| {
            if matches!(event, FieldEvent::Submitted) {
                editor.add_list(window, cx);
            }
        });
        let signed_in = trackers::account(&core, Service::AniList).is_some();
        let mut editor = Self {
            status: mark.as_ref().map(|mark| mark.status).or(kept.then(|| own.unwrap_or(Status::Current))),
            score: mark.as_ref().map_or(0., |mark| mark.score),
            total: mark.as_ref().map_or(0, |mark| mark.total).max(anilist_sync::total(&work)),
            private: false,
            fields,
            lists: categories
                .into_iter()
                .filter(|(_, name)| !names.contains(&name.as_str()))
                .map(|(id, name)| (id, name, of.contains(&id)))
                .collect(),
            there: None,
            loading: signed_in,
            signed_in,
            saving: false,
            sure: false,
            error: None,
            scroll: ScrollHandle::new(),
            _typed: typed,
            work,
        };
        editor.set(Blank::Progress, mark.map_or(progress, |mark| mark.progress.max(progress)).to_string(), window, cx);
        if signed_in {
            editor.look(window, cx);
        }
        editor
    }

    fn text(&self, of: Blank, cx: &App) -> String {
        self.fields[of as usize].read(cx).text().trim().to_owned()
    }

    fn number(&self, of: Blank, cx: &App) -> Result<u32> {
        let text = self.text(of, cx);
        if text.is_empty() { Ok(0) } else { text.parse().map_err(|_| anyhow!("“{text}” is not a number.")) }
    }

    fn set(&self, of: Blank, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.fields[of as usize].update(cx, |field, cx| field.set_text(text, window, cx));
    }

    /// Reads what AniList has.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (core, work) = (Core::get(cx), self.work.clone());
        cx.spawn_in(window, async move |this, cx| {
            let found = blocking::unblock(move || -> Result<_> {
                let Some(track) = trackers::track(&core, Service::AniList, &work)? else { return Ok(None) };
                let (mark, rest) = anilist_sync::read(&core, &track.id)?;
                Ok(Some((track, mark, rest)))
            })
            .await;
            this.update_in(cx, |editor, window, cx| {
                editor.loading = false;
                match found {
                    Ok(Some((track, mark, rest))) => {
                        if let Some(mark) = &mark {
                            let here = editor.number(Blank::Progress, cx).unwrap_or(0);
                            editor.status = Some(mark.status);
                            editor.score = mark.score;
                            editor.total = mark.total.max(editor.total);
                            editor.set(Blank::Progress, mark.progress.max(here).to_string(), window, cx);
                        }
                        editor.private = rest.private;
                        editor.set(Blank::Volumes, rest.volumes.to_string(), window, cx);
                        editor.set(Blank::Repeat, rest.repeat.to_string(), window, cx);
                        editor.set(Blank::Started, written(rest.started), window, cx);
                        editor.set(Blank::Finished, written(rest.finished), window, cx);
                        editor.set(Blank::Notes, rest.notes.clone(), window, cx);
                        editor.there = Some((track, mark, rest));
                    }
                    Ok(None) => editor.error = Some("AniList has no title by this name. It is kept here only.".into()),
                    Err(error) => editor.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Fills in what follows from it, where nothing was written yet.
    fn choose(&mut self, status: Status, window: &mut Window, cx: &mut Context<Self>) {
        self.status = Some(status);
        let today = written(today(cx));
        if status != Status::Planned && self.text(Blank::Started, cx).is_empty() && self.starts() {
            self.set(Blank::Started, today.clone(), window, cx);
        }
        if status == Status::Completed {
            if self.total > 0 {
                self.set(Blank::Progress, self.total.to_string(), window, cx);
            }
            if self.text(Blank::Finished, cx).is_empty() {
                self.set(Blank::Finished, today, window, cx);
            }
        }
        cx.notify();
    }

    /// Whether it was on no list, or only planned.
    fn starts(&self) -> bool {
        self.there.as_ref().is_some_and(|(_, mark, _)| mark.as_ref().is_none_or(|m| m.status == Status::Planned))
    }

    fn step(&mut self, of: Blank, by: i64, window: &mut Window, cx: &mut Context<Self>) {
        let most = if matches!(of, Blank::Progress) && self.total > 0 { self.total } else { 99_999 };
        let to = (i64::from(self.number(of, cx).unwrap_or(0)) + by).clamp(0, most.into());
        self.set(of, to.to_string(), window, cx);
        cx.notify();
    }

    fn add_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.text(Blank::List, cx);
        if name.is_empty() {
            return;
        }
        match Core::get(cx).store.add_category(&name) {
            Ok(id) => match self.lists.iter_mut().find(|(known, ..)| *known == id) {
                Some((.., on)) => *on = true,
                None => self.lists.push((id, name, true)),
            },
            Err(error) => self.error = Some(error.to_string()),
        }
        self.set(Blank::List, String::new(), window, cx);
        cx.notify();
    }

    /// What is on screen now, or what is wrong with it.
    fn filled(&self, cx: &App) -> Result<(Mark, Rest)> {
        let mark = Mark {
            status: self.status.unwrap_or(Status::Planned),
            progress: self.number(Blank::Progress, cx)?,
            score: self.score,
            total: self.total,
        };
        ensure!(
            self.total == 0 || mark.progress <= self.total,
            "It has {} {}s.",
            self.total,
            self.work.kind.unit().to_lowercase()
        );
        let rest = Rest {
            entry: self.there.as_ref().and_then(|(.., rest)| rest.entry),
            started: date(&self.text(Blank::Started, cx))?,
            finished: date(&self.text(Blank::Finished, cx))?,
            volumes: self.number(Blank::Volumes, cx)?,
            repeat: self.number(Blank::Repeat, cx)?,
            notes: self.text(Blank::Notes, cx),
            private: self.private,
        };
        Ok((mark, rest))
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_list(window, cx);
        let (mark, rest) = match self.filled(cx) {
            Ok(filled) => filled,
            Err(error) => {
                self.error = Some(error.to_string());
                return cx.notify();
            }
        };
        let (work, lists, there) = (self.work.clone(), self.lists.clone(), self.there.clone());
        let done = if there.is_some() { "Saved, on AniList too." } else { "Saved." };
        self.run(done, window, cx, move |core| {
            // First where it can fail, so that both stay alike.
            if let Some((track, before, _)) = there.filter(|(track, ..)| !track.off) {
                anilist_sync::write(core, &track.id, before.as_ref(), &mark, &rest)?;
                core.store.save_track(&work, &Track { mark: Some(mark.clone()), ..track })?;
                core.store.heard(&work.key, Service::AniList, u32::MAX)?;
            }
            keep(core, &work, &mark, &lists)?;
            tell_others(core, &work, &mark);
            Ok(())
        });
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.sure, true) {
            return cx.notify();
        }
        let (work, there) = (self.work.clone(), self.there.clone());
        self.run("Removed.", window, cx, move |core| {
            if let Some((track, _, rest)) = there {
                if let Some(entry) = rest.entry {
                    anilist_sync::remove(core, entry)?;
                }
                core.store.save_track(&work, &Track { mark: None, ..track })?;
                core.store.heard(&work.key, Service::AniList, u32::MAX)?;
            }
            core.store.set_in_library(&work, false)
        });
    }

    fn run(
        &mut self,
        done: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Core) -> Result<()> + Send + 'static,
    ) {
        if std::mem::replace(&mut self.saving, true) {
            return;
        }
        self.error = None;
        let core = Core::get(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = blocking::unblock(move || work(&core)).await;
            this.update_in(cx, |editor, window, cx| {
                editor.saving = false;
                match result {
                    Ok(()) => {
                        overlay::close(window, cx);
                        say(done, cx);
                        refresh(cx);
                    }
                    Err(error) => editor.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // Drawing

    fn header(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette_of(tint(&self.work), cx);
        let ground = palette(cx).surface;
        let narrow = compact(window);
        let cover = ArtKey::cover(&self.work, Fit::Thumb);
        let width = px(if narrow { 76. } else { 96. });
        let facts: Vec<_> = self.work.facts.iter().take(3).cloned().collect();
        div()
            .relative()
            .flex_none()
            .h(px(if narrow { 150. } else { 178. }))
            // Inside the frame of the dialog.
            .m(px(1.))
            .overflow_hidden()
            .child(div().absolute().inset_0().child(backdrop(&self.work, window, cx)).opacity(0.7))
            .child(scrim(0., ground, 1.))
            .child(div().absolute().left_0().right_0().bottom_0().h(px(56.)).child(pixel::dissolve(ground, 8.)))
            .child(
                div()
                    .absolute()
                    .left(px(if narrow { 16. } else { 24. }))
                    .right(px(if narrow { 16. } else { 24. }))
                    .bottom_0()
                    .flex()
                    .items_end()
                    .gap(px(16.))
                    .child(div().flex_none().w(width).h(width * 1.5).child(picture(
                        cover.as_ref(),
                        RADIUS,
                        colors.raised,
                        window,
                        cx,
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pb(px(4.))
                            .child(
                                div()
                                    .font_family(DISPLAY)
                                    .text_size(px(if narrow { 28. } else { 36. }))
                                    .line_height(relative(0.95))
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .child(self.work.title.clone()),
                            )
                            .child(
                                div().text_size(px(13.)).truncate().text_color(colors.muted).child(facts.join(" · ")),
                            ),
                    ),
            )
            .child(
                filled_icon_button("close", "x", "Close", ground.opacity(0.75), cx)
                    .absolute()
                    .top(px(10.))
                    .right(px(10.))
                    .on_click(|_, window, cx| overlay::close(window, cx)),
            )
    }

    fn stepper(&self, name: &'static str, of: Blank, note: Option<String>, cx: &mut Context<Self>) -> Div {
        let raised = palette(cx).raised;
        let by = |id: &'static str, label: &'static str, by: i64| {
            filled_icon_button((id, of as usize), id, format!("{label} {}", name.to_lowercase()), raised, cx)
                .on_click(cx.listener(move |editor, _, window, cx| editor.step(of, by, window, cx)))
        };
        let (less, more) = (by("minus", "Fewer", -1), by("plus", "More", 1));
        let box_ = field("hash", &self.fields[of as usize], cx).flex_1().min_w_0();
        let note = note.map(|note| div().flex_none().text_size(px(14.)).child(note));
        part(name, cx).child(div().flex().items_center().gap(px(8.)).child(less).child(box_.children(note)).child(more))
    }

    fn day(&self, name: &'static str, of: Blank, cx: &mut Context<Self>) -> Div {
        part(name, cx).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(field("calendar", &self.fields[of as usize], cx).flex_1().min_w_0())
                .child(chip(("today", of as usize), "Today", false, cx).h(CONTROL).on_click(cx.listener(
                    move |editor, _, window, cx| {
                        let today = written(today(cx));
                        editor.set(of, today, window, cx);
                    },
                ))),
        )
    }

    /// What only AniList has.
    fn rest(&self, wide: bool, cx: &mut Context<Self>) -> Div {
        let dates = pair(wide, self.day("Started", Blank::Started, cx), self.day("Finished", Blank::Finished, cx));
        let again = if self.work.kind == Kind::Anime { "Rewatches" } else { "Rereads" };
        let again = self.stepper(again, Blank::Repeat, None, cx);
        let private = part("Shown to others", cx).child(div().flex().child(segmented(
            "private",
            &[(false, "On AniList"), (true, "Private")],
            self.private,
            cx,
            cx.listener(|editor, private, _, cx| {
                editor.private = *private;
                cx.notify();
            }),
        )));
        let notes = part("Notes", cx).child(field("pencil", &self.fields[Blank::Notes as usize], cx));
        div().flex().flex_col().gap(px(20.)).child(dates).child(pair(wide, again, private)).child(notes)
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let listed = self.status.is_some() && (self.there.as_ref().is_some_and(|(.., rest)| rest.entry.is_some()))
            || Core::get(cx).store.in_library(&self.work.key).unwrap_or_default();
        let remove = listed.then(|| {
            let label = if self.sure { "Press again to remove it" } else { "Remove" };
            button("remove", label, Some("trash-2"), Tone::Quiet, cx)
                .on_click(cx.listener(|editor, _, window, cx| editor.remove(window, cx)))
        });
        let save = button("save", if self.saving { "Saving" } else { "Save" }, Some("check"), Tone::Primary, cx)
            .on_click(cx.listener(|editor, _, window, cx| editor.save(window, cx)));
        let error = self.error.clone().map(|error| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .pb(px(12.))
                .text_size(px(14.))
                .child(icon("triangle-alert", 24., colors.accent))
                .child(div().flex_1().min_w_0().child(error))
        });
        div().flex_none().child(div().h(px(1.)).bg(colors.line)).child(
            div()
                .p(px(16.))
                .children(error)
                .child(div().flex().gap(px(12.)).children(remove).child(div().flex_1()).child(save)),
        )
    }
}

/// What someone calls a title themselves.
fn rename(work: Work, window: &Window, cx: &mut App) {
    let Own { title, cover, blurb } = Core::get(cx).store.own(&work.key);
    let asks = vec![
        Ask { text: title, ..Ask::new("Name") },
        Ask { text: cover, ..Ask::new("Address of a cover") },
        Ask { text: blurb, ..Ask::new("Description") },
    ];
    let about = "Only for you, in this app. What is left empty stays as AniList or the source has it.";
    form("Your own name for it", about, asks, "Save", window, cx, move |texts, _, cx| {
        let [title, cover, blurb] = texts.try_into().unwrap_or_default();
        if !cover.is_empty() && !["https://", "http://", "file:"].iter().any(|start| cover.starts_with(start)) {
            return say("A cover needs an address that begins with https://.", cx);
        }
        let store = &Core::get(cx).store;
        // Without one of its own it needs the cover it came with, which its page asks for again.
        let saved = store.set_own(&work.key, &Own { title, cover, blurb }).and_then(|()| store.save_work(&work));
        if let Err(error) = saved {
            return say(error.to_string(), cx);
        }
        renew(cx);
    });
}

/// Two parts beside each other where there is room.
fn pair(wide: bool, one: Div, other: Div) -> Div {
    let both = div().flex().gap(px(20.));
    if wide { both.child(one.flex_1()).child(other.flex_1()) } else { both.flex_col().child(one).child(other) }
}

fn part(name: &'static str, cx: &App) -> Div {
    let name = div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(palette(cx).muted).child(name);
    div().flex().flex_col().min_w_0().gap(px(8.)).child(name)
}

fn today(cx: &App) -> Date {
    let (year, month, day) = civil(now() + Core::get(cx).store.clock_offset());
    [year as u32, month as u32, day as u32]
}

/// "2024-05-01", or less of it.
fn written([year, month, day]: Date) -> String {
    match (year, month, day) {
        (0, ..) => String::new(),
        (_, 0, _) => format!("{year}"),
        (.., 0) => format!("{year}-{month:02}"),
        _ => format!("{year}-{month:02}-{day:02}"),
    }
}

fn date(text: &str) -> Result<Date> {
    if text.is_empty() {
        return Ok([0; 3]);
    }
    let wrong = || anyhow!("“{text}” is not a date. Write it like 2024-05-01.");
    let mut date = [0; 3];
    let parts: Vec<&str> = text.split(['-', '/', '.']).collect();
    ensure!(parts.len() <= 3, wrong());
    for (to, part) in date.iter_mut().zip(parts) {
        *to = part.trim().parse().map_err(|_| wrong())?;
    }
    ensure!((1900..=2200).contains(&date[0]) && date[1] <= 12 && date[2] <= 31, wrong());
    Ok(date)
}

/// Makes the library like it.
fn keep(core: &Core, work: &Work, mark: &Mark, lists: &[(i64, String, bool)]) -> Result<()> {
    let store = &core.store;
    if !store.in_library(&work.key)? {
        store.set_in_library(work, true)?;
    }
    anilist_sync::shelve(core, work, mark.status)?;
    for (id, _, on) in lists {
        store.set_category(&work.key, *id, *on)?;
    }
    // Every number up to it is finished, and none after it.
    let entries = store.entries(&work.key)?;
    let numbered = (1..=mark.progress).map(|number| Entry::numbered(number.into()));
    let mut seen = HashSet::new();
    let all: Vec<Entry> = entries.into_iter().chain(numbered).filter(|entry| seen.insert(entry.key())).collect();
    let progress = store.progress(&work.key)?;
    let done = |entry: &&Entry| progress.get(&entry.key()).is_some_and(|progress| progress.done);
    let (up_to, after): (Vec<&Entry>, Vec<&Entry>) =
        all.iter().filter(|entry| entry.number > 0.).partition(|entry| entry.number <= mark.progress.into());
    let missing: Vec<&Entry> = up_to.into_iter().filter(|entry| !done(entry)).collect();
    let undone: Vec<&Entry> = after.into_iter().filter(done).collect();
    if !missing.is_empty() {
        store.set_done(work, &missing, true)?;
    }
    if !undone.is_empty() {
        store.set_done(work, &undone, false)?;
    }
    Ok(())
}

/// The other sites someone is signed in to, as far as the title was found there.
fn tell_others(core: &Core, work: &Work, mark: &Mark) {
    for track in core.store.tracks(&work.key).unwrap_or_default() {
        let Track { service, .. } = track;
        if service == Service::AniList || track.off || track.id.is_empty() || trackers::account(core, service).is_none()
        {
            continue;
        }
        let told = trackers::write(core, service, work.kind, &track.id, mark)
            .and_then(|()| core.store.save_track(work, &Track { mark: Some(mark.clone()), ..track }));
        if let Err(error) = told {
            log::warn!("telling {} about {}: {error}", service.name(), work.title);
            core.queue.say(format!("{} was not told: {error}", service.name()));
        }
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let wide = !compact(window);
        let kind = self.work.kind;
        let statuses = Status::ALL.into_iter().map(|status| {
            chip(("status", status as usize), status.name(kind), self.status == Some(status), cx)
                .on_click(cx.listener(move |editor, _, window, cx| editor.choose(status, window, cx)))
        });
        let statuses = part("Status", cx).child(div().flex().flex_wrap().gap(px(8.)).children(statuses));
        let of = (self.total > 0).then(|| format!("of {}", self.total));
        let progress = self.stepper(if kind == Kind::Anime { "Episodes" } else { "Chapters" }, Blank::Progress, of, cx);
        let editor = cx.weak_entity();
        let track = slider("score", "Score", self.score / 10., cx, move |to, _, cx| {
            editor
                .update(cx, |editor, cx| {
                    editor.score = (to * 20.).round() / 2.;
                    cx.notify();
                })
                .ok();
        });
        let score = part("Score", cx).child(
            div().flex().items_center().gap(px(16.)).h(CONTROL).child(track.flex_1()).child(
                div()
                    .flex_none()
                    .w(px(44.))
                    .text_right()
                    .font_family(DISPLAY)
                    .text_size(px(32.))
                    .text_color(if self.score > 0. { colors.accent } else { colors.muted })
                    .child(if self.score > 0. { self.score.to_string() } else { "–".into() }),
            ),
        );
        let body = match kind {
            Kind::Anime => div().child(pair(wide, progress, score)),
            Kind::Manga | Kind::Novel => {
                let volumes = self.there.is_some().then(|| self.stepper("Volumes", Blank::Volumes, None, cx));
                let volumes = volumes.unwrap_or_else(div);
                div().flex().flex_col().gap(px(20.)).child(pair(wide, progress, volumes)).child(score)
            }
        };
        let own = self.lists.iter().map(|(id, name, on)| {
            let id = *id;
            chip(("list", id as usize), name.clone(), *on, cx).on_click(cx.listener(move |editor, _, _, cx| {
                if let Some((.., on)) = editor.lists.iter_mut().find(|(known, ..)| *known == id) {
                    *on = !*on;
                }
                cx.notify();
            }))
        });
        let own = div().flex().flex_wrap().gap(px(8.)).children(own);
        let lists = part("Your own lists", cx)
            .when(!self.lists.is_empty(), |el| el.child(own))
            .child(field("plus", &self.fields[Blank::List as usize], cx).max_w(px(360.)));
        let rest = self.there.is_some().then(|| self.rest(wide, cx));
        let waiting = self.loading.then(|| {
            let text = div().text_size(px(14.)).text_color(colors.muted).child("Looking at your AniList entry");
            div().flex().items_center().gap(px(12.)).child(spinner("reading", cx)).child(text)
        });
        let hint = (!self.signed_in).then(|| {
            let text = "Connect AniList under Settings, Sync, and what you save here is saved there too.";
            div().text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(text)
        });
        let sites = (!trackers::connected(&Core::get(cx), kind).is_empty()).then(|| {
            let work = self.work.clone();
            chip("sites", "Which title it is on each site", false, cx)
                .child(icon("link", 24., colors.muted))
                .on_click(move |event, window, cx| tracking_menu(work.clone(), event.position(), window, cx))
        });
        let names = {
            let work = self.work.clone();
            let names =
                chip("names", "Its name, cover and description", false, cx).child(icon("pencil", 24., colors.muted));
            names.on_click(move |_, window, cx| rename(work.clone(), window, cx))
        };
        let more = div().flex().flex_wrap().gap(px(8.)).child(names).children(sites);
        let room = window.viewport_size().height * 0.92;
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .max_h(room)
            .pb(window.insets().effective().bottom)
            .child(self.header(window, cx))
            .child(
                div()
                    .id("entry")
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.scroll)
                    .gap(px(20.))
                    .px(px(if wide { 24. } else { 16. }))
                    .py(px(20.))
                    .child(statuses)
                    .child(body)
                    .children(waiting)
                    .children(rest)
                    .child(lists)
                    .children(hint)
                    .child(more),
            )
            .child(self.footer(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{date, keep, written};
    use crate::core::Core;
    use crate::model::{Entry, Work};
    use crate::trackers::{Mark, Status};

    #[test]
    fn dates_can_be_parts() {
        for text in ["", "2024", "2024-05", "2024-05-01"] {
            assert_eq!(written(date(text).unwrap()), text);
        }
        assert_eq!(date("2024/5/1").unwrap(), [2024, 5, 1]);
        for text in ["May", "24-05-01", "2024-13", "2024-05-01-02"] {
            assert!(date(text).is_err(), "{text}");
        }
    }

    #[test]
    fn the_library_follows() {
        let dir = std::env::temp_dir().join(format!("komado-entry-{}", std::process::id()));
        let core = Core::open(dir.clone(), dir.join("cache")).unwrap();
        let work = Work::unknown("al:1".into(), 1);
        let five: Vec<Entry> = (1..=5).map(|number| Entry::numbered(number.into())).collect();
        core.store.set_done(&work, &five.iter().collect::<Vec<_>>(), true).unwrap();
        let own = core.store.add_category("Friday").unwrap();
        core.store.save_entries(&work.key, &five).unwrap();
        let mark = Mark { status: Status::Paused, progress: 3, ..Mark::default() };
        keep(&core, &work, &mark, &[(own, "Friday".into(), true)]).unwrap();

        let progress = core.store.progress("al:1").unwrap();
        let done = |number: u32| progress.get(&format!("n{number}")).is_some_and(|progress| progress.done);
        assert_eq!((1..=5).map(done).collect::<Vec<_>>(), [true, true, true, false, false]);
        assert!(core.store.in_library("al:1").unwrap());
        assert_eq!(core.store.categories_of("al:1").unwrap().len(), 2, "its own list, and Paused");
        std::fs::remove_dir_all(dir).ok();
    }
}
