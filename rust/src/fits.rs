//! Would an item also be right for the build when it's finished? It only decides between offers that are about as good now, and marks
//! an item. It never changes what an item is worth. None = no, or it can't be known: nothing is said then.
use std::collections::{BTreeMap, BTreeSet};

use crate::engine::{is_armour, parse_item, GameData, Item, SLOTS};
use crate::model::Analysis;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// the very unique it wears
    Same,
    /// the same kind of item, with the same kinds of stats
    Kind,
}
impl Fit {
    pub fn mark(self) -> &'static str {
        match self { Fit::Same => "Your final build wears this one.", Fit::Kind => "It also fits your final build." }
    }
}
/// Ordinary passives of a build that's past the campaign. (The level can't tell: a .build file is always read at level 90.)
const FINISHED: f64 = 80.0;
/// On every good item, whatever the build.
const COMMON: [&str; 17] = ["resistance", "to strength", "to dexterity", "to intelligence", "all attributes", "maximum life", "life regeneration", "maximum mana", "mana regeneration", "rarity of items", "movement speed", "quality", "charm", "flask", "stun threshold", "light radius", "attribute requirements"];
/// Damage of a kind the final build shows nowhere isn't for it.
const KINDS: [&str; 7] = ["fire", "cold", "lightning", "chaos", "physical", "spell", "minion"];

/// What the finished build wears, by slot. A slot with several items to choose from is left out.
fn goal(a: &Analysis, gd: &GameData) -> Option<BTreeMap<String, Item>> {
    let (p, you) = (a.plan.as_ref()?, &a.you.as_ref()?.state);
    let (c, st) = (&p.details.counts, &p.state);
    let other = st.class_name != you.class_name || (!st.ascendancy.is_empty() && !you.ascendancy.is_empty() && st.ascendancy != you.ascendancy);
    if other || st.item_sets.len() > 1 || c.normal + c.notable + c.keystone - c.shared < FINISHED {
        return None;
    }
    let twice = |slot: &str| p.extra.iter().any(|x| crate::buildfile::slot_map(&x.id) == Some(slot));
    Some(p.details.items.iter().filter(|(s, _)| SLOTS.contains(&s.as_str()) && !twice(s)).filter_map(|(s, i)| Some((s.clone(), parse_item(&i.raw, gd)?))).collect())
}
/// The stats that say which build an item is for. Its own defences (armour, a focus) are one.
fn telling(it: &Item, armour: bool) -> BTreeSet<&str> {
    let own = |k: &str| (armour || it.ty.as_deref() == Some("Focus")) && (k.starts_with("+# to ") || k.starts_with("#% increased ")) && ["armour", "evasion", "energy shield"].iter().any(|d| k.contains(d));
    it.mods.iter().filter(|m| m.kind == "explicit" && !m.key.is_empty() && !COMMON.iter().any(|c| m.key.contains(c))).map(|m| if own(&m.key) { "defence" } else { m.key.as_str() }).collect()
}
/// The level its base asks for.
fn level(it: &Item, gd: &GameData) -> f64 {
    it.base_data.map_or(0.0, |i| gd.bases[i].req.l)
}
/// A base this many levels below the one it wears won't last until then.
const LEVELS: f64 = 15.0;
fn defences(it: &Item, gd: &GameData) -> [bool; 3] {
    it.base_data.and_then(|i| gd.bases[i].ar.as_ref()).map_or([false; 3], |a| [a.a > 0.0, a.e > 0.0, a.es > 0.0])
}
fn one(it: &Item, want: &Item, goal: &BTreeMap<String, Item>, gd: &GameData) -> Option<Fit> {
    if want.rarity == "UNIQUE" {
        return (it.rarity == "UNIQUE" && it.name.eq_ignore_ascii_case(&want.name)).then_some(Fit::Same);
    }
    if want.rarity != "RARE" || !matches!(it.rarity.as_str(), "RARE" | "MAGIC") || it.ty.is_none() || it.ty != want.ty || level(it, gd) < level(want, gd) - LEVELS {
        return None;
    }
    let armour = is_armour(it.ty.as_deref()?);
    if armour {
        let (has, wants) = (defences(it, gd), defences(want, gd));
        if !has.contains(&true) || (0..3).any(|i| has[i] && !wants[i]) {
            return None;
        }
    }
    let (mine, theirs) = (telling(it, armour), telling(want, armour));
    let shown = |k: &str| goal.values().any(|g| telling(g, false).iter().any(|x| x.contains(k)));
    if KINDS.iter().any(|k| mine.iter().any(|x| x.contains(k)) && !shown(k)) {
        return None;
    }
    // (on armour the kind of defence already says something. Elsewhere one stat in common is chance)
    let least = if armour { 1 } else { 2 };
    let shared = mine.intersection(&theirs).count();
    (theirs.len() >= least && shared >= least && 2 * shared >= mine.len()).then_some(Fit::Kind)
}
pub fn of(a: &Analysis, raw: &str, slot: &str, gd: &GameData) -> Option<Fit> {
    let goal = goal(a, gd)?;
    let it = parse_item(raw, gd)?;
    let slots = if slot.starts_with("Ring") { vec!["Ring 1", "Ring 2"] } else { vec![slot] };
    let all: Vec<Fit> = slots.iter().filter_map(|s| one(&it, goal.get(*s)?, &goal, gd)).collect();
    all.iter().find(|f| **f == Fit::Same).or(all.first()).copied()
}

#[cfg(test)]
mod tests {
    use super::{of, Fit};
    use crate::engine::GameData;
    use crate::model::{Analysis, Counts, DetailItem, Details, ExtraItem, IdTitle, Plan, PobState, You};

    fn item(rarity: &str, name: &str, base: &str, mods: &[&str]) -> String {
        format!("Rarity: {rarity}\n{name}\n{base}\nImplicits: 0\n{}", mods.join("\n"))
    }
    #[test]
    fn only_what_the_finished_build_would_wear() {
        let gd = GameData::new(
            serde_json::from_value(serde_json::json!({ "meta": {}, "mods": [], "runes": [], "bases": [
                { "n": "Iron Ring", "ty": "Ring", "tags": ["ring"] },
                { "n": "Rawhide Boots", "ty": "Boots", "tags": ["boots"], "req": { "l": 60 }, "ar": { "a": 0, "e": 40, "es": 0 } },
                { "n": "Old Boots", "ty": "Boots", "tags": ["boots"], "req": { "l": 11 }, "ar": { "a": 0, "e": 10, "es": 0 } },
                { "n": "Frayed Shoes", "ty": "Boots", "tags": ["boots"], "req": { "l": 60 }, "ar": { "a": 0, "e": 20, "es": 10 } },
                { "n": "Tense Crossbow", "ty": "Crossbow", "tags": ["crossbow"] },
                { "n": "Wide Belt", "ty": "Belt", "tags": ["belt"] }
            ] }))
            .unwrap(),
        );
        let phys = ["Adds 5 to 9 Physical Damage to Attacks", "Adds 3 to 7 Cold Damage to Attacks", "+60 to maximum Life"];
        let evasion = ["40% increased Evasion Rating", "+30% to Fire Resistance"];
        let worn = |v: &[(&str, String)]| v.iter().map(|(s, raw)| (s.to_string(), DetailItem { raw: raw.clone(), ..Default::default() })).collect();
        let state = |class: &str| PobState { class_name: class.into(), ..Default::default() };
        let a = |boots: String| Analysis {
            plan: Some(Plan {
                state: state("Mercenary"),
                details: Details {
                    counts: Counts { normal: 90.0, ..Default::default() },
                    items: worn(&[("Ring 1", item("UNIQUE", "Blackheart", "Iron Ring", &[])), ("Ring 2", item("RARE", "Doom Loop", "Iron Ring", &phys)), ("Boots", boots), ("Weapon 1", item("RARE", "Rift Bane", "Tense Crossbow", &["80% increased Physical Damage", "15% increased Attack Speed"]))]),
                    ..Default::default()
                },
                ..Default::default()
            }),
            you: Some(You { state: state("Mercenary"), ..Default::default() }),
            ..Default::default()
        };
        let build = a(item("RARE", "Dusk Pace", "Rawhide Boots", &evasion));
        let ring = |mods: &[&str]| item("RARE", "Pain Turn", "Iron Ring", mods);
        let is = |a: &Analysis, raw: &str, slot: &str| of(a, raw, slot, &gd);
        // either ring will do
        assert_eq!(is(&build, &ring(&["Adds 1 to 4 Physical Damage to Attacks", "Adds 1 to 2 Cold Damage to Attacks", "+20% to Fire Resistance"]), "Ring 1"), Some(Fit::Kind));
        assert_eq!(is(&build, &item("UNIQUE", "Blackheart", "Iron Ring", &[]), "Ring 2"), Some(Fit::Same));
        // for another kind of build, or nothing that tells
        assert_eq!(is(&build, &ring(&["Adds 1 to 4 Physical Damage to Attacks", "Adds 1 to 2 Cold Damage to Attacks", "30% increased Spell Damage"]), "Ring 1"), None);
        assert_eq!(is(&build, &ring(&["+60 to maximum Life", "+30% to Cold Resistance"]), "Ring 1"), None);
        assert_eq!(is(&build, &ring(&["Adds 1 to 4 Physical Damage to Attacks"]), "Ring 1"), None);
        // armour: the same defences, or fewer
        let (ev, both) = (item("RARE", "Gale Pace", "Rawhide Boots", &["+20 to Evasion Rating"]), item("RARE", "Gale Pace", "Frayed Shoes", &["30% increased Evasion and Energy Shield"]));
        assert_eq!((is(&build, &ev, "Boots"), is(&build, &both, "Boots")), (Some(Fit::Kind), None));
        assert_eq!(is(&a(both.clone()), &ev, "Boots"), Some(Fit::Kind));
        // ones you'll have outgrown by then
        assert_eq!(is(&build, &item("RARE", "Gale Pace", "Old Boots", &["+20 to Evasion Rating"]), "Boots"), None);
        // a rare where it wears a unique, and a slot it leaves open
        assert_eq!(is(&a(item("UNIQUE", "Wanderlust", "Frayed Shoes", &[])), &ev, "Boots"), None);
        assert_eq!(is(&build, &item("RARE", "Corpse Lash", "Wide Belt", &["+60 to maximum Life"]), "Belt"), None);
        // it can't be known: another class, not finished, several sets of gear, several boots to choose from, no build
        let but = |f: fn(&mut Plan)| {
            let mut x = build.clone();
            f(x.plan.as_mut().unwrap());
            is(&x, &ev, "Boots")
        };
        assert_eq!(but(|_| ()), Some(Fit::Kind));
        assert_eq!(but(|p| p.state.class_name = "Witch".into()), None);
        assert_eq!(but(|p| p.details.counts.normal = 60.0), None);
        assert_eq!(but(|p| p.state.item_sets = vec![IdTitle::default(), IdTitle::default()]), None);
        assert_eq!(but(|p| p.extra = vec![ExtraItem { id: "Boots1".into(), ..Default::default() }]), None);
        assert_eq!(but(|p| p.extra = vec![ExtraItem { id: "Weapon2".into(), ..Default::default() }]), Some(Fit::Kind));
        assert_eq!(is(&Analysis { plan: None, ..build.clone() }, &ev, "Boots"), None);
    }
}
