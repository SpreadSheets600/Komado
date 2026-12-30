use super::*;

impl Novel {
    pub fn place_marks(&mut self, cx: &mut Context<Self>) {
        let (key, texts) = (self.entry().key(), texts(&self.blocks));
        let marks = Core::get(cx).store.marks(&self.work.key).unwrap_or_default();
        let here = marks.into_iter().filter(|mark| mark.entry == key);
        self.marks = here
            .filter_map(|mark| {
                let (block, range) = mark.place(&texts)?;
                Some(Placed { block, range, mark })
            })
            .collect();
        cx.notify();
    }

    pub(super) fn keep(&mut self, mark: &Mark, cx: &mut Context<Self>) {
        self.changed(Core::get(cx).store.set_mark(&self.work, mark), cx);
    }

    fn changed(&mut self, saved: Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = saved {
            say(format!("That was not saved. {error}"), cx);
        }
        self.place_marks(cx);
    }

    pub(super) fn sentence_menu(
        &self,
        block: usize,
        byte: usize,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_guest() {
            return;
        }
        let text = self.blocks[block].text();
        let marked = self.marks.iter().find(|placed| placed.block == block && placed.range.contains(&byte));
        let Some(range) = marked.map(|placed| placed.range.clone()).or_else(|| sentence_at(&text, byte)) else {
            return;
        };
        let mark = marked.map(|placed| placed.mark.clone()).unwrap_or_else(|| Mark {
            entry: self.entry().key(),
            label: self.entry().label(self.work.kind),
            block,
            start: range.start,
            words: text[range.clone()].to_owned(),
            color: 0,
            note: String::new(),
            at: 0,
        });
        let novel = cx.weak_entity();
        menu(mark.words.clone(), at, window, cx, move |_| {
            let act = |act: fn(&mut Self, &Mark, &mut Window, &mut Context<Self>)| {
                let (novel, mark) = (novel.clone(), mark.clone());
                move |window: &mut Window, cx: &mut App| {
                    novel.update(cx, |novel, cx| act(novel, &mark, window, cx)).ok();
                }
            };
            let colored = |color: u8| {
                let (novel, mark) = (novel.clone(), mark.clone().colored(color));
                move |_: &mut Window, cx: &mut App| {
                    novel.update(cx, |novel, cx| novel.keep(&mark, cx)).ok();
                }
            };
            let (from, range) = (novel.clone(), range.clone());
            let mut items = vec![Item::new("Read aloud from here", "headphones", move |window, cx| {
                from.update(cx, |novel, cx| novel.listen_from(block, range.clone(), window, cx)).ok();
            })];
            items.extend(
                MARKS
                    .iter()
                    .zip(1..)
                    .map(|((name, color), ix)| Item::color(*name, *color, mark.color == ix, colored(ix))),
            );
            let kept = if mark.is_kept() && mark.color == 0 { "bookmark-check" } else { "bookmark" };
            items.push(Item::new("Bookmark", kept, colored(0)));
            let note = if mark.note.is_empty() { "Write a note" } else { "Change the note" };
            items.push(Item::new(note, "pencil", act(Self::write_note)));
            items.push(Item::new(
                "Copy",
                "layers",
                act(|_, mark, _, cx| {
                    give(mark.words.clone(), "Copied.", cx);
                }),
            ));
            if mark.is_kept() {
                items.push(Item::new(
                    "Take the mark away",
                    "trash-2",
                    act(|novel, mark, _, cx| {
                        undo::remove_mark(&novel.work.key, mark, cx);
                        novel.place_marks(cx);
                    }),
                ));
            }
            items
        });
    }

    fn write_note(&mut self, mark: &Mark, window: &mut Window, cx: &mut Context<Self>) {
        let ask = Ask { text: mark.note.clone(), ..Ask::new("A note, if you like") };
        let (novel, words, mark) = (cx.weak_entity(), mark.words.clone(), mark.clone());
        form("Note", words, vec![ask], "Save", window, cx, move |texts, _, cx| {
            let mark = mark.clone().noted(texts.concat());
            novel.update(cx, |novel, cx| novel.keep(&mark, cx)).ok();
        });
    }

    pub(super) fn mark_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = self.aloud.as_ref().and_then(|now| now.place.clone()).map(|(block, range)| (block, range.start));
        let first = || (self.at..self.blocks.len()).find(|block| !self.blocks[*block].text().trim().is_empty());
        let Some((block, byte)) = read.or_else(|| Some((first()?, 0))) else { return };
        let room = window.viewport_size();
        let at = point((room.width - px(270.)) / 2., room.height * 0.25);
        self.sentence_menu(block.min(self.blocks.len() - 1), byte, at, window, cx);
    }

    pub(super) fn find(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.is_guest() {
            return;
        }
        self.auto = None;
        let here = Here { novel: cx.weak_entity(), ix: self.ix, texts: texts(&self.blocks) };
        find::open(self.work.clone(), self.entries.clone(), Some(here), window, cx);
    }
}
