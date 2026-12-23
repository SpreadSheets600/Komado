//! Lists on other sites: signing in, and where a title is on each.

use crate::anilist_sync;
use crate::app::refresh;
use crate::core::Core;
use crate::mascot::{Pose, cat};
use crate::model::Work;
use crate::overlay::{Ask, Item, form, menu, say};
use crate::pages::connect;
use crate::pages::settings::{Group, Row, Settings, pick};
use crate::pixel::exchange;
use crate::store::now;
use crate::theme::{DISPLAY, palette};
use crate::trackers::{self, Account, Mark, Service, Track, Way};
use crate::ui::*;
use anyhow::Result;
use gpui::{prelude::*, *};

/// Does something that takes a while, and says why if it does not work.
fn later<T: Send + 'static>(
    cx: &mut App,
    work: impl FnOnce(&Core) -> Result<T> + Send + 'static,
    then: impl FnOnce(T, &mut App) + 'static,
) {
    let core = Core::get(cx);
    cx.spawn(async move |cx| {
        let done = blocking::unblock(move || work(&core)).await;
        cx.update(|cx| {
            match done {
                Ok(value) => then(value, cx),
                Err(error) => say(error.to_string(), cx),
            }
            refresh(cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

// The accounts in the settings

/// What there is to say of the library and someone's AniList list.
fn anilist(all: bool, window: &Window, cx: &mut Context<Settings>) -> Vec<Row> {
    let colors = palette(cx);
    let core = Core::get(cx);
    let narrow = compact(window);
    let Some(account) = trackers::account(&core, Service::AniList) else {
        let connect = button("connect-anilist", "Connect AniList", Some("link"), Tone::Primary, cx)
            .on_click(|_, window, cx| connect(Service::AniList, window, cx));
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(10.))
            .child(heading("One list, here and there", cx))
            .child(div().text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(
                "Your AniList comes into the library. What you finish, add, rate or move to another list goes back there, a few seconds later. It works in both directions, and never asks AniList for more than it allows.",
            ))
            .child(div().pt(px(6.)).child(connect));
        let picture = cat(Pose::Wait, 128.);
        let both = div().flex().gap(px(24.)).when(narrow, |el| el.flex_col()).when(!narrow, |el| el.items_center());
        return vec![Row::bare(both.child(picture).child(words))];
    };
    let count = |found: Result<usize>| found.map_or_else(|_| "–".into(), |count| count.to_string());
    let here = count(core.store.library().map(|all| all.len()));
    let there = count(core.store.marked(Service::AniList).map(|all| all.len()));
    let running = anilist_sync::is_running();
    let side = |name: &'static str, count: String, text: String| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(2.))
            .child(icon(name, 24., colors.accent))
            .child(div().font_family(DISPLAY).text_size(px(46.)).line_height(px(46.)).child(count))
            .child(div().max_w_full().truncate().text_size(px(13.)).text_color(colors.muted).child(text))
    };
    let who = if account.name.is_empty() { "on AniList".into() } else { format!("on {}’s AniList", account.name) };
    let sides = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(side("library", here, "in your library".into()))
        .child(exchange(running, colors.accent, colors.text.opacity(0.35)))
        .child(side("user", there, who));
    let error = core.store.setting(anilist_sync::ERROR).filter(|text| !text.is_empty());
    let (sign, text) = match (&error, synced(&core)) {
        _ if running => (None, "Looking at both sides".to_owned()),
        (Some(error), _) => (Some("triangle-alert"), error.clone()),
        (None, Some(when)) => (Some("circle-check"), format!("Both alike as of {when}")),
        (None, None) => (Some("clock"), "Not compared yet".into()),
    };
    let state = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(10.))
        .text_size(px(14.))
        .line_height(px(20.))
        .child(match sign {
            Some(name) => icon(name, 24., colors.accent).into_any_element(),
            None => spinner("syncing", cx).into_any_element(),
        })
        .child(div().flex_1().min_w_0().child(text));
    let acts = div()
        .flex()
        .gap(px(10.))
        .child(button("sync", "Sync now", Some("refresh-cw"), Tone::Primary, cx).on_click(|_, _, cx| {
            later(cx, anilist_sync::sync_all, |(), _| {});
        }))
        .child(
            button("leave-anilist", "Disconnect", Some("log-out"), Tone::Quiet, cx)
                .on_click(|_, window, cx| disconnect(Service::AniList, window, cx)),
        );
    let foot = div()
        .flex()
        .gap(px(14.))
        .when(narrow, |el| el.flex_col())
        .when(!narrow, |el| el.items_center())
        .child(state)
        .child(acts);
    let whole = anilist_sync::keeps_library(&core);
    let mut rows = vec![
        Row::bare(div().flex().flex_col().gap(px(20.)).py(px(6.)).child(sides).child(foot)),
        pick(
            anilist_sync::LIBRARY,
            "What is kept alike",
            "The library, its lists, scores and progress. Or only mark there what you finish here, and leave the library alone.",
            &[("1", "Everything"), ("0", "Only progress")],
            "1",
            cx,
        ),
    ];
    if whole {
        rows.push(pick(
            anilist_sync::REMOVE,
            "When a title leaves your library",
            "AniList then loses its score and notes too, so it is left there unless you say otherwise.",
            &[("0", "Leave it there"), ("1", "Take it off")],
            "0",
            cx,
        ));
    }
    rows.extend(lately(all, &core, cx));
    rows
}

/// What the last syncs did.
fn lately(all: bool, core: &Core, cx: &mut Context<Settings>) -> Option<Row> {
    const FEW: usize = 5;
    let colors = palette(cx);
    let events = anilist_sync::events(core);
    let more = events.len() > FEW;
    let lines = events.iter().rev().take(if all { events.len() } else { FEW }).map(|event| {
        let way = if event.there { "arrow-right" } else { "arrow-left" };
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .py(px(5.))
            .text_size(px(14.))
            .line_height(px(20.))
            .child(icon(way, 24., if event.there { colors.accent } else { colors.muted }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(event.title.clone()))
                    .child(div().truncate().text_size(px(13.)).text_color(colors.muted).child(event.what.clone())),
            )
            .child(div().flex_none().text_size(px(13.)).text_color(colors.muted).child(relative_time(event.at - now())))
    });
    let lines: Vec<_> = lines.collect();
    let toggle = more.then(|| {
        outlined("all-events", if all { "Fewer" } else { "All of them" }, cx)
            .on_click(cx.listener(|page, _, _, cx| page.show_all_events(cx)))
    });
    let row = Row::new("Lately", "To the right is what AniList heard from here, to the left what came from there.");
    let row = match toggle {
        Some(toggle) => row.control(toggle),
        None => row,
    };
    (!lines.is_empty()).then(|| row.below(div().flex().flex_col().children(lines)))
}

/// The sites besides AniList.
fn others(cx: &mut Context<Settings>) -> Vec<Row> {
    let core = Core::get(cx);
    let all = Service::ALL.into_iter().filter(|service| *service != Service::AniList);
    let rows = all.map(|service| {
        let id = service as usize;
        let Some(account) = trackers::account(&core, service) else {
            let about = if service == Service::MangaUpdates { "For manga only." } else { "Not connected." };
            let button = button(("connect", id), "Connect", Some("link"), Tone::Quiet, cx)
                .aria_label(format!("Connect {}", service.name()))
                .on_click(move |_, window, cx| connect(service, window, cx));
            return Row::new(service.name(), about).control(button);
        };
        let who = if account.name.is_empty() { "Connecting".into() } else { format!("Connected as {}.", account.name) };
        let bring = (service == Service::MyAnimeList).then(|| {
            button("bring-list", "Bring in your list", Some("file-down"), Tone::Quiet, cx).on_click(move |_, _, cx| {
                say("Bringing in your list. This can take a few minutes.", cx);
                later(cx, trackers::bring_in, |count, cx| say(format!("{count} titles are now in your library."), cx));
            })
        });
        let leave = button(("leave", id), "Disconnect", Some("log-out"), Tone::Quiet, cx)
            .aria_label(format!("Disconnect {}", service.name()))
            .on_click(move |_, window, cx| disconnect(service, window, cx));
        Row::new(service.name(), who).wide(div().flex().flex_wrap().gap(px(10.)).children(bring).child(leave))
    });
    rows.collect()
}

/// The part of the settings about accounts. `all` shows everything the last syncs did.
pub fn accounts(all: bool, window: &Window, cx: &mut Context<Settings>) -> Vec<Group> {
    vec![
        Group::new("AniList", anilist(all, window, cx)),
        Group::new("Other sites", others(cx))
            .about("What you finish in Komado is marked on these too. They are told, and not asked."),
    ]
}

/// When the last sync with AniList was.
fn synced(core: &Core) -> Option<String> {
    let at: i64 = core.store.setting(anilist_sync::AT)?.parse().ok()?;
    Some(relative_time(at - now()))
}

fn disconnect(service: Service, window: &Window, cx: &mut App) {
    let text = "Komado forgets the account. Your library stays as it is, and so does the list there.";
    form(format!("Disconnect {}?", service.name()), text, Vec::new(), "Disconnect", window, cx, move |_, _, cx| {
        later(cx, move |core| trackers::disconnect(core, service), |(), _| {});
    });
}

pub fn welcome(service: Service) -> impl FnOnce(Account, &mut App) {
    move |account, cx| {
        if service == Service::AniList {
            anilist_sync::shortly();
        }
        say(format!("Connected to {} as {}.", service.name(), account.name), cx)
    }
}

pub fn connect(service: Service, window: &Window, cx: &mut App) {
    if service.way() == Way::Password {
        let asks = vec![Ask::new("Name or email"), Ask { secret: true, ..Ask::new("Password") }];
        let text = "Your password is sent to the site once, and not kept.";
        return form(format!("Connect {}", service.name()), text, asks, "Connect", window, cx, move |texts, _, cx| {
            later(cx, move |core| trackers::sign_in(core, service, &texts[0], &texts[1]), welcome(service));
        });
    }
    // Builds without a registration of their own use someone's.
    let Some(client) = service.built_in() else { return connect::open(service, window, cx) };
    let account = connect::visit(service, client.into(), String::new(), cx);
    say("Agree in your browser, then come back here.", cx);
    cx.spawn(async move |cx| {
        let found = account.await;
        cx.update(|cx| {
            match found {
                Ok(account) => welcome(service)(account, cx),
                Err(error) => say(error.to_string(), cx),
            }
            refresh(cx);
        });
    })
    .detach();
}

// A title

fn on(core: &Core, work: &Work, service: Service) -> Option<Track> {
    let tracks = core.store.tracks(&work.key).unwrap_or_default();
    tracks.into_iter().find(|track| track.service == service)
}

fn unit(work: &Work, mark: &Mark) -> String {
    let done = format!("{} {}", work.kind.unit().to_lowercase(), mark.progress);
    if mark.total > 0 { format!("{done} of {}", mark.total) } else { done }
}

/// Reads again where a title is on a site. AniList's marks come with every sync.
fn look(work: Work, service: Service, cx: &mut App) {
    later(
        cx,
        move |core| {
            let Some(mut track) = trackers::track(core, service, &work)?.filter(|track| !track.off) else {
                return Ok(());
            };
            if service == Service::AniList && track.mark.is_some() {
                return Ok(());
            }
            track.mark = trackers::read(core, service, work.kind, &track.id)?;
            core.store.save_track(&work, &track)
        },
        |(), _| {},
    );
}

/// Where a title is on every site connected.
pub fn tracking_menu(work: Work, at: Point<Pixels>, window: &Window, cx: &mut App) {
    let services = trackers::connected(&Core::get(cx), work.kind);
    for service in &services {
        look(work.clone(), *service, cx);
    }
    menu("On other sites", at, window, cx, move |cx| {
        let core = Core::get(cx);
        let items = services.iter().map(|service| {
            let (work, service) = (work.clone(), *service);
            let state = match on(&core, &work, service) {
                Some(track) if track.off => "not marked there".into(),
                Some(Track { mark: Some(mark), .. }) if mark.progress > 0 => unit(&work, &mark),
                Some(Track { mark: Some(mark), .. }) => mark.status.name(work.kind).to_lowercase(),
                Some(track) if !track.id.is_empty() => "not on your list".into(),
                _ => "not found yet".to_owned(),
            };
            Item::new(format!("{} · {state}", service.name()), "flag", move |window, cx| {
                service_menu(work.clone(), service, at, window, cx)
            })
        });
        items.collect()
    });
}

fn service_menu(work: Work, service: Service, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu(service.name(), at, window, cx, move |cx| {
        let core = Core::get(cx);
        let track = on(&core, &work, service);
        let find = {
            let work = work.clone();
            Item::new("Choose the title there", "search", move |window, cx| find(work.clone(), service, at, window, cx))
        };
        let Some(track) = track.filter(|track| track.off || !track.id.is_empty()) else { return vec![find] };
        if track.off {
            let work = work.clone();
            return vec![Item::new("Mark it there again", "flag", move |_, cx| {
                let track = Track { off: false, ..track.clone() };
                if let Err(error) = Core::get(cx).store.save_track(&work, &track) {
                    say(error.to_string(), cx);
                }
                look(work.clone(), service, cx);
            })];
        }
        let mut items = vec![find];
        let page = service.page(work.kind, &track.id);
        items.push(Item::new(format!("Open on {}", service.name()), "external-link", move |_, cx| cx.open_url(&page)));
        items.push({
            let work = work.clone();
            Item::new("Do not mark it there", "x", move |_, cx| {
                let track = Track { off: true, ..track.clone() };
                if let Err(error) = Core::get(cx).store.save_track(&work, &track) {
                    say(error.to_string(), cx);
                }
            })
        });
        items
    });
}

/// Looks for a title on a site by a name someone types.
fn find(work: Work, service: Service, at: Point<Pixels>, window: &Window, cx: &mut App) {
    let ask = vec![Ask { text: work.title.clone(), ..Ask::new("Its name there") }];
    let handle = window.window_handle();
    form(format!("Search {}", service.name()), "", ask, "Search", window, cx, move |texts, _, cx| {
        let (own, text) = (work.clone(), texts[0].clone());
        later(
            cx,
            {
                let kind = own.kind;
                move |core| trackers::search(core, service, kind, &text)
            },
            move |found, cx| {
                if found.is_empty() {
                    return say("Nothing by that name there.", cx);
                }
                handle
                    .update(cx, |_, window, cx| {
                        menu("Which one is it?", at, window, cx, move |_| {
                            let items = found.iter().map(|found| {
                                let (work, found) = (own.clone(), found.clone());
                                let label = if found.detail.is_empty() {
                                    found.title.clone()
                                } else {
                                    format!("{} · {}", found.title, found.detail)
                                };
                                Item::new(label, "", move |_, cx| {
                                    let (id, title) = (found.id.clone(), found.title.clone());
                                    let track = Track { service, id, title, mark: None, off: false };
                                    if let Err(error) = Core::get(cx).store.save_track(&work, &track) {
                                        return say(error.to_string(), cx);
                                    }
                                    look(work.clone(), service, cx);
                                })
                            });
                            items.collect()
                        })
                    })
                    .ok();
            },
        );
    });
}
