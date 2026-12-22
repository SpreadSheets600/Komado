use crate::art::{ArtKey, Fit};
use crate::core::Core;
use crate::extensions::{self, Installed, Package, Repo};
use crate::input::{FieldEvent, TextField};
use crate::model::Kind;
use crate::pages::browse::field;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::collections::HashSet;

pub struct Extensions {
    repos: Vec<Repo>,
    installed: Vec<Installed>,
    address: Entity<TextField>,
    filter: Entity<TextField>,
    kind: Kind,
    /// Packages being installed or removed, and repositories being read.
    busy: HashSet<String>,
    error: Option<String>,
    list: ListState,
    rows: Vec<Row>,
    _typed: [Subscription; 2],
}

/// The page is one list: installed extensions first, then what the repositories offer.
#[derive(Clone)]
enum Row {
    Top,
    Heading(String),
    Installed(Box<Installed>, Option<Package>),
    Available(Package),
    Bottom,
}

impl Extensions {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| TextField::new("https://… repository link", cx));
        let filter = cx.new(|cx| TextField::new("Find an extension", cx));
        let typed = [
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
            filter,
            kind: Kind::Anime,
            busy: HashSet::new(),
            error: None,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            rows: Vec::new(),
            _typed: typed,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let store = &Core::get(cx).store;
        self.repos = store.repos().unwrap_or_default();
        self.installed = store.extensions().unwrap_or_default();
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let (language, adult) = (core.language(), core.flag("adult"));
        let wanted = self.filter.read(cx).text().trim().to_lowercase();
        let offered = || self.repos.iter().flat_map(|repo| &repo.packages);
        let mut rows = vec![Row::Top];

        let installed: Vec<_> = self.installed.iter().filter(|e| e.package.kind == self.kind).collect();
        if !installed.is_empty() {
            rows.push(Row::Heading("Installed".into()));
        }
        for extension in &installed {
            let newer = offered().find(|p| p.pkg == extension.package.pkg && p.code > extension.package.code);
            rows.push(Row::Installed(Box::new((*extension).clone()), newer.cloned()));
        }
        let mut available: Vec<_> = offered()
            .filter(|p| p.kind == self.kind && (adult || !p.adult))
            .filter(|p| matches!(p.lang.as_str(), "all" | "multi") || p.lang == language)
            .filter(|p| wanted.is_empty() || p.name.to_lowercase().contains(&wanted))
            .filter(|p| installed.iter().all(|e| e.package.pkg != p.pkg))
            .cloned()
            .collect();
        available.dedup_by(|a, b| a.pkg == b.pkg);
        if !available.is_empty() {
            rows.push(Row::Heading("Available".into()));
        }
        rows.extend(available.into_iter().map(Row::Available));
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

    // Drawing

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (left, right) = gutters(window);
        let row = match self.rows[ix].clone() {
            Row::Top => self.top(window, cx),
            Row::Heading(text) => heading(text, cx).pt(px(30.)).pb(px(8.)),
            Row::Installed(extension, newer) => self.installed(*extension, newer, window, cx),
            Row::Available(package) => self.available(package, window, cx),
            Row::Bottom => div().h(safe_bottom(window)),
        };
        div().pl(left).pr(right).child(row.w_full().max_w(px(860.))).into_any_element()
    }

    fn top(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let reading = self.busy.contains(self.address.read(cx).text().trim());
        let add = button("add", if reading { "Reading…" } else { "Add" }, Some("plus"), Tone::Primary, cx)
            .h(px(48.))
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
                            .child(div().font_weight(FontWeight::MEDIUM).truncate().child(repo.name.clone()))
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
        let kinds = [("Anime", Kind::Anime), ("Manga", Kind::Manga)];
        let any = !repos.is_empty() || !self.installed.is_empty();
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .pt(safe_top(window) + px(44.))
            .child(page_title("Extensions", window, cx))
            .child(
                div().text_size(px(16.)).line_height(px(25.)).max_w(px(620.)).text_color(colors.muted).child(
                    "Series come from extensions, and extensions from repositories other people keep. Komado reads Mihon and Aniyomi ones. Add only repositories you trust: extensions are programs.",
                ),
            )
            .child(
                div().flex().gap(px(10.)).child(div().flex_1().min_w_0().child(field(&self.address, cx))).child(add),
            )
            .children(self.error.clone().map(|error| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon("triangle-alert", 18., colors.accent))
                    .child(div().flex_1().min_w_0().child(error))
            }))
            .when(any, |el| {
                el.child(div().flex().flex_col().gap(px(6.)).children(repos)).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .children(kinds.map(|(label, kind)| {
                            chip(label, label, self.kind == kind, cx).on_click(cx.listener(move |page, _, _, cx| {
                                page.kind = kind;
                                page.arrange(cx);
                            }))
                        }))
                        .child(div().flex_1().min_w(px(200.)).child(field(&self.filter, cx))),
                )
            })
    }

    fn line(&self, package: &Package, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let badge = (!package.icon.is_empty()).then(|| ArtKey::url(package.icon.clone(), Fit::Thumb));
        let mut about = vec![package.lang.to_uppercase(), package.version.clone()];
        if package.adult {
            about.push("18+".into());
        }
        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .py(px(9.))
            .child(div().size(px(42.)).flex_none().child(picture(badge.as_ref(), px(8.), colors.raised, window, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div().text_size(px(16.)).font_weight(FontWeight::MEDIUM).truncate().child(package.name.clone()),
                    )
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
        self.line(package, window, cx).when(busy, |el| el.child(loading(pkg.clone(), cx))).when(!busy, |el| {
            el.children(newer.map(|newer| {
                button(SharedString::from(format!("update-{pkg}")), "Update", None, Tone::Primary, cx)
                    .on_click(cx.listener(move |page, _, _, cx| page.install(newer.clone(), cx)))
            }))
            .child(
                icon_button(SharedString::from(format!("remove-{pkg}")), "trash-2", format!("Remove {name}"), cx)
                    .on_click(cx.listener(move |page, _, _, cx| page.uninstall(extension.clone(), cx))),
            )
        })
    }

    fn available(&self, package: Package, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let busy = self.busy.contains(&package.pkg);
        let pkg = SharedString::from(package.pkg.clone());
        self.line(&package, window, cx).when(busy, |el| el.child(loading(pkg.clone(), cx))).when(!busy, |el| {
            el.child(
                button(pkg.clone(), "Install", None, Tone::Quiet, cx)
                    .aria_label(format!("Install {}", package.name))
                    .on_click(cx.listener(move |page, _, _, cx| page.install(package.clone(), cx))),
            )
        })
    }
}

impl Render for Extensions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        list(self.list.clone(), cx.processor(Self::row)).size_full()
    }
}
