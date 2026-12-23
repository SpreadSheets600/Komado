//! Lists on other sites: signing in, and where a title is on each.

use crate::anilist_sync;
use crate::app::refresh;
use crate::core::Core;
use crate::model::{Entry, Work};
use crate::overlay::{Ask, Item, form, menu, say};
use crate::pages::settings::Settings;
use crate::store::now;
use crate::theme::palette;
use crate::trackers::{self, Account, Mark, Service, Status, Track, Way};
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

/// The sites someone can be signed in to.
pub fn accounts(cx: &mut Context<Settings>) -> Div {
    let colors = palette(cx);
    let core = Core::get(cx);
    let rows: Vec<_> = Service::ALL
        .into_iter()
        .map(|service| {
            let account = trackers::account(&core, service);
            let who = match &account {
                Some(account) if account.name.is_empty() => "Connecting".into(),
                Some(account) if service == Service::AniList => match synced(&core) {
                    Some(state) => format!("{} · {state}", account.name),
                    None => format!("Connected as {}", account.name),
                },
                Some(account) => format!("Connected as {}", account.name),
                None if service == Service::MangaUpdates => "Comics only".into(),
                None => "Not connected".into(),
            };
            let (label, icon, tone) = if account.is_some() {
                ("Manage", "ellipsis-vertical", Tone::Quiet)
            } else {
                ("Connect", "link", Tone::Quiet)
            };
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .py(px(8.))
                .border_t_1()
                .border_color(colors.line)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(service.name()))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(14.))
                                .text_color(if account.is_some() { colors.accent } else { colors.muted })
                                .child(who),
                        ),
                )
                .child(
                    button(("account", service as usize), label, Some(icon), tone, cx)
                        .aria_label(format!("{label} {}", service.name()))
                        .on_click(cx.listener(move |_, event: &ClickEvent, window, cx| {
                            if account.is_some() {
                                manage(service, event.position(), window, cx)
                            } else {
                                connect(service, event.position(), window, cx)
                            }
                        })),
                )
        })
        .collect();
    panel(cx)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(heading("Accounts", cx).text_size(px(17.)))
        .child(
            div().pb(px(8.)).text_size(px(14.)).line_height(px(21.)).text_color(colors.muted).child(
                "What you finish in Komado is marked on these sites too. Each title has its own page for them, behind the flag beside its lists.",
            ),
        )
        .children(rows)
}

/// How the last sync with AniList went.
fn synced(core: &Core) -> Option<String> {
    let setting = |key| core.store.setting(key).filter(|text| !text.is_empty());
    if let Some(error) = setting(anilist_sync::ERROR) {
        return Some(error);
    }
    let at: i64 = setting(anilist_sync::AT)?.parse().ok()?;
    Some(format!("synced {}", relative_time(at - now())))
}

fn manage(service: Service, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu(service.name(), at, window, cx, move |cx| {
        let mut items = Vec::new();
        if service == Service::AniList {
            let keeps = anilist_sync::keeps_library(&Core::get(cx));
            items.push(Item::new("Sync now", "refresh-cw", move |_, cx| {
                later(cx, anilist_sync::sync, |(), cx| say("Your library and AniList are alike.", cx));
            }));
            items.push(Item::toggle("Keep my library and AniList alike", keeps, move |_, cx| {
                let value = if keeps { "0" } else { "1" };
                if let Err(error) = Core::get(cx).store.set_setting(anilist_sync::LIBRARY, value) {
                    say(error.to_string(), cx);
                }
            }));
        }
        if service == Service::MyAnimeList {
            items.push(Item::new("Bring in your list", "file-down", move |_, cx| {
                say(format!("Bringing in your list from {}. This can take a few minutes.", service.name()), cx);
                later(cx, trackers::bring_in, |count, cx| say(format!("{count} titles are now in your library."), cx));
            }));
        }
        items.push(Item::new("Disconnect", "log-out", move |_, cx| {
            later(cx, move |core| trackers::disconnect(core, service), |(), _| {});
        }));
        items
    });
}

fn welcome(service: Service) -> impl FnOnce(Account, &mut App) {
    move |account, cx| {
        if service == Service::AniList {
            anilist_sync::soon();
        }
        say(format!("Connected to {} as {}.", service.name(), account.name), cx)
    }
}

fn connect(service: Service, at: Point<Pixels>, window: &Window, cx: &mut App) {
    match service.way() {
        Way::Password => form(
            format!("Connect {}", service.name()),
            "Your password is sent to the site once, and not kept.",
            vec![Ask::new("Name or email"), Ask { secret: true, ..Ask::new("Password") }],
            "Connect",
            window,
            cx,
            move |texts, _, cx| {
                later(cx, move |core| trackers::sign_in(core, service, &texts[0], &texts[1]), welcome(service));
            },
        ),
        Way::Token(page) => menu(format!("Connect {}", service.name()), at, window, cx, move |_| {
            vec![
                Item::new("Make a token on the site", "external-link", move |_, cx| cx.open_url(page)),
                paste_token(service),
            ]
        }),
        Way::Browser { secret } => {
            if let Some(client) = service.built_in() {
                return browse(service, client.into(), String::new(), cx);
            }
            menu(format!("Connect {}", service.name()), at, window, cx, move |_| {
                let mut items = vec![
                    Item::new("1. Register an app on the site", "external-link", move |_, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(trackers::RETURN.into()));
                        say(format!("The address to give it as redirect URL is copied: {}", trackers::RETURN), cx);
                        cx.open_url(service.register());
                    }),
                    Item::new("2. Enter its client ID", "key", move |window, cx| {
                        ask_client(service, secret, window, cx)
                    }),
                ];
                if service == Service::AniList {
                    items.push(paste_token(service));
                }
                items
            });
        }
    }
}

fn paste_token(service: Service) -> Item {
    Item::new("Paste a token", "key", move |window, cx| {
        let ask = vec![Ask { secret: true, ..Ask::new("Access token") }];
        form("Paste the token", "", ask, "Connect", window, cx, move |texts, _, cx| {
            later(cx, move |core| trackers::use_token(core, service, texts[0].trim()), welcome(service));
        });
    })
}

/// Sites want every app registered, and builds without a registration of their own use someone's.
fn ask_client(service: Service, secret: bool, window: &Window, cx: &mut App) {
    let key = format!("client.{}", service.name());
    let known = Core::get(cx).store.setting(&key).unwrap_or_default();
    let mut asks = vec![Ask { text: known, ..Ask::new("Client ID") }];
    if secret {
        asks.push(Ask { secret: true, ..Ask::new("Client secret") });
    }
    form(
        format!("Connect {}", service.name()),
        format!(
            "The app you registered needs {} as its redirect URL. The browser asks for the rest.",
            trackers::RETURN
        ),
        asks,
        "Continue",
        window,
        cx,
        move |mut texts, _, cx| {
            let secret = if secret { texts.pop().unwrap_or_default() } else { String::new() };
            let client = texts.pop().unwrap_or_default();
            if client.is_empty() {
                return say("There is no client ID in it.", cx);
            }
            if let Err(error) = Core::get(cx).store.set_setting(&key, &client) {
                log::error!("saving the client ID: {error}");
            }
            browse(service, client, secret, cx);
        },
    );
}

/// Signs in with the browser.
fn browse(service: Service, client: String, secret: String, cx: &mut App) {
    later(
        cx,
        move |_| trackers::visit(service, &client, &secret),
        move |visit, cx| {
            cx.open_url(&visit.url);
            say("Agree in your browser, then come back here.", cx);
            later(cx, move |core| trackers::finish(core, visit), welcome(service));
        },
    );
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
        let mark = track.mark.clone();
        let mut items = Vec::new();
        for status in Status::ALL {
            let own = mark.as_ref().is_some_and(|mark| mark.status == status);
            let (work, track, now) = (work.clone(), track.clone(), mark.clone().unwrap_or_default());
            items.push(Item::toggle(status.name(work.kind), own, move |_, cx| {
                // What is completed is seen to the end.
                let progress = if status == Status::Completed { now.total.max(now.progress) } else { now.progress };
                put(work.clone(), track.clone(), Mark { status, progress, ..now.clone() }, cx);
            }));
        }
        let now = mark.clone().unwrap_or_default();
        items.push({
            let (work, track, now) = (work.clone(), track.clone(), now.clone());
            let label = format!("{}s finished: {}", work.kind.unit(), now.progress);
            Item::new(label, "hash", move |window, cx| {
                let (work, track, now) = (work.clone(), track.clone(), now.clone());
                let ask = Ask { text: now.progress.to_string(), ..Ask::new("A number") };
                let title = format!("{}s finished", work.kind.unit());
                form(title, "", vec![ask], "Save", window, cx, move |texts, _, cx| match texts[0].parse() {
                    Ok(progress) => put(work.clone(), track.clone(), Mark { progress, ..now.clone() }, cx),
                    Err(_) => say("That is not a number.", cx),
                });
            })
        });
        items.push({
            let (work, track, now) = (work.clone(), track.clone(), now.clone());
            let label = if now.score > 0. { format!("Your score: {}", now.score) } else { "Give it a score".into() };
            Item::new(label, "star", move |window, cx| scores(work.clone(), track.clone(), now.clone(), at, window, cx))
        });
        let store = &core.store;
        let here = store.progress(&work.key).unwrap_or_default();
        let missing: Vec<Entry> = (1..=now.progress)
            .map(|number| Entry::numbered(number as f64))
            .filter(|entry| !here.get(&entry.key()).is_some_and(|progress| progress.done))
            .collect();
        if !missing.is_empty() {
            let work = work.clone();
            let label = format!("Mark up to {} as finished here", now.progress);
            items.push(Item::new(label, "check-check", move |_, cx| {
                let entries: Vec<&Entry> = missing.iter().collect();
                if let Err(error) = Core::get(cx).store.set_done(&work, &entries, true) {
                    say(error.to_string(), cx);
                }
                refresh(cx);
            }));
        }
        items.push(find);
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

fn scores(work: Work, track: Track, now: Mark, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu("Your score", at, window, cx, move |_| {
        let item = |score: u8| {
            let (work, track, now) = (work.clone(), track.clone(), now.clone());
            let label = if score == 0 { "None".into() } else { score.to_string() };
            Item::choice(label, now.score.round() as u8 == score, move |_, cx| {
                put(work.clone(), track.clone(), Mark { score: score.into(), ..now.clone() }, cx)
            })
        };
        (0..=10).rev().map(item).collect()
    });
}

/// Shows a change at once, and tells the site.
fn put(work: Work, track: Track, mark: Mark, cx: &mut App) {
    let before = track.clone();
    let after = Track { mark: Some(mark.clone()), ..track };
    if let Err(error) = Core::get(cx).store.save_track(&work, &after) {
        return say(error.to_string(), cx);
    }
    cx.refresh_windows();
    later(
        cx,
        move |core| {
            trackers::write(core, after.service, work.kind, &after.id, &mark)
                .inspect_err(|_| drop(core.store.save_track(&work, &before)))?;
            let alike = after.service == Service::AniList && anilist_sync::keeps_library(core);
            if alike && core.store.in_library(&work.key)? {
                anilist_sync::shelve(core, &work, mark.status)?;
            }
            Ok(())
        },
        |(), _| {},
    );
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
