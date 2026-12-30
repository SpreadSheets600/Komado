use super::*;

impl TitlePage {
    pub(super) fn load_entries(&mut self, cx: &mut Context<Self>) {
        let (core, kind) = (Core::get(cx), self.work.kind);
        let links = core.store.tries(&self.work).unwrap_or_default();
        let stays = core.store.stays(&self.work);
        self.stage = Stage::Loading;
        self.swapped = None;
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
                            let why = if empty { "has nothing of this" } else { "did not work just now" };
                            format!("{} {why}. This is from {}.", links[0].source_name, link.source_name)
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
                let new = page.links.iter().find(|link| !stays && !links.contains(link));
                if let Some(new) = new.cloned() {
                    return page.choose(new, cx);
                }
                match failure {
                    Some(error) if !page.entries.is_empty() => {
                        page.swapped = Some(format!("This list is from last time. {error}"));
                        cx.notify();
                    }
                    Some(error) if !page.looked && !stays => page.look(Some(error), cx),
                    Some(error) if !empty => {
                        page.listed(Vec::new(), cx);
                        page.stage = Stage::Failed(error);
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
        if *self.entries != entries {
            self.chosen = None;
        }
        self.entries = Arc::new(entries);
        if self.work.kind == Kind::Anime
            && !self.resume
            && let Some(entry) = self.entries.get(self.next_up())
        {
            let next = prepare(Core::get(cx), self.work.clone(), entry.clone());
            self.ahead = cx.spawn(async move |_, _| next.await);
        }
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

    pub(super) fn sort(&mut self) {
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
        replace_rows(&self.list, 2..2 + shown, self.order.len());
    }

    fn uploads(&self) -> HashSet<usize> {
        uploads(&self.entries, &self.hidden, self.preferred.as_deref())
    }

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

    pub(super) fn next_up(&self) -> usize {
        let mut next = resume_index(&self.entries, |key| self.progress.get(key).cloned());
        if self.skips && !self.entries.get(next).is_none_or(|entry| self.progress.contains_key(&entry.key())) {
            let aside = self.entries[next].aside().is_some();
            next = following(&self.entries, next, true).filter(|_| aside).unwrap_or(next);
        }
        let (key, uploads) = (self.entries.get(next).map(Entry::key), self.uploads());
        let same = |ix: &usize| uploads.contains(ix) && Some(self.entries[*ix].key()) == key;
        (0..self.entries.len()).find(same).unwrap_or(next)
    }

    pub(super) fn route(&self, ix: usize) -> Route {
        let (entries, ix) = self.readable(ix);
        Route::Entry { work: self.work.clone(), entries, ix, page: None }
    }

    pub(super) fn toggle_done(&mut self, ix: usize, cx: &mut Context<Self>) {
        let done = self.progress.get(&self.entries[ix].key()).is_some_and(|p| p.done);
        self.mark(&[ix], !done, cx);
    }

    pub(super) fn mark(&mut self, which: &[usize], done: bool, cx: &mut Context<Self>) {
        if which.len() > 1 {
            let entries = which.iter().map(|ix| self.entries[*ix].clone()).collect();
            undo::finish(vec![(self.work.clone(), entries)], done, cx);
            return self.refresh(cx);
        }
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

    pub(super) fn download(&mut self, which: &[usize], cx: &mut Context<Self>) {
        let entries: Vec<&Entry> = which.iter().map(|ix| &self.entries[*ix]).collect();
        if let Err(error) = downloads::add(&Core::get(cx), &self.work, &entries) {
            say(error.to_string(), cx);
        }
        self.refresh(cx);
    }

    pub(super) fn remove(&mut self, keys: &[String], cx: &mut Context<Self>) {
        undo::drop_downloads(&self.work.key, keys, cx);
        self.refresh(cx);
    }

    pub(super) fn to_download(&self) -> Vec<usize> {
        let (mut order, uploads) = (story_order(&self.entries), self.uploads());
        order.retain(|ix| {
            let key = self.entries[*ix].key();
            uploads.contains(ix)
                && !self.progress.get(&key).is_some_and(|p| p.done)
                && !self.downloads.contains_key(&key)
        });
        order
    }

    pub(super) fn up_to(&self, ix: usize) -> Vec<usize> {
        let order = story_order(&self.entries);
        let end = order.iter().position(|other| *other == ix).map_or(0, |at| at + 1);
        order[..end].to_vec()
    }

    pub(super) fn export(&mut self, which: &[usize], cx: &mut Context<Self>) {
        let (core, work) = (Core::get(cx), self.work.clone());
        let entries: Vec<Entry> = which.iter().map(|ix| self.entries[*ix].clone()).collect();
        cx.spawn(async move |_, cx| {
            let saved = blocking::unblock(move || local::export(&core, &work, &entries)).await;
            cx.update(|cx| say(saved.unwrap_or_else(|error| error.to_string()), cx));
        })
        .detach();
    }

    pub(super) fn groups(&self) -> Vec<String> {
        let mut groups: Vec<_> = self.entries.iter().filter_map(|entry| entry.scanlator.clone()).collect();
        groups.sort();
        groups.dedup();
        groups.retain(|name| !name.is_empty());
        groups
    }
}
