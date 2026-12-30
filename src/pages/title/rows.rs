use super::*;

impl TitlePage {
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

    fn pick(&mut self, ix: usize, cx: &mut Context<Self>) {
        let chosen = self.chosen.get_or_insert_default();
        if !chosen.remove(&ix) {
            chosen.insert(ix);
        }
        cx.notify();
    }

    pub fn stop_choosing(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.chosen.take().is_some()
    }

    fn pick_to(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(chosen) = &mut self.chosen else { return };
        let at = |ix: &usize| self.order.iter().position(|other| other == ix);
        let Some(to) = at(&ix) else { return };
        if let Some(from) = chosen.iter().filter_map(at).min_by_key(|from| from.abs_diff(to)) {
            chosen.extend(&self.order[from.min(to)..=from.max(to)]);
        }
        cx.notify();
    }

    pub(super) fn bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let count = self.chosen.as_ref()?.len();
        let text = if count == 0 { "Choose from the list".to_owned() } else { format!("{count} chosen") };
        let act = |id: &'static str,
                   name: &'static str,
                   label: &'static str,
                   act: fn(&mut Self, &[usize], &mut Context<Self>),
                   cx: &mut Context<Self>| {
            icon_button(id, name, label, cx).when(count == 0, |el| el.opacity(0.35)).on_click(cx.listener(
                move |page, _, _, cx| {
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

    pub(super) fn groups_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match ix {
            0 => self.header(window, cx).into_any_element(),
            1 => self.about(window, cx).into_any_element(),
            ix if ix < 2 + self.order.len() => self.entry(self.order[ix - 2], window, cx),
            _ => {
                let end = div().child(div().h(safe_bottom(window)));
                if self.part == Part::Entries {
                    return end.into_any_element();
                }
                let elsewhere = |work: &&Work| !self.story.iter().any(|(step, _)| step.work.key == work.key);
                let related: Vec<Work> = self.details.related.iter().filter(elsewhere).cloned().collect();
                let related = works("related", "Related", None, &self.shelves[0], &related, window, cx);
                let similar =
                    works("similar", "More like this", None, &self.shelves[1], &self.details.similar, window, cx);
                let shelves =
                    div().child(self.story(window, cx)).child(self.cast(window, cx)).child(related).child(similar);
                div().child(shelves.pl(column(window).0 - gutters(window).0)).child(end).into_any_element()
            }
        }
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

        let aside = entry.aside().filter(|_| self.work.kind == Kind::Anime).map(|word| tag(word, cx));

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
                            .when(!meta.is_empty() || aside.is_some(), |el| {
                                let meta = div().min_w_0().truncate().child(meta.join(" · "));
                                let row = div().flex().items_center().gap(px(8.)).text_size(px(13.));
                                el.child(row.text_color(colors.muted).children(aside).child(meta))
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
