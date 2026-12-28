//! Something like the item the guide wears: which of its stats to look for, how much of each is realistic at your level, the search on the
//! trade site, and how many of them an offer has. The guide's item is for the finished build: at your level nobody can wear its rolls,
//! so the kinds of stats are what's looked for.
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::engine::{GameData, Item};

/// A stat of the guide's item, and the least of it that counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Aim {
    /// template, as in `ItemMod::key`
    pub key: String,
    pub name: String,
    pub least: f64,
}
#[derive(Clone, Debug, Default)]
pub struct Wanted {
    pub aims: Vec<Aim>,
    /// stats no item you can wear has yet
    pub later: Vec<String>,
}
/// Of the guide's roll / of the best roll at your level: whichever is less has to be there.
const OF_GUIDE: f64 = 0.7;
const OF_BEST: f64 = 0.5;

/// "gain deflection rating equal to #% of evasion rating" → "deflection rating"
fn name(key: &str) -> String {
    let n = crate::sale::name(key);
    // (a weapon has both: more of it in percent, and some added)
    let n = if key.starts_with("adds ") { format!("added {n}") } else { n };
    let n = n.split(" equal to ").next().unwrap_or_default().trim_start_matches("gain ");
    n.replace("#% ", "").replace("# ", "")
}
impl Aim {
    /// "maximum life 40+", "movement speed 10%+"
    pub fn words(&self) -> String {
        format!("{} {}{}+", self.name, (self.least * 10.0).round() / 10.0, if self.key.contains("#%") { "%" } else { "" })
    }
}

/// The stats to look for. (What comes with the base, and what only a craft or a corruption gives, can't be rolled: it's left out.)
pub fn wanted(guide: &Item, level: f64, gd: &GameData) -> Wanted {
    let mut out = Wanted::default();
    let Some(tags) = guide.base_data.map(|b| &gd.bases[b].tag_set) else { return out };
    let mut sums: Vec<(&str, f64)> = vec![];
    for m in guide.mods.iter().filter(|m| m.kind == "explicit" && m.value > 0.0) {
        match sums.iter_mut().find(|s| s.0 == m.key) {
            Some(s) => s.1 += m.value,
            None => sums.push((&m.key, m.value)),
        }
    }
    for (key, value) in sums {
        if gd.max_at(key, Some(tags), 100.0).is_none() {
            continue;
        }
        let name = name(key);
        match gd.max_at(key, Some(tags), level) {
            Some(best) => {
                let v = (value * OF_GUIDE).min(best * OF_BEST);
                out.aims.push(Aim { key: key.into(), name, least: if v >= 1.0 { v.floor() } else { v } });
            }
            None => out.later.push(name),
        }
    }
    out
}

/// The searches to try, the strictest first; the next one is for when nobody sells that. Empty: nothing to look for.
pub fn queries(guide: &Item, w: &Wanted, level: f64, budget: f64, gd: &GameData, ids: &HashMap<String, String>, session: bool) -> Vec<Value> {
    if guide.rarity == "UNIQUE" {
        // (whatever it costs and whenever you can wear it: it's that one or none)
        return vec![json!({ "query": { "status": { "option": crate::trade::INSTANT }, "name": guide.name, "type": guide.base, "stats": [{ "type": "and", "filters": [] }] }, "sort": { "price": "asc" } })];
    }
    let Some(b) = guide.base_data.map(|b| &gd.bases[b]) else { return vec![] };
    let Some(cat) = crate::trade::category(&b.ty, &b.st) else { return vec![] };
    let (mut count, mut weight): (Vec<Value>, Vec<Value>) = (vec![], vec![]);
    for a in &w.aims {
        let Some(id) = crate::trade::stat_id(&a.key, &b.ty, ids) else { continue };
        count.push(json!({ "id": id, "value": { "min": a.least } }));
        // each stat weighs the same, however large its numbers are
        weight.push(json!({ "id": id, "value": { "weight": (10_000.0 / a.least.max(0.1)).round() / 100.0 } }));
    }
    let n = count.len();
    if n == 0 {
        return vec![];
    }
    let mut filters = json!({
        "type_filters": { "filters": { "rarity": { "option": "nonunique" }, "category": { "option": cat } } },
        "req_filters": { "filters": { "lvl": { "max": level.max(1.0) as i64 } } },
        "trade_filters": { "filters": { "price": { "max": budget.max(1.0), "option": "exalted" } } },
    });
    // armour of the same kind: evasion where the guide has evasion
    if let Some(d) = b.ar.as_ref() {
        for (has, id) in [(d.a, "ar"), (d.e, "ev"), (d.es, "es")] {
            if has > 0.0 {
                filters["equipment_filters"]["filters"][id] = json!({ "min": 1 });
            }
        }
    }
    let with = |stats: Value, sort: Value| json!({ "query": { "status": { "option": crate::trade::INSTANT }, "filters": filters, "stats": stats }, "sort": sort });
    let least = |n: usize| json!({ "type": "count", "value": { "min": n }, "filters": count });
    let half = n.div_ceil(2);
    let mut out = vec![];
    if session {
        // (only for who's signed in: the closest come first)
        out.push(with(json!([{ "type": "weight", "value": { "min": 0.01 }, "filters": weight }, least(half)]), json!({ "statgroup.0": "desc" })));
    }
    let strict = if n > 2 { n - 1 } else { n };
    // (with one less each time, but no more than three searches)
    let mut steps = vec![strict, strict.saturating_sub(1).max(half), half];
    steps.dedup();
    out.extend(steps.into_iter().map(|n| with(json!([least(n)]), json!({ "price": "asc" }))));
    out
}

/// How much an offer is like the guide's item.
#[derive(Clone, Debug, PartialEq)]
pub struct Like {
    pub has: usize,
    pub of: usize,
    pub lacks: Vec<String>,
}
pub fn like(it: &Item, w: &Wanted) -> Like {
    // (rolls are read as whole numbers)
    let lacks: Vec<String> = w.aims.iter().filter(|a| it.stat(&a.key) + 0.05 < a.least).map(|a| a.name.clone()).collect();
    Like { has: w.aims.len() - lacks.len(), of: w.aims.len(), lacks }
}
impl Like {
    /// "4 of the 5 stats, no attack speed"
    pub fn words(&self) -> String {
        match self.lacks.len() {
            0 if self.of == 1 => "Has the stat to look for".into(),
            0 => format!("Has all {} stats", self.of),
            1 | 2 => format!("Has {} of the {} stats, short on {}", self.has, self.of, crate::assess::list(&self.lacks)),
            _ => format!("Has {} of the {} stats", self.has, self.of),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::parse_item;

    fn gd() -> GameData {
        let m = |id: &str, t: &str, l: f64, text: &str| json!({ "id": id, "t": t, "a": id, "g": id, "l": l, "x": [text], "w": [["boots", 1]] });
        GameData::new(serde_json::from_value(json!({ "meta": {}, "runes": [],
            "bases": [{ "n": "Drakeskin Boots", "ty": "Boots", "tags": ["boots"], "req": { "l": 65 }, "ar": { "a": 0, "e": 200, "es": 0 } }],
            "mods": [m("Life1", "P", 1.0, "+(60-80) to maximum Life"), m("Life2", "P", 70.0, "+(120-150) to maximum Life"), m("Ms", "P", 1.0, "(10-20)% increased Movement Speed"), m("Fire", "S", 1.0, "+(20-30)% to Fire Resistance"), m("Chaos", "S", 60.0, "+(20-23)% to Chaos Resistance")] })).unwrap())
    }
    #[test]
    fn the_guides_stats_at_your_level() {
        let gd = gd();
        let boots = |mods: &str| parse_item(&format!("Rarity: RARE\nPlan Drakeskin Boots\nDrakeskin Boots\nImplicits: 0\n{mods}"), &gd).unwrap();
        let guide = boots("35% increased Movement Speed\n+150 to maximum Life\n+12% to Fire Resistance\n+23% to Chaos Resistance\nHas 2 Charm Slot");
        let w = wanted(&guide, 40.0, &gd);
        // half of the best roll there is at level 40, or most of the guide's if that's less
        assert_eq!(w.aims.iter().map(|a| (a.name.as_str(), a.least)).collect::<Vec<_>>(), [("movement speed", 10.0), ("maximum life", 40.0), ("fire resistance", 8.0)]);
        assert_eq!(w.later, ["chaos resistance"]);
        assert_eq!((w.aims[0].words(), w.aims[1].words()), ("movement speed 10%+".into(), "maximum life 40+".into()));
        assert_eq!(name("gain deflection rating equal to #% of evasion rating"), "deflection rating");
        let l = like(&boots("15% increased Movement Speed\n+50 to maximum Life"), &w);
        assert_eq!((l.has, l.words()), (2, "Has 2 of the 3 stats, short on fire resistance".to_string()));
        assert_eq!(like(&guide, &w).words(), "Has all 3 stats");

        let ids: HashMap<String, String> = [("#% increased movement speed", "explicit.ms"), ("# to maximum life", "explicit.life")].map(|(a, b)| (a.to_string(), b.to_string())).into();
        let q = queries(&guide, &w, 40.0, 10.0, &gd, &ids, false);
        // all but one of three is already half of them
        assert_eq!((q.len(), &q[0]["query"]["stats"][0]["value"]["min"]), (1, &json!(2)));
        let f = &q[0]["query"]["filters"];
        assert_eq!((&f["equipment_filters"]["filters"], &f["req_filters"]["filters"]["lvl"]["max"]), (&json!({ "ev": { "min": 1 } }), &json!(40)));
        assert_eq!(f["type_filters"]["filters"]["category"]["option"], "armour.boots");
        let q = queries(&guide, &w, 40.0, 10.0, &gd, &ids, true);
        assert_eq!((&q[0]["sort"], &q[0]["query"]["stats"][1]["type"]), (&json!({ "statgroup.0": "desc" }), &json!("count")));
        assert!(queries(&guide, &Wanted::default(), 40.0, 10.0, &gd, &ids, true).is_empty());
    }
}
