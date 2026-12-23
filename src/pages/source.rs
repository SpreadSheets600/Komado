//! What a source lets people choose: its settings, its filters, and passing its site's check.

use crate::core::Core;
use crate::extensions::{Installed, Source};
use crate::overlay::{Ask, Item, form, menu, say};
use crate::ui::*;
use anyhow::Result;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};

// Settings

/// The settings of an extension's sources, which ask the sites themselves or change how they are read.
pub fn extension_settings(extension: Installed, at: Point<Pixels>, window: &Window, cx: &mut App) {
    if let [source] = extension.sources.as_slice() {
        let source = source.clone();
        return source_settings(extension, source, at, window, cx);
    }
    menu(extension.package.name.clone(), at, window, cx, move |_| {
        let items = extension.sources.iter().map(|source| {
            let (extension, own) = (extension.clone(), source.clone());
            let lang =
                if source.lang.is_empty() { String::new() } else { format!(" · {}", source.lang.to_uppercase()) };
            Item::new(format!("{}{lang}", source.name), "settings", move |window, cx| {
                source_settings(extension.clone(), own.clone(), at, window, cx)
            })
        });
        items.collect()
    });
}

type Settings = Rc<RefCell<Vec<Value>>>;

pub fn source_settings(extension: Installed, source: Source, at: Point<Pixels>, window: &Window, cx: &mut App) {
    let core = Core::get(cx);
    let window = window.window_handle();
    cx.spawn(async move |cx| {
        let found: Result<Vec<Value>> = core.host.source(&extension, &source.id, "preferences", json!({})).await;
        window
            .update(cx, |_, window, cx| match found {
                Ok(settings) if settings.is_empty() => say(format!("{} has no settings.", source.name), cx),
                Ok(settings) => {
                    settings_menu(Rc::new((extension, source)), Rc::new(RefCell::new(settings)), at, window, cx)
                }
                Err(error) => say(error.to_string(), cx),
            })
            .ok();
    })
    .detach();
}

fn words(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn list(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().map(words).collect()
}

fn settings_menu(of: Rc<(Installed, Source)>, settings: Settings, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu(format!("{} settings", of.1.name), at, window, cx, move |_| {
        let all = settings.borrow();
        let items = all.iter().enumerate().filter(|(_, setting)| setting["enabled"] != false).map(|(ix, setting)| {
            let title = words(&setting["title"]);
            let (of, settings) = (of.clone(), settings.clone());
            match setting["type"].as_str() {
                Some("switch") => {
                    let on = setting["value"] == true;
                    Item::toggle(title, on, move |_, cx| set(&of, &settings, ix, json!(!on), cx))
                }
                Some("list") => {
                    let (names, values) = (list(&setting["entries"]), list(&setting["values"]));
                    let now = values.iter().position(|value| setting["value"] == json!(value));
                    let now = now.and_then(|ix| names.get(ix)).cloned().unwrap_or_default();
                    Item::new(format!("{title}: {now}"), "list", move |window, cx| {
                        choices(of.clone(), settings.clone(), ix, false, at, window, cx)
                    })
                }
                Some("multiselect") => {
                    let count = setting["value"].as_array().map_or(0, Vec::len);
                    Item::new(format!("{title}: {count} chosen"), "list-checks", move |window, cx| {
                        choices(of.clone(), settings.clone(), ix, true, at, window, cx)
                    })
                }
                Some("text") => {
                    let now = words(&setting["value"]);
                    let about = words(&setting["summary"]);
                    let label =
                        if now.is_empty() || secret(&title) { title.clone() } else { format!("{title}: {now}") };
                    Item::new(label, "pencil", move |window, cx| {
                        let (of, settings) = (of.clone(), settings.clone());
                        let ask = Ask { text: now.clone(), secret: secret(&title), ..Ask::new("Value") };
                        form(title.clone(), about.clone(), vec![ask], "Save", window, cx, move |texts, _, cx| {
                            set(&of, &settings, ix, json!(texts[0]), cx);
                        });
                    })
                }
                _ => {
                    let about = words(&setting["summary"]);
                    let text = if about.is_empty() { title.clone() } else { format!("{title}. {about}") };
                    Item::new(title, "info", move |_, cx| say(text.clone(), cx))
                }
            }
        });
        items.collect()
    });
}

fn secret(title: &str) -> bool {
    let title = title.to_lowercase();
    ["password", "token", "secret", "api key"].iter().any(|word| title.contains(word))
}

/// The values of a setting that has a few.
fn choices(
    of: Rc<(Installed, Source)>,
    settings: Settings,
    ix: usize,
    several: bool,
    at: Point<Pixels>,
    window: &Window,
    cx: &mut App,
) {
    let title = words(&settings.borrow()[ix]["title"]);
    menu(title, at, window, cx, move |_| {
        let setting = settings.borrow()[ix].clone();
        let (names, values) = (list(&setting["entries"]), list(&setting["values"]));
        let own = if several { list(&setting["value"]) } else { vec![words(&setting["value"])] };
        let items = names.into_iter().zip(values).map(|(name, value)| {
            let on = own.contains(&value);
            let (of, settings, own) = (of.clone(), settings.clone(), own.clone());
            if !several {
                return Item::choice(name, on, move |_, cx| set(&of, &settings, ix, json!(value), cx));
            }
            Item::toggle(name, on, move |_, cx| {
                let mut new = own.clone();
                if on {
                    new.retain(|other| *other != value)
                } else {
                    new.push(value.clone())
                }
                set(&of, &settings, ix, json!(new), cx);
            })
        });
        items.collect()
    });
}

fn set(of: &Rc<(Installed, Source)>, settings: &Settings, ix: usize, value: Value, cx: &mut App) {
    let key = settings.borrow()[ix]["key"].clone();
    let before = std::mem::replace(&mut settings.borrow_mut()[ix]["value"], value.clone());
    let (core, of, settings) = (Core::get(cx), of.clone(), settings.clone());
    cx.spawn(async move |cx| {
        let params = json!({ "key": key, "value": value });
        let saved: Result<Value> = core.host.source(&of.0, &of.1.id, "setPreference", params).await;
        if let Err(error) = saved {
            settings.borrow_mut()[ix]["value"] = before;
            cx.update(|cx| {
                say(error.to_string(), cx);
                cx.refresh_windows();
            });
        }
    })
    .detach();
}

// Filters

/// A source's filters as it describes them, with what was chosen.
#[derive(Clone, Default)]
pub struct Filters(Rc<RefCell<Vec<Value>>>);

type Show = Rc<dyn Fn(&mut App)>;

impl Filters {
    pub fn new(described: Vec<Value>) -> Self {
        Self(Rc::new(RefCell::new(described)))
    }

    pub fn states(&self) -> Value {
        json!(*self.0.borrow())
    }

    /// A filter, or one of a group.
    fn with<T>(&self, path: &[usize], act: impl FnOnce(&mut Value) -> T) -> T {
        let mut all = self.0.borrow_mut();
        let own = &mut all[path[0]];
        act(if let Some(ix) = path.get(1) { &mut own["filters"][*ix] } else { own })
    }

    fn put(&self, path: &[usize], state: Value) {
        self.with(path, |filter| filter["state"] = state);
    }
}

/// What is chosen, in a few words.
fn chosen(filter: &Value) -> String {
    let named = |ix: &Value| words(&filter["values"][ix.as_u64().unwrap_or(0) as usize]);
    match filter["type"].as_str() {
        Some("select") => named(&filter["state"]),
        Some("sort") if filter["state"].is_object() => {
            let way = if filter["state"]["ascending"] == true { "↑" } else { "↓" };
            format!("{} {way}", named(&filter["state"]["index"]))
        }
        Some("text") => words(&filter["state"]),
        Some("group") => {
            let own = filter["filters"].as_array().into_iter().flatten();
            let count = own.filter(|own| is_set(own)).count();
            if count > 0 { format!("{count} chosen") } else { String::new() }
        }
        _ => String::new(),
    }
}

fn is_set(filter: &Value) -> bool {
    let state = &filter["state"];
    *state == true || state.as_i64().unwrap_or(0) > 0 || state.as_str().is_some_and(|text| !text.is_empty())
}

pub fn filters_menu(filters: Filters, show: Show, at: Point<Pixels>, window: &Window, cx: &mut App) {
    menu("Filters", at, window, cx, move |_| {
        let mut items = vec![Item::new("Show what matches", "search", {
            let show = show.clone();
            move |_, cx| show(cx)
        })];
        let count = filters.0.borrow().len();
        items.extend((0..count).filter_map(|ix| line(&filters, &[ix], &show, at)));
        items
    });
}

fn line(filters: &Filters, path: &[usize], show: &Show, at: Point<Pixels>) -> Option<Item> {
    let filter = filters.with(path, |filter| filter.clone());
    let name = words(&filter["name"]);
    let now = chosen(&filter);
    let label = if now.is_empty() { name.clone() } else { format!("{name}: {now}") };
    let (own, path, show) = (filters.clone(), path.to_vec(), show.clone());
    // Choosing one goes back to all of them.
    let back = {
        let (filters, show) = (filters.clone(), show.clone());
        move |window: &mut Window, cx: &mut App| filters_menu(filters.clone(), show.clone(), at, window, cx)
    };
    Some(match filter["type"].as_str()? {
        "checkbox" => {
            let on = filter["state"] == true;
            Item::toggle(name, on, move |_, _| own.put(&path, json!(!on)))
        }
        "tristate" => {
            let state = filter["state"].as_i64().unwrap_or(0);
            let label = if state == 2 { format!("Not {name}") } else { name };
            Item::toggle(label, state > 0, move |_, _| own.put(&path, json!((state + 1) % 3)))
        }
        "select" => Item::new(label, "list", move |window, cx| {
            let (own, path, filter, back) = (own.clone(), path.clone(), filter.clone(), back.clone());
            menu(name.clone(), at, window, cx, move |_| {
                let items = list(&filter["values"]).into_iter().enumerate().map(|(ix, value)| {
                    let (own, path, back) = (own.clone(), path.clone(), back.clone());
                    Item::choice(value, filter["state"] == ix, move |window, cx| {
                        own.put(&path, json!(ix));
                        back(window, cx);
                    })
                });
                items.collect()
            });
        }),
        "sort" => Item::new(label, "arrow-up-down", move |window, cx| {
            let (own, path, filter, back) = (own.clone(), path.clone(), filter.clone(), back.clone());
            menu(name.clone(), at, window, cx, move |_| {
                let items = list(&filter["values"]).into_iter().enumerate().map(|(ix, value)| {
                    let on = filter["state"]["index"] == ix;
                    // The one in use turns around.
                    let ascending = on && filter["state"]["ascending"] != true;
                    let (own, path, back) = (own.clone(), path.clone(), back.clone());
                    Item::choice(value, on, move |window, cx| {
                        own.put(&path, json!({ "index": ix, "ascending": ascending }));
                        back(window, cx);
                    })
                });
                items.collect()
            });
        }),
        "text" => Item::new(label, "pencil", move |window, cx| {
            let (own, path, back) = (own.clone(), path.clone(), back.clone());
            let ask = Ask { text: words(&filter["state"]), ..Ask::new("Text") };
            form(name.clone(), "", vec![ask], "Done", window, cx, move |texts, window, cx| {
                own.put(&path, json!(texts[0]));
                back(window, cx);
            });
        }),
        "group" => {
            let count = filter["filters"].as_array().map_or(0, Vec::len);
            Item::new(label, "list-filter", move |window, cx| {
                let (own, path, show, back) = (own.clone(), path.clone(), show.clone(), back.clone());
                menu(name.clone(), at, window, cx, move |_| {
                    let mut items = vec![Item::new("Done", "arrow-left", back.clone())];
                    items.extend((0..count).filter_map(|ix| line(&own, &[path[0], ix], &show, at)));
                    items
                });
            })
        }
        // Headers and lines only say something to whoever scrolls past them.
        _ => return None,
    })
}

// Checks

/// Passes a site's check, for an error that is about one. `again` is what to do once it is.
pub fn check_button<T: 'static>(
    error: &str,
    cx: &mut Context<T>,
    again: fn(&mut T, &mut Context<T>),
) -> Option<Stateful<Div>> {
    let check = Core::get(cx).host.check_in(error)?;
    let pass = cx.listener(move |_, _, _, cx| {
        let (core, check) = (Core::get(cx), check.clone());
        #[cfg(target_os = "android")]
        {
            let _ = (core, again);
            if let Err(error) = crate::android::pass(&check) {
                say(error.to_string(), cx);
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            say("Pass the check in the window that opens. It closes on its own.", cx);
            cx.spawn(async move |this, cx| {
                let own = (core.clone(), check.clone());
                let passed: Result<Value> = async {
                    let cookies = blocking::unblock(move || crate::browser::pass(&own.0, &own.1)).await?;
                    core.host.call("setCookies", json!({ "url": check.url, "cookies": cookies })).await
                }
                .await;
                this.update(cx, |page, cx| match passed {
                    Ok(_) => again(page, cx),
                    Err(error) => say(error.to_string(), cx),
                })
                .ok();
            })
            .detach();
        }
    });
    Some(button("pass-check", "Pass the check", Some("shield-check"), Tone::Primary, cx).on_click(pass))
}

#[cfg(test)]
mod tests {
    use super::{Filters, chosen};
    use serde_json::json;

    #[test]
    fn filters_keep_what_is_chosen() {
        let filters = Filters::new(vec![
            json!({ "name": "Status", "type": "select", "values": ["Any", "Ongoing"], "state": 0 }),
            json!({ "name": "Genres", "type": "group", "filters": [
                { "name": "Action", "type": "tristate", "state": 0 }, { "name": "Drama", "type": "checkbox", "state": false }
            ]}),
            json!({ "name": "Order", "type": "sort", "values": ["Name", "Date"], "state": null }),
        ]);
        filters.put(&[0], json!(1));
        filters.put(&[1, 0], json!(2));
        filters.put(&[2], json!({ "index": 1, "ascending": false }));
        let states = filters.states();
        assert_eq!(states[1]["filters"][0]["state"], 2);
        let said: Vec<_> = states.as_array().unwrap().iter().map(chosen).collect();
        assert_eq!(said, ["Ongoing", "1 chosen", "Date ↓"]);
    }
}
