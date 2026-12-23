//! Keeps the library and someone's AniList list alike. What AniList counts is lists asked for and
//! titles saved (see `anilist::ask`), so one question brings everything that changed there since the
//! last time, and only what changed here is told, a pause after it did.

use crate::anilist::{self, SPARE};
use crate::core::Core;
use crate::model::{Entry, Kind, Work};
use crate::store::now;
use crate::trackers::{self, ANILIST, Mark, Service, Status, Track, moved};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Condvar, Mutex},
    time::Duration,
};

/// When the newest change taken from AniList was made there.
const SEEN: &str = "anilist.seen";
pub const AT: &str = "anilist.at";
pub const ERROR: &str = "anilist.error";
/// "0" when only what is finished here is marked there, and the library is left alone.
pub const LIBRARY: &str = "anilist.library";

const EVERY: Duration = Duration::from_secs(30 * 60);
/// Chapters read one after another become one change.
const PAUSE: Duration = Duration::from_secs(15);
/// Someone who adds a title may look there right away.
const SHORT_PAUSE: Duration = Duration::from_secs(2);
/// Titles saved in one question.
const AT_ONCE: usize = 8;
/// Titles from sources looked for there by name, each time.
const SEARCHES: usize = 6;

/// How long to wait before telling, once there is something to tell.
static ASKED: (Mutex<Option<Duration>>, Condvar) = (Mutex::new(None), Condvar::new());

/// Something was finished here.
pub fn soon() {
    ask_after(PAUSE);
}

/// The library changed.
pub fn shortly() {
    ask_after(SHORT_PAUSE);
}

fn ask_after(pause: Duration) {
    *ASKED.0.lock().unwrap() = Some(pause);
    ASKED.1.notify_one();
}

/// Now, some seconds after something changed, and every half an hour.
pub fn start(core: Core) {
    std::thread::spawn(move || {
        loop {
            if let Err(error) = sync(&core) {
                log::warn!("syncing with AniList: {error:#}");
            }
            let (asked, bell) = &ASKED;
            let mut asked = bell.wait_timeout_while(asked.lock().unwrap(), EVERY, |asked| asked.is_none()).unwrap().0;
            // One that is in more of a hurry does not wait for the one before it.
            while let Some(pause) = asked.take() {
                asked = bell.wait_timeout_while(asked, pause, |asked| asked.is_none()).unwrap().0;
            }
        }
    });
}

/// Another account's list has nothing to do with this one's.
pub fn forget(core: &Core) -> Result<()> {
    core.store.forget_marks(Service::AniList)?;
    for key in [SEEN, AT, ERROR] {
        core.store.set_setting(key, "")?;
    }
    Ok(())
}

pub fn keeps_library(core: &Core) -> bool {
    core.store.setting(LIBRARY).as_deref() != Some("0")
}

/// Takes what is new there, then tells what is new here. Blocks.
pub fn sync(core: &Core) -> Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _held = ONE_AT_A_TIME.lock().unwrap();
    let Some(account) = trackers::account(core, Service::AniList) else { return Ok(()) };
    let done = exchange(core, account.user.parse()?);
    core.store.set_setting(ERROR, &done.as_ref().err().map(ToString::to_string).unwrap_or_default())?;
    if done.is_ok() {
        core.store.set_setting(AT, &now().to_string())?;
    }
    core.queue.changed();
    done
}

fn exchange(core: &Core, user: i64) -> Result<()> {
    let seen = core.store.setting(SEEN).and_then(|at| at.parse().ok()).unwrap_or(0);
    let first = seen == 0;
    let recent = if first { None } else { changed_since(core, user, seen)? };
    let rows = recent.map_or_else(|| everything(core, user), Ok)?;
    let newest = rows.iter().map(|row| row.at).max().unwrap_or(seen.max(1));
    let came = take(core, &rows, first)?;
    if first && came > 0 {
        core.queue.say(format!("{came} titles from AniList are in your library."));
    }
    for some in changes(core, first)?.chunks(AT_ONCE) {
        let body = json!({ "query": telling(some) });
        let answer = trackers::ask_anilist(core, some.len() as u32, SPARE, &body)?;
        told(core, some, &answer["data"])?;
        if !first {
            announce(core, some, &answer["data"]);
        }
    }
    // Only now, so that a first time that was cut short starts over.
    core.store.set_setting(SEEN, &newest.to_string())
}

/// A title on someone's list.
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

/// What changed there, or nothing when it is so much that the whole list is cheaper.
fn changed_since(core: &Core, user: i64, seen: i64) -> Result<Option<Vec<Row>>> {
    let query = format!(
        "query ($user: Int) {{ Page(perPage: 50) {{ mediaList(userId: $user, sort: UPDATED_TIME_DESC) {{ {ROW} }} }} }}"
    );
    let body = json!({ "query": anilist::with_card(&query), "variables": { "user": user } });
    let answer = trackers::ask_anilist(core, 1, SPARE, &body)?;
    let Some(rows) = answer["data"]["Page"]["mediaList"].as_array() else { bail!("AniList did not give your list.") };
    // Two changes can share a second.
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
                        hasNextChunk lists {{ isCustomList entries {{ {ROW} }} }} }} }}"
            );
            let body = json!({ "query": anilist::with_card(&query), "variables": { "user": user, "chunk": chunk } });
            let answer = trackers::ask_anilist(core, 1, SPARE, &body)?;
            let found = &answer["data"]["MediaListCollection"];
            let Some(lists) = found["lists"].as_array() else { bail!("AniList did not give your list.") };
            // Custom lists have the same titles again.
            let lists = lists.iter().filter(|list| list["isCustomList"] != true);
            rows.extend(lists.flat_map(|list| list["entries"].as_array().into_iter().flatten()).filter_map(row));
            if found["hasNextChunk"] != true {
                break;
            }
        }
    }
    // The library shows what was added last first.
    rows.sort_by_key(|row| row.at);
    Ok(rows)
}

/// Brings these here, and says how many titles were not in the library before.
fn take(core: &Core, rows: &[Row], first: bool) -> Result<usize> {
    let store = &core.store;
    let whole = keeps_library(core);
    let mut came = 0;
    for Row { work, mark, .. } in rows {
        // The one already here knows its source. One from a source has a key of its own.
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
        }
        if here && before.map(|before| before.status) != Some(mark.status) {
            shelve(core, &work, mark.status)?;
        }
        let progress = store.progress(&work.key)?;
        let missing: Vec<Entry> = (1..=mark.progress)
            .map(|number| Entry::numbered(number.into()))
            .filter(|entry| !progress.get(&entry.key()).is_some_and(|progress| progress.done))
            .collect();
        if !missing.is_empty() {
            store.set_done(&work, &missing.iter().collect::<Vec<_>>(), true)?;
        }
    }
    Ok(came)
}

/// Puts a title in the list named after where someone is with it. What they are at has none.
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

/// Something AniList has to hear.
struct Change {
    work: Work,
    track: Track,
    new: Mark,
    /// The episode or chapter that was waiting to be told.
    waiting: u32,
}

/// What was finished here, and the titles added to the library that are not on the list there.
fn changes(core: &Core, first: bool) -> Result<Vec<Change>> {
    let store = &core.store;
    let waiting = store.awaiting()?.into_iter().filter(|(_, service, _)| *service == Service::AniList);
    let mut works: Vec<(Work, u32)> = waiting.map(|(work, _, number)| (work, number)).collect();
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
        // Nothing by that name there.
        let Some(track) = track else {
            store.heard(&work.key, Service::AniList, waiting)?;
            continue;
        };
        let known = track.mark.is_some();
        let reached =
            if whole && (first || !known) { waiting.max(highest(&store.progress(&work.key)?)) } else { waiting };
        let fresh = || Mark { status: Status::Planned, total: total(&work), ..Mark::default() };
        let old = track.mark.clone().unwrap_or_else(fresh);
        let new = moved(old.clone(), reached);
        if known && new == old {
            store.heard(&work.key, Service::AniList, waiting)?;
        } else {
            out.push(Change { work, track, new, waiting });
        }
    }
    Ok(out)
}

/// The last episode or chapter finished here.
pub fn highest(progress: &HashMap<String, crate::model::Progress>) -> u32 {
    let done = progress.values().filter(|progress| progress.done);
    done.filter_map(|progress| progress.entry.strip_prefix('n')?.parse::<f64>().ok()).fold(0., f64::max) as u32
}

/// "12 episodes" among what is known about a title.
pub fn total(work: &Work) -> u32 {
    let count =
        |fact: &String| fact.strip_suffix(" episodes").or_else(|| fact.strip_suffix(" chapters"))?.parse::<u32>().ok();
    work.facts.iter().find_map(count).unwrap_or(0)
}

fn telling(changes: &[Change]) -> String {
    let saves = changes.iter().enumerate().map(|(ix, Change { track, new, .. })| {
        // Saying it again would end a rewatch, which is only "watching" here.
        let same = track.mark.as_ref().is_some_and(|old| old.status == new.status);
        let status = if same { String::new() } else { format!(", status: {}", new.status.word(ANILIST)) };
        let id: i64 = track.id.parse().unwrap_or(0);
        format!("m{ix}: SaveMediaListEntry(mediaId: {id}, progress: {}{status}) {{ id }}", new.progress)
    });
    format!("mutation {{ {} }}", saves.collect::<Vec<_>>().join(" "))
}

fn told(core: &Core, changes: &[Change], answer: &Value) -> Result<()> {
    for (ix, Change { work, track, new, waiting }) in changes.iter().enumerate() {
        // One AniList does not take, such as a title it removed, will not be taken next time either.
        let off = answer[format!("m{ix}")].is_null();
        if off {
            log::warn!("AniList did not take {}", work.title);
        }
        core.store.save_track(work, &Track { mark: Some(new.clone()), off, ..track.clone() })?;
        core.store.heard(&work.key, Service::AniList, *waiting)?;
        let moved = track.mark.as_ref().map(|old| old.status) != Some(new.status);
        if moved && !off && keeps_library(core) && core.store.in_library(&work.key)? {
            shelve(core, work, new.status)?;
        }
    }
    Ok(())
}

/// Says which titles are on the list there from now on.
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

// One title, edited by hand

/// Year, month and day. What nobody knows of it is 0.
pub type Date = [u32; 3];

/// What AniList keeps about a title besides the mark.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rest {
    /// The number of the entry. None when the title is not on the list.
    pub entry: Option<i64>,
    pub started: Date,
    pub finished: Date,
    pub volumes: u32,
    pub repeat: u32,
    pub notes: String,
    pub private: bool,
}

/// What AniList has about a title now. Blocks.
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

/// Writes all of an entry. `before` is what was there. Blocks.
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
    // Saying it again would end a rewatch, which is only "watching" here.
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

/// Takes a title off the list there. Blocks.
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
    use crate::model::Progress;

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
        assert_eq!(take(&core, &[entry(9, "CURRENT", 2, 10)], false).unwrap(), 0, "it does not come a second time");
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
        // In the library before the account was: one that is there with less, one that is not there.
        store.set_in_library(&own(1), true).unwrap();
        read(&own(1), 7);
        store.set_in_library(&own(4), true).unwrap();

        let rows = [entry(1, "PAUSED", 5, 10), entry(2, "REPEATING", 3, 11), entry(3, "DROPPED", 1, 12)];
        assert_eq!(take(&core, &rows, true).unwrap(), 1, "what was dropped does not come");
        assert!(store.progress("al:2").unwrap()["n3"].done);
        let paused = store.add_category("Paused").unwrap();
        assert_eq!(store.categories_of("al:1").unwrap(), [paused]);

        let mut found = changes(&core, true).unwrap();
        found.sort_by_key(|change| change.track.id.clone());
        assert_eq!(
            telling(&found),
            "mutation { m0: SaveMediaListEntry(mediaId: 1, progress: 7, status: CURRENT) { id } \
             m1: SaveMediaListEntry(mediaId: 4, progress: 0, status: PLANNING) { id } }"
        );
        told(&core, &found, &json!({ "m0": { "id": 1 }, "m1": null })).unwrap();
        assert!(store.categories_of("al:1").unwrap().is_empty(), "it is being read again");
        assert!(changes(&core, false).unwrap().is_empty(), "all of it was told, or refused for good");

        // A rewatch goes on as one, and three chapters are one change.
        for number in 4..=6 {
            store.await_track(&own(2), Service::AniList, number).unwrap();
        }
        let found = changes(&core, false).unwrap();
        assert_eq!(telling(&found), "mutation { m0: SaveMediaListEntry(mediaId: 2, progress: 6) { id } }");
        told(&core, &found, &json!({ "m0": { "id": 2 } })).unwrap();

        // Going back there stays, and another list there is another list here.
        take(&core, &[entry(1, "COMPLETED", 2, 20)], false).unwrap();
        assert!(changes(&core, false).unwrap().is_empty());
        let completed = store.add_category("Completed").unwrap();
        assert_eq!(store.categories_of("al:1").unwrap(), [completed]);

        forget(&core).unwrap();
        assert_eq!(changes(&core, true).unwrap().len(), 2, "another account has none of it, and one was refused");
        std::fs::remove_dir_all(dir).ok();
    }
}
