use super::*;

impl TitlePage {
    pub(super) fn load_source_details(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let Some(link) = self.work.origin().cloned() else { return };
        let key = about_key(&self.work.key);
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

    pub(super) fn connect(&mut self, cx: &mut Context<Self>) {
        if self.work.title.is_empty() {
            return;
        }
        self.links = Core::get(cx).store.links(&self.work).unwrap_or_default();
        if self.links.is_empty() { self.look(None, cx) } else { self.load_entries(cx) }
    }

    pub(super) fn look(&mut self, failure: Option<String>, cx: &mut Context<Self>) {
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
            let (core, work) = (&core, &work);
            let ask = async |rank: usize| {
                let (extension, source) = &sources[rank];
                (rank, find(core, work, extension, source).await)
            };
            let mut asked: FuturesUnordered<_> = (0..sources.len()).map(&ask).collect();
            let mut waiting: HashSet<usize> = (0..sources.len()).collect();
            let mut first: Option<(usize, Link)> = None;
            let mut patience = pending().boxed_local();
            let mut best: Option<(f32, Link)> = None;
            let mut error = failure.clone();
            loop {
                let late = match select(asked.next(), &mut patience).await {
                    Either::Left((None, _)) => break,
                    Either::Left((Some((rank, found)), _)) => {
                        waiting.remove(&rank);
                        match found {
                            Ok(Some((score, link))) if score > 0.95 => {
                                this.update(cx, |page, cx| page.found(link.clone(), cx)).ok();
                                if first.is_none() {
                                    patience = cx.background_executor().timer(PATIENCE).boxed_local();
                                }
                                if first.as_ref().is_none_or(|(top, _)| rank < *top) {
                                    first = Some((rank, link));
                                }
                            }
                            Ok(Some((score, link))) if best.as_ref().is_none_or(|(top, _)| score > *top) => {
                                best = Some((score, link));
                            }
                            Ok(_) => {}
                            Err(problem) => {
                                error.get_or_insert(problem.to_string());
                            }
                        }
                        false
                    }
                    Either::Right(_) => {
                        patience = pending().boxed_local();
                        true
                    }
                };
                if let Some((rank, link)) = &first
                    && (late || waiting.iter().all(|other| other > rank))
                {
                    this.update(cx, |page, cx| page.settle_on(link, cx)).ok();
                }
            }
            this.update(cx, |page, cx| {
                if !matches!(page.stage, Stage::Looking) {
                    return;
                }
                page.stage = match (best, error) {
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
        if matches!(self.stage, Stage::Failed(_)) && !Core::get(cx).store.stays(&self.work) {
            return self.choose(link, cx);
        }
        self.remember(link, cx);
        cx.notify();
    }

    fn settle_on(&mut self, link: &Link, cx: &mut Context<Self>) {
        if matches!(self.stage, Stage::Looking) {
            self.choose(link.clone(), cx);
        }
    }

    pub(super) fn stay_with(&mut self, link: Link, cx: &mut Context<Self>) {
        self.arrange("source", "1", cx);
        self.choose(link, cx);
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

    pub(super) fn choose(&mut self, link: Link, cx: &mut Context<Self>) {
        self.picker = None;
        if self.work.link.as_ref().is_none_or(|own| !own.same_source(&link)) {
            self.entries = Arc::default();
            self.sort();
        }
        self.remember(link.clone(), cx);
        self.use_link(link, cx);
        self.load_entries(cx);
    }

    pub(super) fn use_link(&mut self, link: Link, cx: &mut Context<Self>) {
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

    pub(super) fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn search_source(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn picker(&self, picker: &Picker, window: &mut Window, cx: &mut Context<Self>) -> Div {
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
                    .on_click(cx.listener(move |page, _, _, cx| page.stay_with(link.clone(), cx)))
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
                div().id("matches").flex().gap(px(16.)).p(px(4.)).map(sideways).children(found).into_any_element()
            })
    }
}
