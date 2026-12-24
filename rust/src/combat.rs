//! Combat understanding on top of Path of Building:
//!  - which situations your build creates (chill/freeze/shock/ignite/armour break/…) from PoB's numbers for your main skill
//!  - "clearing" vs "boss" presets → applied to PoB's Configuration so every calculation reflects real fights
//!  - stat probes: what a typical roll of each stat does for YOU (PoB recalculation), used for priorities and item weights
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};

use crate::engine::{res_vector, templ, GameData};
use crate::model::{Capabilities, CombatProfile, Probes, Situation, Stats};

const ELEMENTS: [&str; 5] = ["Physical", "Fire", "Cold", "Lightning", "Chaos"];

pub fn dps_of(s: &Stats) -> f64 {
    let f = s.g("FullDPS");
    if f != 0.0 {
        return f;
    }
    let c = s.g("CombinedDPS");
    if c != 0.0 {
        return c;
    }
    s.g("TotalDPS") + s.g("TotalDot")
}
/// Damage against packs and against a boss, when a boss takes a lot less of it.
pub fn boss_drop(c: &crate::model::Combat) -> Option<(f64, f64)> {
    let (packs, boss) = (dps_of(&c.clear), dps_of(&c.boss));
    (packs > 0.0 && boss > 0.0 && boss < packs * 0.65).then_some((packs, boss))
}
pub fn ehp_of(s: &Stats) -> f64 {
    let t = s.g("TotalEHP");
    if t != 0.0 {
        t
    } else {
        s.g("Life") + s.g("EnergyShield")
    }
}
pub fn ms_of(s: &Stats) -> f64 {
    let m = s.g("EffectiveMovementSpeedMod");
    if m != 0.0 {
        return m;
    }
    let m = s.g("MovementSpeedMod");
    if m != 0.0 {
        m
    } else {
        1.0
    }
}
/// What counts more, damage or staying alive.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Balance { #[default] Build, Damage, Even, Safer }
/// How you play, as far as it decides what an item is worth.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct Play { pub hardcore: bool, pub balance: Balance }
impl Play { pub fn is_default(&self) -> bool { *self == Play::default() } }

/// How much tankiness counts against damage. 0.8 is the middle; in hardcore it counts double (one death ends the character).
fn weight_of(p: Play, build: f64) -> f64 {
    (match p.balance { Balance::Build => build, Balance::Damage => 0.5, Balance::Even => 0.8, Balance::Safer => 1.2 }) * if p.hardcore { 2.0 } else { 1.0 }
}
static HARDCORE: AtomicBool = AtomicBool::new(false);
static BALANCE: AtomicU8 = AtomicU8::new(0);
/// what the build you follow asks for, in percent (`lean`)
static BUILD: AtomicU32 = AtomicU32::new(80);
pub fn play() -> Play {
    Play { hardcore: hardcore(), balance: match BALANCE.load(Relaxed) { 1 => Balance::Damage, 2 => Balance::Even, 3 => Balance::Safer, _ => Balance::Build } }
}
/// how often that was changed
static CHANGES: AtomicU32 = AtomicU32::new(0);
pub fn play_no() -> u32 { CHANGES.load(Relaxed) }
pub fn set_play(p: Play) {
    if p != play() {
        set_hardcore(p.hardcore);
        BALANCE.store(p.balance as u8, Relaxed);
        CHANGES.fetch_add(1, Relaxed);
    }
}
pub fn hardcore() -> bool { HARDCORE.load(Relaxed) }
pub fn set_hardcore(on: bool) { HARDCORE.store(on, Relaxed); }
/// The build that's followed from now on. None: nothing to go by.
pub fn follow(build: Option<f64>) { BUILD.store((build.unwrap_or(0.8) * 100.0).round() as u32, Relaxed); }
pub fn tank_weight() -> f64 { weight_of(play(), BUILD.load(Relaxed) as f64 / 100.0) }
/// value of a change = ln(DPS ratio) + w·ln(EHP ratio) + 1.5·Δmovement speed (≈ % gain, scale-free; w = tank_weight)
pub fn value_of(after: &Stats, before: &Stats) -> f64 {
    ((dps_of(after) + 1.0) / (dps_of(before) + 1.0)).ln() + tank_weight() * ((ehp_of(after) + 1.0) / (ehp_of(before) + 1.0)).ln() + 1.5 * (ms_of(after) - ms_of(before))
}

pub fn damage_shares(c: &CombatProfile) -> BTreeMap<String, f64> {
    let total: f64 = ELEMENTS.iter().map(|e| c.types.get(*e).copied().unwrap_or(0.0)).sum();
    ELEMENTS.iter().map(|e| (e.to_string(), if total > 0.0 { c.types.get(*e).copied().unwrap_or(0.0) / total } else { 0.0 })).collect()
}

/// What the build does to enemies, judged from PoB's numbers.
pub fn capabilities(c: &CombatProfile) -> Capabilities {
    let sh = damage_shares(c);
    let a = &c.ailments;
    let s = |k: &str| sh.get(k).copied().unwrap_or(0.0);
    Capabilities {
        chill: s("Cold") > 0.05 || a.g("CurrentChill") > 0.0,
        freeze: a.g("FreezeBuildupAvg") > 0.0 || s("Cold") >= 0.3,
        freeze_bosses: a.g("FreezeBuildupAvg") >= 25.0,
        shock: s("Lightning") > 0.05 || a.g("CurrentShock") > 0.0,
        electrocute: a.g("ElectrocuteBuildupAvg") > 0.0,
        ignite: a.g("IgniteChance") >= 5.0 || s("Fire") >= 0.3,
        armour_break: a.g("ArmourBreakPerHit") > 0.0,
        poison: a.g("PoisonChance") >= 10.0,
        bleed: a.g("BleedChance") >= 10.0,
        shares: sh,
    }
}

/// var → [clearing, boss] given capabilities. Vars not listed are "situational" (off unless you switch them on).
fn rule(var: &str, k: &Capabilities) -> Option<[bool; 2]> {
    Some(match var {
        "conditionEnemyChilled" | "conditionEnemyChilledByYourHits" => [k.chill, k.chill],
        "conditionEnemyFrozen" | "conditionFrozenEnemyRecently" => [k.freeze, k.freeze_bosses],
        "conditionEnemyBrittle" => [k.chill, false],
        "conditionEnemyShocked" => [k.shock, k.shock],
        "conditionEnemyElectrocuted" => [k.electrocute, false],
        "conditionEnemyIgnited" | "conditionEnemyBurning" => [k.ignite, k.ignite],
        "conditionEnemyArmourBroken" => [k.armour_break, k.armour_break],
        "conditionEnemyPoisoned" => [k.poison, k.poison],
        "conditionEnemyBleeding" => [k.bleed, k.bleed],
        "conditionEnemyImmobilised" => [k.freeze || k.electrocute, k.freeze_bosses],
        "conditionKilledRecently" => [true, false],
        "conditionEnemyMoving" => [true, false],
        "conditionEnemyFullLife" => [false, false],
        _ => return None,
    })
}
/// always worth setting when plausible, even if no mod references them (e.g. shock makes enemies take more damage)
const CORE: [&str; 5] = ["conditionEnemyChilled", "conditionEnemyFrozen", "conditionEnemyShocked", "conditionEnemyIgnited", "conditionEnemyArmourBroken"];

pub fn mode_boss(mode: &str) -> &'static str {
    match mode {
        "boss" => "Boss",
        "pinnacle" => "Pinnacle",
        _ => "None",
    }
}

pub struct Preset {
    pub values: Map<String, Value>,
    pub situations: Vec<Situation>,
    pub capabilities: Capabilities,
}

fn label_for(v: &str) -> String {
    let s = v.strip_prefix("condition").unwrap_or(v);
    let mut out = String::new();
    for ch in s.chars() {
        if ch.is_ascii_uppercase() {
            out.push(' ');
        }
        out.push(ch);
    }
    let out = out.trim().to_string();
    let out = match out.strip_prefix("Enemy ") {
        Some(r) => format!("Enemy is {r}"),
        None => out,
    };
    out + "?"
}

/// Configuration values for a mode, plus a description of each situation for the UI.
pub fn preset_for(c: &CombatProfile, mode: &str, overrides: &BTreeMap<String, bool>) -> Preset {
    let k = capabilities(c);
    let idx = if mode == "clear" { 0 } else { 1 };
    let mut values = Map::new();
    values.insert("enemyIsBoss".into(), Value::String(mode_boss(mode).into()));
    let mut situations = vec![];
    let mut seen = BTreeSet::new();
    let vars: Vec<String> = CORE.iter().map(|s| s.to_string()).chain(c.relevant.iter().map(|r| r.var.clone())).collect();
    for v in vars {
        if !seen.insert(v.clone()) {
            continue;
        }
        let r = rule(&v, &k);
        let rel = c.relevant.iter().find(|x| x.var == v);
        if r.is_none() && rel.is_none() {
            continue;
        }
        let auto = r.map_or(false, |r| r[idx]);
        let on = overrides.get(&v).copied().unwrap_or(auto);
        values.insert(v.clone(), Value::Bool(on));
        situations.push(Situation {
            label: rel.map(|x| x.label.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| label_for(&v)),
            auto,
            on,
            overridden: overrides.contains_key(&v),
            your_build: r.map_or(false, |r| r[0] || r[1]),
            referenced: rel.is_some(),
            sources: rel.map(|x| x.sources.clone()).unwrap_or_default(),
            flipped: None,
            var: v,
        });
    }
    Preset { values, situations, capabilities: k }
}

/// Probe catalogue for this build (typical rolls).
pub fn probe_lines(c: &CombatProfile, stats: &Stats) -> Vec<String> {
    let sh = damage_shares(c);
    let els: Vec<&str> = ELEMENTS.iter().copied().filter(|e| sh.get(*e).copied().unwrap_or(0.0) > 0.03).collect();
    let mut l: Vec<String> = vec![];
    let mut add = |s: String| {
        if !l.contains(&s) {
            l.push(s)
        }
    };
    // (minions hit with their own damage and crits: what makes you hit harder does nothing for them)
    let own = stats.get("MinionDPS").is_none();
    for e in els.iter().filter(|_| own) {
        add(format!("25% increased {e} Damage"));
    }
    if own && els.iter().any(|e| *e != "Physical" && *e != "Chaos") {
        add("25% increased Elemental Damage".into());
    }
    if own {
        add("30% increased Critical Hit Chance".into());
        add("20% increased Critical Damage Bonus".into());
    }
    if c.flag("attack") {
        add("10% increased Attack Speed".into());
        add("+100 to Accuracy Rating".into());
        let mut atk: Vec<&str> = vec!["Physical"];
        for e in &els {
            if !atk.contains(e) {
                atk.push(e)
            }
        }
        for e in atk {
            if e != "Chaos" {
                add(format!("Adds 5 to 10 {e} Damage to Attacks"));
            }
        }
    }
    if c.flag("spell") {
        add("25% increased Spell Damage".into());
        add("10% increased Cast Speed".into());
        add("+1 to Level of all Spell Skills".into());
        for e in &els {
            if *e != "Physical" {
                add(format!("+1 to Level of all {e} Spell Skills"));
            }
        }
    }
    if c.flag("projectile") {
        add("25% increased Projectile Damage".into());
        add("+1 to Level of all Projectile Skills".into());
    }
    if c.flag("melee") {
        add("25% increased Melee Damage".into());
        add("+1 to Level of all Melee Skills".into());
    }
    if c.flag("area") {
        add("20% increased Area of Effect".into());
    }
    if c.flag("minion") {
        crate::army::probe_lines().into_iter().for_each(|x| add(x.into()));
    }
    add("+50 to maximum Life".into());
    if stats.g("EnergyShield") > 20.0 {
        add("+40 to maximum Energy Shield".into());
    }
    if stats.g("Armour") > 50.0 {
        add("+150 to Armour".into());
    }
    if stats.g("Evasion") > 50.0 {
        add("+150 to Evasion Rating".into());
    }
    for e in ["Fire", "Cold", "Lightning"] {
        add(format!("+20% to {e} Resistance"));
    }
    add("10% increased Movement Speed".into());
    l
}

/// Turn probe results into PoB-measured item weights for the item engine (0–10 per stat template).
pub fn probe_weights(lines: &[String], res: &Probes, gd: Option<&GameData>, level: f64) -> HashMap<String, f64> {
    let mut unit: HashMap<String, f64> = HashMap::new();
    for (i, line) in lines.iter().enumerate() {
        let t = templ(line);
        if res_vector(&t.key, 1.0).is_some() {
            continue; // resistances are handled by the capped-resistance model
        }
        let Some(r) = res.lines.get(i) else { continue };
        let v = value_of(r, &res.base) + crate::army::room(r, &res.base);
        let tv = if t.value != 0.0 { t.value } else { 1.0 };
        let rf = gd.and_then(|g| g.max_at(&t.key, None, level).or_else(|| g.max_at(&t.key, None, 100.0))).unwrap_or(tv);
        let u = v.max(0.0) * (rf / tv);
        unit.insert(t.key.clone(), u);
        if let Some(e) = t.key.strip_prefix("adds # to # ").and_then(|s| s.strip_suffix(" damage to attacks")) {
            if !e.contains(' ') {
                unit.insert(format!("adds # to # {e} damage"), u); // weapon-local flat damage behaves similarly
            }
        }
    }
    let max = unit.values().copied().fold(1e-6, f64::max);
    unit.into_iter().map(|(k, v)| (k, (10.0 * v / max).min(10.0))).collect()
}

#[cfg(test)]
mod balance_tests {
    use super::{weight_of, Balance, Play};
    #[test]
    fn hardcore_doubles_whatever_was_picked() {
        let w = |hardcore, balance, build| weight_of(Play { hardcore, balance }, build);
        for (b, soft) in [(Balance::Build, 0.65), (Balance::Damage, 0.5), (Balance::Even, 0.8), (Balance::Safer, 1.2)] {
            assert_eq!((w(false, b, 0.65), w(true, b, 0.65)), (soft, soft * 2.0));
        }
        assert_eq!(weight_of(Play::default(), 0.8), 0.8);
    }
}
