use crate::art::{ArtKey, Fit};
use crate::core::Core;
use crate::extensions::{self, Installed, Package, Repo};
use crate::input::{FieldEvent, TextField};
use crate::model::Kind;
use crate::pages::{browse::field, source::extension_settings};
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::collections::HashSet;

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
            added: false,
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
        let bare = |text: &str| text.to_lowercase().replace(' ', "");
        let wanted = bare(self.filter.read(cx).text());
        let matches = |package: &Package| bare(&package.name).contains(&wanted);
        let offered = || self.repos.iter().flat_map(|repo| &repo.packages);
        let mut rows = vec![Row::Top];

        let installed: Vec<_> = self.installed.iter().filter(|e| e.package.kind == self.kind).collect();
        let shown: Vec<_> = installed.iter().filter(|e| matches(&e.package)).collect();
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

    // Drawing

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (left, right) = gutters(window);
        let row = match self.rows[ix].clone() {
            Row::Top => self.top(window, cx),
            Row::Heading(text) => heading(text, cx).pt(px(26.)).pb(px(12.)),
            Row::Installed(extension, newer) => self.installed(*extension, newer, window, cx).mb(px(8.)),
            Row::Available(package) => self.available(package, window, cx).mb(px(8.)),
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
        let any = !repos.is_empty() || !self.installed.is_empty();
        let about = "Series come from extensions, and extensions from repositories other people keep. Paste a link to one for Mihon, Aniyomi, Mangayomi or LNReader. Add only those you trust: extensions are programs.";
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
            .when(any, |el| {
                el.child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .when(narrow, |el| el.flex_col())
                        .child(kinds)
                        .child(div().when(!narrow, |el| el.flex_1()).child(field("search", &self.filter, cx))),
                )
            })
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
        panel(cx).flex().items_center().gap(px(13.)).p(px(11.)).child(badge).child(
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
        self.line(package, window, cx).when(busy, |el| el.child(loading(pkg.clone(), cx))).when(!busy, |el| {
            el.children(newer.map(|newer| {
                button(SharedString::from(format!("update-{pkg}")), "Update", None, Tone::Primary, cx)
                    .on_click(cx.listener(move |page, _, _, cx| page.install(newer.clone(), cx)))
            }))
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
