use crate::core::Core;
use crate::library::model::Work;
use crate::lists::anilist::{self, Linked};
use crate::lists::anilist_sync;
use crate::lists::trackers::Status;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const LASTS: i64 = 7 * 86_400;
const ROUNDS: usize = 12;
const MOST: usize = 80;
const AT_ONCE: usize = 50;

pub const PREQUEL: &str = "PREQUEL";
pub const SEQUEL: &str = "SEQUEL";
pub const PARENT: &str = "PARENT";
pub const SIDE: &str = "SIDE_STORY";
pub const SUMMARY: &str = "SUMMARY";
pub const FOLLOWED: [&str; 5] = [PREQUEL, SEQUEL, PARENT, SIDE, SUMMARY];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Place {
    Story(usize),
    Side,
    Recap,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Step {
    pub work: Work,
    pub place: Place,
}

pub fn of(core: &Core, id: i64) -> Result<Vec<Step>> {
    let key = key_of(Some(id));
    let known = core.store.cached::<Vec<Step>>(&key);
    if let Some((steps, _)) = known.as_ref().filter(|(_, age)| *age < LASTS) {
        return Ok(steps.clone());
    }
    match gather(core, id) {
        Ok(found) => {
            let steps = arrange(id, found);
            core.store.cache(&key, &steps)?;
            for step in steps.iter().filter(|step| matches!(step.place, Place::Story(_))) {
                core.store.cache(&key_of(step.work.anilist), &steps)?;
            }
            Ok(steps)
        }
        Err(error) => known.map(|(steps, _)| steps).ok_or(error),
    }
}

fn key_of(id: Option<i64>) -> String {
    format!("order:{}", id.unwrap_or_default())
}

fn gather(core: &Core, id: i64) -> Result<HashMap<i64, Linked>> {
    let mut found: HashMap<i64, Linked> = HashMap::new();
    let (mut asked, mut next) = (HashSet::new(), vec![id]);
    for _ in 0..ROUNDS {
        if next.is_empty() || found.len() >= MOST {
            break;
        }
        asked.extend(next.iter().copied());
        found.extend(anilist::linked(core, &next)?.into_iter().map(|linked| (linked.id, linked)));
        let around = found.values().flat_map(|linked| &linked.relations);
        let around = around.filter(|(relation, id)| FOLLOWED.contains(&relation.as_str()) && !asked.contains(id));
        next = around.map(|(_, id)| *id).collect();
        next.sort_unstable();
        next.dedup();
        next.truncate(AT_ONCE);
    }
    Ok(found)
}

fn arrange(start: i64, mut found: HashMap<i64, Linked>) -> Vec<Step> {
    if !found.contains_key(&start) {
        return Vec::new();
    }
    let around = |id: i64, relations: &[&str]| -> Vec<i64> {
        let to = found[&id]
            .relations
            .iter()
            .filter(|(relation, to)| relations.contains(&relation.as_str()) && found.contains_key(to));
        to.map(|(_, to)| *to).collect()
    };
    let (mut root, mut seen) = (start, HashSet::from([start]));
    while let Some(parent) = around(root, &[PARENT]).into_iter().find(|parent| seen.insert(*parent)) {
        root = parent;
    }
    let (mut story, mut at) = (vec![root], 0);
    while at < story.len() {
        for id in around(story[at], &[PREQUEL, SEQUEL]) {
            if !story.contains(&id) {
                story.push(id);
            }
        }
        at += 1;
    }
    let when = |id: &i64| (found[id].date, *id);
    story.sort_by_key(when);
    let mut ordered: Vec<i64> = Vec::new();
    while !story.is_empty() {
        let ready = |id: &i64| around(*id, &[PREQUEL]).iter().all(|before| !story.contains(before));
        let next = story.iter().position(ready).unwrap_or(0);
        ordered.push(story.remove(next));
    }
    let recaps: HashSet<i64> = found.keys().flat_map(|id| around(*id, &[SUMMARY])).collect();
    let mut sides: Vec<i64> = found.keys().copied().filter(|id| !ordered.contains(id)).collect();
    sides.sort_by_key(when);
    let mut after: Vec<Vec<i64>> = vec![Vec::new(); ordered.len() + 1];
    for id in sides {
        let place = ordered.iter().rposition(|other| found[other].date <= found[&id].date).map_or(0, |ix| ix + 1);
        after[place].push(id);
    }
    let mut steps = Vec::new();
    for (ix, sides) in after.into_iter().enumerate() {
        if let Some(id) = ix.checked_sub(1).map(|ix| ordered[ix]) {
            steps.push((id, Place::Story(ix)));
        }
        steps.extend(sides.into_iter().map(|id| (id, if recaps.contains(&id) { Place::Recap } else { Place::Side })));
    }
    steps.into_iter().filter_map(|(id, place)| Some(Step { work: found.remove(&id)?.work, place })).collect()
}

pub fn is_seen(core: &Core, work: &Work) -> bool {
    if anilist_sync::shelved(core, work).is_ok_and(|status| status == Some(Status::Completed)) {
        return true;
    }
    let entries = core.store.entries(&work.key).unwrap_or_default();
    let progress = core.store.progress(&work.key).unwrap_or_default();
    !entries.is_empty() && entries.iter().all(|entry| progress.get(&entry.key()).is_some_and(|p| p.done))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_series_is_put_in_the_order_of_its_story() {
        let of = |id: i64, date: i64, relations: &[(&str, i64)]| {
            let relations = relations.iter().map(|(relation, to)| ((*relation).to_owned(), *to)).collect();
            (id, Linked { id, date, relations, work: Work::unknown(format!("al:{id}"), id) })
        };
        let found = || {
            HashMap::from([
                of(1, 20060101, &[(PREQUEL, 2), (SEQUEL, 3), (SIDE, 4), (SUMMARY, 5), ("ALTERNATIVE", 9)]),
                of(2, 20110101, &[(SEQUEL, 1)]),
                of(3, 20140101, &[(PREQUEL, 1)]),
                of(4, 20070101, &[(PARENT, 1)]),
                of(5, 20150101, &[(PARENT, 1)]),
            ])
        };
        let order = |start| {
            let steps = arrange(start, found());
            steps.into_iter().map(|step| (step.work.anilist.unwrap(), step.place)).collect::<Vec<_>>()
        };
        let whole =
            [(2, Place::Story(1)), (1, Place::Story(2)), (4, Place::Side), (3, Place::Story(3)), (5, Place::Recap)];
        assert_eq!(order(1), whole);
        assert_eq!(order(4), whole);
        assert!(order(7).is_empty());
    }
}
