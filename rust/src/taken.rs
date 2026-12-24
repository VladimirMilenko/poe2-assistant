//! Passives and levels straight from the game's log. The account only shows a character as the game's servers last saved it,
//! often minutes behind; the log names every passive the moment it's taken or refunded. What the account doesn't have yet is
//! kept next to its character (`Ahead`) and put on top of it wherever the character is read.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// A line of the log: the game's own name of a passive ("crossbow16"), taken or refunded.
#[derive(Clone, Debug, PartialEq)]
pub struct Logged {
    pub id: String,
    pub on: bool,
}

/// What the log knows and the account doesn't yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ahead {
    pub take: Vec<i64>,
    pub refund: Vec<i64>,
    pub level: Option<u32>,
}
impl Ahead {
    pub fn is_empty(&self) -> bool {
        *self == Ahead::default()
    }
}

/// What's needed of Path of Building's passive tree.
#[derive(Default)]
pub struct Links {
    ids: HashMap<String, i64>,
    next: HashMap<i64, Vec<i64>>,
    /// where a tree starts, and campaign rewards: these hang on nothing
    free: HashSet<i64>,
}
impl Links {
    fn read(tree: &Value) -> Links {
        let mut l = Links::default();
        for (k, n) in tree["nodes"].as_object().into_iter().flatten() {
            let Ok(k) = k.parse::<i64>() else { continue };
            if let Some(id) = n["stringId"].as_str() {
                l.ids.insert(id.into(), k);
            }
            if n["classesStart"].is_array() || n["isAscendancyStart"] == true || n["isQuestReward"] == true {
                l.free.insert(k);
            }
            for to in n["connections"].as_array().into_iter().flatten().filter_map(|c| c["id"].as_i64()) {
                l.next.entry(k).or_default().push(to);
                l.next.entry(to).or_default().push(k);
            }
        }
        l
    }
    #[cfg(feature = "shots")]
    pub fn name(&self, node: i64) -> Option<String> {
        self.ids.iter().find(|x| *x.1 == node).map(|x| x.0.clone())
    }
    /// The newest tree Path of Building has. Read once.
    pub fn newest() -> Option<Arc<Links>> {
        static LAST: Mutex<Option<(PathBuf, Arc<Links>)>> = Mutex::new(None);
        let version = |p: &PathBuf| {
            let (a, b) = p.file_name()?.to_str()?.split_once('_')?;
            Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?))
        };
        let dirs = std::fs::read_dir(crate::paths::pob_src().join("TreeData")).ok()?.flatten().map(|e| e.path());
        let file = dirs.filter(|p| version(p).is_some()).max_by_key(version)?.join("tree.json");
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, l)) = last.as_ref().filter(|l| l.0 == file) {
            return Some(l.clone());
        }
        let l = Arc::new(Links::read(&serde_json::from_str(&std::fs::read_to_string(&file).ok()?).ok()?));
        *last = Some((file, l.clone()));
        Some(l)
    }
}

fn inner(v: &mut Value) -> &mut Value {
    if v["character"].is_object() { &mut v["character"] } else { v }
}

/// What the log has on top of the account's character. The log doesn't say who took a passive: when one hangs on nothing this
/// character has, someone else is being played, and none of them count.
pub fn ahead(json: &str, log: &[Logged], level: Option<u32>, links: Option<&Links>) -> Ahead {
    let Ok(mut v) = serde_json::from_str::<Value>(json) else { return Ahead::default() };
    let ch = inner(&mut v);
    let mut out = Ahead { level: level.filter(|l| ch["level"].as_u64().map_or(false, |h| (*l as u64) > h)), ..Default::default() };
    let Some(links) = links.filter(|_| ch["passives"]["hashes"].is_array()) else { return out };
    let sets = ch["passives"]["specialisations"].as_object().into_iter().flat_map(|s| s.values());
    let has: HashSet<i64> = std::iter::once(&ch["passives"]["hashes"]).chain(sets).filter_map(Value::as_array).flatten().filter_map(Value::as_i64).collect();
    let mut now = has.clone();
    for l in log {
        // (a passive newer than the tree: nothing can be said about it)
        let Some(&n) = links.ids.get(&l.id) else { continue };
        if l.on { now.insert(n) } else { now.remove(&n) };
    }
    let mut new: Vec<i64> = now.difference(&has).copied().collect();
    new.sort();
    let mut held: HashSet<i64> = now.intersection(&has).copied().collect();
    let mut left = new.clone();
    loop {
        let before = left.len();
        left.retain(|n| {
            let holds = links.free.contains(n) || links.next.get(n).into_iter().flatten().any(|x| held.contains(x) || links.free.contains(x));
            if holds {
                held.insert(*n);
            }
            !holds
        });
        if left.is_empty() {
            break;
        }
        if left.len() == before {
            return out;
        }
    }
    out.take = new;
    out.refund = has.difference(&now).copied().collect();
    out.refund.sort();
    out
}

/// The account's character with what the log has on top.
pub fn put_on(json: &str, a: &Ahead) -> String {
    if a.is_empty() {
        return json.to_string();
    }
    let Ok(mut v) = serde_json::from_str::<Value>(json) else { return json.to_string() };
    let ch = inner(&mut v);
    if let Some(l) = a.level.filter(|l| ch["level"].as_u64().map_or(true, |h| h < *l as u64)) {
        ch["level"] = json!(l);
    }
    let p = &mut ch["passives"];
    let gone = |n: &Value| n.as_i64().map_or(false, |n| a.refund.contains(&n));
    if let Some(h) = p["hashes"].as_array_mut() {
        h.retain(|n| !gone(n));
        for n in &a.take {
            if !h.iter().any(|x| x.as_i64() == Some(*n)) {
                h.push(json!(n));
            }
        }
        // (the way the account lists them, so that it's the same character when the account catches up)
        h.sort_by_key(|n| n.as_i64());
    }
    for set in p["specialisations"].as_object_mut().into_iter().flat_map(|s| s.values_mut()).filter_map(Value::as_array_mut) {
        set.retain(|n| !gone(n));
    }
    if let Some(o) = p["skill_overrides"].as_object_mut() {
        a.refund.iter().for_each(|n| {
            o.remove(&n.to_string());
        });
    }
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    // start 1 – 2 – 3 – 4, a reward 9, and 20 – 21 far away
    fn links() -> Links {
        Links::read(&json!({ "nodes": {
            "1": { "stringId": "start", "classesStart": ["Witch"], "connections": [{ "id": 2 }] },
            "2": { "stringId": "a", "connections": [{ "id": 3 }] },
            "3": { "stringId": "b", "connections": [{ "id": 4 }] },
            "4": { "stringId": "c" },
            "9": { "stringId": "reward", "isQuestReward": true },
            "20": { "stringId": "far", "connections": [{ "id": 21 }] },
            "21": { "stringId": "further" },
        } }))
    }
    fn ch(h: &[i64], set: &[i64]) -> String {
        json!({ "character": { "level": 10, "passives": { "hashes": h, "specialisations": { "set1": set }, "skill_overrides": { "3": { "name": "Strength" } } } } }).to_string()
    }
    fn log(l: &[(&str, bool)]) -> Vec<Logged> {
        l.iter().map(|(id, on)| Logged { id: id.to_string(), on: *on }).collect()
    }
    #[test]
    fn passives_from_the_log_go_on_top() {
        let l = links();
        let of = |json: &str, x: &[(&str, bool)]| ahead(json, &log(x), None, Some(&l));
        // two in a row, in either order
        for x in [[("b", true), ("c", true)], [("c", true), ("b", true)]] {
            assert_eq!(of(&ch(&[2], &[]), &x).take, [3, 4]);
        }
        // the account caught up: nothing on top, and the same character as before
        let on = put_on(&ch(&[2], &[]), &of(&ch(&[2], &[]), &[("b", true), ("c", true)]));
        assert_eq!(on, put_on(&ch(&[2, 3, 4], &[]), &Ahead { level: Some(10), ..Default::default() }));
        assert!(of(&ch(&[2, 3, 4], &[]), &[("b", true), ("c", true)]).is_empty());
        // taken and given back, given back, and one of a weapon set
        assert!(of(&ch(&[2], &[]), &[("b", true), ("b", false)]).is_empty());
        let a = of(&ch(&[2, 3], &[4]), &[("c", false), ("b", false)]);
        assert_eq!((a.take.len(), &a.refund[..]), (0, &[3, 4][..]));
        let v: Value = serde_json::from_str(&put_on(&ch(&[2, 3], &[4]), &a)).unwrap();
        assert_eq!(v["character"]["passives"], json!({ "hashes": [2], "specialisations": { "set1": [] }, "skill_overrides": {} }));
        assert!(of(&ch(&[2, 3], &[4]), &[("c", true)]).is_empty());
        // rewards hang on nothing; a name the tree doesn't know is passed over
        assert_eq!(of(&ch(&[2], &[]), &[("reward", true), ("new", true)]).take, [9]);
    }
    #[test]
    fn someone_elses_passives_stay_out() {
        let l = links();
        assert!(ahead(&ch(&[2], &[]), &log(&[("b", true), ("far", true), ("further", true)]), None, Some(&l)).is_empty());
        assert!(ahead(&ch(&[2], &[]), &log(&[("b", true)]), None, None).is_empty());
        assert!(ahead("not json", &log(&[("b", true)]), Some(3), Some(&l)).is_empty());
    }
    /// A real log on a real character: POE2_REAL has character.json, Client.txt and tree.json.
    #[test]
    #[ignore]
    fn a_real_log() {
        let dir = PathBuf::from(std::env::var("POE2_REAL").unwrap());
        let read = |f: &str| String::from_utf8_lossy(&std::fs::read(dir.join(f)).unwrap()).to_string();
        let c: crate::config::StoredCharacter = serde_json::from_str(&read("character.json")).unwrap();
        let st = Mutex::new(crate::clientlog::LogStatus::default());
        read("Client.txt").lines().for_each(|l| drop(crate::clientlog::parse(l, &st)));
        let s = st.lock().unwrap();
        let t = std::time::Instant::now();
        let links = Links::read(&serde_json::from_str(&read("tree.json")).unwrap());
        println!("tree read in {} ms, {} free", t.elapsed().as_millis(), links.free.len());
        println!("since the login: {:?}\nahead: {:?}", s.passives, ahead(&c.json, &s.passives, s.levels.get(&c.name).copied(), Some(&links)));
    }
    #[test]
    fn a_level_only_goes_up() {
        assert_eq!(ahead(&ch(&[2], &[]), &[], Some(11), None).level, Some(11));
        assert_eq!(ahead(&ch(&[2], &[]), &[], Some(10), None).level, None);
        let v: Value = serde_json::from_str(&put_on(&ch(&[2], &[]), &Ahead { level: Some(11), ..Default::default() })).unwrap();
        assert_eq!(v["character"]["level"], 11);
    }
}
