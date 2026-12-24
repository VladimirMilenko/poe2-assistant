//! Does a build lean towards damage or towards staying alive? Read from what its author spent notable, keystone and ascendancy
//! passives on. Its damage and tankiness numbers can't say: they depend on the skill, the level and wished-for gear.
use regex::Regex;
use std::sync::LazyLock;

use crate::model::{Analysis, Details, Plan};

macro_rules! re {
    ($s:expr) => {{
        static R: LazyLock<Regex> = LazyLock::new(|| Regex::new($s).unwrap());
        &*R
    }};
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side { Tank, Damage }

/// A passive's lines, put together again where the text was broken over two.
fn joined(stats: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for l in stats.iter().flat_map(|s| s.split('\n')).map(str::trim).filter(|l| !l.is_empty()) {
        match out.last_mut() {
            Some(last) if l.starts_with(|c: char| c.is_lowercase()) => { last.push(' '); last.push_str(l); }
            _ => out.push(l.to_string()),
        }
    }
    out
}
fn side(line: &str) -> Option<Side> {
    let l = line.to_lowercase();
    // (what it does, without the condition: "evasion if you have hit an enemy" is defence)
    let l = re!(r"^(.+?),? (if|while|when|whenever|for each|for every|per|during)\b.*$").captures(&l).map_or(l.clone(), |c| c[1].to_string());
    let less = re!(r"^-\d|\b(reduced|less|lose|cannot|no|slower|halved)\b").is_match(&l);
    let hurts = re!(r"\b(damage|critical|(attack|cast|skill|warcry|reload|bolt|projectile) speed|projectiles?|area of effect|accuracy|penetrat\w*|break|broken|exposure|chain|pierce|fork|magnitudes?|buildup|culling|immobilis\w*|reload|bolts?|to level of|enem(y|ies))\b").is_match(&l);
    let other = re!(r"\b(flasks?|costs?|charms?|mana|sockets?|penalt(y|ies))\b").is_match(&l);
    let tank = |good: bool| good.then_some(Side::Tank);
    if re!(r"\b(minions?|allies|ally|totems?|companions?)\b").is_match(&l) {
        return (hurts && !less).then_some(Side::Damage); // their life isn't yours
    }
    let foe = re!(r"^enem|\benem(y|ies)\b.*\btake\b").is_match(&l);
    // what reaches you: here "less" is good
    if !foe && re!(r"\bdamage (from .*)?(is )?taken\b|\btake \d+(\.\d+)?% less\b|\b(against|on|affecting) you\b|\bprevent\b.*\bdamage\b|\bof armour also applies\b").is_match(&l) {
        return tank(re!(r"\b(reduced|less|slower|faster|prevent|recouped|also applies|taken (from|as))\b").is_match(&l) && !l.contains("as mana"));
    }
    if !other && !l.contains("enem") && re!(r"\b(life|energy shield) (recoup\w*|leech\w*|regenerat\w*|recharge|recovery)\b|\b(recouped|leech\w*|regenerate\w*)\b.*\b(life|energy shield)\b|\bimmune\b|\b(stun|ailment) threshold\b|\bdeflect\w*\b|\bblock\b|\bguard\b|\bbarrier\b|\bsorcery ward\b|\bavoid\b").is_match(&l) {
        return tank(!less);
    }
    if hurts {
        return (!less && !l.contains("as mana")).then_some(Side::Damage);
    }
    tank(!other && !less && re!(r"\b(life|energy shield|armour|evasion|resistances?|runic ward)\b").is_match(&l))
}

/// The share of defence in the guide builds tried is about this.
const MIDDLE: f64 = 0.30;
/// As many ordinary passives count along, so a few of one kind don't decide.
const ORDINARY: f64 = 8.0;
/// Fewer that say something: too early to tell.
const FEWEST: usize = 15;
/// This far from the middle is still balanced.
const EVEN: f64 = 0.07;

/// (on defence, on damage, passives counted)
fn spent(d: &Details) -> (f64, f64, usize) {
    d.nodes.iter().fold((0.0, 0.0, 0), |(t, h, n), x| {
        let s: Vec<Side> = joined(&x.stats).iter().filter_map(|l| side(l)).collect();
        if s.is_empty() { return (t, h, n); }
        let part = s.iter().filter(|x| **x == Side::Tank).count() as f64 / s.len() as f64;
        (t + part, h + 1.0 - part, n + 1)
    })
}
fn weight_for(tank: f64, damage: f64, counted: usize) -> Option<f64> {
    if counted < FEWEST { return None; }
    let x = (tank + MIDDLE * ORDINARY) / (tank + damage + ORDINARY) - MIDDLE;
    let x = x.signum() * (x.abs() - EVEN).max(0.0);
    // (in steps, so one passive more doesn't turn the advice over)
    Some(((0.8 + 2.5 * x).clamp(0.6, 1.0) * 20.0).round() / 20.0)
}
pub fn weight(d: &Details) -> Option<f64> {
    let (t, h, n) = spent(d);
    weight_for(t, h, n)
}
/// What the build you follow asks for. None: there's none, it's for another class, or it has too few passives to tell.
pub fn of_plan(plan: Option<&Plan>, class: &str) -> Option<f64> {
    plan.filter(|p| !class.is_empty() && p.state.class_name == class).and_then(|p| weight(&p.details))
}
/// For Setup, under "By build".
pub fn says(a: Option<&Analysis>) -> &'static str {
    let Some(a) = a else { return "The build you follow decides." };
    let Some(p) = a.plan.as_ref() else { return "You follow no build, so damage and staying alive are balanced." };
    match of_plan(Some(p), a.you.as_ref().map_or("", |y| &y.state.class_name)) {
        None => "The app can't tell from this build, so damage and staying alive are balanced.",
        Some(w) if w < 0.79 => "Your build leans towards damage, so damage counts a bit more.",
        Some(w) if w > 0.81 => "Your build leans towards staying alive, so that counts a bit more.",
        Some(_) => "Your build is balanced between damage and staying alive.",
    }
}

#[cfg(test)]
mod tests {
    use super::{joined, side, weight, weight_for, Side};
    use crate::model::{Details, PassiveNode};
    /// Builds people play, each with the tree of its time. Needs Path of Building's trees.
    #[test]
    fn builds_people_play() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut trees = std::collections::HashMap::new();
        for (name, least, most) in [("99-deadeye", 0.6, 0.7), ("90-pathfinder", 0.7, 0.79), ("100-amazon", 0.7, 0.79), ("65", 0.8, 0.8), ("75", 0.8, 0.8), ("88", 0.8, 0.8), ("95-chaos-immune", 0.8, 0.8), ("90-limit-70", 0.8, 0.9)] {
            let Ok(xml) = std::fs::read_to_string(root.join(format!("test/fixtures/maps-{name}.xml"))) else { return };
            let spec = &xml[xml.find("<Spec ").unwrap()..];
            let of = |k: &str| spec.split_once(&format!("{k}=\"")).unwrap().1.split('"').next().unwrap().to_string();
            let version = of("treeVersion");
            let Ok(file) = std::fs::read_to_string(root.join(format!("vendor/pob/src/TreeData/{version}/tree.json"))) else { return };
            let tree: &serde_json::Value = trees.entry(version).or_insert_with(|| serde_json::from_str(&file).unwrap());
            let big = |n: &&serde_json::Value| n["isNotable"] == true || n["isKeystone"] == true || n["ascendancyName"].is_string();
            let nodes = of(" nodes").split(',').map(|id| &tree["nodes"][id]).filter(big).map(|n| PassiveNode { stats: n["stats"].as_array().into_iter().flatten().filter_map(|s| s.as_str()).map(String::from).collect(), ..Default::default() }).collect();
            let w = weight(&Details { nodes, ..Default::default() }).unwrap();
            assert!((least..=most).contains(&w), "{name}: {w}");
        }
    }
    #[test]
    fn what_a_passive_is_for() {
        for t in ["Take 30% less Damage", "10% less Elemental Damage taken", "Hits against you have 25% reduced Critical Damage Bonus", "10% reduced Duration of Ailments on You", "All Damage is taken from Mana before Life", "60% increased Evasion Rating if you have Hit an Enemy Recently", "+30% of Armour also applies to Elemental Damage", "Immune to Chaos Damage and Bleeding"] {
            assert_eq!(side(t), Some(Side::Tank), "{t}");
        }
        for t in ["Break 20% of Armour", "Damage Penetrates 15% Resistance", "Enemies you Mark take 10% increased Damage", "40% increased Damage while on Full Energy Shield", "Minions deal 20% increased Damage"] {
            assert_eq!(side(t), Some(Side::Damage), "{t}");
        }
        for t in ["20% increased Damage taken", "20% reduced Evasion Rating", "Minions have 20% increased maximum Life", "-5% to maximum Fire Resistance", "10% of Damage Recouped as Mana"] {
            assert_eq!(side(t), None, "{t}");
        }
        assert_eq!(joined(&["Deal 5% of their maximum".into(), "life as Physical Damage".into()]), ["Deal 5% of their maximum life as Physical Damage"]);
    }
    #[test]
    fn the_balance_moves_a_little_and_only_when_it_is_clear() {
        for (t, h, n, w) in [(0.0, 14.0, 14, None), (4.5, 29.5, 34, Some(0.65)), (7.5, 31.5, 39, Some(0.75)), (11.83, 20.17, 32, Some(0.8)), (8.7, 12.3, 21, Some(0.85)), (0.0, 40.0, 40, Some(0.6)), (40.0, 0.0, 40, Some(1.0))] {
            assert_eq!(weight_for(t, h, n), w, "{t} {h}");
        }
    }
}
