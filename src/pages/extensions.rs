use crate::anilist::{self, listings};
use crate::art::{ArtKey, Fit};
use crate::core::Core;
use crate::extensions::{self, Installed, Package, Repo};
use crate::input::{FieldEvent, TextField};
use crate::mascot::Pose;
use crate::model::{Kind, Work};
use crate::pages::{
    browse::field,
    source::{check_button, extension_settings},
};
use crate::store::now;
use crate::theme::palette;
use crate::trial::{self, Outcome};
use crate::ui::*;
use futures::stream::{self, StreamExt};
use gpui::{prelude::*, *};
use std::collections::{HashMap, HashSet};

pub struct Extensions {
    repos: Vec<Repo>,
    installed: Vec<Installed>,
    address: Entity<TextField>,
    /// The link in the field was added, and can go.
    added: bool,
    filter: Entity<TextField>,
    kind: Kind,
    /// Packages being installed or removed, and repositories being read.
    busy: HashSet<String>,
    error: Option<String>,
    list: ListState,
    rows: Vec<Row>,
    /// The title to try extensions with, and the one picked at random if one was.
    wanted: Entity<TextField>,
    picked: Option<Work>,
    /// The one picked still has to be written in the field.
    written: bool,
    /// How the sources of each package did.
    trials: HashMap<String, Vec<Trial>>,
    trying: Task<()>,
    _typed: [Subscription; 3],
}

#[derive(Clone)]
struct Trial {
    /// The source, and its name.
    source: String,
    name: String,
    /// Those over. The one after them is going on while `ended` is not set.
    steps: Vec<Outcome>,
    ended: bool,
}

/// The page is one list: installed extensions first, then what the repositories offer.
#[derive(Clone)]
enum Row {
    Top,
    Tester,
    Heading(String),
    Installed(Box<Installed>, Option<Package>),
    Available(Package),
    Nothing,
    Bottom,
}

impl Extensions {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| TextField::new("https://… repository link", cx));
        let filter = cx.new(|cx| TextField::new("Find an extension", cx));
        let wanted = cx.new(|cx| TextField::new("Any title", cx));
        let typed = [
            cx.subscribe(&wanted, |page, _, event, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    page.test(None, false, cx);
                }
            }),
            cx.subscribe(&address, |page, _, event, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    page.add_repo(cx);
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
            _typed: typed,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        self.repos = store.repos().unwrap_or_default();
        let first = self.rows.is_empty();
        self.installed = store.extensions().unwrap_or_default();
        // Opens on a kind there is something of.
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
        let offered = || self.repos.iter().flat_map(|repo| &repo.packages).chain([&own]);
        let mut rows = vec![Row::Top];

        let installed: Vec<_> = self.installed.iter().filter(|e| e.package.kind == self.kind).collect();
        let shown: Vec<_> = installed.iter().filter(|e| matches(&e.package)).collect();
        if !installed.is_empty() {
            rows.push(Row::Tester);
        }
        if !shown.is_empty() {
            rows.push(Row::Heading("Installed".into()));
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
        if !available.is_empty() {
            rows.push(Row::Heading("Available".into()));
        }
        rows.extend(available.into_iter().map(Row::Available));
        if rows.len() == 1 {
            rows.push(Row::Nothing);
        }
        rows.push(Row::Bottom);
        self.list.splice(0..self.list.item_count(), rows.len());
        self.rows = rows;
        cx.notify();
    }

    fn add_repo(&mut self, cx: &mut Context<Self>) {
        let address = self.address.read(cx).text().trim().to_owned();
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
                    // Shows the kind it has, so adding a manga repository does not look like nothing happened.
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

    /// Looks a title up in the sources of one package, or of all, and goes on to its pages or video.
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
            // Each may wake an extension of its own.
            stream::iter(runs).buffer_unordered(4).collect::<Vec<_>>().await;
        });
    }

    // Drawing

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (left, right) = gutters(window);
        let row = match self.rows[ix].clone() {
            Row::Top => self.top(window, cx),
            Row::Tester => self.tester(window, cx).mt(px(16.)),
            Row::Heading(text) => heading(text, cx).pt(px(26.)).pb(px(12.)),
            Row::Installed(extension, newer) => self.installed(*extension, newer, window, cx).mb(px(8.)),
            Row::Available(package) => self.available(package, window, cx).mb(px(8.)),
            Row::Nothing => {
                let kind = self.kind.shelf().to_lowercase();
                let (title, text) = if self.filter.read(cx).text().is_empty() {
                    let text = "Paste the link of a repository above, and what it offers is listed here.";
                    (format!("No {kind} extensions yet"), text)
                } else {
                    (format!("No {kind} extension by that name"), "Check the spelling, or add another repository.")
                };
                notice(Pose::Sleep, title, text, cx).pt(px(36.))
            }
            Row::Bottom => div().h(safe_bottom(window)),
        };
        div().pl(left).pr(right).child(row.w_full().max_w(px(860.))).into_any_element()
    }

    fn top(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        if std::mem::take(&mut self.added) {
            self.address.update(cx, |field, cx| field.set_text("", window, cx));
        }
        let reading = self.busy.contains(self.address.read(cx).text().trim());
        let add = button("add", if reading { "Reading…" } else { "Add" }, Some("plus"), Tone::Primary, cx)
            .h(px(50.))
            .on_click(cx.listener(|page, _, _, cx| page.add_repo(cx)));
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
        let about = "Manga from MangaDex is here from the start. Everything else, all anime included, comes from repositories other people keep: paste a link to one for Mihon, Aniyomi or Mangayomi. Add only those you trust, extensions are programs.";
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(page_title("Extensions", Some(about), window, cx))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(div().flex_1().min_w_0().child(field("puzzle", &self.address, cx)))
                    .child(add),
            )
            .children(self.error.clone().map(|error| {
                panel(cx)
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(icon("triangle-alert", 18., colors.accent))
                    .child(div().flex_1().min_w_0().child(error))
            }))
            .when(!repos.is_empty(), |el| {
                el.child(panel(cx).py(px(10.)).pr(px(6.)).flex().flex_col().gap(px(4.)).children(repos))
            })
            .child(
                div()
                    .flex()
                    .gap(px(10.))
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
        let files = if self.kind == Kind::Anime { "video" } else { "pages" };
        let about = format!("Looks a title up in each extension, then opens its cover, {unit}s and {files}.");
        let test = button("test", "Test all", Some("flask-conical"), Tone::Primary, cx)
            .h(px(50.))
            .on_click(cx.listener(|page, _, _, cx| page.test(None, false, cx)));
        let random = button("random", "Random", Some("shuffle"), Tone::Quiet, cx)
            .aria_label("Test all with a random title")
            .h(px(50.))
            .on_click(cx.listener(|page, _, _, cx| page.test(None, true, cx)));
        panel(cx)
            .flex()
            .flex_col()
            .gap(px(14.))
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
                            .gap(px(3.))
                            .child(heading("Do they work?", cx))
                            .child(div().text_size(px(14.)).text_color(colors.muted).child(about)),
                    )
                    .when(going, |el| el.child(spinner("testing", cx))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .when(narrow, |el| el.flex_col())
                    .child(div().when(!narrow, |el| el.flex_1()).min_w_0().child(field("search", &self.wanted, cx)))
                    .child(div().flex().gap(px(10.)).child(test).child(random)),
            )
    }

    /// How each source of a package did, step by step.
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
                        Some((Ok(_), _)) => icon("circle-check", 18., colors.accent).into_any_element(),
                        Some((Err(_), _)) => icon("circle-x", 18., colors.text).into_any_element(),
                        None if !trial.ended && ix == trial.steps.len() => {
                            let id = SharedString::from(format!("trying-{}-{ix}", trial.source));
                            spinner(id, cx).into_any_element()
                        }
                        None => icon("minus", 18., colors.muted.opacity(0.5)).into_any_element(),
                    };
                    let time = done.map(|(_, time)| format!("{:.1} s", time.as_secs_f32()));
                    let text = done.map(|(found, _)| match found {
                        Ok(text) | Err(text) => text.clone(),
                    });
                    div()
                        .flex()
                        .gap(px(9.))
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
                                        .gap(px(7.))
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
                    .gap(px(10.))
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
        let rows = div().flex().flex_col().gap(px(16.)).px(px(6.)).pt(px(14.)).pb(px(6.)).children(rows);
        Some(rows)
    }

    fn line(&self, package: &Package, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let badge = div().size(px(44.)).flex_none();
        let badge = if package.icon.is_empty() {
            let symbol = icon("puzzle", 20., colors.muted);
            badge.flex().items_center().justify_center().rounded(RADIUS).bg(colors.raised).child(symbol)
        } else {
            let art = ArtKey::url(package.icon.clone(), Fit::Thumb);
            badge.child(picture(Some(&art), RADIUS, colors.raised, window, cx))
        };
        let mut about = vec![package.lang.to_uppercase(), package.version.clone()];
        if package.adult {
            about.push("18+".into());
        }
        div().flex().items_center().gap(px(13.)).child(badge).child(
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
        let line = self.line(package, window, cx);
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
        panel(cx).p(px(11.)).child(line).children(results)
    }

    fn available(&self, package: Package, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let busy = self.busy.contains(&package.pkg);
        let pkg = SharedString::from(package.pkg.clone());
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
        panel(cx).p(px(11.)).child(line)
    }
}

/// One of the titles many people follow now, which a source should have. Its other names help to find it.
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        list(self.list.clone(), cx.processor(Self::row)).size_full()
    }
}
