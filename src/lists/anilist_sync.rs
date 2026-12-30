use crate::core::Core;
use crate::library::model::{Entry, Kind, Progress, Work};
use crate::library::store::now;
use crate::lists::anilist::{self, SPARE};
use crate::lists::trackers::{self, ANILIST, Mark, Service, Status, Track, moved};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const SEEN: &str = "anilist.seen";
pub const AT: &str = "anilist.at";
pub const ERROR: &str = "anilist.error";
pub const LIBRARY: &str = "anilist.library";
pub const REMOVE: &str = "anilist.remove";
const WHOLE: &str = "anilist.whole";
const HERE: &str = "anilist.here";
const BACK: &str = "anilist.back";
const LOG: &str = "anilist.log";
const LOGGED: usize = 60;

const DAY: i64 = 86_400;
const EVERY: Duration = Duration::from_secs(30 * 60);
const PAUSE: Duration = Duration::from_secs(15);
const SHORT_PAUSE: Duration = Duration::from_secs(2);
const AT_ONCE: usize = 8;
const SEARCHES: usize = 6;

static ASKED: (Mutex<Option<Duration>>, Condvar) = (Mutex::new(None), Condvar::new());

pub fn went_back(core: &Core, work: &Work) {
    if core.flag("incognito") || trackers::account(core, Service::AniList).is_none() {
        return;
    }
    let mut keys = keys(core, BACK).unwrap_or_default();
    keys.insert(work.key.clone());
    let kept = core.store.heard(&work.key, Service::AniList, u32::MAX).and_then(|()| keep_keys(core, BACK, &keys));
    if let Err(error) = kept {
        log::error!("keeping what AniList has to hear: {error}");
    }
    soon();
}

fn keys(core: &Core, setting: &str) -> Option<HashSet<String>> {
    serde_json::from_str(&core.store.setting(setting)?).ok()
}

fn keep_keys(core: &Core, setting: &str, keys: &HashSet<String>) -> Result<()> {
    core.store.set_setting(setting, &serde_json::to_string(keys)?)
}

pub fn soon() {
    ask_after(PAUSE);
}

pub fn shortly() {
    ask_after(SHORT_PAUSE);
}

fn ask_after(pause: Duration) {
    *ASKED.0.lock().unwrap() = Some(pause);
    ASKED.1.notify_one();
}

pub fn start(core: Core) {
    std::thread::spawn(move || {
        loop {
            if let Err(error) = sync(&core) {
                log::warn!("syncing with AniList: {error:#}");
            }
            let (asked, bell) = &ASKED;
            let mut asked = bell.wait_timeout_while(asked.lock().unwrap(), EVERY, |asked| asked.is_none()).unwrap().0;
            while let Some(pause) = asked.take() {
                asked = bell.wait_timeout_while(asked, pause, |asked| asked.is_none()).unwrap().0;
            }
        }
    });
}

pub fn forget(core: &Core) -> Result<()> {
    core.store.forget_marks(Service::AniList)?;
    for key in [SEEN, AT, ERROR, WHOLE, HERE, BACK, LOG] {
        core.store.set_setting(key, "")?;
    }
    Ok(())
}

pub fn keeps_library(core: &Core) -> bool {
    core.store.setting(LIBRARY).as_deref() != Some("0")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub at: i64,
    pub there: bool,
    pub title: String,
    pub what: String,
}

pub fn events(core: &Core) -> Vec<Event> {
    core.store.setting(LOG).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn log(core: &Core, mut new: Vec<Event>) -> Result<()> {
    if new.is_empty() {
        return Ok(());
    }
    let mut all = events(core);
    all.append(&mut new);
    all.drain(..all.len().saturating_sub(LOGGED));
    core.store.set_setting(LOG, &serde_json::to_string(&all)?)
}

fn event(there: bool, work: &Work, what: impl Into<String>) -> Event {
    Event { at: now(), there, title: work.title.clone(), what: what.into() }
}

static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn is_running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

pub fn sync_all(core: &Core) -> Result<()> {
    core.store.set_setting(WHOLE, "")?;
    sync(core)
}

pub fn sync(core: &Core) -> Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _held = ONE_AT_A_TIME.lock().unwrap();
    let Some(account) = trackers::account(core, Service::AniList) else { return Ok(()) };
    RUNNING.store(true, Ordering::Relaxed);
    core.queue.changed();
    let done = account.user.parse().map_err(Into::into).and_then(|user| exchange(core, user));
    RUNNING.store(false, Ordering::Relaxed);
    core.store.set_setting(ERROR, &done.as_ref().err().map(ToString::to_string).unwrap_or_default())?;
    if done.is_ok() {
        core.store.set_setting(AT, &now().to_string())?;
    }
    core.queue.changed();
    done
}

fn exchange(core: &Core, user: i64) -> Result<()> {
    let number = |key: &str| core.store.setting(key).and_then(|at| at.parse().ok()).unwrap_or(0);
    let seen: i64 = number(SEEN);
    let first = seen == 0;
    let mut whole = first || now() - number(WHOLE) > DAY;
    let recent = if whole { None } else { changed_since(core, user, seen)? };
    whole |= recent.is_none();
    let rows = recent.map_or_else(|| everything(core, user), Ok)?;
    let newest = rows.iter().map(|row| row.at).max().unwrap_or(0).max(seen).max(1);
    if whole && !first {
        let gone = take_away(core, &rows)?;
        log(core, gone)?;
    }
    let (came, news) = take(core, &rows, first)?;
    if first {
        if came > 0 {
            core.queue.say(format!("{came} titles from AniList are in your library."));
        }
        let what = format!("{came} came into your library");
        log(core, vec![Event { at: now(), there: false, title: "Your list".into(), what }])?;
    } else {
        log(core, news)?;
    }
    let before = keys(core, HERE);
    take_off(core, before.as_ref())?;
    for some in changes(core, first, before.as_ref())?.chunks(AT_ONCE) {
        let body = json!({ "query": telling(some) });
        let answer = trackers::ask_anilist(core, some.len() as u32, SPARE, &body)?;
        told(core, some, &answer["data"])?;
        if !first {
            announce(core, some, &answer["data"]);
        }
    }
    let here = core.store.saved_keys()?.into_iter().collect();
    keep_keys(core, HERE, &here)?;
    if whole {
        core.store.set_setting(WHOLE, &now().to_string())?;
    }
    core.store.set_setting(SEEN, &newest.to_string())
}

struct Row {
    work: Work,
    mark: Mark,
    at: i64,
}

const ROW: &str = "status progress score(format: POINT_10_DECIMAL) updatedAt media { ...card }";

fn row(value: &Value) -> Option<Row> {
    let media = &value["media"];
    let work = anilist::works(&json!([media])).pop()?;
    let number = |value: &Value| value.as_u64().unwrap_or(0) as u32;
    let mark = Mark {
        status: Status::of(ANILIST, value["status"].as_str()?),
        progress: number(&value["progress"]),
        score: value["score"].as_f64().unwrap_or(0.) as f32,
        total: number(&media[if work.kind == Kind::Anime { "episodes" } else { "chapters" }]),
    };
    Some(Row { work, mark, at: value["updatedAt"].as_i64().unwrap_or(0) })
}

fn changed_since(core: &Core, user: i64, seen: i64) -> Result<Option<Vec<Row>>> {
    let query = format!(
        "query ($user: Int) {{ Page(perPage: 50) {{ mediaList(userId: $user, sort: UPDATED_TIME_DESC) {{ {ROW} }} }} }}"
    );
    let body = json!({ "query": anilist::with_card(&query), "variables": { "user": user } });
    let answer = trackers::ask_anilist(core, 1, SPARE, &body)?;
    let Some(rows) = answer["data"]["Page"]["mediaList"].as_array() else { bail!("AniList did not give your list.") };
    let new: Vec<Row> = rows.iter().filter_map(row).filter(|row| row.at >= seen).collect();
    Ok((new.len() < 50).then_some(new))
}

fn everything(core: &Core, user: i64) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    for kind in ["ANIME", "MANGA"] {
        for chunk in 1.. {
            let query = format!(
                "query ($user: Int, $chunk: Int) {{
                    MediaListCollection(userId: $user, type: {kind}, chunk: $chunk, perChunk: 500) {{
                        hasNextChunk lists {{ entries {{ {ROW} }} }} }} }}"
            );
            let body = json!({ "query": anilist::with_card(&query), "variables": { "user": user, "chunk": chunk } });
            let answer = trackers::ask_anilist(core, 1, SPARE, &body)?;
            let found = &answer["data"]["MediaListCollection"];
            let Some(lists) = found["lists"].as_array() else { bail!("AniList did not give your list.") };
            rows.extend(lists.iter().flat_map(|list| list["entries"].as_array().into_iter().flatten()).filter_map(row));
            if found["hasNextChunk"] != true {
                break;
            }
        }
    }
    let mut seen = HashSet::new();
    rows.retain(|row| seen.insert(row.work.anilist));
    rows.sort_by_key(|row| row.at);
    Ok(rows)
}

fn take_away(core: &Core, rows: &[Row]) -> Result<Vec<Event>> {
    let store = &core.store;
    let there: HashSet<String> = rows.iter().filter_map(|row| Some(row.work.anilist?.to_string())).collect();
    let known = store.marked(Service::AniList)?;
    let count = known.len();
    let gone: Vec<_> = known.into_iter().filter(|(_, track)| !there.contains(&track.id)).collect();
    if gone.len() > 10 && gone.len() * 2 > count {
        bail!(
            "AniList says {} of your {count} titles are gone, so nothing was changed here. If that is right, disconnect it and connect it again.",
            gone.len()
        );
    }
    let mut events = Vec::new();
    for (work, track) in gone {
        store.save_track(&work, &Track { mark: None, ..track })?;
        if keeps_library(core) && store.in_library(&work.key)? {
            store.set_in_library(&work, false)?;
            events.push(event(false, &work, "left your library, as it left your list"));
        }
    }
    Ok(events)
}

fn take_off(core: &Core, before: Option<&HashSet<String>>) -> Result<()> {
    let store = &core.store;
    if !keeps_library(core) || !core.flag(REMOVE) {
        return Ok(());
    }
    let mut events = Vec::new();
    for (work, track) in store.marked(Service::AniList)? {
        let left = before.is_some_and(|before| before.contains(&work.key)) && !store.in_library(&work.key)?;
        let other = store.work_tracked(Service::AniList, &track.id)?;
        if !left || other.is_some_and(|other| store.in_library(&other.key).unwrap_or(true)) {
            continue;
        }
        if let Some(entry) = read(core, &track.id)?.1.entry {
            remove(core, entry)?;
        }
        store.save_track(&work, &Track { mark: None, ..track })?;
        events.push(event(true, &work, "taken off your list"));
    }
    log(core, events)
}

fn take(core: &Core, rows: &[Row], first: bool) -> Result<(usize, Vec<Event>)> {
    let store = &core.store;
    let whole = keeps_library(core);
    let (mut came, mut events) = (0, Vec::new());
    for Row { work, mark, .. } in rows {
        let id = work.anilist.unwrap_or_default().to_string();
        let here =
            store.work_tracked(Service::AniList, &id)?.map_or_else(|| store.work(&work.key), |work| Ok(Some(work)));
        let work = here?.unwrap_or_else(|| work.clone());
        let known = store.tracks(&work.key)?.into_iter().find(|track| track.service == Service::AniList);
        if known.as_ref().is_some_and(|track| track.off) {
            continue;
        }
        let before = known.and_then(|track| track.mark);
        if !first && before.as_ref() == Some(mark) {
            continue;
        }
        let title = work.title.clone();
        store
            .save_track(&work, &Track { service: Service::AniList, id, title, mark: Some(mark.clone()), off: false })?;
        if !whole {
            continue;
        }
        let mut here = store.in_library(&work.key)?;
        if !here && mark.status != Status::Dropped {
            store.set_in_library(&work, true)?;
            (here, came) = (true, came + 1);
            events.push(event(false, &work, "came into your library"));
        }
        let moved = before.as_ref().map(|before| before.status) != Some(mark.status);
        if here && moved {
            shelve(core, &work, mark.status)?;
        }
        let progress = store.progress(&work.key)?;
        let highest = highest(&progress);
        let missing = catch_up(core, &work, &progress, mark.progress)?;
        if before.as_ref().is_some_and(|before| before.progress > mark.progress && before.progress == highest) {
            let after: Vec<Entry> =
                done(&progress).filter(|number| *number > mark.progress.into()).map(Entry::numbered).collect();
            store.set_done(&work, &after.iter().collect::<Vec<_>>(), false)?;
        }
        if before.is_some() && here {
            let what = [
                moved.then(|| format!("now {}", mark.status.name(work.kind))),
                (missing || mark.progress < highest).then(|| at(&work, mark.progress)),
            ];
            let what: Vec<String> = what.into_iter().flatten().collect();
            if !what.is_empty() {
                events.push(event(false, &work, what.join(", ")));
            }
        }
    }
    Ok((came, events))
}

fn at(work: &Work, number: u32) -> String {
    format!("{} {number}", work.kind.unit().to_lowercase())
}

fn catch_up(core: &Core, work: &Work, progress: &HashMap<String, Progress>, number: u32) -> Result<bool> {
    let missing: Vec<Entry> = (1..=number)
        .map(|number| Entry::numbered(number.into()))
        .filter(|entry| !progress.get(&entry.key()).is_some_and(|progress| progress.done))
        .collect();
    if !missing.is_empty() {
        core.store.set_done(work, &missing.iter().collect::<Vec<_>>(), true)?;
    }
    Ok(!missing.is_empty())
}

pub fn shelve(core: &Core, work: &Work, status: Status) -> Result<()> {
    let names = Status::ALL.map(|status| status.name(work.kind));
    let of = core.store.categories_of(&work.key)?;
    for (id, name) in core.store.categories()? {
        if name != status.name(work.kind) && names.contains(&name.as_str()) && of.contains(&id) {
            core.store.set_category(&work.key, id, false)?;
        }
    }
    if status != Status::Current {
        let list = core.store.add_category(status.name(work.kind))?;
        core.store.set_category(&work.key, list, true)?;
    }
    Ok(())
}

pub fn shelved(core: &Core, work: &Work) -> Result<Option<Status>> {
    let of = core.store.categories_of(&work.key)?;
    let names: Vec<String> =
        core.store.categories()?.into_iter().filter(|(id, _)| of.contains(id)).map(|(_, name)| name).collect();
    let mut on = Status::ALL.into_iter().filter(|status| names.iter().any(|name| name == status.name(work.kind)));
    Ok(match (on.next(), on.next()) {
        (None, _) => Some(Status::Current),
        (Some(status), None) => Some(status),
        _ => None,
    })
}

struct Change {
    work: Work,
    track: Track,
    new: Mark,
    waiting: u32,
}

fn changes(core: &Core, first: bool, before: Option<&HashSet<String>>) -> Result<Vec<Change>> {
    let store = &core.store;
    let back = keys(core, BACK).unwrap_or_default();
    let waiting = store.awaiting()?.into_iter().filter(|(_, service, _)| *service == Service::AniList);
    let mut works: Vec<(Work, u32)> = waiting.map(|(work, _, number)| (work, number)).collect();
    for key in back.iter().filter(|key| !works.iter().any(|(work, _)| work.key == **key)).collect::<Vec<_>>() {
        works.extend(store.work(key)?.map(|work| (work, 0)));
    }
    let whole = keeps_library(core);
    if whole {
        let told: Vec<String> = works.iter().map(|(work, _)| work.key.clone()).collect();
        let mut searches = SEARCHES;
        for work in store.library()?.into_iter().map(|saved| saved.work).filter(|work| !told.contains(&work.key)) {
            let known = work.anilist.is_some()
                || store
                    .tracks(&work.key)?
                    .iter()
                    .any(|track| track.service == Service::AniList && !track.id.is_empty());
            if !known {
                if searches == 0 || trackers::missed(core, Service::AniList, &work) {
                    continue;
                }
                searches -= 1;
            }
            works.push((work, 0));
        }
    }
    let mut out = Vec::new();
    for (work, waiting) in works {
        let track = trackers::track(core, Service::AniList, &work)?.filter(|track| !track.off);
        let Some(track) = track else {
            store.heard(&work.key, Service::AniList, waiting)?;
            continue;
        };
        let known = track.mark.is_some();
        let highest = highest(&store.progress(&work.key)?);
        let again = back.contains(&work.key);
        let reached = if again || whole && (first || !known) { waiting.max(highest) } else { waiting };
        let fresh = || Mark { status: Status::Planned, total: total(&work), ..Mark::default() };
        let old = track.mark.clone().unwrap_or_else(fresh);
        let mut new = moved(old.clone(), reached);
        if known && again && highest < old.progress {
            new.progress = highest;
            if new.status == Status::Completed {
                new.status = Status::Current;
            }
        } else if whole && (!first || !known) && new.progress == old.progress && store.in_library(&work.key)? {
            if known && before.is_some_and(|before| !before.contains(&work.key)) {
                shelve(core, &work, old.status)?;
            } else if let Some(status) = shelved(core, &work)?.filter(|status| *status != old.status) {
                let meant = match status {
                    Status::Current => known && matches!(old.status, Status::Paused | Status::Dropped),
                    _ => !known || before.is_some(),
                };
                if meant {
                    new.status = status;
                    if status == Status::Completed {
                        new.progress = new.progress.max(new.total);
                    }
                }
            }
        }
        if known && new == old {
            store.heard(&work.key, Service::AniList, waiting)?;
        } else {
            out.push(Change { work, track, new, waiting });
        }
    }
    let settled: Vec<&String> = back.iter().filter(|key| !out.iter().any(|change| change.work.key == **key)).collect();
    if !settled.is_empty() {
        let mut left = keys(core, BACK).unwrap_or_default();
        left.retain(|key| !settled.contains(&key));
        keep_keys(core, BACK, &left)?;
    }
    Ok(out)
}

pub fn highest(progress: &HashMap<String, Progress>) -> u32 {
    done(progress).fold(0., f64::max) as u32
}

fn done(progress: &HashMap<String, Progress>) -> impl Iterator<Item = f64> {
    let done = progress.values().filter(|progress| progress.done);
    done.filter_map(|progress| progress.entry.strip_prefix('n')?.parse().ok())
}

pub fn total(work: &Work) -> u32 {
    let count =
        |fact: &String| fact.strip_suffix(" episodes").or_else(|| fact.strip_suffix(" chapters"))?.parse::<u32>().ok();
    work.facts.iter().find_map(count).unwrap_or(0)
}

fn telling(changes: &[Change]) -> String {
    let saves = changes.iter().enumerate().map(|(ix, Change { track, new, .. })| {
        let same = track.mark.as_ref().is_some_and(|old| old.status == new.status);
        let status = if same { String::new() } else { format!(", status: {}", new.status.word(ANILIST)) };
        let id: i64 = track.id.parse().unwrap_or(0);
        format!("m{ix}: SaveMediaListEntry(mediaId: {id}, progress: {}{status}) {{ id }}", new.progress)
    });
    format!("mutation {{ {} }}", saves.collect::<Vec<_>>().join(" "))
}

fn told(core: &Core, changes: &[Change], answer: &Value) -> Result<()> {
    let mut events = Vec::new();
    for (ix, Change { work, track, new, waiting }) in changes.iter().enumerate() {
        let off = answer[format!("m{ix}")].is_null();
        if off {
            log::warn!("AniList did not take {}", work.title);
        }
        core.store.save_track(work, &Track { mark: Some(new.clone()), off, ..track.clone() })?;
        core.store.heard(&work.key, Service::AniList, *waiting)?;
        let old = track.mark.as_ref();
        let moved = old.map(|old| old.status) != Some(new.status);
        if moved && !off && keeps_library(core) && core.store.in_library(&work.key)? {
            shelve(core, work, new.status)?;
            catch_up(core, work, &core.store.progress(&work.key)?, new.progress)?;
        }
        let what = [
            off.then(|| "not taken by AniList".to_owned()),
            (!off && moved).then(|| format!("now {}", new.status.name(work.kind))),
            (!off && old.map_or(0, |old| old.progress) != new.progress).then(|| at(work, new.progress)),
        ];
        events.push(event(true, work, what.into_iter().flatten().collect::<Vec<_>>().join(", ")));
    }
    log(core, events)
}

fn announce(core: &Core, changes: &[Change], answer: &Value) {
    let taken = |ix: usize| !answer[format!("m{ix}")].is_null();
    let new = changes.iter().enumerate().filter(|(ix, change)| change.track.mark.is_none() && taken(*ix));
    match new.map(|(_, change)| change).collect::<Vec<_>>()[..] {
        [] => {}
        [Change { work, new, .. }] => {
            let list = new.status.name(work.kind);
            core.queue.say(format!("{} is on your AniList list as {list}.", work.title));
        }
        ref more => core.queue.say(format!("{} titles are now on your AniList list.", more.len())),
    }
}

pub type Date = [u32; 3];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rest {
    pub entry: Option<i64>,
    pub started: Date,
    pub finished: Date,
    pub volumes: u32,
    pub repeat: u32,
    pub notes: String,
    pub private: bool,
}

pub fn read(core: &Core, id: &str) -> Result<(Option<Mark>, Rest)> {
    let query = "query ($id: Int) { Media(id: $id) { episodes chapters mediaListEntry { id status progress
        score(format: POINT_10_DECIMAL) progressVolumes repeat notes private
        startedAt { year month day } completedAt { year month day } } } }";
    let body = json!({ "query": query, "variables": { "id": id.parse::<i64>()? } });
    let answer = trackers::ask_anilist(core, 1, 1, &body)?;
    Ok(entry_of(&answer["data"]["Media"]))
}

fn entry_of(media: &Value) -> (Option<Mark>, Rest) {
    let entry = &media["mediaListEntry"];
    if entry.is_null() {
        return (None, Rest::default());
    }
    let number = |value: &Value| value.as_u64().unwrap_or(0) as u32;
    let date = |value: &Value| ["year", "month", "day"].map(|part| number(&value[part]));
    let mark = Mark {
        status: Status::of(ANILIST, entry["status"].as_str().unwrap_or_default()),
        progress: number(&entry["progress"]),
        score: entry["score"].as_f64().unwrap_or(0.) as f32,
        total: number(&media["episodes"]).max(number(&media["chapters"])),
    };
    let rest = Rest {
        entry: entry["id"].as_i64(),
        started: date(&entry["startedAt"]),
        finished: date(&entry["completedAt"]),
        volumes: number(&entry["progressVolumes"]),
        repeat: number(&entry["repeat"]),
        notes: entry["notes"].as_str().unwrap_or_default().into(),
        private: entry["private"] == true,
    };
    (Some(mark), rest)
}

pub fn write(core: &Core, id: &str, before: Option<&Mark>, mark: &Mark, rest: &Rest) -> Result<()> {
    let body = entry_to(id.parse()?, before, mark, rest);
    let answer = trackers::ask_anilist(core, 1, 1, &body)?;
    if answer["data"]["SaveMediaListEntry"].is_null() {
        bail!("AniList did not take it: {}", answer["errors"][0]["message"].as_str().unwrap_or("no reason given"));
    }
    Ok(())
}

fn entry_to(id: i64, before: Option<&Mark>, mark: &Mark, rest: &Rest) -> Value {
    let part = |number: u32| if number == 0 { Value::Null } else { number.into() };
    let date = |[year, month, day]: Date| json!({ "year": part(year), "month": part(month), "day": part(day) });
    let mut variables = json!({
        "id": id, "progress": mark.progress, "score": (mark.score.clamp(0., 10.) * 10.).round() as i64,
        "volumes": rest.volumes, "repeat": rest.repeat, "notes": rest.notes, "private": rest.private,
        "started": date(rest.started), "finished": date(rest.finished),
    });
    if before.is_none_or(|before| before.status != mark.status) {
        variables["status"] = mark.status.word(ANILIST).into();
    }
    let query = "mutation ($id: Int, $status: MediaListStatus, $progress: Int, $score: Int, $volumes: Int,
        $repeat: Int, $notes: String, $private: Boolean, $started: FuzzyDateInput, $finished: FuzzyDateInput) {
        SaveMediaListEntry(mediaId: $id, status: $status, progress: $progress, scoreRaw: $score,
            progressVolumes: $volumes, repeat: $repeat, notes: $notes, private: $private,
            startedAt: $started, completedAt: $finished) { id } }";
    json!({ "query": query, "variables": variables })
}

pub fn remove(core: &Core, entry: i64) -> Result<()> {
    let query = "mutation ($id: Int) { DeleteMediaListEntry(id: $id) { deleted } }";
    let answer = trackers::ask_anilist(core, 1, 1, &json!({ "query": query, "variables": { "id": entry } }))?;
    if answer["data"]["DeleteMediaListEntry"]["deleted"] != true {
        bail!("AniList did not take it off your list.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::model::Progress;

    fn entry(id: i64, status: &str, progress: u32, at: i64) -> Row {
        row(&json!({
            "status": status, "progress": progress, "score": 8.5, "updatedAt": at,
            "media": { "id": id, "type": "MANGA", "title": { "romaji": format!("Title {id}") }, "chapters": 20 },
        }))
        .unwrap()
    }

    #[test]
    fn an_entry_goes_back_as_it_came() {
        let media = json!({ "episodes": 12, "mediaListEntry": {
            "id": 5, "status": "REPEATING", "progress": 3, "score": 8.5, "progressVolumes": null, "repeat": 1,
            "notes": "Again!", "private": false, "startedAt": { "year": 2024, "month": 5, "day": null },
            "completedAt": { "year": null, "month": null, "day": null } } });
        let (mark, rest) = entry_of(&media);
        let mark = mark.unwrap();
        assert_eq!((mark.total, rest.started, rest.finished), (12, [2024, 5, 0], [0; 3]));

        let same = entry_to(7, Some(&mark), &mark, &rest);
        assert!(same["variables"].get("status").is_none(), "it stays a rewatch");
        assert_eq!(same["variables"]["score"], 85);
        assert_eq!(same["variables"]["started"], json!({ "year": 2024, "month": 5, "day": null }));
        let done = entry_to(7, Some(&mark), &Mark { status: Status::Completed, ..mark.clone() }, &rest);
        assert_eq!(done["variables"]["status"], "COMPLETED");
        assert_eq!(entry_of(&json!({ "mediaListEntry": null })), (None, Rest::default()));
    }

    #[test]
    fn a_title_from_a_source_is_the_one_there() {
        let dir = std::env::temp_dir().join(format!("komado-anilist-src-{}", std::process::id()));
        let core = Core::open(dir.clone(), dir.join("cache")).unwrap();
        let own = Work { key: "src:a:b".into(), anilist: None, ..entry(9, "CURRENT", 0, 0).work };
        core.store.set_in_library(&own, true).unwrap();
        let track = Track { service: Service::AniList, id: "9".into(), title: "A".into(), mark: None, off: false };
        core.store.save_track(&own, &track).unwrap();
        assert_eq!(take(&core, &[entry(9, "CURRENT", 2, 10)], false).unwrap().0, 0, "it does not come a second time");
        assert_eq!(core.store.library().unwrap().len(), 1);
        assert!(core.store.progress("src:a:b").unwrap()["n2"].done);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn both_sides_become_alike() {
        let dir = std::env::temp_dir().join(format!("komado-anilist-{}", std::process::id()));
        let core = Core::open(dir.clone(), dir.join("cache")).unwrap();
        let store = &core.store;
        let own = |id: i64| entry(id, "CURRENT", 0, 0).work;
        let read = |work: &Work, number: u32| {
            let progress = Progress { entry: format!("n{number}"), done: true, ..Progress::default() };
            store.set_progress(work, &progress).unwrap();
        };
        store.set_in_library(&own(1), true).unwrap();
        read(&own(1), 7);
        store.set_in_library(&own(4), true).unwrap();

        let rows = [entry(1, "PAUSED", 5, 10), entry(2, "REPEATING", 3, 11), entry(3, "DROPPED", 1, 12)];
        assert_eq!(take(&core, &rows, true).unwrap().0, 1, "what was dropped does not come");
        assert!(store.progress("al:2").unwrap()["n3"].done);
        let paused = store.add_category("Paused").unwrap();
        assert_eq!(store.categories_of("al:1").unwrap(), [paused]);

        let mut found = changes(&core, true, None).unwrap();
        found.sort_by_key(|change| change.track.id.clone());
        assert_eq!(
            telling(&found),
            "mutation { m0: SaveMediaListEntry(mediaId: 1, progress: 7, status: CURRENT) { id } \
             m1: SaveMediaListEntry(mediaId: 4, progress: 0, status: PLANNING) { id } }"
        );
        told(&core, &found, &json!({ "m0": { "id": 1 }, "m1": null })).unwrap();
        assert!(store.categories_of("al:1").unwrap().is_empty(), "it is being read again");
        assert!(changes(&core, false, None).unwrap().is_empty(), "all of it was told, or refused for good");

        for number in 4..=6 {
            store.await_track(&own(2), Service::AniList, number).unwrap();
        }
        let found = changes(&core, false, None).unwrap();
        assert_eq!(telling(&found), "mutation { m0: SaveMediaListEntry(mediaId: 2, progress: 6) { id } }");
        told(&core, &found, &json!({ "m0": { "id": 2 } })).unwrap();

        take(&core, &[entry(1, "COMPLETED", 2, 20)], false).unwrap();
        assert!(changes(&core, false, None).unwrap().is_empty());
        let completed = store.add_category("Completed").unwrap();
        assert_eq!(store.categories_of("al:1").unwrap(), [completed]);

        forget(&core).unwrap();
        assert_eq!(changes(&core, true, None).unwrap().len(), 2, "another account has none of it, and one was refused");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    #[cfg(not(target_os = "android"))]
    fn both_ways() {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let site = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/site/anilist.py");
        let mut site = Command::new("python3").arg(site).stdout(Stdio::piped()).spawn().unwrap();
        let mut port = String::new();
        BufReader::new(site.stdout.take().unwrap()).read_line(&mut port).unwrap();
        let address = format!("http://127.0.0.1:{}/", port.trim());

        let dir = std::env::temp_dir().join(format!("komado-both-ways-{}", std::process::id()));
        let mut core = Core::open(dir.clone(), dir.join("cache")).unwrap();
        core.answered_at(&address);
        let store = &core.store;
        let edit = |change: Value| drop(core.http.post(format!("{address}edit")).send_json(change).unwrap());
        let there = |id: &str| -> Value {
            let mut list = core.http.get(format!("{address}list")).call().unwrap();
            let entry = list.body_mut().read_json::<Value>().unwrap()[id].take();
            json!([entry["status"], entry["progress"]])
        };
        let list = |key: &str| {
            let of = store.categories_of(key).unwrap();
            let all = store.categories().unwrap().into_iter().filter(|(id, _)| of.contains(id));
            all.map(|(_, name)| name).collect::<Vec<_>>()
        };
        let put = |key: &str, name: &str, on: bool| {
            let id = store.add_category(name).unwrap();
            store.set_category(key, id, on).unwrap();
        };
        let work = |id: i64| store.work(&format!("al:{id}")).unwrap().unwrap();
        let mark = |id: i64, number: u32, done: bool| {
            store.set_done(&work(id), &[&Entry::numbered(number.into())], done).unwrap();
            if done {
                store.await_track(&work(id), Service::AniList, number).unwrap();
            } else {
                went_back(&core, &work(id));
            }
        };
        let last = || events(&core).last().map(|event| (event.there, event.what.clone())).unwrap();

        let own = |id: i64, title: &str| Work {
            title: title.into(),
            kind: Kind::Manga,
            ..Work::unknown(format!("al:{id}"), id)
        };
        store.set_in_library(&own(5, "Lighthouse Letters"), true).unwrap();
        put("al:5", "Completed", true);
        store.set_in_library(&own(3, "Rain Over Mizu"), true).unwrap();
        trackers::use_token(&core, Service::AniList, "a token").unwrap();
        sync(&core).unwrap();
        assert_eq!(store.library().unwrap().len(), 5);
        assert_eq!(there("5"), json!(["COMPLETED", 18]));
        assert_eq!((highest(&store.progress("al:3").unwrap()), list("al:3")), (11, vec!["Paused".to_owned()]));

        mark(1, 4, true);
        sync(&core).unwrap();
        assert_eq!((there("1"), last()), (json!(["CURRENT", 4]), (true, "episode 4".into())));
        mark(1, 4, false);
        sync(&core).unwrap();
        assert_eq!(there("1"), json!(["CURRENT", 3]));

        put("al:1", "Paused", true);
        sync(&core).unwrap();
        assert_eq!(there("1"), json!(["PAUSED", 3]));
        put("al:1", "Paused", false);
        sync(&core).unwrap();
        assert_eq!(there("1"), json!(["CURRENT", 3]));
        put("al:2", "Planned", false);
        put("al:2", "Completed", true);
        sync(&core).unwrap();
        assert_eq!(there("2"), json!(["COMPLETED", 24]));
        assert_eq!(highest(&store.progress("al:2").unwrap()), 24);

        edit(json!({ "id": 1, "progress": 9 }));
        sync(&core).unwrap();
        assert_eq!(highest(&store.progress("al:1").unwrap()), 9);
        edit(json!({ "id": 1, "progress": 6, "status": "DROPPED" }));
        sync(&core).unwrap();
        assert_eq!((highest(&store.progress("al:1").unwrap()), list("al:1")), (6, vec!["Dropped".to_owned()]));
        assert_eq!(last(), (false, "now Dropped, episode 6".into()));

        store.set_in_library(&work(6), false).unwrap();
        sync_all(&core).unwrap();
        assert_eq!(there("6"), json!(["COMPLETED", 13]));
        assert!(!store.in_library("al:6").unwrap(), "it does not come back by itself");
        store.set_in_library(&work(6), true).unwrap();
        sync(&core).unwrap();
        assert_eq!(list("al:6"), ["Completed"]);
        store.set_setting(REMOVE, "1").unwrap();
        store.set_in_library(&work(6), false).unwrap();
        sync(&core).unwrap();
        assert_eq!((there("6"), last()), (json!([null, null]), (true, "taken off your list".into())));

        edit(json!({ "id": 3, "status": null }));
        sync_all(&core).unwrap();
        assert!(!store.in_library("al:3").unwrap());
        assert_eq!(highest(&store.progress("al:3").unwrap()), 11);

        let before = events(&core);
        sync_all(&core).unwrap();
        assert_eq!(events(&core), before);

        site.kill().unwrap();
        site.wait().unwrap();
        std::fs::remove_dir_all(dir).ok();
    }
}
