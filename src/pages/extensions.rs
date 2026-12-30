use crate::core::Core;
use crate::input::field::{FieldEvent, TextField};
use crate::library::local;
use crate::library::model::{Kind, Work};
use crate::library::store::now;
use crate::lists::anilist::{self, listings};
use crate::look::art::{ArtKey, Fit};
use crate::look::mascot::Pose;
use crate::look::overlay::{Item, menu, say};
use crate::look::pixel::{STEP, framed};
use crate::look::theme::palette;
use crate::look::ui::*;
use crate::pages::{
    self,
    browse::field,
    give,
    source::{check_button, extension_settings},
};
use crate::sources::extensions::{self, AT_ONCE, Installed, Package, Repo};
use crate::sources::setup::{self, Setup};
use crate::sources::trial::{self, Outcome, Report, Verdict};
use futures::stream::{self, StreamExt};
use gpui::{prelude::*, *};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

const REPORTS: &str = "reports";

pub struct Extensions {
    repos: Vec<Repo>,
    installed: Vec<Installed>,
    address: Entity<TextField>,
    added: bool,
    filter: Entity<TextField>,
    kind: Kind,
    busy: HashSet<String>,
    error: Option<String>,
    list: ListState,
    rows: Vec<Row>,
    wanted: Entity<TextField>,
    picked: Option<Work>,
    written: bool,
    trials: HashMap<String, Vec<Trial>>,
    trying: Task<()>,
    reports: HashMap<String, Report>,
    visiting: HashSet<String>,
    round: Option<(usize, usize)>,
    touring: Task<()>,
    _typed: [Subscription; 3],
}

#[derive(Clone)]
struct Trial {
    source: String,
    name: String,
    steps: Vec<Outcome>,
    ended: bool,
}

#[derive(Clone)]
enum Row {
    Top,
    Tester,
    Finder(usize),
    Heading(String),
    Order,
    Installed(Box<Installed>, Option<Package>),
    Available(Package),
    Nothing,
    Bottom,
}

impl Row {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Heading(own), Self::Heading(name)) => own == name,
            (Self::Installed(own, _), Self::Installed(extension, _)) => own.package.pkg == extension.package.pkg,
            (Self::Available(own), Self::Available(package)) => own.pkg == package.pkg,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

struct Carried(String);

struct Ghost(SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        div()
            .relative()
            .px(px(16.))
            .py(px(10.))
            .child(framed(colors.raised, colors.accent, STEP))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.text)
            .child(self.0.clone())
    }
}

impl Extensions {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| TextField::new("Repository or setup link", cx));
        let filter = cx.new(|cx| TextField::new("Find an extension", cx));
        let wanted = cx.new(|cx| TextField::new("Any title", cx));
        let typed = [
            cx.subscribe(&wanted, |page, _, event, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    page.test(None, false, cx);
                }
            }),
            cx.subscribe_in(&address, window, |page: &mut Self, _, event, window, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    page.add_repo(window, cx);
                }
            }),
            cx.subscribe(&filter, |page, _, _, cx| page.arrange(cx)),
        ];
        Self {
            repos: Vec::new(),
            installed: Vec::new(),
            address,
            added: false,
            filter,
            kind: Kind::Anime,
            busy: HashSet::new(),
            error: None,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            rows: Vec::new(),
            wanted,
            picked: None,
            written: true,
            trials: HashMap::new(),
            trying: Task::ready(()),
            reports: HashMap::new(),
            visiting: HashSet::new(),
            round: None,
            touring: Task::ready(()),
            _typed: typed,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let core = &Core::get(cx);
        let store = &core.store;
        self.repos = store.repos().unwrap_or_default();
        let first = self.rows.is_empty();
        self.installed = extensions::in_order(core).unwrap_or_default();
        if first {
            self.reports = store.cached(REPORTS).map(|(reports, _)| reports).unwrap_or_default();
        }
        if first
            && self.repos.is_empty()
            && let Some(any) = self.installed.first()
        {
            self.kind = any.package.kind;
        }
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let (language, adult) = (core.language(), core.flag("adult"));
        let bare = |text: &str| text.to_lowercase().replace(' ', "");
        let wanted = bare(self.filter.read(cx).text());
        let matches = |package: &Package| bare(&package.name).contains(&wanted);
        let own = extensions::own(&language);
        let offered = || self.repos.iter().flat_map(|repo| &repo.packages).chain(&own);
        let mut rows = vec![Row::Top];

        let installed: Vec<_> = self.installed.iter().filter(|e| e.package.kind == self.kind).collect();
        let shown: Vec<_> = installed.iter().filter(|e| matches(&e.package)).collect();
        if !installed.is_empty() {
            rows.push(Row::Tester);
        }
        if !shown.is_empty() {
            rows.push(Row::Heading("Installed".into()));
        }
        if self.movable(installed.len(), cx) {
            rows.push(Row::Order);
        }
        for extension in shown {
            let newer = offered().find(|p| p.pkg == extension.package.pkg && p.code > extension.package.code);
            rows.push(Row::Installed(Box::new((**extension).clone()), newer.cloned()));
        }
        let mut available: Vec<_> = offered()
            .filter(|p| p.kind == self.kind && (adult || !p.adult))
            .filter(|p| extensions::speaks(&p.lang, &language))
            .filter(|p| matches(p))
            .filter(|p| installed.iter().all(|e| e.package.pkg != p.pkg))
            .cloned()
            .collect();
        available.dedup_by(|a, b| a.pkg == b.pkg);
        available.sort_by_key(|p| self.reports.get(&p.pkg).map_or((Verdict::Fails, Reverse(1), 0), Report::rank));
        if !available.is_empty() {
            rows.push(Row::Finder(available.len()));
            rows.push(Row::Heading("Available".into()));
        }
        rows.extend(available.into_iter().map(Row::Available));
        if rows.len() == 1 {
            rows.push(Row::Nothing);
        }
        rows.push(Row::Bottom);
        let top = self.list.logical_scroll_top();
        let kept = self.rows.iter().enumerate().skip(top.item_ix).find_map(|(ix, row)| {
            let offset_in_item = if ix == top.item_ix { top.offset_in_item } else { px(0.) };
            Some(ListOffset { item_ix: rows.iter().position(|new| new.is(row))?, offset_in_item })
        });
        self.list.splice(0..self.list.item_count(), rows.len());
        self.list.scroll_to(kept.unwrap_or_default());
        self.rows = rows;
        cx.notify();
    }

    fn movable(&self, installed: usize, cx: &App) -> bool {
        installed > 1 && self.filter.read(cx).text().is_empty()
    }

    fn place(&self, pkg: &str) -> Option<usize> {
        self.rows.iter().position(|row| matches!(row, Row::Installed(extension, _) if extension.package.pkg == pkg))
    }

    fn put(&mut self, pkg: &str, to: usize, cx: &mut Context<Self>) {
        let Some(from) = self.place(pkg) else { return };
        if from == to || !matches!(self.rows.get(to), Some(Row::Installed(..))) {
            return;
        }
        let row = self.rows.remove(from);
        self.rows.insert(to, row);
        let changed = from.min(to)..from.max(to) + 1;
        self.list.splice(changed.clone(), changed.len());
        let order = self.rows.iter().filter_map(|row| match row {
            Row::Installed(extension, _) => Some(extension.package.pkg.clone()),
            _ => None,
        });
        let core = Core::get(cx);
        if let Err(error) = extensions::put_first(&core, order.collect()) {
            self.error = Some(error.to_string());
        }
        let front = extensions::marked(&core, extensions::FRONT);
        self.installed.sort_by_key(|extension| extension.rank(&front));
        cx.notify();
    }

    fn carry(&mut self, over: usize, event: &DragMoveEvent<Carried>, cx: &mut Context<Self>) {
        let (bounds, y) = (event.bounds, event.event.position.y);
        let pkg = event.drag(cx).0.clone();
        let Some(from) = self.place(&pkg).filter(|_| (bounds.top()..bounds.bottom()).contains(&y)) else { return };
        let past = if from < over { y > bounds.center().y } else { y < bounds.center().y };
        if past {
            self.put(&pkg, over, cx);
        }
    }

    fn grip(&self, package: &Package, cx: &mut Context<Self>) -> Stateful<Div> {
        let (name, page) = (SharedString::from(package.name.clone()), cx.weak_entity());
        let (pkg, shown) = (package.pkg.clone(), name.clone());
        icon_button(SharedString::from(format!("move-{pkg}")), "grip-vertical", format!("Move {name}"), cx)
            .ml(px(-6.))
            .cursor_grab()
            .on_drag(Carried(pkg.clone()), move |_, _, _, cx| cx.new(|_| Ghost(shown.clone())))
            .on_key_down(cx.listener({
                let pkg = pkg.clone();
                move |page, event: &KeyDownEvent, _, cx| {
                    let up = match event.keystroke.key.as_str() {
                        "up" => true,
                        "down" => false,
                        _ => return,
                    };
                    cx.stop_propagation();
                    page.step(&pkg, up, cx);
                }
            }))
            .on_click(move |event: &ClickEvent, window, cx| {
                let (page, pkg) = (page.clone(), pkg.clone());
                menu(name.clone(), event.position(), window, cx, move |_| {
                    [("Move up", "arrow-up", true), ("Move down", "arrow-down", false)]
                        .map(|(label, icon, up)| {
                            let (page, pkg) = (page.clone(), pkg.clone());
                            Item::new(label, icon, move |_, cx| {
                                page.update(cx, |page, cx| page.step(&pkg, up, cx)).ok();
                            })
                        })
                        .into()
                });
            })
    }

    fn step(&mut self, pkg: &str, up: bool, cx: &mut Context<Self>) {
        if let Some(at) = self.place(pkg) {
            self.put(pkg, if up { at - 1 } else { at + 1 }, cx);
        }
    }

    fn share(&mut self, cx: &mut Context<Self>) {
        match Setup::mine(&Core::get(cx)).and_then(|setup| setup.invitation()) {
            Ok(text) => give(text, "Copied. Whoever opens it can add the same.", cx),
            Err(error) => say(error.to_string(), cx),
        }
    }

    fn add_repo(&mut self, window: &Window, cx: &mut Context<Self>) {
        let address = self.address.read(cx).text().trim().to_owned();
        if let Some(found) = setup::find(&address) {
            self.added = true;
            cx.notify();
            return pages::setup::open(found, window, cx);
        }
        if !address.is_empty() {
            self.read_repo(address, cx);
        }
    }

    fn read_repo(&mut self, address: String, cx: &mut Context<Self>) {
        self.error = None;
        self.busy.insert(address.clone());
        cx.notify();
        let core = Core::get(cx);
        cx.spawn(async move |this, cx| {
            let asked = address.clone();
            let found = blocking::unblock(move || {
                let repo = extensions::fetch_repo(&core, &asked)?;
                core.store.save_repo(&repo)?;
                anyhow::Ok(repo)
            })
            .await;
            this.update(cx, |page, cx| {
                page.busy.remove(&address);
                match found {
                    Ok(repo) => {
                        page.added = page.address.read(cx).text().trim() == address;
                        if repo.packages.iter().all(|p| p.kind != page.kind)
                            && let Some(first) = repo.packages.first()
                        {
                            page.kind = first.kind;
                        }
                    }
                    Err(error) => page.error = Some(error.to_string()),
                }
                page.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    fn remove_repo(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Err(error) = Core::get(cx).store.remove_repo(url) {
            self.error = Some(error.to_string());
        }
        self.refresh(cx);
    }

    fn install(&mut self, package: Package, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let pkg = package.pkg.clone();
        self.run(pkg, async move { extensions::install(core, package).await.map(drop) }, cx);
    }

    fn uninstall(&mut self, extension: Installed, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        self.run(extension.package.pkg.clone(), extensions::uninstall(core, extension), cx);
    }

    fn run(&mut self, pkg: String, work: impl Future<Output = anyhow::Result<()>> + 'static, cx: &mut Context<Self>) {
        if !self.busy.insert(pkg.clone()) {
            return;
        }
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |page, cx| {
                page.busy.remove(&pkg);
                page.error = done.err().map(|error| error.to_string());
                page.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    fn test(&mut self, only: Option<String>, random: bool, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let kind = self.kind;
        let typed = self.wanted.read(cx).text().trim().to_owned();
        let known = self.picked.clone().filter(|work| work.title == typed && work.kind == kind);
        let known =
            known.or((!typed.is_empty()).then(|| Work { title: typed, kind, ..Work::unknown(String::new(), 0) }));
        let known = known.filter(|_| !random);
        let mut asked = extensions::sources(&core, kind);
        asked.retain(|(extension, _)| only.as_ref().is_none_or(|only| *only == extension.package.pkg));
        self.error = None;
        self.trials.clear();
        for (extension, source) in &asked {
            let (source, name) = (source.id.clone(), source.name.clone());
            let trial = Trial { source, name, steps: Vec::new(), ended: false };
            self.trials.entry(extension.package.pkg.clone()).or_default().push(trial);
        }
        cx.notify();
        self.trying = cx.spawn(async move |this, cx| {
            let found = match known {
                Some(work) => Ok(work),
                None => pick(core.clone(), kind).await,
            };
            let work = match found {
                Ok(work) => work,
                Err(error) => {
                    this.update(cx, |page, cx| {
                        page.trials.clear();
                        page.error = Some(error.to_string());
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            this.update(cx, |page, cx| {
                page.written = false;
                page.picked = Some(work.clone());
                cx.notify();
            })
            .ok();
            let runs = asked.iter().map(|(extension, source)| {
                let (core, work, this, mut cx) = (&core, &work, this.clone(), cx.clone());
                async move {
                    let mut change = |act: &mut dyn FnMut(&mut Trial)| {
                        this.update(&mut cx, |page, cx| {
                            let trials = page.trials.get_mut(&extension.package.pkg);
                            if let Some(trial) = trials.and_then(|all| all.iter_mut().find(|t| t.source == source.id)) {
                                act(trial);
                            }
                            cx.notify();
                        })
                        .ok();
                    };
                    let tell = |outcome: Outcome| change(&mut |trial| trial.steps.push(outcome.clone()));
                    trial::run(core, extension, source, work, tell).await;
                    change(&mut |trial| trial.ended = true);
                }
            });
            stream::iter(runs).buffer_unordered(4).collect::<Vec<_>>().await;
        });
    }

    fn offered(&self) -> impl Iterator<Item = &Package> {
        self.rows.iter().filter_map(|row| if let Row::Available(package) = row { Some(package) } else { None })
    }

    fn tour(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let asked: Vec<_> = self.offered().cloned().collect();
        self.round = Some((0, asked.len()));
        cx.notify();
        let all = core.art.with_file_name("visiting");
        self.touring = cx.spawn(async move |this, cx| {
            let dir = all.join(now().to_string());
            blocking::unblock(move || std::fs::remove_dir_all(all).ok()).await;
            let visits = asked.iter().map(|package| {
                let (core, dir, this, mut cx) = (&core, dir.clone(), this.clone(), cx.clone());
                async move {
                    this.update(&mut cx, |page, cx| {
                        page.visiting.insert(package.pkg.clone());
                        cx.notify();
                    })
                    .ok();
                    let patience = cx.background_executor().timer(trial::PATIENCE);
                    let report = trial::visit(core, package, dir, patience).await;
                    this.update(&mut cx, |page, cx| {
                        page.visiting.remove(&package.pkg);
                        page.reports.insert(package.pkg.clone(), report);
                        page.round = page.round.map(|(done, all)| (done + 1, all));
                        if let Err(error) = core.store.cache(REPORTS, &page.reports) {
                            log::warn!("keeping what was found out: {error}");
                        }
                        cx.notify();
                    })
                    .ok();
                }
            });
            stream::iter(visits).buffer_unordered(AT_ONCE).collect::<Vec<_>>().await;
            this.update(cx, |page, cx| page.end_tour(cx)).ok();
        });
    }

    fn end_tour(&mut self, cx: &mut Context<Self>) {
        self.round = None;
        self.visiting.clear();
        let top = self.list.logical_scroll_top();
        self.arrange(cx);
        self.list.scroll_to(top);
    }

    fn save_table(&self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let rows = self.offered().filter_map(|package| Some((package, self.reports.get(&package.pkg)?)));
        let table = trial::table(rows);
        let name = format!("komado-{}-sources.csv", self.kind.shelf().to_lowercase());
        cx.spawn(async move |_, cx| {
            let write = move || local::hand_out(&core, &name, |path| Ok(std::fs::write(path, table)?));
            let saved = blocking::unblock(write).await;
            let text = saved.map_or_else(|error| error.to_string(), |place| format!("Saved in {place}."));
            cx.update(|cx| say(text, cx));
        })
        .detach();
    }

    fn finder(&self, count: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let found = |verdict| {
            let of = self.offered().filter_map(|package| self.reports.get(&package.pkg));
            of.filter(|report| report.verdict == verdict).count()
        };
        let found: Vec<_> = Verdict::ALL.into_iter().map(|verdict| (verdict, found(verdict))).collect();
        let known = found.iter().any(|(_, count)| *count > 0);
        let counts = found.into_iter().filter(|(_, count)| *count > 0);
        let counts: Vec<_> = counts.map(|(verdict, count)| format!("{}: {count}", verdict.name())).collect();
        let about = "Opens each one below for a moment, without installing it: looks for well-known titles, then loads a page, a text or a video. The best come first.";
        let act = match self.round {
            Some(_) => {
                button("stop-tour", "Stop", Some("x"), Tone::Quiet, cx).on_click(cx.listener(|page, _, _, cx| {
                    page.touring = Task::ready(());
                    page.end_tour(cx);
                }))
            }
            None => button("tour", format!("Try all {count}"), Some("flask-conical"), Tone::Primary, cx)
                .on_click(cx.listener(|page, _, _, cx| page.tour(cx))),
        };
        let save = (known && self.round.is_none()).then(|| {
            button("save-table", "Save as a table", Some("file-down"), Tone::Quiet, cx)
                .on_click(cx.listener(|page, _, _, cx| page.save_table(cx)))
        });
        panel(cx)
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(heading("Which ones are good?", cx))
                    .child(div().text_size(px(14.)).text_color(colors.muted).child(about)),
            )
            .children(self.round.map(|(done, all)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(spinner("touring", cx))
                    .child(div().flex_1().min_w_0().child(bar(done as f32 / all.max(1) as f32, &colors)))
                    .child(div().flex_none().text_size(px(14.)).child(format!("{done} of {all}")))
            }))
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .when(!narrow, |el| el.items_center())
                    .when(narrow, |el| el.flex_col())
                    .child(div().flex().flex_wrap().gap(px(12.)).child(act).children(save))
                    .when(known, |el| {
                        let counts = counts.join(" · ");
                        el.child(div().min_w_0().text_size(px(14.)).text_color(colors.muted).child(counts))
                    }),
            )
    }

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (left, right) = column(window);
        let row = match self.rows[ix].clone() {
            Row::Top => self.top(window, cx),
            Row::Tester => self.tester(window, cx).mt(px(16.)),
            Row::Finder(count) => self.finder(count, window, cx).mt(px(16.)),
            Row::Heading(text) => heading(text, cx).pt(px(24.)).pb(px(12.)),
            Row::Order => {
                let text = "They are asked in this order. Drag one by its handle to have it asked sooner or later.";
                div().pb(px(12.)).text_size(px(14.)).text_color(palette(cx).muted).child(text)
            }
            Row::Installed(extension, newer) => div()
                .pb(px(8.))
                .on_drag_move(cx.listener(move |page, event, _, cx| page.carry(ix, event, cx)))
                .child(self.installed(*extension, newer, window, cx)),
            Row::Available(package) => self.available(package, window, cx).mb(px(8.)),
            Row::Nothing => {
                let kind = self.kind.shelf().to_lowercase();
                let (title, text) = if self.filter.read(cx).text().is_empty() {
                    let text = "Paste the link of a repository above, and what it offers is listed here.";
                    (format!("No {kind} extensions yet"), text)
                } else {
                    (format!("No {kind} extension by that name"), "Check the spelling, or add another repository.")
                };
                notice(Pose::Sleep, title, text, cx).pt(px(40.))
            }
            Row::Bottom => div().h(safe_bottom(window)),
        };
        div().pl(left).pr(right).child(row.w_full()).into_any_element()
    }

    fn top(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        if std::mem::take(&mut self.added) {
            self.address.update(cx, |field, cx| field.set_text("", window, cx));
        }
        let reading = self.busy.contains(self.address.read(cx).text().trim());
        let add = button("add", if reading { "Reading…" } else { "Add" }, Some("plus"), Tone::Primary, cx)
            .on_click(cx.listener(|page, _, window, cx| page.add_repo(window, cx)));
        let repos: Vec<_> = self
            .repos
            .iter()
            .enumerate()
            .map(|(ix, repo)| {
                let (again, gone) = (repo.url.clone(), repo.url.clone());
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(repo.name.clone()))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .truncate()
                                    .text_color(colors.muted)
                                    .child(format!("{} extensions", repo.packages.len())),
                            ),
                    )
                    .child(
                        icon_button(("repo-again", ix), "refresh-cw", format!("Check {} for updates", repo.name), cx)
                            .on_click(cx.listener(move |page, _, _, cx| page.read_repo(again.clone(), cx))),
                    )
                    .child(
                        icon_button(("repo-gone", ix), "trash-2", format!("Remove {}", repo.name), cx)
                            .on_click(cx.listener(move |page, _, _, cx| page.remove_repo(&gone, cx))),
                    )
            })
            .collect();
        let share = (!self.repos.is_empty()).then(|| {
            button("share", "Share", Some("link"), Tone::Quiet, cx)
                .aria_label("Share your repositories and extensions")
                .on_click(cx.listener(|page, _, _, cx| page.share(cx)))
                .into_any_element()
        });
        let kinds = Kind::ALL.map(|kind| (kind, kind.shelf()));
        let kinds = segmented(
            "kind",
            &kinds,
            self.kind,
            cx,
            cx.listener(|page, kind, _, cx| {
                page.kind = *kind;
                page.arrange(cx);
            }),
        );
        let about = "MangaDex, Project Gutenberg and VidRift are here from the start. For more, paste the link of a repository for Mihon, Aniyomi, Mangayomi or LNReader, or a setup that someone shared. Extensions are programs: add only those you trust.";
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(page_title("Extensions", Some(about), share, window, cx))
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().child(field("puzzle", &self.address, cx)))
                    .child(add),
            )
            .children(self.error.clone().map(|error| {
                panel(cx)
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(icon("triangle-alert", 24., colors.accent))
                    .child(div().flex_1().min_w_0().child(error))
            }))
            .when(!repos.is_empty(), |el| {
                el.child(panel(cx).py(px(10.)).pr(px(6.)).flex().flex_col().gap(px(4.)).children(repos))
            })
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .when(narrow, |el| el.flex_col())
                    .child(kinds)
                    .child(div().when(!narrow, |el| el.flex_1()).child(field("search", &self.filter, cx))),
            )
    }

    fn tester(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        if !std::mem::replace(&mut self.written, true)
            && let Some(picked) = self.picked.clone()
        {
            self.wanted.update(cx, |field, cx| field.set_text(&picked.title, window, cx));
        }
        let going = self.trials.values().flatten().any(|trial| !trial.ended);
        let unit = self.kind.unit().to_lowercase();
        let files = match self.kind {
            Kind::Manga => "pages",
            Kind::Novel => "text",
            Kind::Anime => "video",
        };
        let about = format!("Looks a title up in each extension, then opens its cover, {unit}s and {files}.");
        let test = button("test", "Test all", Some("flask-conical"), Tone::Primary, cx)
            .on_click(cx.listener(|page, _, _, cx| page.test(None, false, cx)));
        let random = button("random", "Random", Some("shuffle"), Tone::Quiet, cx)
            .aria_label("Test all with a random title")
            .on_click(cx.listener(|page, _, _, cx| page.test(None, true, cx)));
        panel(cx)
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(heading("Do they work?", cx))
                            .child(div().text_size(px(14.)).text_color(colors.muted).child(about)),
                    )
                    .when(going, |el| el.child(spinner("testing", cx))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .when(narrow, |el| el.flex_col())
                    .child(div().when(!narrow, |el| el.flex_1()).min_w_0().child(field("search", &self.wanted, cx)))
                    .child(div().flex().gap(px(12.)).child(test).child(random)),
            )
    }

    fn results(&self, package: &Package, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let trials = self.trials.get(&package.pkg)?;
        let colors = palette(cx);
        let narrow = compact(window);
        let rows: Vec<_> = trials
            .iter()
            .map(|trial| {
                let steps = trial::steps(package.kind).into_iter().enumerate().map(|(ix, name)| {
                    let done = trial.steps.get(ix);
                    let sign = match done {
                        Some((Ok(_), _)) => icon("circle-check", 24., colors.accent).into_any_element(),
                        Some((Err(_), _)) => icon("circle-x", 24., colors.text).into_any_element(),
                        None if !trial.ended && ix == trial.steps.len() => {
                            let id = SharedString::from(format!("trying-{}-{ix}", trial.source));
                            spinner(id, cx).into_any_element()
                        }
                        None => icon("minus", 24., colors.muted.opacity(0.5)).into_any_element(),
                    };
                    let time = done.map(|(_, time)| format!("{:.1} s", time.as_secs_f32()));
                    let text = done.map(|(found, _)| match found {
                        Ok(text) | Err(text) => text.clone(),
                    });
                    div()
                        .flex()
                        .gap(px(8.))
                        .min_w_0()
                        .when(!narrow, |el| el.flex_1())
                        .child(div().flex_none().size(px(20.)).child(sign))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(8.))
                                        .text_color(if done.is_some() { colors.text } else { colors.muted })
                                        .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                                        .children(time.map(|time| div().text_color(colors.muted).child(time))),
                                )
                                .children(text.map(|text| {
                                    div().line_clamp(3).text_ellipsis().text_color(colors.muted).child(text)
                                })),
                        )
                });
                let steps: Vec<_> = steps.collect();
                let check = trial.steps.iter().find_map(|(found, _)| {
                    check_button(found.as_ref().err()?, cx, |page: &mut Self, cx| page.test(None, false, cx))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .when(trials.len() > 1, |el| {
                        el.child(div().font_weight(FontWeight::SEMIBOLD).child(trial.name.clone()))
                    })
                    .child(
                        div()
                            .flex()
                            .gap(px(if narrow { 10. } else { 16. }))
                            .when(narrow, |el| el.flex_col())
                            .children(steps),
                    )
                    .children(check.map(|check| div().flex().child(check)))
            })
            .collect();
        let rows = div().flex().flex_col().gap(px(16.)).px(px(6.)).pt(px(16.)).pb(px(6.)).children(rows);
        Some(rows)
    }

    fn line(&self, package: &Package, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let badge = div().size(px(44.)).flex_none();
        let badge = if package.icon.is_empty() {
            let symbol = icon("puzzle", 24., colors.muted);
            badge.flex().items_center().justify_center().rounded(SMALL).bg(colors.raised).child(symbol)
        } else {
            let art = ArtKey::url(package.icon.clone(), Fit::Thumb);
            badge.child(picture(Some(&art), SMALL, colors.raised, window, cx))
        };
        let mut about = vec![package.lang.to_uppercase(), package.version.clone()];
        if package.adult {
            about.push("18+".into());
        }
        div().flex().items_center().gap(px(12.)).child(badge).child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(package.name.clone()))
                .child(div().text_size(px(13.)).truncate().text_color(colors.muted).child(about.join(" · "))),
        )
    }

    fn installed(
        &self,
        extension: Installed,
        newer: Option<Package>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let package = &extension.package;
        let busy = self.busy.contains(&package.pkg);
        let pkg = SharedString::from(package.pkg.clone());
        let name = package.name.clone();
        let results = self.results(package, window, cx);
        let count = self.installed.iter().filter(|other| other.package.kind == self.kind).count();
        let grip = self.movable(count, cx).then(|| self.grip(package, cx));
        let line = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .children(grip)
            .child(self.line(package, window, cx).flex_1().min_w_0());
        let line =
            line.when(busy, |el| el.child(div().px(px(12.)).child(spinner(pkg.clone(), cx)))).when(!busy, |el| {
                el.children(newer.map(|newer| {
                    button(SharedString::from(format!("update-{pkg}")), "Update", None, Tone::Primary, cx)
                        .on_click(cx.listener(move |page, _, _, cx| page.install(newer.clone(), cx)))
                }))
                .child({
                    let own = extension.package.pkg.clone();
                    let label = format!("Test {name}");
                    icon_button(SharedString::from(format!("test-{pkg}")), "flask-conical", label, cx)
                        .on_click(cx.listener(move |page, _, _, cx| page.test(Some(own.clone()), false, cx)))
                })
                .child({
                    let own = extension.clone();
                    let label = format!("Settings of {name}");
                    icon_button(SharedString::from(format!("settings-{pkg}")), "settings", label, cx).on_click(
                        move |event: &ClickEvent, window, cx| {
                            extension_settings(own.clone(), event.position(), window, cx);
                        },
                    )
                })
                .child(
                    icon_button(SharedString::from(format!("remove-{pkg}")), "trash-2", format!("Remove {name}"), cx)
                        .on_click(cx.listener(move |page, _, _, cx| page.uninstall(extension.clone(), cx))),
                )
            });
        panel(cx).p(px(12.)).child(line).children(results)
    }

    fn available(&self, package: Package, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let busy = self.busy.contains(&package.pkg) || self.visiting.contains(&package.pkg);
        let pkg = SharedString::from(package.pkg.clone());
        let report = self.reports.get(&package.pkg).map(|report| self.report(report, cx));
        let line = self
            .line(&package, window, cx)
            .when(busy, |el| el.child(div().px(px(12.)).child(spinner(pkg.clone(), cx))))
            .when(!busy, |el| {
                el.child(
                    button(pkg.clone(), "Install", None, Tone::Quiet, cx)
                        .aria_label(format!("Install {}", package.name))
                        .on_click(cx.listener(move |page, _, _, cx| page.install(package.clone(), cx))),
                )
            });
        panel(cx).p(px(12.)).child(line).children(report)
    }

    fn report(&self, report: &Report, cx: &App) -> Div {
        let colors = palette(cx);
        let (name, color) = match report.verdict {
            Verdict::Works => ("circle-check", colors.accent),
            Verdict::Check => ("shield-check", colors.text),
            Verdict::Partly => ("triangle-alert", colors.text),
            Verdict::Fails => ("circle-x", colors.muted),
        };
        div()
            .flex()
            .gap(px(8.))
            .pt(px(10.))
            .px(px(6.))
            .text_size(px(13.))
            .line_height(px(18.))
            .text_color(if report.verdict == Verdict::Works { colors.text } else { colors.muted })
            .child(div().flex_none().size(px(18.)).child(icon(name, 18., color)))
            .child(div().flex_1().min_w_0().line_clamp(3).text_ellipsis().child(report.text()))
    }
}

async fn pick(core: Core, kind: Kind) -> anyhow::Result<Work> {
    blocking::unblock(move || {
        let listing = listings(kind).next().expect("each kind has listings");
        let (mut works, _) = anilist::browse(&core, listing, 1)?;
        anyhow::ensure!(!works.is_empty(), "AniList has no title to try now. Type one.");
        Ok(works.swap_remove(now() as usize % works.len()))
    })
    .await
}

impl Render for Extensions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = list(self.list.clone(), cx.processor(Self::row));
        tall(&self.list, rows, None, window, cx)
    }
}
