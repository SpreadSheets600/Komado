mod entries;
mod head;
mod links;
mod rows;

use crate::app::{Route, Tab, back, go};
use crate::core::Core;
use crate::input::field::{FieldEvent, TextField};
use crate::library::downloads::{self, Download, State};
use crate::library::local::{self, LOCAL};
use crate::library::model::{Entry, Kind, Link, Progress, Work, following, resume_index, story_order};
use crate::library::order::{self, Place, Step};
use crate::library::store::now;
use crate::library::undo;
use crate::lists::anilist::{self, Details};
use crate::lists::anilist_sync;
use crate::lists::trackers;
use crate::look::art::{self, ArtKey, Fit};
use crate::look::mascot::Pose;
use crate::look::overlay::{Ask, Item as MenuItem, form, menu, say};
use crate::look::pixel::{self, stepped};
use crate::look::theme::{DISPLAY, palette};
use crate::look::ui::*;
use crate::pages::{
    browse::field,
    entry::edit,
    find as finding,
    home::{save_button, works},
    looks::{about_key, details_key, original},
    reader::bookmarks_menu,
    source::check_button,
    together,
};
use crate::sources::extensions::{About, Installed, Item, Items, Source, about, entries, find, sources};
use crate::watch::video::{prepare, skips_filler};
use anyhow::Result;
use futures::{
    FutureExt,
    future::{Either, pending, select},
    stream::{FuturesUnordered, StreamExt},
};
use gpui::{prelude::*, *};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

const DETAILS_FRESH: i64 = 6 * 3600;
const MAX_SOURCES: usize = 12;
const PATIENCE: Duration = Duration::from_secs(4);

type Act = Box<dyn Fn(&mut TitlePage, &mut Context<TitlePage>)>;

enum Stage {
    Looking,
    Loading,
    Ready,
    NoSources,
    NotFound,
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Entries,
    Related,
}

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
    order: Vec<usize>,
    newest_first: bool,
    unfinished: bool,
    skips: bool,
    only: Option<Only>,
    bookmarked: HashSet<String>,
    hidden: Vec<String>,
    preferred: Option<String>,
    chosen: Option<HashSet<usize>>,
    progress: HashMap<String, Progress>,
    downloads: HashMap<String, Download>,
    resume: bool,
    whole_blurb: bool,
    part: Part,
    picker: Option<Picker>,
    field: Entity<TextField>,
    list: ListState,
    shelves: [ScrollHandle; 4],
    story: Vec<(Step, bool)>,
    story_task: Task<()>,
    links: Vec<Link>,
    looked: bool,
    swapped: Option<String>,
    search: Task<()>,
    work_task: Task<()>,
    ahead: Task<()>,
    window: AnyWindowHandle,
    _typed: Subscription,
}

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
            skips: false,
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
            story: Vec::new(),
            story_task: Task::ready(()),
            links: Vec::new(),
            looked: false,
            swapped: None,
            search: Task::ready(()),
            work_task: Task::ready(()),
            ahead: Task::ready(()),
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
        self.skips = self.work.kind == Kind::Anime && skips_filler(&Core::get(cx));
        let store = &Core::get(cx).store;
        self.progress = store.progress(&self.work.key).unwrap_or_default();
        let downloads = store.downloads_of(&self.work.key).unwrap_or_default();
        self.downloads = downloads.into_iter().map(|download| (download.entry.key(), download)).collect();
        self.saved = store.in_library(&self.work.key).unwrap_or_default();
        let marks = store.bookmarks(&self.work.key).unwrap_or_default();
        let own = store.marks(&self.work.key).unwrap_or_default();
        self.bookmarked = marks.into_iter().map(|mark| mark.entry).chain(own.into_iter().map(|m| m.entry)).collect();
        if self.unfinished || self.only.is_some() {
            self.sort();
        }
        if matches!(self.stage, Stage::NoSources) && !sources(&Core::get(cx), self.work.kind).is_empty() {
            self.connect(cx);
        }
        cx.notify();
    }

    pub fn renew(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        self.work = core.store.renamed(original(&core, &self.work));
        self.load_details(cx);
        self.refresh(cx);
    }

    pub fn seed(&self) -> Option<Hsla> {
        tint(&self.work)
    }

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
        let key = details_key(id);
        if let Some((details, age)) = core.store.cached::<Details>(&key) {
            self.show_details(details, cx);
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

    fn load_story(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.work.anilist else { return };
        let core = Core::get(cx);
        self.story_task = cx.spawn(async move |this, cx| {
            let found = blocking::unblock(move || {
                let steps = order::of(&core, id)?.into_iter().map(|step| {
                    let step = Step { work: core.store.renamed(step.work), ..step };
                    let seen = order::is_seen(&core, &step.work);
                    (step, seen)
                });
                anyhow::Ok(steps.collect())
            });
            match found.await {
                Ok(story) => {
                    this.update(cx, |page, cx| {
                        page.story = story;
                        cx.notify();
                    })
                    .ok();
                }
                Err(error) => log::warn!("the order of {id}: {error}"),
            }
        });
    }

    fn toggle_saved(&mut self, cx: &mut Context<Self>) {
        undo::keep(std::slice::from_ref(&self.work), !self.saved, cx);
        self.refresh(cx);
    }

    fn is_local(&self) -> bool {
        self.work.link.as_ref().is_some_and(|link| link.pkg == LOCAL)
    }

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
}

impl Render for TitlePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
