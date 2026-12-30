use crate::core::Core;
use crate::input::field::{FieldEvent, TextField};
use crate::library::local;
use crate::library::model::Work;
use crate::library::store::Own;
use crate::lists::anilist::{self, Details};
use crate::look::art::{self, ArtKey, Fit};
use crate::look::overlay::say;
use crate::look::theme::{ACCENTS, palette, to_hex};
use crate::look::ui::*;
use crate::pages::{browse::field, entry::part, subtitles::swatch};
use crate::sources::extensions::{About, about};
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};

const MOST_NAMES: usize = 10;
const MOST_COVERS: usize = 8;

pub fn details_key(id: i64) -> String {
    format!("details-2:{id}")
}

pub fn about_key(work: &str) -> String {
    format!("about:{work}")
}

pub fn original(core: &Core, work: &Work) -> Work {
    let details = work.anilist.and_then(|id| core.store.cached::<Details>(&details_key(id)));
    if let Some(found) = details.and_then(|(details, _)| details.work) {
        return Work { key: work.key.clone(), link: work.link.clone(), ..found };
    }
    let (own, mut work) = (core.store.own(&work.key), work.clone());
    let before = work.origin().map(|link| link.title.clone()).or_else(|| work.aliases.first().cloned());
    if let Some(before) = before.filter(|_| !own.title.is_empty()) {
        work.title = before;
    }
    if !own.color.is_empty() {
        work.color = None;
    }
    if let Some((known, _)) = core.store.cached::<About>(&about_key(&work.key)) {
        work.cover = known.cover.or(work.cover);
        work.blurb = known.description.as_deref().map(anilist::plain_text).or(work.blurb);
    }
    work
}

pub struct Looks {
    original: Work,
    before: Own,
    cover: String,
    color: String,
    title: Entity<TextField>,
    address: Entity<TextField>,
    blurb: Entity<TextField>,
    note: Entity<TextField>,
    covers: Vec<ArtKey>,
    looking: bool,
    taking: Task<()>,
    _asking: Task<()>,
    _typed: [Subscription; 4],
}

impl Looks {
    pub fn new(work: &Work, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let core = Core::get(cx);
        let (original, own) = (original(&core, work), core.store.own(&work.key));
        let mut make = |hint: &str, text: &str| {
            let (hint, text) = (hint.to_owned(), text.to_owned());
            cx.new(|cx| {
                let mut field = TextField::new(hint, cx);
                field.set_text(text, window, cx);
                field
            })
        };
        let title = make(&original.title, &own.title);
        let address = make("https://", if own.cover.starts_with("http") { &own.cover } else { "" });
        let blurb = make("Your own description", &own.blurb);
        let note = make("Shown on its page, only to you", &own.note);
        let redraw = |_: &mut Self, _, _: &FieldEvent, cx: &mut Context<Self>| cx.notify();
        let typed = cx.subscribe(&address, |looks: &mut Self, address, event, cx| {
            let text = address.read(cx).text().trim().to_owned();
            if matches!(event, FieldEvent::Changed) && (!text.is_empty() || looks.cover.starts_with("http")) {
                looks.cover = if is_address(&text) { text } else { String::new() };
            }
            cx.notify();
        });
        let typed = [cx.subscribe(&title, redraw), typed, cx.subscribe(&blurb, redraw), cx.subscribe(&note, redraw)];
        let mut looks = Self {
            cover: own.cover.clone(),
            color: own.color.clone(),
            before: own,
            original,
            title,
            address,
            blurb,
            note,
            covers: Vec::new(),
            looking: true,
            taking: Task::ready(()),
            _asking: Task::ready(()),
            _typed: typed,
        };
        looks._asking = looks.ask(cx);
        looks
    }

    fn ask(&self, cx: &mut Context<Self>) -> Task<()> {
        let (core, work) = (Core::get(cx), self.original.clone());
        cx.spawn(async move |this, cx| {
            if let Some(id) = work.anilist.filter(|id| core.store.cached::<Details>(&details_key(*id)).is_none()) {
                let (own, asked) = (core.clone(), work.clone());
                let found = blocking::unblock(move || {
                    own.store.cache(&details_key(id), &anilist::details(&own, id)?)?;
                    anyhow::Ok(original(&own, &asked))
                });
                if let Ok(found) = found.await {
                    this.update(cx, |looks, cx| {
                        looks.original = found;
                        cx.notify();
                    })
                    .ok();
                }
            }
            for link in core.store.links(&work).unwrap_or_default().iter().take(MOST_COVERS) {
                let Ok(About { cover: Some(cover), .. }) = about(&core, link).await else { continue };
                let key = ArtKey::of_source(link, &cover, Fit::Thumb);
                this.update(cx, |looks, cx| {
                    let known = ArtKey::cover(&looks.original, Fit::Thumb).as_ref() == Some(&key);
                    if !known && !looks.covers.contains(&key) {
                        looks.covers.push(key);
                        cx.notify();
                    }
                })
                .ok();
            }
            this.update(cx, |looks, cx| {
                looks.looking = false;
                cx.notify();
            })
            .ok();
        })
    }

    fn own(&self, cx: &App) -> Own {
        let text = |field: &Entity<TextField>| field.read(cx).text().trim().to_owned();
        Own {
            title: Some(text(&self.title)).filter(|title| *title != self.original.title).unwrap_or_default(),
            cover: self.cover.clone(),
            blurb: text(&self.blurb),
            color: self.color.clone(),
            note: text(&self.note),
        }
    }

    pub fn shown(&self, cx: &App) -> Work {
        self.own(cx).over(self.original.clone())
    }

    pub fn changed(&self, cx: &App) -> Result<Option<(Work, Own)>> {
        let address = self.address.read(cx).text().trim();
        ensure!(address.is_empty() || is_address(address), "A cover needs an address that begins with https://.");
        let own = self.own(cx);
        Ok((own != self.before).then(|| (self.original.clone(), own)))
    }

    fn wear(&mut self, cover: String, window: &mut Window, cx: &mut Context<Self>) {
        self.taking = Task::ready(());
        self.cover.clear();
        self.address.update(cx, |field, cx| field.set_text("", window, cx));
        self.cover = cover;
        cx.notify();
    }

    fn take(&mut self, key: &ArtKey, window: &mut Window, cx: &mut Context<Self>) {
        let (core, work) = (Core::get(cx), self.original.key.clone());
        let key = ArtKey { fit: Fit::Cover, ..key.clone() };
        self.keep(window, cx, async move {
            art::fetch(&core, &key).await?;
            blocking::unblock(move || local::cover_from(&core, &work, &std::fs::read(art::file(&core, &key))?)).await
        });
    }

    fn bring(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use this picture".into()),
        };
        let chosen = cx.prompt_for_paths(options);
        let (core, work, now) = (Core::get(cx), self.original.key.clone(), self.cover.clone());
        self.keep(window, cx, async move {
            let Some(path) = chosen.await??.and_then(|paths| paths.into_iter().next()) else { return Ok(now) };
            blocking::unblock(move || {
                let picture = std::fs::read(path)?;
                ensure!(image::guess_format(&picture).is_ok(), "This file is no picture Komado can show.");
                local::cover_from(&core, &work, &picture)
            })
            .await
        });
    }

    fn keep(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        cover: impl Future<Output = Result<String>> + 'static,
    ) {
        self.taking = cx.spawn_in(window, async move |this, cx| {
            let cover = cover.await;
            this.update_in(cx, |looks, window, cx| match cover {
                Ok(cover) => looks.wear(cover, window, cx),
                Err(error) => say(format!("The cover was not changed. {error}"), cx),
            })
            .ok();
        });
    }

    fn names(&self, cx: &mut Context<Self>) -> Div {
        let shown = self.shown(cx).title;
        let mut names: Vec<&String> = Vec::new();
        for name in std::iter::once(&self.original.title).chain(&self.original.native).chain(&self.original.aliases) {
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        let chips = names.into_iter().take(MOST_NAMES).enumerate().map(|(ix, name)| {
            let text = if ix == 0 { String::new() } else { name.clone() };
            chip(("name", ix), name.clone(), *name == shown, cx).max_w_full().overflow_hidden().on_click(cx.listener(
                move |looks, _, window, cx| {
                    looks.title.update(cx, |field, cx| field.set_text(text.clone(), window, cx));
                },
            ))
        });
        let chips: Vec<_> = chips.collect();
        part("Name", cx)
            .child(field("pencil", &self.title, cx))
            .when(chips.len() > 1, |el| el.child(div().flex().flex_wrap().gap(px(8.)).children(chips)))
    }

    fn pictures(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut choices = Vec::new();
        if let Some(key) = ArtKey::cover(&self.original, Fit::Thumb) {
            let own = self.cover.is_empty();
            choices.push(
                choice(0, "The cover it came with", &key, own, window, cx)
                    .on_click(cx.listener(|looks, _, window, cx| looks.wear(String::new(), window, cx))),
            );
        }
        let worn = Work { cover: Some(self.cover.clone()), ..self.original.clone() };
        if let Some(key) = ArtKey::cover(&worn, Fit::Thumb).filter(|_| !self.cover.is_empty()) {
            choices.push(choice(1, "Your cover", &key, true, window, cx));
        }
        for (ix, key) in self.covers.iter().enumerate() {
            let taken = key.clone();
            choices.push(
                choice(ix + 2, "A cover from a source", key, false, window, cx)
                    .on_click(cx.listener(move |looks, _, window, cx| looks.take(&taken, window, cx))),
            );
        }
        let row = sideways(div().id("covers").flex().gap(px(12.))).children(choices);
        let looking = self.looking.then(|| spinner("covers-coming", cx));
        let file = chip("cover-file", "From a file", false, cx)
            .on_click(cx.listener(|looks, _, window, cx| looks.bring(window, cx)));
        part("Cover", cx).child(row).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(field("link", &self.address, cx).flex_1().min_w_0())
                .children(looking)
                .child(file.h(CONTROL)),
        )
    }

    fn colors(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let paint = |color: String| {
            cx.listener(move |looks: &mut Self, _: &ClickEvent, _, cx| {
                looks.color = color.clone();
                cx.notify();
            })
        };
        let artwork = paint(String::new());
        let swatches = ACCENTS.map(|(id, name, color)| {
            let hex = to_hex(color);
            (id, name, color, hex == self.color, paint(hex))
        });
        let artwork = chip("artwork", "From the artwork", self.color.is_empty(), cx).on_click(artwork);
        let swatches =
            swatches.map(|(id, name, color, on, paint)| swatch(id, name, color, on, &colors, cx).on_click(paint));
        part("Colour", cx).child(div().flex().flex_wrap().items_center().gap(px(8.)).child(artwork).children(swatches))
    }
}

impl Render for Looks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let about = "Only for you, in this app. What you leave empty stays as it came.";
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(self.names(cx))
            .child(self.pictures(window, cx))
            .child(self.colors(cx))
            .child(part("Description", cx).child(field("file-text", &self.blurb, cx)))
            .child(part("A note for yourself", cx).child(field("bookmark", &self.note, cx)))
            .child(div().text_size(px(14.)).line_height(px(21.)).text_color(palette(cx).muted).child(about))
    }
}

fn is_address(text: &str) -> bool {
    ["https://", "http://"].iter().any(|start| text.starts_with(start))
}

fn choice(ix: usize, label: &'static str, key: &ArtKey, on: bool, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let colors = palette(cx);
    pressable(div().id(("cover", ix)), label, cx)
        .aria_selected(on)
        .flex_none()
        .w(px(84.))
        .h(px(124.))
        .p(px(3.))
        .border_2()
        .border_color(if on { colors.accent } else { transparent_black() })
        .active(|s| s.opacity(0.7))
        .child(picture(Some(key), RADIUS, colors.raised, window, cx))
}
