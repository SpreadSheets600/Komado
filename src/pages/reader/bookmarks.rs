use super::*;

impl Reader {
    pub(super) fn page_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.pages.get(self.at).cloned() else { return };
        let name = format!("{} {} page {}", self.work.title, self.entry().label(self.work.kind), self.at + 1);
        let reader = cx.weak_entity();
        let (work, entries, any) = (self.work.clone(), self.entries.clone(), !self.bookmarks.is_empty());
        let guest = self.is_guest();
        menu(format!("Page {}", self.at + 1), at, window, cx, move |_| {
            let (saved, again, copied) = (key.clone(), key.clone(), key.clone());
            let (name, reader, noted) = (name.clone(), reader.clone(), reader.clone());
            let mut items = vec![Item::new("Save this picture", "download", move |_, cx| save(&saved, &name, cx))];
            if !cfg!(target_os = "android") {
                items.push(Item::new("Copy it", "layers", move |_, cx| copy(&copied, cx)));
            }
            if guest {
                return items;
            }
            items.push(Item::new("Bookmark it with a note", "pencil", move |window, cx| {
                noted.update(cx, |reader, cx| reader.write_note(window, cx)).ok();
            }));
            if any {
                let (work, entries) = (work.clone(), entries.clone());
                items.push(Item::new("All bookmarks", "bookmark", move |window, cx| {
                    bookmarks_menu(&work, &entries, at, swap, window, cx)
                }));
            }
            let (own, work) = (key.clone(), work.clone());
            items.push(Item::new("Make it the cover", "bookmark-check", move |_, cx| make_cover(&own, &work, cx)));
            items.push(Item::new("Load it again", "refresh-cw", move |_, cx| {
                art::retry(&again, cx);
                reader.update(cx, |_, cx| cx.notify()).ok();
            }));
            items
        });
    }

    pub(super) fn bookmark(&self) -> Option<&Bookmark> {
        let key = self.entry().key();
        self.bookmarks.iter().find(|mark| mark.entry == key && mark.page == self.at)
    }

    pub(super) fn toggle_bookmark(&mut self, cx: &mut Context<Self>) {
        match self.bookmark().is_some() {
            true => self.set_bookmark(None, cx),
            false => self.set_bookmark(Some(String::new()), cx),
        }
    }

    fn set_bookmark(&mut self, note: Option<String>, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let mark = Bookmark {
            entry: self.entry().key(),
            label: self.entry().label(self.work.kind),
            page: self.at,
            note: note.clone().unwrap_or_default(),
            at: now(),
        };
        if note.is_none() {
            let key = self.work.key.clone();
            let remove = |core: &Core| core.store.remove_bookmark(&key, &mark);
            undo::change("The bookmark is gone.", std::slice::from_ref(&key), remove, |_| (), cx);
        } else if let Err(error) = core.store.set_bookmark(&self.work, &mark) {
            say(format!("That was not saved. {error}"), cx);
        }
        self.read_bookmarks(cx);
    }

    pub fn read_bookmarks(&mut self, cx: &mut Context<Self>) {
        self.bookmarks = Core::get(cx).store.bookmarks(&self.work.key).unwrap_or_default();
        cx.notify();
    }

    fn write_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.bookmark().map(|mark| mark.note.clone()).unwrap_or_default();
        let asks = vec![Ask { text, ..Ask::new("A note, if you like") }];
        let reader = cx.weak_entity();
        form(format!("Bookmark page {}", self.at + 1), "", asks, "Save", window, cx, move |texts, _, cx| {
            let note = texts.into_iter().next().unwrap_or_default();
            reader.update(cx, |reader, cx| reader.set_bookmark(Some(note), cx)).ok();
        });
    }
}
