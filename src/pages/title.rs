use crate::anilist::{self, Details};
use crate::anilist_sync;
use crate::app::{Route, Tab, back, go};
use crate::art::{self, ArtKey, Fit};
use crate::core::Core;
use crate::downloads::{self, Download, State};
use crate::extensions::{About, Installed, Item, Items, Source, about, entries, find, sources};
use crate::input::{FieldEvent, TextField};
use crate::local::{self, LOCAL};
use crate::mascot::Pose;
use crate::model::{Entry, Kind, Link, Progress, Work, resume_index, story_order};
use crate::overlay::{Ask, Item as MenuItem, form, menu, say};
use crate::pages::{
    browse::field,
    entry::edit,
    home::{save_button, works},
    reader::bookmarks_menu,
    source::check_button,
};
use crate::pixel::{self, stepped};
use crate::store::now;
use crate::theme::{DISPLAY, palette};
use crate::trackers;
use crate::ui::*;
use anyhow::Result;
use futures::stream::{FuturesUnordered, StreamExt};
use gpui::{prelude::*, *};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

const DETAILS_FRESH: i64 = 6 * 3600;
/// Enough to find a title without asking every site someone has installed.
const MAX_SOURCES: usize = 12;

type Act = Box<dyn Fn(&mut TitlePage, &mut Context<TitlePage>)>;

enum Stage {
    /// Looking for the title in the installed sources.
    Looking,
    Loading,
    Ready,
    NoSources,
    NotFound,
    Failed(String),
}

/// What the lower half of the page shows.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Entries,
    Related,
}

/// What else than being unfinished a list can be narrowed to.
#[derive(Clone, Copy, PartialEq)]
enum Only {
    Downloaded,
    Bookmarked,
}

pub struct TitlePage {
    work: Work,
    details: Details,
    saved: bool,
    stage: Stage,
    entries: Arc<Vec<Entry>>,
    /// Entry indices in the order shown.
    order: Vec<usize>,
    newest_first: bool,
    /// Hides what is finished.
    unfinished: bool,
    /// Shows only those with something about them.
    only: Option<Only>,
    /// Those with a bookmark in them.
    bookmarked: HashSet<String>,
    /// Groups whose uploads are hidden.
    hidden: Vec<String>,
    /// The group whose upload is taken when there are several.
    preferred: Option<String>,
    /// Those chosen to do something with, while choosing.
    chosen: Option<HashSet<usize>>,
    progress: HashMap<String, Progress>,
    downloads: HashMap<String, Download>,
    resume: bool,
    whole_blurb: bool,
    part: Part,
    picker: Option<Picker>,
    field: Entity<TextField>,
    list: ListState,
    shelves: [ScrollHandle; 3],
    /// Every source the title is known in.
    links: Vec<Link>,
    /// All installed sources were asked for it since the page opened.
    looked: bool,
    /// Why the list is not from the source chosen.
    swapped: Option<String>,
    search: Task<()>,
    work_task: Task<()>,
    window: AnyWindowHandle,
    _typed: Subscription,
}

/// Choosing where the episodes or chapters come from.
struct Picker {
    source: (Installed, Source),
    found: Vec<Item>,
    loading: bool,
    error: Option<String>,
    search: Task<()>,
}

impl TitlePage {
    pub fn new(mut work: Work, resume: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let core = Core::get(cx);
        if work.link.is_none() {
            work.link = core.store.work(&work.key).ok().flatten().and_then(|saved| saved.link);
        }
        let entries = core.store.entries(&work.key).unwrap_or_default();
        let field = cx.new(|cx| TextField::new("Search this source", cx));
        let typed = cx.subscribe(&field, |page, _, event, cx| {
            if matches!(event, FieldEvent::Submitted) {
                page.search_source(cx);
            }
        });
        let mut page = Self {
            newest_first: work.kind == Kind::Manga,
            unfinished: false,
            only: None,
            bookmarked: HashSet::new(),
            hidden: Vec::new(),
            preferred: None,
            chosen: None,
            work,
            details: Details::default(),
            saved: false,
            stage: Stage::Looking,
            entries: Arc::new(entries),
            order: Vec::new(),
            progress: HashMap::new(),
            downloads: HashMap::new(),
            resume,
            whole_blurb: false,
            part: Part::Entries,
            picker: None,
            field,
            list: ListState::new(3, ListAlignment::Top, px(600.)),
            shelves: Default::default(),
            links: Vec::new(),
            looked: false,
            swapped: None,
            search: Task::ready(()),
            work_task: Task::ready(()),
            window: window.window_handle(),
            _typed: typed,
        };
        page.view_settings(cx);
        page.refresh(cx);
        page.load_details(cx);
        page.connect(cx);
        page
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        self.progress = store.progress(&self.work.key).unwrap_or_default();
        let downloads = store.downloads_of(&self.work.key).unwrap_or_default();
        self.downloads = downloads.into_iter().map(|download| (download.entry.key(), download)).collect();
        self.saved = store.in_library(&self.work.key).unwrap_or_default();
        let marks = store.bookmarks(&self.work.key).unwrap_or_default();
        self.bookmarked = marks.into_iter().map(|mark| mark.entry).collect();
        if self.unfinished || self.only.is_some() {
            self.sort();
        }
        // Someone may have gone to install a source and come back.
        if matches!(self.stage, Stage::NoSources) && !sources(&Core::get(cx), self.work.kind).is_empty() {
            self.connect(cx);
        }
        cx.notify();
    }

    /// Someone gave it a name or a cover of their own, or took one back.
    pub fn renew(&mut self, cx: &mut Context<Self>) {
        self.load_details(cx);
        self.work = Core::get(cx).store.renamed(self.work.clone());
        self.refresh(cx);
    }

    pub fn seed(&self) -> Option<Hsla> {
        tint(&self.work)
    }

    /// How this title's list was last arranged.
    fn view_settings(&mut self, cx: &App) {
        let store = &Core::get(cx).store;
        if let Some(order) = store.setting(&format!("title.order:{}", self.work.key)) {
            self.newest_first = order == "newest";
        }
        self.unfinished = store.setting(&format!("title.unfinished:{}", self.work.key)).as_deref() == Some("1");
        let hidden = store.setting(&format!("title.hidden:{}", self.work.key));
        self.hidden = hidden.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        self.preferred = store.setting(&format!("title.preferred:{}", self.work.key)).filter(|name| !name.is_empty());
        self.only = match store.setting(&format!("title.only:{}", self.work.key)).as_deref() {
            Some("downloaded") => Some(Only::Downloaded),
            Some("bookmarked") => Some(Only::Bookmarked),
            _ => None,
        };
    }

    fn arrange(&mut self, setting: &str, value: &str, cx: &mut Context<Self>) {
        if let Err(error) = Core::get(cx).store.set_setting(&format!("title.{setting}:{}", self.work.key), value) {
            log::error!("saving how {} is arranged: {error}", self.work.title);
        }
        self.view_settings(cx);
        self.sort();
        cx.notify();
    }

    fn load_details(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let Some(id) = self.work.anilist else {
            return self.load_source_details(cx);
        };
        let key = format!("details-2:{id}");
        if let Some((details, age)) = core.store.cached::<Details>(&key) {
            self.show_details(details, cx);
            // What has ended hardly changes.
            let fresh = if self.work.has_ended() { 7 * 86_400 } else { DETAILS_FRESH };
            if age < fresh {
                return;
            }
        }
        cx.spawn(async move |this, cx| {
            let found = blocking::unblock(move || {
                let found = anilist::details(&core, id)?;
                core.store.cache(&key, &found)?;
                anyhow::Ok(found)
            })
            .await;
            this.update(cx, |page, cx| match found {
                Ok(details) => page.show_details(details, cx),
                Err(error) if page.work.title.is_empty() => {
                    page.stage = Stage::Failed(error.to_string());
                    cx.notify();
                }
                Err(error) => log::warn!("details of {id}: {error}"),
            })
            .ok();
        })
        .detach();
    }

    fn show_details(&mut self, mut details: Details, cx: &mut Context<Self>) {
        let was_unknown = self.work.title.is_empty();
        if let Some(work) = details.work.take() {
            let work = Core::get(cx).store.renamed(work);
            self.work = Work { link: self.work.link.take(), ..work };
        }
        self.details = details;
        if self.saved {
            Core::get(cx).store.save_work(&self.work).ok();
        }
        if was_unknown {
            self.newest_first = self.work.kind == Kind::Manga;
            self.view_settings(cx);
            self.connect(cx);
        }
        cx.notify();
    }

    /// Titles opened from a source have only what that source says about them.
    fn load_source_details(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let Some(link) = self.work.origin().cloned() else { return };
        let key = format!("about:{}", self.work.key);
        if let Some((known, age)) = core.store.cached::<About>(&key) {
            self.show_about(known, cx);
            if age < DETAILS_FRESH {
                return;
            }
        }
        cx.spawn(async move |this, cx| {
            let found = about(&core, &link).await;
            if let Ok(found) = &found
                && let Err(error) = core.store.cache(&key, found)
            {
                log::warn!("keeping {key}: {error}");
            }
            this.update(cx, |page, cx| match found {
                Ok(found) => page.show_about(found, cx),
                Err(error) => log::warn!("details of {}: {error}", page.work.title),
            })
            .ok();
        })
        .detach();
    }

    fn show_about(&mut self, found: About, cx: &mut Context<Self>) {
        let work = &mut self.work;
        work.cover = found.cover.or(work.cover.take());
        work.banner = found.background;
        work.blurb = found.description.as_deref().map(anilist::plain_text);
        work.genres = found.genres;
        work.genres.retain(|genre| genre.chars().any(char::is_alphanumeric));
        work.credit = found.author;
        self.work = Core::get(cx).store.renamed(self.work.clone());
        cx.notify();
    }

    /// Lists the title's episodes or chapters, after finding it in a source if it has none.
    fn connect(&mut self, cx: &mut Context<Self>) {
        if self.work.title.is_empty() {
            return;
        }
        self.links = Core::get(cx).store.links(&self.work).unwrap_or_default();
        if self.links.is_empty() { self.look(None, cx) } else { self.load_entries(cx) }
    }

    /// Asks the installed sources the title is not known in, all at once. The first that surely has it
    /// is used if none is yet, or if those there were failed. The others are remembered.
    fn look(&mut self, failure: Option<String>, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        self.looked = true;
        let mut sources = sources(&core, self.work.kind);
        let any = !sources.is_empty();
        sources.retain(|(extension, source)| {
            self.links.iter().all(|link| (&link.pkg, &link.source) != (&extension.package.pkg, &source.id))
        });
        sources.truncate(MAX_SOURCES);
        self.stage = match &failure {
            None if !any => Stage::NoSources,
            Some(error) if sources.is_empty() => Stage::Failed(error.clone()),
            _ => Stage::Looking,
        };
        cx.notify();
        if !matches!(self.stage, Stage::Looking) {
            return;
        }
        let work = self.work.clone();
        self.search = cx.spawn(async move |this, cx| {
            let mut asked: FuturesUnordered<_> =
                sources.iter().map(|(extension, source)| find(&core, &work, extension, source)).collect();
            let mut best: Option<(f32, Link)> = None;
            let mut error = failure.clone();
            while let Some(found) = asked.next().await {
                match found {
                    Ok(Some((score, link))) if score > 0.95 => {
                        this.update(cx, |page, cx| page.found(link, cx)).ok();
                    }
                    Ok(Some((score, link))) if best.as_ref().is_none_or(|(top, _)| score > *top) => {
                        best = Some((score, link));
                    }
                    Ok(_) => {}
                    Err(problem) => {
                        error.get_or_insert(problem.to_string());
                    }
                }
            }
            this.update(cx, |page, cx| {
                if !matches!(page.stage, Stage::Looking) {
                    return;
                }
                page.stage = match (best, error) {
                    // Only a likely match: fine to start with, not to swap a known one for.
                    (Some((_, link)), _) if failure.is_none() => return page.choose(link, cx),
                    (_, Some(error)) => Stage::Failed(error),
                    _ => Stage::NotFound,
                };
                cx.notify();
            })
            .ok();
        });
    }

    fn found(&mut self, link: Link, cx: &mut Context<Self>) {
        if matches!(self.stage, Stage::Looking | Stage::Failed(_)) {
            return self.choose(link, cx);
        }
        self.remember(link, cx);
        cx.notify();
    }

    fn remember(&mut self, link: Link, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        if let Err(error) = store.save_link(&self.work.key, &link) {
            log::error!("saving a source of {}: {error}", self.work.title);
        }
        match self.links.iter_mut().find(|known| known.same_source(&link)) {
            Some(known) => *known = link,
            None => self.links.push(link),
        }
    }

    fn choose(&mut self, link: Link, cx: &mut Context<Self>) {
        self.picker = None;
        if self.work.link.as_ref().is_none_or(|own| !own.same_source(&link)) {
            // Those of another source.
            self.entries = Arc::default();
            self.sort();
        }
        self.remember(link.clone(), cx);
        self.use_link(link, cx);
        self.load_entries(cx);
    }

    fn use_link(&mut self, link: Link, cx: &mut Context<Self>) {
        // The one from before sources were remembered in a list of their own.
        if let Some(before) = self.work.link.replace(link) {
            if self.links.iter().all(|known| !known.same_source(&before)) {
                self.remember(before.clone(), cx);
            }
            self.work.origin.get_or_insert(before);
        }
        if let Err(error) = Core::get(cx).store.save_work(&self.work) {
            log::error!("saving {}: {error}", self.work.title);
        }
    }

    /// From the source in use, or the first other one that answers.
    fn load_entries(&mut self, cx: &mut Context<Self>) {
        let (core, kind) = (Core::get(cx), self.work.kind);
        let mut links = self.links.clone();
        links.sort_by_key(|link| !self.work.link.as_ref().is_some_and(|own| own.same_source(link)));
        self.stage = Stage::Loading;
        self.swapped = None;
        // Those seen last time can be read while the source is asked again.
        if !self.entries.is_empty() {
            self.show_entries(cx);
        }
        cx.notify();
        self.work_task = cx.spawn(async move |this, cx| {
            let mut failure = None;
            let mut empty = false;
            for link in &links {
                match entries(&core, kind, link).await {
                    Ok(entries) if entries.is_empty() => empty = true,
                    Ok(entries) => {
                        let link = link.clone();
                        let swapped = (link != links[0]).then(|| {
                            format!(
                                "{} did not work just now. This is from {}.",
                                links[0].source_name, link.source_name
                            )
                        });
                        this.update(cx, |page, cx| {
                            page.swapped = swapped;
                            page.use_link(link, cx);
                            page.listed(entries, cx);
                        })
                        .ok();
                        return;
                    }
                    Err(error) => {
                        failure.get_or_insert(error.to_string());
                    }
                }
            }
            this.update(cx, |page, cx| {
                // One may have turned up since.
                if let Some(new) = page.links.iter().find(|link| !links.contains(link)).cloned() {
                    return page.choose(new, cx);
                }
                match failure {
                    Some(error) if !page.entries.is_empty() => {
                        page.swapped = Some(format!("This list is from last time. {error}"));
                        cx.notify();
                    }
                    Some(error) if !page.looked => page.look(Some(error), cx),
                    Some(error) if !empty => {
                        page.stage = Stage::Failed(error);
                        cx.notify();
                    }
                    _ => page.listed(Vec::new(), cx),
                }
            })
            .ok();
        });
    }

    fn listed(&mut self, entries: Vec<Entry>, cx: &mut Context<Self>) {
        if let Err(error) = Core::get(cx).store.save_entries(&self.work.key, &entries) {
            log::error!("saving the list of {}: {error}", self.work.title);
        }
        // Places in the list before mean nothing in another one.
        if *self.entries != entries {
            self.chosen = None;
        }
        self.entries = Arc::new(entries);
        self.show_entries(cx);
    }

    fn show_entries(&mut self, cx: &mut Context<Self>) {
        self.stage = Stage::Ready;
        self.sort();
        cx.notify();
        if std::mem::take(&mut self.resume) && !self.entries.is_empty() {
            let ix = self.next_up();
            let route = self.route(ix);
            cx.defer({
                let window = self.window;
                move |cx| {
                    window.update(cx, |_, window, cx| go(route, window, cx)).ok();
                }
            });
        }
    }

    fn sort(&mut self) {
        self.order = if self.part == Part::Entries { story_order(&self.entries) } else { Vec::new() };
        let uploads = self.uploads();
        self.order.retain(|ix| {
            let key = self.entries[*ix].key();
            uploads.contains(ix)
                && !(self.unfinished && self.progress.get(&key).is_some_and(|p| p.done))
                && match self.only {
                    Some(Only::Downloaded) => self.downloads.contains_key(&key),
                    Some(Only::Bookmarked) => self.bookmarked.contains(&key),
                    None => true,
                }
        });
        if self.newest_first {
            self.order.reverse();
        }
        let shown = self.list.item_count() - 3;
        self.list.splice(2..2 + shown, self.order.len());
    }

    /// The uploads someone wants to see, by their groups.
    fn uploads(&self) -> HashSet<usize> {
        uploads(&self.entries, &self.hidden, self.preferred.as_deref())
    }

    /// The list as it is read or watched, and the place in it of one of `entries`.
    fn readable(&self, ix: usize) -> (Arc<Vec<Entry>>, usize) {
        let uploads = self.uploads();
        if uploads.len() == self.entries.len() {
            return (self.entries.clone(), ix);
        }
        let kept: Vec<usize> =
            (0..self.entries.len()).filter(|other| uploads.contains(other) || *other == ix).collect();
        let at = kept.iter().position(|other| *other == ix).unwrap_or(0);
        (Arc::new(kept.into_iter().map(|ix| self.entries[ix].clone()).collect()), at)
    }

    fn next_up(&self) -> usize {
        let next = resume_index(&self.entries, |key| self.progress.get(key).cloned());
        let (key, uploads) = (self.entries.get(next).map(Entry::key), self.uploads());
        let same = |ix: &usize| uploads.contains(ix) && Some(self.entries[*ix].key()) == key;
        (0..self.entries.len()).find(same).unwrap_or(next)
    }

    fn route(&self, ix: usize) -> Route {
        let (entries, ix) = self.readable(ix);
        Route::Entry { work: self.work.clone(), entries, ix, page: None }
    }

    fn toggle_saved(&mut self, cx: &mut Context<Self>) {
        match Core::get(cx).store.set_in_library(&self.work, !self.saved) {
            Ok(()) => self.saved = !self.saved,
            Err(error) => log::error!("saving {}: {error}", self.work.title),
        }
        anilist_sync::shortly();
        cx.notify();
    }

    fn toggle_done(&mut self, ix: usize, cx: &mut Context<Self>) {
        let done = self.progress.get(&self.entries[ix].key()).is_some_and(|p| p.done);
        self.mark(&[ix], !done, cx);
    }

    fn mark(&mut self, which: &[usize], done: bool, cx: &mut Context<Self>) {
        let entries: Vec<&Entry> = which.iter().map(|ix| &self.entries[*ix]).collect();
        if let Err(error) = Core::get(cx).store.set_done(&self.work, &entries, done) {
            say(format!("That was not saved. {error}"), cx);
        } else if done {
            trackers::reached(&Core::get(cx), &self.work, entries);
        } else {
            anilist_sync::went_back(&Core::get(cx), &self.work);
        }
        self.refresh(cx);
    }

    fn download(&mut self, which: &[usize], cx: &mut Context<Self>) {
        let entries: Vec<&Entry> = which.iter().map(|ix| &self.entries[*ix]).collect();
        if let Err(error) = downloads::add(&Core::get(cx), &self.work, &entries) {
            say(error.to_string(), cx);
        }
        self.refresh(cx);
    }

    fn remove(&mut self, keys: &[String], cx: &mut Context<Self>) {
        if let Err(error) = downloads::remove(&Core::get(cx), &self.work.key, keys) {
            say(error.to_string(), cx);
        }
        self.refresh(cx);
    }

    /// Those not finished and not downloaded, in the order of the story.
    fn to_download(&self) -> Vec<usize> {
        let (mut order, uploads) = (story_order(&self.entries), self.uploads());
        order.retain(|ix| {
            let key = self.entries[*ix].key();
            uploads.contains(ix)
                && !self.progress.get(&key).is_some_and(|p| p.done)
                && !self.downloads.contains_key(&key)
        });
        order
    }

    /// This one and all that come before it.
    fn up_to(&self, ix: usize) -> Vec<usize> {
        let order = story_order(&self.entries);
        let end = order.iter().position(|other| *other == ix).map_or(0, |at| at + 1);
        order[..end].to_vec()
    }

    fn entry_menu(&mut self, ix: usize, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let entry = &self.entries[ix];
        let kind = self.work.kind;
        let done = self.progress.get(&entry.key()).is_some_and(|p| p.done);
        let downloaded = self.downloads.contains_key(&entry.key());
        let here = self.is_local();
        let between = self.chosen.as_ref().is_some_and(|chosen| !chosen.is_empty());
        let page = cx.weak_entity();
        menu(entry.label(kind), at, window, cx, move |_| {
            let item = |label: &'static str,
                        name: &'static str,
                        act: fn(&mut Self, usize, &mut Window, &mut Context<Self>)| {
                let page = page.clone();
                MenuItem::new(label, name, move |window, cx| {
                    page.update(cx, |page, cx| act(page, ix, window, cx)).ok();
                })
            };
            let mut items = vec![
                item(kind.verb(), kind.icon(), |page, ix, window, cx| go(page.route(ix), window, cx)),
                item(if done { "Mark as not finished" } else { "Mark as finished" }, "check", |page, ix, _, cx| {
                    page.toggle_done(ix, cx)
                }),
                item("Mark all up to here as finished", "check-check", |page, ix, _, cx| {
                    page.mark(&page.up_to(ix), true, cx)
                }),
                if between {
                    item("Choose all up to here", "list-checks", |page, ix, _, cx| page.pick_to(ix, cx))
                } else {
                    item("Choose several", "list-checks", |page, ix, _, cx| page.pick(ix, cx))
                },
            ];
            if !here {
                items.push(if downloaded {
                    item("Remove the download", "trash-2", |page, ix, _, cx| page.remove(&[page.entries[ix].key()], cx))
                } else {
                    item("Download", "download", |page, ix, _, cx| page.download(&[ix], cx))
                });
            }
            if downloaded && kind == Kind::Manga {
                items.push(item("Save it as a CBZ file", "file-down", |page, ix, _, cx| page.export(&[ix], cx)));
            }
            items
        });
    }

    fn is_local(&self) -> bool {
        self.work.link.as_ref().is_some_and(|link| link.pkg == LOCAL)
    }

    // Several at once

    fn pick(&mut self, ix: usize, cx: &mut Context<Self>) {
        let chosen = self.chosen.get_or_insert_default();
        if !chosen.remove(&ix) {
            chosen.insert(ix);
        }
        cx.notify();
    }

    /// Whether something was being chosen until now.
    pub fn stop_choosing(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.chosen.take().is_some()
    }

    /// Everything shown between this one and the nearest that is chosen.
    fn pick_to(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(chosen) = &mut self.chosen else { return };
        let at = |ix: &usize| self.order.iter().position(|other| other == ix);
        let Some(to) = at(&ix) else { return };
        if let Some(from) = chosen.iter().filter_map(at).min_by_key(|from| from.abs_diff(to)) {
            chosen.extend(&self.order[from.min(to)..=from.max(to)]);
        }
        cx.notify();
    }

    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let count = self.chosen.as_ref()?.len();
        let text = if count == 0 { "Choose from the list".to_owned() } else { format!("{count} chosen") };
        let act = |id: &'static str,
                   name: &'static str,
                   label: &'static str,
                   act: fn(&mut Self, &[usize], &mut Context<Self>),
                   cx: &mut Context<Self>| {
            icon_button(id, name, label, cx).when(count == 0, |el| el.opacity(0.35)).on_click(cx.listener(
                move |page, _, _, cx| {
                    // In the order of the story, so downloads come in it too.
                    let mut chosen = story_order(&page.entries);
                    chosen.retain(|ix| page.chosen.as_ref().is_some_and(|chosen| chosen.contains(ix)));
                    if !chosen.is_empty() {
                        act(page, &chosen, cx);
                    }
                },
            ))
        };
        let all =
            icon_button("choose-all", "list-checks", "Choose all shown", cx).on_click(cx.listener(|page, _, _, cx| {
                let shown: HashSet<usize> = page.order.iter().copied().collect();
                page.chosen = Some(if page.chosen.as_ref() == Some(&shown) { HashSet::new() } else { shown });
                cx.notify();
            }));
        let mut acts = div()
            .flex()
            .child(all)
            .child(act("finish", "check-check", "Mark as finished", |page, all, cx| page.mark(all, true, cx), cx))
            .child(act("again", "rotate-ccw", "Mark as not finished", |page, all, cx| page.mark(all, false, cx), cx));
        if !self.is_local() {
            acts = acts.child(act("get", "download", "Download", |page, all, cx| page.download(all, cx), cx));
            if !self.downloads.is_empty() {
                let remove = |page: &mut Self, all: &[usize], cx: &mut Context<Self>| {
                    let keys: Vec<_> = all.iter().map(|ix| page.entries[*ix].key()).collect();
                    page.remove(&keys, cx);
                };
                acts = acts.child(act("drop", "trash-2", "Remove the downloads", remove, cx));
                if self.work.kind == Kind::Manga && !compact(window) {
                    acts = acts.child(act("export", "file-down", "Save as CBZ files", Self::export, cx));
                }
            }
        }
        let done = icon_button("choose-done", "x", "Stop choosing", cx).on_click(cx.listener(|page, _, _, cx| {
            page.chosen = None;
            cx.notify();
        }));
        Some(choosing_bar(text, acts.child(done), window, cx))
    }

    fn export(&mut self, which: &[usize], cx: &mut Context<Self>) {
        let (core, work) = (Core::get(cx), self.work.clone());
        let entries: Vec<Entry> = which.iter().map(|ix| self.entries[*ix].clone()).collect();
        cx.spawn(async move |_, cx| {
            let saved = blocking::unblock(move || local::export(&core, &work, &entries)).await;
            cx.update(|cx| say(saved.unwrap_or_else(|error| error.to_string()), cx));
        })
        .detach();
    }

    /// Scrolls to one by its number.
    fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let unit = self.work.kind.unit().to_lowercase();
        let page = cx.weak_entity();
        form(format!("Go to a {unit}"), "", vec![Ask::new("Its number")], "Go", window, cx, move |texts, _, cx| {
            let wanted = texts[0].replace(',', ".").parse::<f64>();
            page.update(cx, |page, cx| {
                let at = |ix: &usize| wanted.as_ref().is_ok_and(|number| page.entries[*ix].number == *number);
                match page.order.iter().position(at) {
                    Some(at) => {
                        page.list.scroll_to(ListOffset { item_ix: 1 + at, offset_in_item: px(0.) });
                        cx.notify();
                    }
                    None => say(format!("There is no {unit} {} in this list.", texts[0]), cx),
                }
            })
            .ok();
        });
    }

    /// Whose uploads are shown, and whose come first.
    fn groups_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        menu("Groups", at, window, cx, move |cx| {
            let Some(page) = this.upgrade() else { return Vec::new() };
            let page = page.read(cx);
            let groups = page.groups();
            let act = |setting: &'static str, value: String| {
                let this = this.clone();
                move |_: &mut Window, cx: &mut App| {
                    this.update(cx, |page, cx| page.arrange(setting, &value, cx)).ok();
                }
            };
            let shown = groups.iter().map(|name| {
                let shown = !page.hidden.contains(name);
                let mut hidden = page.hidden.clone();
                hidden.retain(|other| other != name);
                if shown {
                    hidden.push(name.clone());
                }
                MenuItem::toggle(format!("Show {name}"), shown, act("hidden", json!(hidden).to_string()))
            });
            let first = groups.iter().map(|name| {
                let on = page.preferred.as_ref() == Some(name);
                let value = if on { String::new() } else { name.clone() };
                MenuItem::toggle(format!("Prefer {name}"), on, act("preferred", value))
            });
            shown.chain(first).collect()
        });
    }

    fn groups(&self) -> Vec<String> {
        let mut groups: Vec<_> = self.entries.iter().filter_map(|entry| entry.scanlator.clone()).collect();
        groups.sort();
        groups.dedup();
        groups.retain(|name| !name.is_empty());
        groups
    }

    /// How the list is arranged, and what can be done with all of it.
    fn list_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let title = match self.work.kind {
            Kind::Anime => "Episodes",
            Kind::Manga | Kind::Novel => "Chapters",
        };
        menu(title, at, window, cx, move |cx| {
            let Some(page) = this.upgrade() else { return Vec::new() };
            let page = page.read(cx);
            let act = |act: Act| {
                let this = this.clone();
                move |_: &mut Window, cx: &mut App| {
                    this.update(cx, |page, cx| act(page, cx)).ok();
                }
            };
            let (newest, unfinished, only) = (page.newest_first, page.unfinished, page.only);
            let mut items = vec![
                MenuItem::toggle("Newest first", newest, {
                    act(Box::new(move |page, cx| page.arrange("order", if newest { "oldest" } else { "newest" }, cx)))
                }),
                MenuItem::toggle("Hide the finished", unfinished, {
                    act(Box::new(move |page, cx| page.arrange("unfinished", if unfinished { "0" } else { "1" }, cx)))
                }),
            ];
            for (which, label, value, any) in [
                (Only::Downloaded, "Only the downloaded", "downloaded", !page.downloads.is_empty()),
                (Only::Bookmarked, "Only with a bookmark", "bookmarked", !page.bookmarked.is_empty()),
            ] {
                let on = only == Some(which);
                if any || on {
                    items.push(MenuItem::toggle(label, on, {
                        act(Box::new(move |page, cx| page.arrange("only", if on { "" } else { value }, cx)))
                    }));
                }
            }
            let open =
                |label: &'static str, name: &'static str, act: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                    let this = this.clone();
                    MenuItem::new(label, name, move |window, cx| {
                        this.update(cx, |page, cx| act(page, window, cx)).ok();
                    })
                };
            if page.groups().len() > 1 {
                let this = this.clone();
                items.push(MenuItem::new("Groups", "user", move |window, cx| {
                    this.update(cx, |page, cx| page.groups_menu(at, window, cx)).ok();
                }));
            }
            items.push(open("Go to a number", "hash", Self::find));
            items.push(open("Choose several", "list-checks", |page, _, cx| {
                page.chosen = Some(HashSet::new());
                cx.notify();
            }));
            if !page.bookmarked.is_empty() {
                let (work, entries) = (page.work.clone(), page.entries.clone());
                items.push(MenuItem::new("Bookmarks", "bookmark", move |window, cx| {
                    bookmarks_menu(&work, &entries, at, go, window, cx)
                }));
            }
            let left = if page.is_local() { 0 } else { page.to_download().len() };
            let mut counts = vec![5, 10, left];
            counts.retain(|count| *count > 0 && *count <= left);
            counts.dedup();
            for count in counts {
                let label = match count {
                    _ if count == left && left > 1 => format!("Download all {left} not finished"),
                    1 => "Download the next".into(),
                    _ => format!("Download the next {count}"),
                };
                items.push(MenuItem::new(label, "download", {
                    act(Box::new(move |page, cx| {
                        let mut next = page.to_download();
                        next.truncate(count);
                        page.download(&next, cx);
                    }))
                }));
            }
            if !page.downloads.is_empty() {
                items.push(MenuItem::new("Remove all downloads", "trash-2", {
                    act(Box::new(|page, cx| {
                        let keys: Vec<_> = page.downloads.keys().cloned().collect();
                        page.remove(&keys, cx);
                    }))
                }));
            }
            for (label, name, done) in
                [("Mark all as finished", "check-check", true), ("Mark all as not finished", "rotate-ccw", false)]
            {
                items.push(MenuItem::new(label, name, {
                    act(Box::new(move |page, cx| {
                        let all: Vec<_> = (0..page.entries.len()).collect();
                        page.mark(&all, done, cx);
                    }))
                }));
            }
            items
        });
    }

    // The source picker

    fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            return cx.notify();
        }
        let all = sources(&Core::get(cx), self.work.kind);
        let current = self.work.link.as_ref().map(|link| link.source.as_str());
        let Some(source) = all.iter().find(|(_, s)| Some(s.id.as_str()) == current).or(all.first()).cloned() else {
            return go(Route::Tab(Tab::Extensions), window, cx);
        };
        let title = self.work.title.clone();
        self.field.update(cx, |field, cx| field.set_text(title, window, cx));
        self.pick_from(source, cx);
    }

    fn pick_from(&mut self, source: (Installed, Source), cx: &mut Context<Self>) {
        self.picker = Some(Picker { source, found: Vec::new(), loading: false, error: None, search: Task::ready(()) });
        self.search_source(cx);
    }

    fn search_source(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let text = self.field.read(cx).text().trim().to_owned();
        let Some(picker) = &mut self.picker else { return };
        picker.loading = true;
        picker.error = None;
        let (extension, source) = picker.source.clone();
        picker.search = cx.spawn(async move |this, cx| {
            let found: Result<Items> =
                core.host.source(&extension, &source.id, "search", json!({ "query": text })).await;
            this.update(cx, |page, cx| {
                let Some(picker) = &mut page.picker else { return };
                picker.loading = false;
                match found {
                    Ok(found) => picker.found = found.items,
                    Err(error) => picker.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn picker(&self, picker: &Picker, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (extension, source) = &picker.source;
        let choices = sources(&Core::get(cx), self.work.kind);
        let chips: Vec<_> = choices
            .into_iter()
            .enumerate()
            .map(|(ix, choice)| {
                chip(("pick", ix), choice.1.name.clone(), choice.1.id == source.id, cx)
                    .on_click(cx.listener(move |page, _, _, cx| page.pick_from(choice.clone(), cx)))
            })
            .collect();
        let found: Vec<_> = picker
            .found
            .iter()
            .take(24)
            .enumerate()
            .map(|(ix, item)| {
                let link = extension.link(source, item);
                card(("match", ix), &extension.work(source, item), Some(String::new()), None, px(112.), window, cx)
                    .on_click(cx.listener(move |page, _, _, cx| page.choose(link.clone(), cx)))
            })
            .collect();
        let empty = found.is_empty();
        panel(cx)
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().flex().flex_wrap().gap(px(8.)).children(chips))
            .child(div().max_w(px(520.)).child(field("search", &self.field, cx)))
            .child(if let Some(error) = &picker.error {
                div().text_color(colors.muted).child(error.clone()).into_any_element()
            } else if picker.loading {
                spinner("picker-loading", cx).into_any_element()
            } else if empty {
                div().text_color(colors.muted).child("Nothing by that name here.").into_any_element()
            } else {
                div()
                    .id("matches")
                    .flex()
                    .gap(px(16.))
                    .p(px(4.))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .children(found)
                    .into_any_element()
            })
    }

    // Drawing

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match ix {
            0 => self.header(window, cx).into_any_element(),
            1 => self.about(window, cx).into_any_element(),
            ix if ix < 2 + self.order.len() => self.entry(self.order[ix - 2], window, cx),
            _ => {
                let end = div().child(div().h(safe_bottom(window)));
                if self.part == Part::Entries {
                    return end.into_any_element();
                }
                let related = works("related", "Related", None, &self.shelves[0], &self.details.related, window, cx);
                let similar =
                    works("similar", "More like this", None, &self.shelves[1], &self.details.similar, window, cx);
                let shelves = div().child(self.cast(window, cx)).child(related).child(similar);
                // They begin where the rest of the page does, and go on to the edge.
                div().child(shelves.pl(column(window).0 - gutters(window).0)).child(end).into_any_element()
            }
        }
    }

    /// The characters, main ones first.
    fn cast(&self, window: &mut Window, cx: &mut App) -> Div {
        if self.details.cast.is_empty() {
            return div();
        }
        let colors = palette(cx);
        let size = px(if compact(window) { 92. } else { 116. });
        let people = self.details.cast.iter().map(|(name, role, portrait)| {
            let key = portrait.clone().map(|url| ArtKey::url(url, Fit::Thumb));
            div()
                .flex_none()
                .w(size)
                .flex()
                .flex_col()
                .items_center()
                .child(div().size(size).child(picture(key.as_ref(), RADIUS, colors.raised, window, cx)))
                .child(
                    div()
                        .pt(px(8.))
                        .w_full()
                        .text_center()
                        .text_size(px(13.))
                        .line_height(px(17.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(name.clone()),
                )
                .child(div().pt(px(2.)).text_size(px(12.)).text_color(colors.muted).child(role.clone()))
                .into_any_element()
        });
        let people = people.collect();
        shelf("cast", "Characters", None, &self.shelves[2], people, window, cx)
    }

    fn header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let (left, right) = column(window);
        let height = px(if narrow { 440. } else { 520. });
        let art = if narrow {
            let haze = ArtKey::cover(&self.work, Fit::Haze);
            picture(haze.as_ref(), px(0.), colors.bg, window, cx).opacity(0.75)
        } else {
            backdrop(&self.work, window, cx)
        };
        let width = px(if narrow { 164. } else { 224. });
        let key = ArtKey::cover(&self.work, Fit::Cover);
        let cover = div()
            .flex_none()
            .w(width)
            .h(width * 1.5)
            .rounded(PANEL)
            .shadow(vec![lift(&colors)])
            .relative()
            .child(picture(key.as_ref(), PANEL, colors.raised, window, cx))
            .children(no_cover(&self.work, 64., cx));
        let info = self.info(window, cx);
        div()
            .relative()
            .w_full()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(height)
                    .child(art)
                    .child(scrim(0., colors.bg, if narrow { 1. } else { 0.9 }).top(relative(0.1)))
                    .when(!narrow, |el| el.child(scrim(90., colors.bg, 0.95)))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(height * 0.3)
                            .child(pixel::dissolve(colors.bg, if narrow { 8. } else { 12. })),
                    ),
            )
            .child(settling(height, narrow, &colors))
            .child(
                div()
                    .relative()
                    .flex()
                    .pl(left)
                    .pr(right)
                    .map(|el| {
                        if narrow {
                            el.flex_col()
                                .gap(px(24.))
                                .pt(safe_top(window) + px(58.))
                                .child(div().flex().justify_center().child(cover))
                        } else {
                            el.items_start().gap(px(40.)).pt(safe_top(window) + px(72.)).child(cover)
                        }
                    })
                    .child(info),
            )
            .child(
                filled_icon_button("back", "arrow-left", "Back", colors.bg.opacity(0.7), cx)
                    .absolute()
                    .top(safe_top(window) + px(12.))
                    .left(if narrow { left } else { px(36.) })
                    .on_click(|_, window, cx| back(window, cx)),
            )
    }

    /// Everything about the title besides its pictures.
    fn info(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let ready = matches!(self.stage, Stage::Ready) && !self.entries.is_empty();
        let start = ready.then(|| {
            let ix = self.next_up();
            let entry = &self.entries[ix];
            let started = self.progress.values().any(|p| p.done || p.position > 0.);
            let again = self.progress.get(&entry.key()).is_some_and(|p| p.done);
            let verb = if started && !again { "Continue" } else { self.work.kind.verb() };
            let label = if entry.number >= 0. {
                format!("{verb} {}", entry.label(self.work.kind).to_lowercase())
            } else {
                verb.to_owned()
            };
            button("start", label, Some(self.work.kind.icon()), Tone::Primary, cx)
                .when(narrow, |el| el.flex_1())
                .on_click(cx.listener(move |page, _, window, cx| go(page.route(ix), window, cx)))
        });
        // Phones have no room for its name beside the first.
        let save = if narrow && start.is_some() {
            let name = if self.saved { "bookmark-check" } else { "bookmark" };
            filled_icon_button("save", name, "Keep in library", colors.raised, cx).aria_selected(self.saved)
        } else {
            save_button(self.saved, cx)
        };
        let save = save.on_click(cx.listener(|page, _, _, cx| page.toggle_saved(cx)));
        let edit = button("edit", "Edit", Some("pencil"), Tone::Quiet, cx)
            .aria_label("Edit where you are with it")
            .on_click(cx.listener(|page, _, window, cx| edit(page.work.clone(), window, cx)));
        let whole = self.whole_blurb;
        let blurb = self.work.blurb.clone().filter(|blurb| !blurb.is_empty()).map(|blurb| {
            pressable(div().id("blurb"), if whole { "Show less" } else { "Show all of it" }, cx)
                // In line with the text around it, border and all.
                .mx(px(-2.))
                .max_w(px(700.))
                .rounded(RADIUS)
                .text_size(px(15.))
                .line_height(px(24.))
                .text_color(colors.muted)
                .when(!whole, |el| el.line_clamp(if narrow { 4 } else { 3 }).text_ellipsis())
                .child(if whole { blurb } else { blurb.replace('\n', " ") })
                .on_click(cx.listener(|page, _, _, cx| {
                    page.whole_blurb = !page.whole_blurb;
                    cx.notify();
                }))
        });
        let mut facts = self.work.facts.iter();
        let kind = self.work.kind.shelf();
        let above = match facts.next() {
            Some(form) if !kind.starts_with(form.as_str()) => format!("{kind} · {form}"),
            _ => kind.to_owned(),
        };
        // What was saved may be older than the episode.
        let next = self.details.next.filter(|(_, at)| *at > now());
        let next = next.map(|(episode, at)| format!("Episode {episode} {}", relative_time(at - now())));
        let facts: Vec<_> = facts.chain(&next).map(|text| fact(text, cx)).collect();
        let tags = self
            .work
            .genres
            .iter()
            .take(8)
            .map(|genre| div().child(format!("#{}", genre.to_lowercase().replace(' ', "-"))));
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .when(!narrow, |el| el.flex_1().pt(px(10.)))
            .gap(px(12.))
            .child(label(above, cx))
            .child(series_title(&self.work.title, if narrow { [44., 36., 29.] } else { [66., 52., 38.] }, cx))
            .when(!facts.is_empty(), |el| el.child(div().flex().flex_wrap().gap(px(8.)).children(facts)))
            .children(
                self.work.credit.clone().map(|name| div().text_size(px(14.)).text_color(colors.muted).child(name)),
            )
            .child(div().flex().flex_wrap().gap(px(12.)).py(px(4.)).children(start).child(save).child(edit))
            .children(blurb)
            .when(!self.work.genres.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x(px(12.))
                        .gap_y(px(4.))
                        .text_size(px(13.))
                        .text_color(colors.muted)
                        .children(tags),
                )
            })
    }

    fn about(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (left, right) = column(window);
        let entries = match self.work.kind {
            Kind::Anime => "Episodes",
            Kind::Manga | Kind::Novel => "Chapters",
        };
        let more = [&self.details.related, &self.details.similar].iter().any(|works| !works.is_empty());
        let related = more || !self.details.cast.is_empty();
        let parts = segmented(
            "part",
            &[(Part::Entries, entries), (Part::Related, "More")],
            self.part,
            cx,
            cx.listener(|page, part, _, cx| {
                page.part = *part;
                page.sort();
                cx.notify();
            }),
        );
        let row = div().flex().flex_wrap().items_center().gap(px(12.));
        let row = if related { row.child(parts) } else { row.child(heading(entries, cx).pr(px(8.))) };
        let page = div().w_full().pl(left).pr(right).pt(px(32.)).pb(px(12.)).flex().flex_col().gap(px(16.));
        if self.part == Part::Related {
            return page.child(row);
        }
        let own = self.work.link.as_ref();
        let known: Vec<_> = self
            .links
            .iter()
            .enumerate()
            .map(|(ix, link)| {
                let on = own.is_some_and(|own| own.same_source(link));
                let link = link.clone();
                chip(("known", ix), link.source_name.clone(), on, cx)
                    .on_click(cx.listener(move |page, _, _, cx| page.choose(link.clone(), cx)))
            })
            .collect();
        let swapped = self.swapped.clone().map(|why| div().text_size(px(14.)).text_color(colors.muted).child(why));
        let row = row
            .children(known)
            .when(!matches!(self.stage, Stage::NoSources), |el| {
                el.child(
                    chip("source", if self.links.is_empty() { "Choose a source" } else { "Sources" }, false, cx)
                        .aria_expanded(self.picker.is_some())
                        .child(icon("layers", 24., colors.muted))
                        .on_click(cx.listener(|page, _, window, cx| page.open_picker(window, cx))),
                )
            })
            .when(self.entries.len() > 1, |el| {
                let label = if self.newest_first { "Newest first" } else { "Oldest first" };
                let less = self.order.len() < self.entries.len();
                let color = if less { colors.on_accent } else { colors.muted };
                el.child(
                    chip("order", label, less, cx)
                        .aria_label("Arrange the list")
                        .child(icon("sliders-horizontal", 24., color))
                        .on_click(cx.listener(|page, event: &ClickEvent, window, cx| {
                            page.list_menu(event.position(), window, cx)
                        })),
                )
            });
        let picker = self.picker.as_ref().map(|picker| self.picker(picker, window, cx));
        let state = self.state(cx);
        page.child(row).children(picker).children(swapped).children(state)
    }

    /// What stands in for the list while there is none.
    fn state(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kind = self.work.kind;
        let unit = kind.unit().to_lowercase();
        let again = |cx: &mut Context<Self>| {
            button("again", "Try again", Some("refresh-cw"), Tone::Quiet, cx).on_click(cx.listener(|page, _, _, cx| {
                page.looked = false;
                if page.work.title.is_empty() { page.load_details(cx) } else { page.connect(cx) }
            }))
        };
        let (note, action) = match &self.stage {
            Stage::Looking | Stage::Loading => return Some(loading("entries-loading", cx).into_any_element()),
            Stage::Ready if self.order.is_empty() && !self.entries.is_empty() => {
                (notice(Pose::Sleep, "Nothing to show", "Take a filter off the list to see the others.", cx), None)
            }
            Stage::Ready if self.entries.is_empty() => (
                notice(Pose::Sleep, format!("No {unit}s here"), "This source has the title but nothing in it yet.", cx),
                None,
            ),
            Stage::Ready => return None,
            Stage::NoSources => (
                notice(
                    Pose::Wait,
                    format!("No sources for {} yet", kind.shelf().to_lowercase()),
                    format!("Add the link of an extension repository, install from it, and its {unit}s show up here."),
                    cx,
                ),
                Some(
                    button("add", "Add extensions", Some("plus"), Tone::Primary, cx)
                        .on_click(|_, window, cx| go(Route::Tab(Tab::Extensions), window, cx)),
                ),
            ),
            Stage::NotFound => (
                notice(Pose::Worry, "Not in your sources", "Choose a source above to look for it by another name.", cx),
                None,
            ),
            Stage::Failed(error) => {
                let error = error.clone();
                let pass = check_button(&error, cx, |page, cx| page.connect(cx));
                let both = div().flex().flex_wrap().justify_center().gap(px(12.)).children(pass).child(again(cx));
                return Some(notice(Pose::Worry, "That did not load", error, cx).child(both).into_any_element());
            }
        };
        Some(note.children(action).into_any_element())
    }

    fn download_button(&self, ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let download = self.downloads.get(&self.entries[ix].key());
        let (name, label, color) = match download.map(|download| download.state) {
            None => ("download", "Download", colors.text.opacity(0.28)),
            Some(State::Waiting) => ("clock", "Downloading. Press for more", colors.muted),
            Some(State::Done) => ("circle-check", "Downloaded. Press for more", colors.accent),
            Some(State::Failed) => ("triangle-alert", "The download failed. Press to try again", colors.text),
        };
        let fraction = download.filter(|d| d.state == State::Waiting && d.bytes > 0).map(Download::fraction);
        let missing = download.is_none_or(|download| download.state == State::Failed);
        stepped(pressable(div().id(("download", ix)), label, cx), transparent_black(), colors.text.opacity(0.1))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(44.))
            .mr(px(-8.))
            .child(icon(name, 24., color))
            .children(fraction.map(|fraction| {
                div().absolute().left(px(10.)).right(px(10.)).bottom(px(4.)).child(bar(fraction, &colors))
            }))
            .on_click(cx.listener(move |page, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                if missing { page.download(&[ix], cx) } else { page.entry_menu(ix, event.position(), window, cx) }
            }))
    }

    fn entry(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let narrow = compact(window);
        let (left, right) = column(window);
        let entry = &self.entries[ix];
        let progress = self.progress.get(&entry.key());
        let done = progress.is_some_and(|p| p.done);
        let started = progress.filter(|p| !p.done && p.position > 0.).map(Progress::fraction);
        let label = entry.label(self.work.kind);
        let name = if entry.name.is_empty() { label.clone() } else { entry.name.clone() };
        let when = (entry.uploaded > 0).then(|| relative_time((entry.uploaded / 1000 - now()).min(-1)));
        let mut meta: Vec<String> = when.into_iter().collect();
        meta.extend(entry.scanlator.clone().filter(|name| !name.is_empty()));

        let lead = match self.work.kind {
            Kind::Anime => {
                let stills = &self.details.stills;
                let still = stills.iter().find(|(number, _)| *number == entry.number).map(|(_, url)| url.clone());
                let still = entry.preview.clone().or(still).map(|url| ArtKey::url(url, Fit::Thumb));
                let width = if narrow { px(124.) } else { px(184.) };
                div()
                    .relative()
                    .flex_none()
                    .w(width)
                    .h(width * 0.5625)
                    .rounded(RADIUS)
                    .bg(colors.raised)
                    .child(if still.is_some() {
                        picture(still.as_ref(), RADIUS, colors.raised, window, cx)
                    } else {
                        div().size_full().flex().items_center().justify_center().child(numeral(entry, 40., cx))
                    })
                    .children(started.map(|fraction| {
                        div().absolute().left(px(8.)).right(px(8.)).bottom(px(8.)).child(bar(fraction, &colors))
                    }))
            }
            Kind::Manga | Kind::Novel => div().flex_none().w(px(50.)).text_center().child(numeral(entry, 30., cx)),
        };
        div()
            .pl(left - px(10.))
            .pr(right - px(10.))
            .child(
                pressable(div().id(("entry", ix)), format!("{} {name}", self.work.kind.verb()), cx)
                    .flex()
                    .items_center()
                    .gap(px(if narrow { 10. } else { 20. }))
                    .px(px(8.))
                    .py(px(8.))
                    .rounded(PANEL)
                    .hover(|s| s.bg(colors.raised))
                    .children(self.chosen.as_ref().map(|chosen| {
                        let on = chosen.contains(&ix);
                        let ground = if on { colors.accent } else { colors.raised };
                        div()
                            .relative()
                            .flex_none()
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(pixel::block(ground, pixel::STEP))
                            .when(on, |el| el.child(icon("check", 24., colors.on_accent)))
                    }))
                    .child(lead)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .line_height(px(22.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .text_color(if done { colors.muted } else { colors.text })
                                    .child(name),
                            )
                            .when(!meta.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(px(13.))
                                        .truncate()
                                        .text_color(colors.muted)
                                        .child(meta.join(" · ")),
                                )
                            })
                            .children(
                                started
                                    .filter(|_| self.work.kind != Kind::Anime)
                                    .map(|fraction| div().pt(px(4.)).max_w(px(220.)).child(bar(fraction, &colors))),
                            ),
                    )
                    .when(!self.is_local() && self.chosen.is_none(), |el| el.child(self.download_button(ix, cx)))
                    .child(
                        icon_button(
                            ("done", ix),
                            "check",
                            if done {
                                format!("Mark {label} as not finished")
                            } else {
                                format!("Mark {label} as finished")
                            },
                            cx,
                        )
                        .opacity(if done { 1. } else { 0.28 })
                        .on_click(cx.listener(move |page, _, _, cx| {
                            cx.stop_propagation();
                            page.toggle_done(ix, cx);
                        })),
                    )
                    .on_click(cx.listener(move |page, _, window, cx| {
                        if page.chosen.is_some() { page.pick(ix, cx) } else { go(page.route(ix), window, cx) }
                    }))
                    .on_aux_click(cx.listener(move |page, event: &ClickEvent, window, cx| {
                        page.entry_menu(ix, event.position(), window, cx)
                    })),
            )
            .into_any_element()
    }
}

fn numeral(entry: &Entry, size: f32, cx: &App) -> Div {
    div().font_family(DISPLAY).text_size(px(size)).text_color(palette(cx).accent).child(entry.number_label())
}

impl Render for TitlePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Covers from sources come without a colour. Theirs is read from the picture.
        if self.work.color.is_none()
            && let Some(cover) = ArtKey::cover(&self.work, Fit::Thumb)
            && let Some(Ok(art)) = art::art(&cover, window, cx)
        {
            let c = Rgba::from(art.accent);
            let byte = |v: f32| (v * 255.).round() as u8;
            self.work.color = Some(format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b)));
        }
        let bar = self.bar(window, cx);
        div().relative().size_full().child(list(self.list.clone(), cx.processor(Self::row)).size_full()).children(bar)
    }
}

/// Without the uploads of hidden groups, and with those of the preferred one alone where it has any.
fn uploads(entries: &[Entry], hidden: &[String], preferred: Option<&str>) -> HashSet<usize> {
    let from = |entry: &Entry| entry.scanlator.as_deref() == preferred;
    let theirs: HashSet<String> = match preferred {
        Some(_) => entries.iter().filter(|entry| from(entry)).map(Entry::key).collect(),
        None => HashSet::new(),
    };
    let shown = |entry: &Entry| entry.scanlator.as_ref().is_none_or(|name| !hidden.contains(name));
    (0..entries.len())
        .filter(|ix| {
            let entry = &entries[*ix];
            shown(entry) && (from(entry) || !theirs.contains(&entry.key()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::uploads;
    use crate::model::Entry;
    use std::collections::HashSet;

    #[test]
    fn one_upload_of_each_is_enough() {
        let by = |number, group: &str| Entry { scanlator: Some(group.into()), ..Entry::numbered(number) };
        let entries = [by(1., "a"), by(1., "b"), by(2., "a"), by(3., "c")];
        assert_eq!(uploads(&entries, &[], None).len(), 4);
        assert_eq!(uploads(&entries, &[], Some("b")), HashSet::from([1, 2, 3]));
        assert_eq!(uploads(&entries, &["a".into()], Some("b")), HashSet::from([1, 3]));
    }
}
