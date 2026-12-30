use super::*;

impl TitlePage {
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
            if page.work.kind == Kind::Novel {
                let (work, entries) = (page.work.clone(), page.entries.clone());
                items.push(MenuItem::new("Search and marks", "search", move |window, cx| {
                    finding::open(work.clone(), entries.clone(), None, window, cx)
                }));
            } else if !page.bookmarked.is_empty() {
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

    pub(super) fn story(&self, window: &mut Window, cx: &mut App) -> Div {
        if self.story.len() < 2 {
            return div();
        }
        let width = card_width(window, cx);
        let steps = self.story.iter().enumerate().map(|(ix, (step, seen))| {
            let here = step.work.key == self.work.key;
            let place = match step.place {
                Place::Story(_) => None,
                Place::Side => Some("Side story"),
                Place::Recap => Some("Recap"),
            };
            let state = if here { Some("You are here") } else { seen.then_some("Seen") };
            let about = place.map(str::to_owned).or_else(|| step.work.facts.first().cloned());
            let note: Vec<_> = state.map(str::to_owned).into_iter().chain(about).collect();
            let number = if let Place::Story(number) = step.place { Some(number) } else { None };
            let work = step.work.clone();
            let step = card(ix, &work, Some(note.join(" · ")), number, width, window, cx);
            if here {
                return step.into_any_element();
            }
            step.on_click(move |_, window, cx| go(Route::Title { work: work.clone(), resume: false }, window, cx))
                .into_any_element()
        });
        let steps = steps.collect();
        let title = if self.work.kind == Kind::Anime { "Watch order" } else { "Reading order" };
        shelf("story", title, None, &self.shelves[3], steps, window, cx)
    }

    pub(super) fn cast(&self, window: &mut Window, cx: &mut App) -> Div {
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

    pub(super) fn header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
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
                            .child(pixel::dissolve(colors.bg)),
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
        let alike = if self.work.kind == Kind::Anime { "Watch together" } else { "Read together" };
        let party = button("party", alike, Some("users"), Tone::Quiet, cx)
            .on_click(|_, window, cx| together::open(None, window, cx));
        let whole = self.whole_blurb;
        let blurb = self.work.blurb.clone().filter(|blurb| !blurb.is_empty()).map(|blurb| {
            pressable(div().id("blurb"), if whole { "Show less" } else { "Show all of it" }, cx)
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
        let note = Core::get(cx).store.own(&self.work.key).note;
        let note = (!note.is_empty()).then(|| {
            div()
                .flex()
                .gap(px(8.))
                .max_w(px(700.))
                .text_size(px(15.))
                .line_height(px(24.))
                .child(icon("pencil", 24., colors.accent))
                .child(div().flex_1().min_w_0().child(note))
        });
        let mut facts = self.work.facts.iter();
        let kind = self.work.kind.shelf();
        let above = match facts.next() {
            Some(form) if !kind.starts_with(form.as_str()) => format!("{kind} · {form}"),
            _ => kind.to_owned(),
        };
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
            .children(note)
            .child(
                div().flex().flex_wrap().gap(px(12.)).py(px(4.)).children(start).child(save).child(edit).child(party),
            )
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

    pub(super) fn about(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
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
                if *part == Part::Related && page.story.is_empty() {
                    page.load_story(cx);
                }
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
                    .on_click(cx.listener(move |page, _, _, cx| page.stay_with(link.clone(), cx)))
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

    fn state(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kind = self.work.kind;
        let unit = kind.unit().to_lowercase();
        let again = |cx: &mut Context<Self>| {
            button("again", "Try again", Some("refresh-cw"), Tone::Quiet, cx).on_click(cx.listener(|page, _, _, cx| {
                page.looked = false;
                if page.work.title.is_empty() { page.load_details(cx) } else { page.connect(cx) }
            }))
        };
        let add = |cx: &App| {
            button("add", "Add extensions", Some("plus"), Tone::Primary, cx)
                .on_click(|_, window, cx| go(Route::Tab(Tab::Extensions), window, cx))
        };
        let (note, action) = match &self.stage {
            Stage::Looking | Stage::Loading => return Some(loading("entries-loading", cx).into_any_element()),
            Stage::Ready if self.order.is_empty() && !self.entries.is_empty() => {
                (notice(Pose::Sleep, "Nothing to show", "Take a filter off the list to see the others.", cx), None)
            }
            Stage::Ready if self.entries.is_empty() => (
                notice(
                    Pose::Sleep,
                    format!("No {unit}s here"),
                    "This source has the title but nothing in it. Choose another one above.",
                    cx,
                ),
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
                Some(add(cx)),
            ),
            Stage::NotFound => (
                notice(
                    Pose::Worry,
                    "Not in your sources",
                    "Choose a source above to look for it by another name, or add an extension that has it.",
                    cx,
                ),
                Some(add(cx)),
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
}
