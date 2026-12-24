//! The brain: one ordered plan for this character. Every step is measured by Path of Building *on top of the steps before
//! it*, so the numbers add up (three separate "+30%" tips rarely make +90%). Free things you can do now come first.
//!
//! The UI only reads `BrainPlan`; `think` does the searching (see `think` for how).
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::assess::{article, list, tidy, Delta, Tab};
use crate::assistant::group_text;
use crate::combat::value_of;
use crate::decline::{No, Part};
use crate::engine::{ideal_text, without_each};
use crate::model::{Analysis, Capabilities, Details, Gem, IdealItem, Stats};

/// ascendancy, jewels, weapon set points, charms and flasks
#[path = "brain_more.rs"]
mod more;
pub use more::check_engine;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StepKind {
    /// spend unspent passive points
    Points,
    /// refund weak passives and spend them better
    Respec,
    /// raise gem levels you already qualify for
    Gems,
    /// change support gems
    Supports,
    /// wear something you already own (backpack / kept items)
    Wear,
    /// find / craft / buy a better item for a slot
    Gear,
    /// spend ascendancy points
    Ascend,
    /// a jewel for a socket you have, or can reach
    Jewel,
    /// charms and flasks
    Utility,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cost {
    /// can be done right now for nothing
    Free,
    /// gold (respec)
    Gold(f64),
    /// costs nothing, but comes with your next level-ups (passive points you don't have yet)
    Later,
    /// has to be found, crafted or bought first
    Find,
}

impl Step {
    /// Does it change a number? What an ascendancy passive, a charm or a flask does may not be in Path of Building's.
    pub fn measured(&self) -> bool {
        !matches!(self.kind, StepKind::Ascend | StepKind::Utility) || self.gain.value.abs() >= 0.003
    }
    fn add_note(&mut self, t: Option<String>) {
        if let Some(t) = t {
            self.note = Some(match self.note.take() { Some(x) => format!("{x} {t}"), None => t });
        }
    }
}
#[derive(Clone, Debug)]
pub struct Step {
    /// stable across runs for the same advice ("points", "gear-Weapon 1", …)
    pub id: String,
    pub kind: StepKind,
    pub cost: Cost,
    /// imperative, short: "Spend 4 points toward Full Salvo"
    pub title: String,
    /// one sentence: why this, why now
    pub why: String,
    /// concrete instructions, in order ("Allocate Advanced Munitions", "Replace Ice Bite II with …")
    pub how: Vec<String>,
    /// something to know that isn't an instruction
    pub note: Option<String>,
    /// measured gain on top of the previous steps
    pub gain: Delta,
    /// whole character after this step
    pub after: Stats,
    /// passives to highlight on the tree, in the order to take them
    pub nodes: Vec<i64>,
    /// equipment slot, for Wear / Gear
    pub slot: Option<String>,
    pub tab: crate::assess::Tab,
    /// ways to get it done, the best one first (Gear: craft on what you wear, craft a new one, buy). Empty = `how` says it all.
    pub ways: Vec<Way>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WayKind {
    /// currency on the item you wear
    CraftWorn,
    /// currency on a fresh base
    CraftNew,
    Buy,
}
/// One way to get a step done.
#[derive(Clone, Debug)]
pub struct Way {
    pub kind: WayKind,
    /// imperative, short: "Use a Lesser Essence of the Body on your Expert Vest"
    pub title: String,
    /// what to do, in order
    pub how: Vec<String>,
    /// chance that it ends up better than what you wear, 0..1. None = certain (an essence's stat), or nothing is known
    pub chance: Option<f64>,
    /// the chance rests on an assumption (the game keeps how often each stat rolls to itself): show it as "roughly"
    pub estimate: bool,
    /// what a typical success gives, on top of the steps before
    pub gain: Option<Delta>,
    /// Exalted Orbs, when known
    pub price: Option<f64>,
    /// the orbs, runes and essences it uses, in order, with how many of each
    pub takes: Vec<(String, f64)>,
    /// what they go on: the item you wear, or the base to get in white
    pub on: String,
}

/// Advice you turned down: a step id, or a finer name for what it was about ("gear-Weapon 1", "unique-<name>", …).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Declined {
    pub id: String,
    /// what it said, to show in the list of things you turned down
    pub title: String,
    pub why: DeclineWhy,
    pub at: i64,
    /// your level then
    pub level: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeclineWhy {
    /// not until you bring it back
    Never,
    /// ask again after a few levels
    Later,
    /// too expensive or can't find one: ask again after a few levels, and prefer other ways until then
    CantGet,
}

/// The fight the plan should get you ready for.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct BossFight {
    pub name: String,
    pub area: String,
    pub area_level: f64,
    /// how much of its damage is of each type: ("Physical" | "Fire" | "Cold" | "Lightning" | "Chaos", share), adding up to 1
    pub damage: Vec<(String, f64)>,
}

/// What holds the character back, backed by a measurement.
#[derive(Clone, Debug)]
pub struct Insight {
    /// "Your crit is wasted"
    pub title: String,
    /// "You have 9% crit chance; +100% critical damage would give only +2% damage."
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct BrainPlan {
    /// character now
    pub now: Stats,
    /// after every Free step
    pub free: Stats,
    /// after every step
    pub full: Stats,
    /// in the order to do them
    pub steps: Vec<Step>,
    pub insights: Vec<Insight>,
    /// what each step changes and what can be turned down about it, by step id (see learn.rs)
    pub asks: Vec<crate::learn::Ask>,
    /// the fight it gets you ready for
    pub boss: Option<BossFight>,
    /// it's a plan for maps (`Request::maps`)
    pub maps: Option<crate::maps::Maps>,
    /// slot → the rare it looks for there and the character with it, where that isn't the one of its analysis: see `share_out`
    pub rares: BTreeMap<String, (IdealItem, Stats)>,
    /// Path of Building calculations run for this plan, and how long it took
    pub evals: usize,
    pub ms: u64,
}

impl BrainPlan {
    /// What can be turned down about a step.
    pub fn about(&self, s: &Step) -> Vec<Part> {
        self.asks.iter().find(|a| a.id == s.id).map(|a| a.about.clone()).filter(|p| !p.is_empty()).unwrap_or_else(|| vec![Part::new(&s.id, &s.title)])
    }
}

/// What `think` needs besides the analysis.
#[derive(Clone, Debug, Default)]
pub struct Context {
    /// passive points the character can spend now
    pub unspent: i64,
    /// items owned but not worn, as PoB item text
    pub owned: Vec<String>,
    /// skip trade suggestions
    pub ssf: bool,
    pub gold_per_point: f64,
    /// advice turned down that still counts (the caller leaves out what has run out)
    pub declined: Vec<Declined>,
    /// get ready for this fight first
    pub boss: Option<BossFight>,
    /// what crafting costs, and how much you want to spend
    pub market: crate::craftplan::Market,
    /// how much of what the plan looked for your finds gave, when that's clearly less than all (0.5..1): see learn.rs
    pub luck: Option<f64>,
}

// ───────── how it works ─────────
// 1. `Lab` measures hypothetical characters with PoB (`Bridge.evalPlan`), in short batches so item checks aren't held up.
// 2. Each search proposes a `Change` on top of what earlier searches settled: gem levels, items you own, unspent points,
//    supports, respec, next points, gear.
// 3. `think` puts the changes in order (free first, then the most useful, easy ones with a head start) and
//    measures the whole sequence once more, from scratch: every step's gain is on top of the steps before it.

/// A hypothetical difference from the character as it is.
#[derive(Clone, Debug, Default)]
struct Change {
    add: Vec<i64>,
    remove: Vec<i64>,
    /// attribute to choose on "+5 to any attribute" passives
    attr: BTreeMap<i64, &'static str>,
    /// what to choose on ascendancy passives that have several
    choice: BTreeMap<i64, String>,
    /// passives taken with the points of one weapon set
    set: BTreeMap<i64, i64>,
    items: BTreeMap<String, String>,
    /// (skill group, gem) positions in the character's details → level
    levels: BTreeMap<(usize, usize), f64>,
    /// the main skill's supports, all of them
    supports: Option<Vec<Gem>>,
}
impl Change {
    fn nodes(add: &[i64], remove: &[i64], g: &Graph, pick: &HashMap<i64, &'static str>) -> Change {
        let attr = add.iter().filter(|i| g.get(**i).map_or(false, |n| n.attr)).map(|i| (*i, pick.get(i).copied().unwrap_or("Strength"))).collect();
        Change { add: add.to_vec(), remove: remove.to_vec(), attr, ..Default::default() }
    }
    fn item(slot: &str, raw: &str) -> Change {
        Change { items: [(slot.to_string(), raw.to_string())].into(), ..Default::default() }
    }
    /// this, then `o` on top
    fn and(&self, o: &Change) -> Change {
        let mut c = self.clone();
        c.add.extend(o.add.iter().filter(|i| !self.add.contains(i)));
        c.remove.extend(o.remove.iter().filter(|i| !self.remove.contains(i)));
        c.attr.extend(o.attr.iter().map(|(k, v)| (*k, *v)));
        c.choice.extend(o.choice.clone());
        c.set.extend(o.set.iter().map(|(k, v)| (*k, *v)));
        c.items.extend(o.items.clone());
        c.levels.extend(o.levels.clone());
        if o.supports.is_some() {
            c.supports = o.supports.clone();
        }
        c
    }
    /// Skill groups that differ from the character's, as PoB text by group index.
    fn groups(&self, you: &Details) -> BTreeMap<String, String> {
        let main = main_group(you);
        let mut out = BTreeMap::new();
        for (gi, g) in you.groups.iter().enumerate() {
            let swap = self.supports.as_ref().filter(|_| Some(gi) == main);
            if swap.is_none() && !self.levels.keys().any(|k| k.0 == gi) {
                continue;
            }
            let mut gems: Vec<Gem> = g.gems.iter().enumerate().map(|(i, x)| Gem { level: self.levels.get(&(gi, i)).copied().unwrap_or(x.level), ..x.clone() }).collect();
            if let Some(s) = swap {
                gems.retain(|x| !x.support);
                gems.extend(s.iter().cloned());
            }
            out.insert((g.index as i64).to_string(), group_text(&gems, None));
        }
        out
    }
    fn json(&self, you: &Details, over: Option<&Change>) -> Value {
        let mut groups = self.groups(you);
        if let Some(o) = over {
            let base = o.groups(you);
            groups.retain(|k, v| base.get(k) != Some(v));
        }
        let attr: BTreeMap<String, &str> = self.attr.iter().map(|(k, v)| (k.to_string(), *v)).chain(self.choice.iter().map(|(k, v)| (k.to_string(), v.as_str()))).collect();
        let set: BTreeMap<String, i64> = self.set.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        json!({ "add": self.add, "remove": self.remove, "attr": attr, "set": set, "items": self.items, "groups": groups })
    }
}

pub fn main_group(you: &Details) -> Option<usize> {
    you.groups.iter().position(|g| g.main && g.active().is_some()).or_else(|| you.groups.iter().position(|g| g.active().is_some() && !g.from_item))
}

/// What PoB said about one character, for every plan made of it: with resistances first or more damage, or once more after some
/// advice was turned down. Kept for as long as PoB holds the character (`Assistant::measured`).
#[derive(Default)]
pub struct Measured {
    /// `Change::key` → (stats, the off-hand came off)
    stats: HashMap<String, (Option<Stats>, bool)>,
    /// function and arguments → answer
    answers: HashMap<String, Value>,
}

/// Runs PoB calculations for one character. The engine also serves item checks while you play: calls stay short
/// (~`BATCH_MS`) and the lock is given up between them.
struct Lab<'a> {
    svc: &'a crate::service::Services,
    key: String,
    you: &'a Details,
    evals: usize,
    /// how many of them were known from another plan
    reused: usize,
    longest_ms: f64,
    per_ms: f64,
    t0: std::time::Instant,
    /// for each change of the last `measure`: the off-hand came off, because the weapon needs both hands
    off_hand_off: Vec<bool>,
    /// advice turned down
    no: No,
    /// see `Context.luck`
    luck: f64,
    /// asked before every calculation: true = nobody wants it any more
    stop: Option<&'a dyn Fn() -> bool>,
    /// worked out on the side: everybody else goes first
    aside: bool,
    /// what was measured already: the same character comes up again and again (a winner is settled, a sequence measured once more)
    seen: HashMap<String, (Option<Stats>, bool)>,
}
/// Without a main skill PoB calculates a bare default attack; no advice should be about that.
pub fn without_damage(mut s: Stats) -> Stats {
    s.0.retain(|k, _| !["FullDPS", "CombinedDPS", "TotalDPS", "TotalDot"].contains(&k.as_str()));
    s
}
const BATCH_MS: f64 = 80.0;
const STOPPED: &str = "stopped";
impl<'a> Lab<'a> {
    fn new(svc: &'a crate::service::Services, a: &'a Analysis) -> anyhow::Result<Self> {
        let key = a.key.clone().ok_or_else(|| anyhow::anyhow!("no character"))?;
        Ok(Lab { svc, key, you: &a.you().details, evals: 0, reused: 0, longest_ms: 0.0, per_ms: 6.0, t0: std::time::Instant::now(), off_hand_off: vec![], no: No::default(), luck: 1.0, stop: None, aside: false, seen: HashMap::new() })
    }
    /// What was measured of this character already, also for another plan of it. "stale" when the engine holds someone else.
    fn known(&self) -> anyhow::Result<Arc<Mutex<Measured>>> {
        if self.stop.map_or(false, |stop| stop()) {
            anyhow::bail!(STOPPED);
        }
        self.svc.assistant.measured(&self.key).ok_or_else(|| anyhow::anyhow!("stale"))
    }
    /// `call` for what is the same every time as long as it's the same character.
    fn ask(&self, f: &str, args: Value) -> anyhow::Result<Value> {
        let (known, k) = (self.known()?, format!("{f} {args}"));
        if let Some(v) = known.lock().unwrap().answers.get(&k) {
            return Ok(v.clone());
        }
        let v = self.call(f, args)?;
        known.lock().unwrap().answers.insert(k, v.clone());
        Ok(v)
    }
    fn call(&self, f: &str, args: Value) -> anyhow::Result<Value> {
        if self.stop.map_or(false, |stop| stop()) {
            anyhow::bail!(STOPPED);
        }
        if self.aside {
            std::thread::sleep(std::time::Duration::from_millis(1)); // whoever waits for the engine goes first
        }
        self.svc.assistant.call_on(&self.key, f, args)
    }
    fn secs(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }
    /// Refinements are given up after this many calculations; the plan is good, not perfect. Counted, not timed: the same character
    /// gets the same plan whether the game runs or not. The clock is only for a computer that's far too slow.
    fn enough(&self) -> bool {
        self.evals > SOFT_EVALS || self.secs() > LAST_SECS
    }
    /// Every change measured on its own on top of `on`. `None` = PoB couldn't do it.
    fn measure(&mut self, on: &Change, changes: &[Change]) -> anyhow::Result<Vec<Option<Stats>>> {
        let keys: Vec<String> = changes.iter().map(|c| on.and(c).key(self.you)).collect();
        let mut new: Vec<usize> = vec![];
        for (i, k) in keys.iter().enumerate() {
            if !self.seen.contains_key(k) && !new.iter().any(|j| keys[*j] == *k) {
                new.push(i);
            }
        }
        if !new.is_empty() {
            // (known from another plan counts as calculated, too: the plan must not depend on which one came first, see `enough`)
            let known = self.known()?;
            new.retain(|i| {
                let Some(x) = known.lock().unwrap().stats.get(&keys[*i]).cloned() else { return true };
                self.seen.insert(keys[*i].clone(), x);
                self.evals += 1;
                self.reused += 1;
                false
            });
            let got = self.calculate(on, &new.iter().map(|i| &changes[*i]).collect::<Vec<_>>())?;
            let got: Vec<_> = new.into_iter().map(|i| keys[i].clone()).zip(got).collect();
            known.lock().unwrap().stats.extend(got.iter().cloned());
            self.seen.extend(got);
        }
        let all: Vec<&(Option<Stats>, bool)> = keys.iter().map(|k| &self.seen[k]).collect();
        self.off_hand_off = all.iter().map(|x| x.1).collect();
        Ok(all.into_iter().map(|x| x.0.clone()).collect())
    }
    /// (stats, the off-hand came off) of each.
    fn calculate(&mut self, on: &Change, changes: &[&Change]) -> anyhow::Result<Vec<(Option<Stats>, bool)>> {
        let mut out = Vec::with_capacity(changes.len());
        let common = on.json(self.you, None);
        let idle = main_group(self.you).is_none();
        let mut i = 0;
        while i < changes.len() {
            let n = ((BATCH_MS / self.per_ms) as usize).clamp(4, 80).min(changes.len() - i);
            let cases: Vec<Value> = changes[i..i + n].iter().map(|c| on.and(c).json_delta(self.you, on, c)).collect();
            let t = std::time::Instant::now();
            let r = self.call("evalPlan", json!({ "common": common, "cases": cases }))?;
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            self.longest_ms = self.longest_ms.max(ms);
            // react at once to slow cases, slowly to fast ones
            let per = ms / n as f64;
            self.per_ms = if per > self.per_ms { per } else { self.per_ms * 0.5 + per * 0.5 };
            let got = r["results"].as_array().cloned().unwrap_or_default();
            for k in 0..n {
                let s: Option<Stats> = got.get(k).filter(|v| v.is_object()).and_then(|v| serde_json::from_value(v.clone()).ok());
                out.push((if idle { s.map(without_damage) } else { s }, r["offHandOff"][(k + 1).to_string()] == true));
            }
            self.evals += n;
            i += n;
            if i < changes.len() {
                std::thread::sleep(std::time::Duration::from_millis(1)); // let a waiting item check in
            }
        }
        Ok(out)
    }
    fn one(&mut self, on: &Change, c: &Change) -> anyhow::Result<Option<Stats>> {
        Ok(self.measure(on, std::slice::from_ref(c))?.pop().flatten())
    }
}
impl Change {
    /// The same for the same change, however it came about.
    fn key(&self, you: &Details) -> String {
        let mut c = self.clone();
        c.add.sort_unstable();
        c.remove.sort_unstable();
        c.json(you, None).to_string()
    }
    /// The JSON of `extra` alone, for a case that runs on top of `on` (self = both together).
    fn json_delta(&self, you: &Details, on: &Change, extra: &Change) -> Value {
        let mut v = extra.json(you, None);
        v["groups"] = json!(self.json(you, Some(on))["groups"]);
        v
    }
}

// ───────── what a character is worth ─────────

const ATTRS: [(&str, &str, &str); 3] = [("Str", "ReqStr", "Strength"), ("Dex", "ReqDex", "Dexterity"), ("Int", "ReqInt", "Intelligence")];

/// How many points of each attribute are missing for what you use.
fn short_of(s: &Stats) -> [f64; 3] {
    ATTRS.map(|(a, r, _)| (s.g(r) - s.g(a)).max(0.0))
}
fn spirit_short(s: &Stats) -> f64 {
    s.get("SpiritUnreserved").map_or(0.0, |v| (-v).max(0.0))
}
/// Not to be had at any price: it stops something from working, or in maps it costs a resistance (`maps::keeps_caps`).
pub fn breaks(after: &Stats, before: &Stats) -> bool {
    stops(after, before) || !crate::maps::keeps_caps(after, before)
}
/// Would `after` stop something from working that works now (attribute requirements, spirit), or need an item that can't be
/// put on (`Needs…`: its own attributes don't count for that)?
fn stops(after: &Stats, before: &Stats) -> bool {
    let (a, b) = (short_of(after), short_of(before));
    (0..3).any(|i| a[i] > b[i] + 0.01 || after.get(&format!("Needs{}", ATTRS[i].0)).is_some()) || spirit_short(after) > spirit_short(before) + 0.01
}
/// How often you use the main skill in a second: all the time, or for minions often enough to keep them up.
fn uses(s: &Stats) -> f64 {
    let most = s.g("Speed");
    s.get("MinionCasts").map_or(most, |m| m.min(most))
}
/// How long `pool` lasts when a second takes this much more than it brings, up to 20 (enough: fights pause, flasks refill it).
fn lasts(pool: f64, net: f64) -> f64 {
    if net <= 0.1 { 20.0 } else { (pool.max(0.0) / net).min(20.0) }
}
/// How long half of your life lasts while attacking, when the skill is paid with it. With less than that the next hit is the last.
fn life_lasts(s: &Stats) -> f64 {
    lasts(s.get("LifeUnreserved").unwrap_or(s.g("Life")) / 2.0, s.g("LifeCost") * uses(s) - s.g("LifeRegenRecovery"))
}
/// How long you can keep attacking with a full pool of what the skill costs, in seconds, up to 20.
fn mana_lasts(s: &Stats) -> f64 {
    lasts(s.get("ManaUnreserved").unwrap_or(s.g("Mana")), s.g("ManaCost") * uses(s) - s.g("ManaRegenRecovery")).min(life_lasts(s))
}
/// A pool of mana that's empty sooner than this (seconds) stops you from attacking in a normal fight.
const DRY: f64 = 10.0;
/// value_of, plus two things it doesn't see: what meeting a missed requirement is worth (PoB ignores that the item or gem
/// is switched off), and having the mana to keep attacking. Getting ready for a boss: surviving that fight, too (boss.rs). In maps:
/// resistances (maps.rs).
pub fn worth(after: &Stats, before: &Stats) -> f64 {
    let mana = |s: &Stats| 0.01 * mana_lasts(s) + 0.03 * mana_lasts(s).min(DRY);
    let mut v = value_of(after, before) + crate::boss::worth_of_fight(after, before) + crate::maps::worth_of_maps(after, before) + mana(after) - mana(before) + 0.5 * crate::army::room(after, before);
    let (a, b) = (short_of(after), short_of(before));
    for i in 0..3 {
        if b[i] > 0.0 {
            // almost enough still leaves the skill or item switched off
            v += 0.3 * (1.0 - a[i] / b[i]).clamp(-1.0, 1.0) + if a[i] <= 0.0 { 0.3 } else { 0.0 };
        }
    }
    let (sa, sb) = (spirit_short(after), spirit_short(before));
    if sb > 0.0 {
        v += 0.1 * (1.0 - sa / sb).clamp(-1.0, 1.0) + if sa <= 0.0 { 0.1 } else { 0.0 };
    }
    v
}
/// What a change is worth when there's no fight to get ready for.
fn lasting(after: &Stats, before: &Stats) -> f64 {
    let _none = crate::boss::aim(None);
    worth(after, before)
}
fn fixes(after: &Stats, before: &Stats) -> bool {
    let (a, b) = (short_of(after), short_of(before));
    (0..3).any(|i| b[i] > 0.0 && a[i] <= 0.0) || (spirit_short(before) > 0.0 && spirit_short(after) <= 0.0)
}

// ───────── passive tree ─────────

#[derive(Clone, Debug, Default, Deserialize)]
pub struct GNode {
    #[serde(deserialize_with = "crate::model::de_id")]
    pub id: i64,
    #[serde(default, deserialize_with = "crate::model::de_str")]
    pub name: String,
    #[serde(default, rename = "type", deserialize_with = "crate::model::de_str")]
    pub ty: String,
    #[serde(default, deserialize_with = "crate::model::de_ids")]
    pub links: Vec<i64>,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    pub sd: Vec<String>,
    #[serde(default)]
    pub attr: bool,
    #[serde(default)]
    pub alloc: bool,
    /// doesn't cost a point (campaign rewards, granted)
    #[serde(default)]
    pub free: bool,
    /// weapon set (0 = both)
    #[serde(default, deserialize_with = "crate::model::de_num")]
    pub set: f64,
    /// PoB couldn't read every line
    #[serde(default)]
    pub partial: bool,
}
/// The part of the tree within reach, plus what is allocated.
pub struct Graph {
    nodes: Vec<GNode>,
    at: HashMap<i64, usize>,
    links: Vec<Vec<usize>>,
}
impl Graph {
    pub fn new(nodes: Vec<GNode>) -> Graph {
        let at: HashMap<i64, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let mut links: Vec<Vec<usize>> = nodes.iter().map(|n| n.links.iter().filter_map(|l| at.get(l).copied()).collect()).collect();
        for i in 0..links.len() {
            for j in links[i].clone() {
                if !links[j].contains(&i) {
                    links[j].push(i);
                }
            }
        }
        links.iter_mut().for_each(|l| l.sort_by_key(|i| nodes[*i].id)); // PoB lists them in no fixed order
        Graph { nodes, at, links }
    }
    pub fn get(&self, id: i64) -> Option<&GNode> {
        self.at.get(&id).map(|i| &self.nodes[*i])
    }
    fn allocated(&self) -> HashSet<i64> {
        self.nodes.iter().filter(|n| n.alloc).map(|n| n.id).collect()
    }
    /// Allocated passives that lose their connection to the class start without `gone` (`gone` included).
    pub fn dependents(&self, alloc: &HashSet<i64>, gone: &HashSet<i64>) -> HashSet<i64> {
        let mut seen: HashSet<i64> = HashSet::new();
        let mut q: Vec<usize> = (0..self.nodes.len()).filter(|i| self.nodes[*i].ty == "ClassStart" && self.nodes[*i].alloc).collect();
        while let Some(i) = q.pop() {
            if !seen.insert(self.nodes[i].id) {
                continue;
            }
            q.extend(self.links[i].iter().copied().filter(|j| {
                let id = self.nodes[*j].id;
                alloc.contains(&id) && !gone.contains(&id) && !seen.contains(&id)
            }));
        }
        alloc.iter().copied().filter(|id| gone.contains(id) || (!seen.contains(id) && self.get(*id).map_or(false, |n| !n.free))).collect()
    }
    /// The best ways to spend up to `n` points when every passive is worth `score` (absent = can't be taken), by the
    /// number of points: `out[k]` = sets of k passives, best first, each in an order they can be taken.
    ///
    /// Beam search: a move is a whole path to some passive worth having, so a strong notable behind weak ones is found.
    pub fn best_sets(&self, from: &HashSet<i64>, score: &HashMap<i64, f64>, n: usize, width: usize) -> Vec<Vec<(f64, Vec<i64>)>> {
        let sc: Vec<Option<f64>> = self.nodes.iter().map(|x| score.get(&x.id).copied().filter(|_| !from.contains(&x.id))).collect();
        let roots: Vec<usize> = (0..self.nodes.len()).filter(|i| from.contains(&self.nodes[*i].id) && self.nodes[*i].set == 0.0).collect();
        let mut beams: Vec<Vec<(f64, Vec<usize>)>> = vec![vec![]; n + 1];
        beams[0].push((0.0, vec![]));
        let mut seen: HashSet<Vec<usize>> = HashSet::new();
        for k in 0..=n {
            let mut cur = std::mem::take(&mut beams[k]);
            cur.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            cur.truncate(width);
            if k < n {
                for (v, picks) in &cur {
                    for (gain, path) in self.moves(&roots, picks, &sc, n - k) {
                        let mut all = picks.clone();
                        all.extend(&path);
                        let mut id = all.clone();
                        id.sort_unstable();
                        if seen.insert(id) {
                            beams[all.len()].push((v + gain, all));
                        }
                    }
                }
            }
            beams[k] = cur;
        }
        beams.into_iter().map(|b| b.into_iter().map(|(v, p)| (v, p.into_iter().map(|i| self.nodes[i].id).collect())).collect()).collect()
    }
    /// Shortest paths (≤ `max` points) from the tree plus `picks` to every passive worth something; among equally short
    /// ones the most valuable. At most 30, best value per point first.
    fn moves(&self, roots: &[usize], picks: &[usize], sc: &[Option<f64>], max: usize) -> Vec<(f64, Vec<usize>)> {
        const NONE: usize = usize::MAX;
        let mut dist = vec![NONE; self.nodes.len()];
        let mut acc = vec![0.0; self.nodes.len()];
        let mut prev = vec![NONE; self.nodes.len()];
        let mut layer: Vec<usize> = roots.iter().chain(picks).copied().collect();
        layer.iter().for_each(|i| dist[*i] = 0);
        let mut found = vec![];
        for d in 1..=max {
            let mut next = vec![];
            for &u in &layer {
                for &v in &self.links[u] {
                    let Some(s) = sc[v] else { continue };
                    if dist[v] < d {
                        continue;
                    }
                    let a = acc[u] + s;
                    if dist[v] == NONE {
                        dist[v] = d;
                        next.push(v);
                    } else if a <= acc[v] {
                        continue;
                    }
                    acc[v] = a;
                    prev[v] = u;
                }
            }
            found.extend(next.iter().copied().filter(|v| sc[*v].map_or(false, |s| s > 0.0) && acc[*v] > 0.0));
            layer = next;
        }
        found.sort_by(|a, b| (acc[*b] / dist[*b] as f64).total_cmp(&(acc[*a] / dist[*a] as f64)).then(self.nodes[*a].id.cmp(&self.nodes[*b].id)));
        found
            .into_iter()
            .take(30)
            .map(|v| {
                let mut path = vec![v];
                let mut u = v;
                while dist[prev[u]] > 0 {
                    u = prev[u];
                    path.push(u);
                }
                path.reverse();
                (acc[v], path)
            })
            .collect()
    }
    /// Passives that can be reached with `max` points through the ones in `any`.
    fn within(&self, from: &HashSet<i64>, any: &HashMap<i64, f64>, max: usize) -> HashSet<i64> {
        let mut seen: HashSet<i64> = from.clone();
        let mut layer: Vec<usize> = (0..self.nodes.len()).filter(|i| from.contains(&self.nodes[*i].id) && self.nodes[*i].set == 0.0).collect();
        let mut out = HashSet::new();
        for _ in 0..max {
            let mut next = vec![];
            for j in layer.iter().flat_map(|i| &self.links[*i]) {
                let id = self.nodes[*j].id;
                if any.contains_key(&id) && seen.insert(id) {
                    out.insert(id);
                    next.push(*j);
                }
            }
            layer = next;
        }
        out
    }
    /// The same passives in the order to take them: always connected, the most useful per point first.
    pub fn order(&self, from: &HashSet<i64>, set: &[i64], score: &HashMap<i64, f64>) -> Vec<i64> {
        let only: HashMap<i64, f64> = set.iter().map(|i| (*i, score.get(i).copied().unwrap_or(0.0))).collect();
        let sc: Vec<Option<f64>> = self.nodes.iter().map(|n| only.get(&n.id).copied()).collect();
        let roots: Vec<usize> = (0..self.nodes.len()).filter(|i| from.contains(&self.nodes[*i].id) && self.nodes[*i].set == 0.0).collect();
        let mut picks: Vec<usize> = vec![];
        while picks.len() < set.len() {
            let left: Vec<Option<f64>> = sc.iter().enumerate().map(|(i, s)| s.filter(|_| !picks.contains(&i))).collect();
            let path = self.moves(&roots, &picks, &left, set.len()).into_iter().next().map(|m| m.1).or_else(|| {
                // nothing left with value of its own: any connected one
                (0..self.nodes.len()).find(|i| left[*i].is_some() && self.links[*i].iter().any(|j| roots.contains(j) || picks.contains(j))).map(|i| vec![i])
            });
            match path {
                Some(p) => picks.extend(p),
                None => break,
            }
        }
        picks.into_iter().map(|i| self.nodes[i].id).collect()
    }
    /// Shortest path to `to` from the tree (`to` included), for "what if I took X".
    pub fn path_to(&self, from: &HashSet<i64>, to: i64) -> Option<Vec<i64>> {
        let free: HashMap<i64, f64> = self.nodes.iter().filter(|n| !from.contains(&n.id) && !n.free && (n.ty != "Keystone" || n.id == to)).map(|n| (n.id, if n.id == to { 1.0 } else { 0.0 })).collect();
        if from.contains(&to) {
            return Some(vec![]);
        }
        let sc: Vec<Option<f64>> = self.nodes.iter().map(|x| free.get(&x.id).copied()).collect();
        let roots: Vec<usize> = (0..self.nodes.len()).filter(|i| from.contains(&self.nodes[*i].id) && self.nodes[*i].set == 0.0).collect();
        let t = *self.at.get(&to)?;
        self.moves(&roots, &[], &sc, 40).into_iter().find(|m| m.1.last() == Some(&t)).map(|m| m.1.into_iter().map(|i| self.nodes[i].id).collect())
    }
}

/// A line that takes something away or limits when the rest works.
fn drawback(line: &str) -> bool {
    let l = line.to_lowercase();
    ["cannot", "can't", "reduced", " less ", "lose ", "sacrifice", "usable", "require", "reflected", "instead", "no longer", "only ", "trigger", "consume"].iter().any(|w| l.contains(w))
}

struct Tree {
    g: Graph,
    alloc: HashSet<i64>,
    /// the target build's passives (empty without one, or when it's for another class)
    plan: HashSet<i64>,
    /// turned down as something to go for, but fine to walk over
    soft: HashSet<i64>,
}
impl Tree {
    /// The same tree without the passives that were turned down.
    fn without(self, no: &No) -> Tree {
        let mut nodes = self.g.nodes;
        let soft = no.prune(&mut nodes);
        Tree { g: Graph::new(nodes), soft, ..self }
    }
}
/// What single passives are worth on top of some state.
#[derive(Clone, Default)]
struct Scores {
    solo: HashMap<i64, f64>,
    /// the attribute to choose on attribute passives
    attr: HashMap<i64, &'static str>,
}
impl Scores {
    /// Stick to the target build: its passives count in full, others only connect (and will have to be refunded later).
    fn on_build(&self, t: &Tree) -> HashMap<i64, f64> {
        self.solo.iter().map(|(i, v)| (*i, if t.plan.contains(i) && !t.soft.contains(i) { v + ON_BUILD } else { v.min(0.0) - OFF_BUILD })).collect()
    }
}
const ON_BUILD: f64 = 0.002;
const OFF_BUILD: f64 = 0.015;

/// Passives in reach, each measured alone on top of `on`. Passives with the same text are measured once.
fn score_passives(lab: &mut Lab, on: &Change, now: &Stats, t: &Tree, reach: &HashSet<i64>) -> anyhow::Result<Scores> {
    let mut kinds: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    let mut out = Scores::default();
    for n in t.g.nodes.iter().filter(|n| reach.contains(&n.id)) {
        let planned = t.plan.contains(&n.id);
        // Keystones change how the whole character works, often in ways the numbers don't show: only the build's own.
        // Same for passives with a drawback PoB can't read.
        if !planned && (n.ty == "Keystone" || (n.partial && n.sd.iter().any(|l| drawback(l)))) {
            continue;
        }
        if n.ty == "Socket" || (n.sd.is_empty() || t.soft.contains(&n.id)) && !n.attr {
            out.solo.insert(n.id, 0.0);
            continue;
        }
        kinds.entry(if n.attr { "attribute".into() } else { format!("{}|{}", n.ty, n.sd.join("|")) }).or_default().push(n.id);
    }
    let mut cases = vec![];
    let mut what: Vec<(&Vec<i64>, Option<&'static str>)> = vec![];
    for (k, ids) in &kinds {
        let first = ids[0];
        if k == "attribute" {
            for (_, _, a) in ATTRS {
                cases.push(Change { add: vec![first], attr: [(first, a)].into(), ..Default::default() });
                what.push((ids, Some(a)));
            }
        } else {
            cases.push(Change { add: vec![first], ..Default::default() });
            what.push((ids, None));
        }
    }
    let res = lab.measure(on, &cases)?;
    let mut attr: Vec<(f64, &'static str)> = vec![];
    for ((ids, a), s) in what.iter().zip(res) {
        let v = s.map_or(0.0, |s| worth(&s, now));
        let v = if v.abs() < 1e-5 { 0.0 } else { v };
        match a {
            Some(a) => attr.push((v, a)),
            None => out.solo.extend(ids.iter().map(|i| (*i, v))),
        }
    }
    if let Some(ids) = kinds.get("attribute") {
        // no attribute helps by itself: the one you have least to spare of
        attr.sort_by(|a, b| b.0.total_cmp(&a.0));
        let spare = |a: &str| ATTRS.iter().find(|x| x.2 == a).map_or(0.0, |x| if now.g(x.1) > 0.0 { now.g(x.0) - now.g(x.1) } else { 1e9 });
        let best = if attr.first().map_or(false, |a| a.0 > 1e-4) { attr[0] } else { ATTRS.iter().map(|x| (0.0, x.2)).min_by(|a, b| spare(a.1).total_cmp(&spare(b.1))).unwrap() };
        for i in ids {
            out.solo.insert(*i, if t.soft.contains(i) { best.0.min(0.0) } else { best.0 });
            out.attr.insert(*i, best.1);
        }
    }
    Ok(out)
}

struct Spent {
    order: Vec<i64>,
    change: Change,
    after: Stats,
    value: f64,
}
/// Which size wins: all points used, or the best return per point.
#[derive(Clone, Copy, PartialEq)]
enum Aim {
    Most,
    PerPoint,
}

/// The best use of up to `n` points on top of `on` (whose character is `now`; `gone` = passives being refunded with it).
/// Candidates come from the beam search with single-passive scores; the best of them are measured whole, then the rest of
/// the winner is searched again with its first part taken, because passives change each other's worth.
fn spend(lab: &mut Lab, on: &Change, now: &Stats, t: &Tree, gone: &[i64], s: &Scores, on_build: bool, n: usize, aim: Aim, tries: usize) -> anyhow::Result<Option<Spent>> {
    let mut from: HashSet<i64> = t.alloc.iter().copied().filter(|i| !gone.contains(i)).collect();
    from.extend(on.add.iter().copied());
    from.retain(|i| !on.remove.contains(i));
    let banned: HashSet<i64> = gone.iter().chain(&on.remove).copied().collect();
    let scores = |s: &Scores| -> HashMap<i64, f64> {
        let mut m = if on_build { s.on_build(t) } else { s.solo.clone() };
        m.retain(|i, _| !banned.contains(i));
        m
    };
    let sc = scores(s);
    let extra = |ids: &[i64]| -> f64 { if on_build { ids.iter().map(|i| if t.plan.contains(i) { ON_BUILD } else { -OFF_BUILD }).sum() } else { 0.0 } };
    let rank = |v: f64, k: usize| if aim == Aim::PerPoint { v / (k as f64 + 1.0) } else { v };
    let mut best: Option<(f64, f64, Vec<i64>, Stats)> = None;
    let consider = |lab: &mut Lab, sets: Vec<Vec<i64>>, best: &mut Option<(f64, f64, Vec<i64>, Stats)>| -> anyhow::Result<()> {
        let cases: Vec<Change> = sets.iter().map(|x| Change::nodes(x, gone, &t.g, &s.attr)).collect();
        for (ids, r) in sets.into_iter().zip(lab.measure(on, &cases)?) {
            let Some(r) = r.filter(|r| !breaks(r, now)) else { continue };
            let v = worth(&r, now) + extra(&ids);
            let k = rank(v, ids.len());
            if best.as_ref().map_or(true, |b| k > b.0 + 1e-6) {
                *best = Some((k, v, ids, r));
            }
        }
        Ok(())
    };
    let sets = t.g.best_sets(&from, &sc, n, 60);
    let pick: Vec<Vec<i64>> = match aim {
        Aim::Most => sets.iter().enumerate().rev().filter(|x| x.0 > 0 && !x.1.is_empty()).take(2).enumerate().flat_map(|(i, x)| x.1.iter().take(if i == 0 { tries } else { tries / 3 + 1 }).map(|p| p.1.clone()).collect::<Vec<_>>()).collect(),
        Aim::PerPoint => sets.iter().enumerate().filter(|x| x.0 >= 1).flat_map(|x| x.1.iter().take(tries / 3 + 2).map(|p| p.1.clone()).collect::<Vec<_>>()).collect(),
    };
    consider(lab, pick, &mut best)?;
    let Some(b) = best.clone() else { return Ok(None) };
    // take the winner's first branch, look again at what's best after it
    let order = t.g.order(&from, &b.2, &sc);
    let first = order.iter().position(|i| sc.get(i).copied().unwrap_or(0.0) > 0.005).map_or(order.len(), |p| p + 1);
    if first < order.len() && !lab.enough() {
        let head: Vec<i64> = order[..first].to_vec();
        let on2 = on.and(&Change::nodes(&head, gone, &t.g, &s.attr));
        if let Some(mid) = lab.one(&on2, &Change::default())? {
            let mut top: Vec<(f64, i64)> = sc.iter().filter(|x| *x.1 > 0.0 && !head.contains(x.0)).map(|x| (*x.1, *x.0)).collect();
            top.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            let reach: HashSet<i64> = top.iter().take(90).map(|x| x.1).collect();
            let again = score_passives(lab, &on2, &mid, t, &reach)?;
            let mut s2 = s.clone();
            s2.solo.extend(again.solo);
            let mut from2 = from.clone();
            from2.extend(head.iter().copied());
            let sets = t.g.best_sets(&from2, &scores(&s2), n - first, 40);
            let pick = sets.iter().enumerate().skip(1).rev().filter(|x| !x.1.is_empty()).take(if aim == Aim::Most { 1 } else { 9 }).flat_map(|x| x.1.iter().take(8).map(|p| head.iter().chain(&p.1).copied().collect::<Vec<i64>>()).collect::<Vec<_>>()).collect();
            consider(lab, pick, &mut best)?;
        }
    }
    let (_, _, ids, after) = best.unwrap();
    let order = t.g.order(&from, &ids, &sc);
    let value = worth(&after, now);
    Ok(Some(Spent { change: Change::nodes(&order, gone, &t.g, &s.attr), order, after, value }))
}
/// See `Lab::enough`.
const SOFT_EVALS: usize = 1500;
const LAST_SECS: f64 = 20.0;

/// Refund branches that do little and spend the points better, if it's clearly worth the gold.
struct Respec {
    gone: Vec<i64>,
    spent: Spent,
}
fn respec(lab: &mut Lab, on: &Change, now: &Stats, t: &Tree, s: &Scores, on_build: bool) -> anyhow::Result<(Option<Respec>, HashMap<i64, f64>)> {
    // what each passive you have does by itself (branches first need this, and it shows what is wasted)
    let have: Vec<i64> = {
        let mut v: Vec<i64> = t.g.nodes.iter().filter(|n| n.alloc && !n.free && n.set == 0.0 && n.ty != "ClassStart").map(|n| n.id).collect();
        v.sort_unstable();
        v
    };
    let cases: Vec<Change> = have.iter().map(|i| Change { remove: vec![*i], ..Default::default() }).collect();
    let alone: HashMap<i64, f64> = have.iter().copied().zip(lab.measure(on, &cases)?).filter_map(|(i, r)| r.map(|r| (i, worth(now, &r)))).collect();

    // a branch = a passive and everything hanging on it; never the build's passives or jewel sockets
    let mut branches: Vec<(HashSet<i64>, f64)> = vec![];
    for i in &have {
        let b = t.g.dependents(&t.alloc, &HashSet::from([*i]));
        let fixed = |x: &i64| t.plan.contains(x) || on.remove.contains(x) || t.g.get(*x).map_or(true, |n| n.ty == "Socket" || n.set != 0.0);
        if b.len() <= 5 && !b.iter().any(fixed) {
            let loss = b.iter().map(|x| alone.get(x).copied().unwrap_or(0.0)).sum();
            branches.push((b, loss));
        }
    }
    branches.retain(|b| b.1 / b.0.len() as f64 <= 0.012 && !lab.no.has("respec"));
    branches.sort_by(|a, b| (a.1 / a.0.len() as f64).total_cmp(&(b.1 / b.0.len() as f64)).then_with(|| b.0.len().cmp(&a.0.len())).then_with(|| a.0.iter().min().cmp(&b.0.iter().min())));
    if std::env::var_os("POE2_TRACE").is_some() {
        for i in have.iter().filter(|i| !t.plan.contains(i)) {
            eprintln!("[brain] not in build: {} alone {:.4} dependents {}", counted(t, &[*i]), alone.get(i).copied().unwrap_or(0.0), t.g.dependents(&t.alloc, &HashSet::from([*i])).len());
        }
        for b in &branches {
            eprintln!("[brain] refundable: {} (loses {:.4})", counted(t, &b.0.iter().copied().collect::<Vec<_>>()), b.1);
        }
    }
    let mut best: Option<(f64, Respec)> = None;
    let mut gone: HashSet<i64> = HashSet::new();
    let mut tried = 0;
    for (b, _) in branches {
        if b.is_subset(&gone) {
            continue;
        }
        let mut next: HashSet<i64> = gone.union(&b).copied().collect();
        if next.len() > 6 || tried >= 6 || lab.enough() {
            break;
        }
        // points taken earlier in the plan may hang on these passives
        let with: HashSet<i64> = t.alloc.iter().chain(&on.add).copied().collect();
        next = t.g.dependents(&with, &next);
        if next.iter().any(|x| on.add.contains(x) || t.plan.contains(x)) || next.len() > 6 {
            continue;
        }
        gone = next;
        tried += 1;
        let mut ids: Vec<i64> = gone.iter().copied().collect();
        ids.sort_unstable();
        if let Some(sp) = spend(lab, on, now, t, &ids, s, on_build, ids.len(), Aim::Most, 10)? {
            if std::env::var_os("POE2_TRACE").is_some() {
                eprintln!("[brain] respec {} -> {}: {:.3}", counted(t, &ids), counted(t, &sp.order), sp.value);
            }
            // gold is worth something, and so is not having to fiddle with it
            let net = sp.value - 0.004 * ids.len() as f64;
            if sp.value >= 0.03 && sp.value / ids.len() as f64 >= 0.01 && best.as_ref().map_or(true, |x| net > x.0 + 0.003) {
                best = Some((net, Respec { gone: ids, spent: sp }));
            }
        }
    }
    Ok((best.map(|b| b.1), alone))
}

// ───────── supports ─────────

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Support {
    #[serde(deserialize_with = "crate::model::de_str")]
    name: String,
    #[serde(deserialize_with = "crate::model::de_num")]
    tier: f64,
    lineage: bool,
    #[serde(deserialize_with = "crate::model::de_vec")]
    family: Vec<String>,
    #[serde(deserialize_with = "crate::model::de_num")]
    cost: f64,
    #[serde(deserialize_with = "crate::model::de_vec")]
    lines: Vec<String>,
    /// lines PoB can't calculate
    #[serde(deserialize_with = "crate::model::de_vec")]
    unknown: Vec<String>,
}
impl Support {
    fn same_family(&self, o: &Support) -> bool {
        self.name == o.name || self.family.iter().any(|f| o.family.contains(f))
    }
}
/// The highest support tier you can expect to have at a level. PoB's data has no level requirement for supports, so this
/// is a rule of thumb; owning a higher tier overrules it.
fn tier_at(level: f64) -> f64 {
    match level as i64 {
        i64::MIN..=13 => 1.0,
        14..=27 => 2.0,
        28..=44 => 3.0,
        45..=59 => 4.0,
        _ => 5.0,
    }
}
/// Why a support's calculated bonus can't be trusted for this character, if it can't.
fn trap(s: &Support, caps: &Capabilities) -> Option<&'static str> {
    let all = s.lines.join(" ").replace('\n', " ").to_lowercase();
    let says = |w: &str| all.contains(w);
    if s.unknown.iter().any(|l| drawback(&l.replace('\n', " "))) {
        return Some("has a condition or drawback that isn't in the numbers");
    }
    if (caps.freeze || caps.chill) && says("cannot cause freeze") {
        return Some("stops you from freezing, which your damage counts on");
    }
    if (caps.freeze || caps.chill || caps.shock || caps.ignite) && says("cannot inflict elemental ailments") {
        return Some("stops the freeze, chill, shock or ignite your damage counts on");
    }
    if caps.ignite && says("cannot ignite") {
        return Some("stops the ignite your damage counts on");
    }
    if (caps.shock && says("cannot shock")) || (caps.chill && says("cannot chill")) {
        return Some("stops an effect your damage counts on");
    }
    if says("consume") || says("glory") || says("combo") || says("flask charge") || says("infusion") {
        return Some("needs something you won't always have");
    }
    None
}
/// Only strong when you stand next to the enemy: fine if the build says so.
fn close_range(s: &Support) -> bool {
    s.lines.iter().any(|l| l.replace('\n', " ").contains("metre"))
}
/// Things a support does that a damage number doesn't show.
fn utility(s: &Support) -> Option<&str> {
    s.lines.iter().map(|l| l.as_str()).find(|l| {
        let l = l.to_lowercase();
        ["additional projectile", "chain", "fork", "pierce", "area of effect", "leech", "duration", "knock", "stun", "pin"].iter().any(|w| l.contains(w)) && !drawback(&l)
    })
}

struct SupportSwap {
    gems: Vec<Gem>,
    add: Vec<Support>,
    /// (name, what else it did)
    remove: Vec<(String, Option<String>)>,
    slots: usize,
    skill: String,
    left_out: Vec<(String, &'static str)>,
}
fn supports(lab: &mut Lab, req: &crate::assistant::Request, a: &Analysis, on: &Change, now: &Stats) -> anyhow::Result<Option<SupportSwap>> {
    let you = lab.you;
    let Some(gi) = main_group(you) else { return Ok(None) };
    let g = &you.groups[gi];
    let Some(active) = g.active().filter(|_| !g.from_item) else { return Ok(None) };
    let current: Vec<Gem> = g.gems.iter().filter(|x| x.support && !x.name.is_empty()).cloned().collect();
    let slots = crate::assistant::sockets_from_account(req.character_json.as_deref()).get(&active.name).copied().unwrap_or(current.len().max(2)).max(current.len()).min(5);
    let r = lab.ask("supportCandidates", json!({}))?;
    let all: Vec<Support> = serde_json::from_value(r["supports"].clone())?;
    let info = |n: &str| all.iter().find(|s| s.name == n);
    // supports the target build uses on this skill
    let planned: HashSet<&str> = a.plan.iter().flat_map(|p| &p.details.groups).filter(|x| x.active().map_or(false, |k| k.name == active.name)).flat_map(|x| &x.gems).filter(|x| x.support).map(|x| x.name.as_str()).collect();
    let owned: HashSet<&str> = you.groups.iter().flat_map(|x| &x.gems).filter(|x| x.support).map(|x| x.name.as_str()).collect();
    let tier = owned.iter().filter_map(|n| info(n)).map(|s| s.tier).fold(tier_at(a.level()), f64::max);
    let none = Capabilities::default();
    let caps = a.combat.as_ref().map(|c| &c.capabilities).unwrap_or(&none);
    let mut left_out = vec![];
    let no = lab.no.clone();
    let cands: Vec<&Support> = all
        .iter()
        .filter(|s| {
            if current.iter().any(|c| c.name == s.name) {
                return true;
            }
            let usable = owned.contains(s.name.as_str()) || (s.tier >= 1.0 && s.tier <= tier && !s.lineage);
            if !usable || no.has(&format!("support-{}", s.name)) {
                return false;
            }
            if let Some(why) = trap(s, caps) {
                left_out.push((s.name.clone(), why));
                return false;
            }
            !close_range(s) || planned.contains(s.name.as_str())
        })
        .collect();
    // near ties: what you already use, then what the build uses, then the cheaper one
    let nudge = |s: &Support| -> f64 {
        let has = |w: &str| s.lines.iter().any(|l| l.replace('\n', " ").contains(w));
        f64::from(current.iter().any(|c| c.name == s.name) as u8) * 0.015 + f64::from(planned.contains(s.name.as_str()) as u8) * 0.015 - s.cost.max(0.0) / 20.0 * 0.005 - if has("Movement Speed penalty") { 0.04 } else { 0.0 }
    };
    let gem = |s: &Support| current.iter().find(|c| c.name == s.name).cloned().unwrap_or(Gem { name: s.name.clone(), level: 1.0, support: true, enabled: true, ..Default::default() });
    let set = |x: &[&Support]| Change { supports: Some(x.iter().map(|s| gem(s)).collect()), ..Default::default() };
    let value = |r: &Option<Stats>, x: &[&Support]| r.as_ref().filter(|r| !breaks(r, now)).map(|r| worth(r, now) + x.iter().map(|s| nudge(s)).sum::<f64>());

    // greedy: add the support that helps most, then try to swap each one out
    let mut chosen: Vec<&Support> = vec![];
    let mut best_v = f64::MIN;
    let mut pool = cands.clone();
    while chosen.len() < slots {
        let tries: Vec<Vec<&Support>> = pool.iter().filter(|s| !chosen.iter().any(|c| c.same_family(s))).map(|s| chosen.iter().copied().chain([*s]).collect()).collect();
        let res = lab.measure(on, &tries.iter().map(|t| set(t)).collect::<Vec<_>>())?;
        let mut ranked: Vec<(f64, &Vec<&Support>)> = tries.iter().zip(&res).filter_map(|(t, r)| value(r, t).map(|v| (v, t))).collect();
        ranked.sort_by(|x, y| y.0.total_cmp(&x.0));
        let Some(top) = ranked.first() else { break };
        if !chosen.is_empty() && top.0 <= best_v + 0.002 {
            break;
        }
        best_v = top.0;
        let next = top.1.clone();
        if chosen.is_empty() {
            pool = ranked.iter().take(45).map(|x| *x.1.last().unwrap()).collect();
        }
        chosen = next;
    }
    for pass in 0..2 {
        let mut better = false;
        for i in 0..chosen.len() {
            if lab.enough() {
                break;
            }
            let rest: Vec<&Support> = chosen.iter().enumerate().filter(|x| x.0 != i).map(|x| *x.1).collect();
            let tries: Vec<Vec<&Support>> = pool.iter().take(30).filter(|s| !rest.iter().any(|c| c.same_family(s)) && s.name != chosen[i].name).map(|s| rest.iter().copied().chain([*s]).collect()).collect();
            let res = lab.measure(on, &tries.iter().map(|t| set(t)).collect::<Vec<_>>())?;
            for (t, r) in tries.iter().zip(&res) {
                if let Some(v) = value(r, t).filter(|v| *v > best_v + 0.002) {
                    best_v = v;
                    chosen = t.clone();
                    better = true;
                }
            }
        }
        if !better || pass == 1 {
            break;
        }
    }
    // undo swaps that hardly matter: every change is work, and what you have may do things a damage number doesn't show
    loop {
        let out: Vec<&Support> = current.iter().filter(|c| !chosen.iter().any(|s| s.name == c.name)).filter_map(|c| info(&c.name)).collect();
        let new: Vec<usize> = (0..chosen.len()).filter(|i| !current.iter().any(|c| c.name == chosen[*i].name)).collect();
        let mut tries: Vec<(Vec<&Support>, f64)> = vec![];
        for o in &out {
            for i in &new {
                let mut t = chosen.clone();
                t[*i] = o;
                if (0..t.len()).all(|x| (0..x).all(|y| !t[x].same_family(t[y]))) {
                    tries.push((t, if utility(o).is_some() { 0.05 } else { 0.015 }));
                }
            }
        }
        if tries.is_empty() {
            break;
        }
        let here = lab.one(on, &set(&chosen))?;
        let Some(hv) = here.as_ref().map(|r| worth(r, now)) else { break };
        let res = lab.measure(on, &tries.iter().map(|t| set(&t.0)).collect::<Vec<_>>())?;
        let back = tries.iter().zip(&res).filter_map(|(t, r)| r.as_ref().filter(|r| !breaks(r, now)).map(|r| (hv - worth(r, now), t))).filter(|(loss, t)| *loss < t.1).min_by(|x, y| x.0.total_cmp(&y.0));
        match back {
            Some((_, t)) => chosen = t.0.clone(),
            None => break,
        }
    }
    let add: Vec<Support> = chosen.iter().filter(|s| !current.iter().any(|c| c.name == s.name)).map(|s| (*s).clone()).collect();
    if add.is_empty() {
        return Ok(None);
    }
    let remove = current.iter().filter(|c| !chosen.iter().any(|s| s.name == c.name)).map(|c| (c.name.clone(), info(&c.name).and_then(|s| utility(s)).map(String::from))).collect();
    Ok(Some(SupportSwap { gems: chosen.iter().map(|s| gem(s)).collect(), add, remove, slots, skill: active.name.clone(), left_out }))
}

// ───────── gems, items ─────────

/// Every gem as high as you can use it, without outgrowing your attributes. Returns the levels and what had to wait.
fn gem_levels(lab: &mut Lab, on: &Change, now: &Stats) -> anyhow::Result<(Change, Vec<String>)> {
    let you = lab.you;
    let main = main_group(you);
    let mut ups: Vec<((usize, usize), f64, f64)> = vec![];
    for (gi, g) in you.groups.iter().enumerate().filter(|x| !x.1.from_item) {
        for (i, x) in g.gems.iter().enumerate().filter(|x| x.1.can_level() && !x.1.name.is_empty() && !lab.no.has(&format!("gem-{}", x.1.name))) {
            ups.push(((gi, i), x.level, x.max_level.unwrap_or(x.level)));
        }
    }
    ups.sort_by_key(|u| (Some(u.0 .0) != main, u.0));
    let lift = |list: &[((usize, usize), f64)]| Change { levels: list.iter().copied().collect(), ..Default::default() };
    let all: Vec<((usize, usize), f64)> = ups.iter().map(|u| (u.0, u.2)).collect();
    if all.is_empty() {
        return Ok((Change::default(), vec![]));
    }
    if lab.one(on, &lift(&all))?.map_or(false, |r| !breaks(&r, now)) {
        return Ok((lift(&all), vec![]));
    }
    let mut ok: Vec<((usize, usize), f64)> = vec![];
    let mut waits = vec![];
    for (at, from, to) in ups {
        let steps: Vec<f64> = (1..=6).map(|k| to - (k - 1) as f64).filter(|l| *l > from).collect();
        let cases: Vec<Change> = steps.iter().map(|l| lift(&[ok.clone(), vec![(at, *l)]].concat())).collect();
        let res = lab.measure(on, &cases)?;
        let fit = steps.iter().zip(&res).find(|(_, r)| r.as_ref().map_or(false, |r| !breaks(r, now))).map(|x| *x.0);
        if let Some(l) = fit {
            ok.push((at, l));
        }
        if fit != Some(to) {
            let need = res.first().and_then(|r| r.as_ref()).and_then(|r| {
                let s = short_of(r);
                (0..3).filter(|i| s[*i] > 0.0).max_by(|x, y| s[*x].total_cmp(&s[*y])).map(|i| format!("{:.0} {}", r.g(ATTRS[i].1), ATTRS[i].2))
            });
            let name = &you.groups[at.0].gems[at.1].name;
            waits.push(match need {
                Some(n) => format!("{name} can go to level {to:.0} once you have {n}."),
                None => format!("{name} has to wait: you don't have the spirit for a higher level."),
            });
        }
    }
    Ok((lift(&ok), waits))
}

struct Owned {
    raw: String,
    item: crate::model::ItemSummary,
    slots: Vec<String>,
}
/// Put an item on. An off-hand that can't stay next to it comes off as a part of the change.
fn put_on(slot: &str, raw: &str, off_hand_off: bool) -> Change {
    let mut c = Change::item(slot, raw);
    if off_hand_off {
        c.items.insert("Weapon 2".into(), String::new());
    }
    c
}
/// Items you own that are worth wearing now, one slot at a time, each on top of the ones before.
fn wear(lab: &mut Lab, on: &Change, now: &Stats, level: f64, texts: &[String]) -> anyhow::Result<Vec<(String, Owned, Change)>> {
    let mut own: Vec<Owned> = vec![];
    for raw in texts.iter().take(60) {
        let raw = raw.replace('\r', "");
        if own.iter().any(|o| o.raw == raw) {
            continue;
        }
        let c = lab.svc.assistant.compare(&lab.key, &raw)?;
        lab.evals += c.results.len();
        if c.error.is_some() || c.item.req.level > level || lab.no.has(&format!("wear-{}", c.item.display_name())) {
            continue;
        }
        let slots: Vec<String> = c.results.iter().filter(|r| r.valid && r.current.as_ref().map_or(true, |x| x.name != c.item.name)).map(|r| r.slot.clone()).collect();
        if !slots.is_empty() {
            own.push(Owned { raw, item: c.item, slots });
        }
    }
    let mut out = vec![];
    let (mut on, mut now) = (on.clone(), now.clone());
    let mut used: HashSet<String> = HashSet::new();
    while !own.is_empty() && out.len() < 4 {
        let tries: Vec<(usize, String)> = own.iter().enumerate().flat_map(|(i, o)| o.slots.iter().filter(|s| !used.contains(*s)).map(move |s| (i, s.clone()))).collect();
        let res = lab.measure(&on, &tries.iter().map(|(i, s)| Change::item(s, &own[*i].raw)).collect::<Vec<_>>())?;
        let top = tries.into_iter().zip(res).zip(&lab.off_hand_off).filter_map(|((t, r), off)| r.filter(|r| !breaks(r, &now)).map(|r| (worth(&r, &now), t, r, *off))).max_by(|x, y| x.0.total_cmp(&y.0));
        let Some((_, (i, slot), r, off)) = top.filter(|t| t.0 >= 0.01) else { break };
        let o = own.remove(i);
        let ch = put_on(&slot, &o.raw, off);
        on = on.and(&ch);
        now = r;
        used.insert(slot.clone());
        out.push((slot, o, ch));
    }
    Ok(out)
}

/// Items you own that beat what you wear (after everything in `on`), but need a higher level. Knowing that saves a purchase.
fn waiting(lab: &mut Lab, a: &Analysis, on: &Change, now: &Stats, texts: &[String], gear: &mut [Draft]) -> anyhow::Result<Vec<Insight>> {
    let level = a.level();
    let mut best: BTreeMap<String, (f64, crate::model::ItemSummary, Stats)> = BTreeMap::new();
    for raw in texts.iter().take(60) {
        let raw = raw.replace('\r', "");
        let c = lab.svc.assistant.compare(&lab.key, &raw)?;
        lab.evals += c.results.len();
        if c.error.is_some() || c.item.req.level <= level || c.item.req.level > level + 20.0 {
            continue;
        }
        for r in c.results.iter().filter(|r| r.valid) {
            if let Some(s) = lab.one(on, &Change::item(&r.slot, &raw))? {
                let v = worth(&s, now);
                if v >= 0.08 && best.get(&r.slot).map_or(true, |b| v > b.0) {
                    best.insert(r.slot.clone(), (v, c.item.clone(), s));
                }
            }
        }
    }
    let mut v: Vec<_> = best.into_iter().collect();
    v.sort_by(|x, y| y.1 .0.total_cmp(&x.1 .0));
    let mut names: HashSet<String> = HashSet::new();
    Ok(v.into_iter()
        .filter(|x| names.insert(x.1 .1.name.clone())) // a ring counts for one hand
        .take(2)
        .map(|(slot, (_, i, s))| {
            let d = crate::assess::delta(&s, now);
            let (n, lv, word) = (i.display_name(), i.req.level, slot_word(&slot, Some(&i.ty)));
            let gives = if d.dps_pct >= d.ehp_pct { format!("{:.0}% more damage", d.dps_pct) } else { format!("{:.0}% more tankiness", d.ehp_pct) };
            if let Some(g) = gear.iter_mut().find(|g| lv - level <= 6.0 && g.step.slot.as_deref() == Some(slot.as_str())) {
                g.step.add_note(Some(format!("You already have {n} for level {lv:.0}, so don't spend much here.")));
            }
            Insight { title: format!("Keep {n} for level {lv:.0}"), text: format!("It beats the {word} you wear: {gives}. You're {:.0} level{} away.", (lv - level).ceil(), if lv - level > 1.0 { "s" } else { "" }) }
        })
        .collect())
}

enum Target {
    /// a rare: what to look for, all of it, most useful first
    Rare(IdealItem, Vec<String>),
    /// a unique from the target build
    Unique(crate::model::ItemSummary),
}
/// "+20–25 to maximum Life and 21–26% increased Evasion Rating"
pub fn affix_words(a: &crate::model::Affix) -> String {
    tidy(&a.text).replace(" / ", " and ")
}
/// (slot, what it is, item text) of the uniques your build wears, you don't, and could by now.
fn build_uniques(lab: &Lab, a: &Analysis) -> Vec<(String, crate::model::ItemSummary, String)> {
    let (Some(p), Some(d)) = (&a.plan, &a.divergence) else { return vec![] };
    // rares in a build are endgame wishes; uniques are the same item at any level
    let fits = |slot: &String, i: &crate::model::ItemSummary| i.rarity == "UNIQUE" && i.req.level <= a.level() && d.plan_items.contains_key(slot) && a.you().details.items.get(slot).map_or(true, |c| c.summary.name != i.name) && !lab.no.unique(&i.display_name(), slot);
    p.details.items.iter().filter(|(slot, it)| fits(slot, &it.summary)).map(|(slot, it)| (slot.clone(), it.summary.clone(), it.raw.clone())).collect()
}
/// What to look for next: the slot that adds most on top of everything so far, then the next… None of `taken`.
fn gear(lab: &mut Lab, on: &Change, now: &Stats, a: &Analysis, max: usize, taken: &[String]) -> anyhow::Result<Vec<(String, Target, Change)>> {
    let level = a.level();
    let mut opts: Vec<(String, Option<crate::model::ItemSummary>, String)> = vec![];
    if let Some(l) = &a.items {
        for (slot, e) in &l.slots {
            if let Some(i) = e.by_itself().filter(|i| i.base.req_level <= level && !lab.no.rare(slot)) {
                opts.push((slot.clone(), None, ideal_text(i, level)));
            }
        }
    }
    opts.extend(build_uniques(lab, a).into_iter().map(|(slot, u, raw)| (slot, Some(u), raw)));
    opts.retain(|o| !taken.contains(&o.0));
    let mut out = vec![];
    let (mut on, mut now) = (on.clone(), now.clone());
    while out.len() < max && !opts.is_empty() {
        let res = lab.measure(&on, &opts.iter().map(|o| Change::item(&o.0, &o.2)).collect::<Vec<_>>())?;
        // a unique of the build is one search away, a perfect rare is not (and how close to it your finds came is known, after a few)
        let luck = lab.luck;
        let top = opts.iter().zip(res).zip(&lab.off_hand_off).enumerate().filter_map(|(i, ((o, r), off))| r.filter(|r| !breaks(r, &now) && crate::boss::holds_up(r, &now)).map(|r| (if o.1.is_some() { worth(&r, &now) + 0.05 } else { worth(&r, &now) * luck }, i, r, *off))).max_by(|x, y| x.0.total_cmp(&y.0));
        let Some((_, i, r, off)) = top.filter(|t| t.0 >= 0.03 * luck) else { break };
        let (slot, unique, raw) = opts[i].clone();
        opts.retain(|o| o.0 != slot && unique.as_ref().map_or(true, |u| o.1.as_ref().map_or(true, |x| x.name != u.name)));
        let ch = put_on(&slot, &raw, off);
        let target = match unique {
            Some(u) => Target::Unique(u),
            None => {
                let i = a.items.as_ref().unwrap().slots[&slot].by_itself().cloned().unwrap();
                let want = most_useful(lab, &on, &slot, &i, &r, level)?;
                Target::Rare(i, want)
            }
        };
        on = on.and(&ch);
        now = r;
        out.push((slot, target, ch));
    }
    Ok(out)
}

/// Its stats in words, the ones that matter most first: how much worse it is without each. `with`: the character that has it on.
fn most_useful(lab: &mut Lab, on: &Change, slot: &str, i: &IdealItem, with: &Stats, level: f64) -> anyhow::Result<Vec<String>> {
    let res = lab.measure(on, &without_each(i, level).iter().map(|t| Change::item(slot, t)).collect::<Vec<_>>())?;
    let mut by: Vec<(f64, usize)> = res.into_iter().enumerate().map(|(k, s)| (s.map_or(0.0, |s| worth(with, &s)), k)).collect();
    by.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
    Ok(by.iter().map(|x| affix_words(&i.affixes[x.1])).collect())
}
/// The rares for a slot that make most of the character with `on`: what is worth most, and the same with the resistances that are still
/// needed before everything else. With the character that has each on.
fn rares_for(lab: &mut Lab, a: &Analysis, on: &Change, slot: &str) -> anyhow::Result<Vec<(IdealItem, Stats)>> {
    let level = a.level();
    let Some((e, base)) = a.items.as_ref().and_then(|l| l.slots.get(slot)).and_then(|e| Some((e, &e.by_itself()?.base))) else { return Ok(vec![]) };
    let text = |k: &[usize]| Change::item(slot, &crate::engine::rare_text(base, &k.iter().map(|k| &e.choice[*k]).collect::<Vec<_>>(), level));
    let cases: Vec<Change> = std::iter::once(text(&[])).chain((0..e.choice.len()).map(|k| text(&[k]))).collect();
    let mut res = lab.measure(on, &cases)?.into_iter();
    let Some(bare) = res.next().flatten() else { return Ok(vec![]) };
    let each: Vec<Option<Stats>> = res.collect();
    let of = |f: &dyn Fn(&Stats) -> f64| each.iter().map(|s| s.as_ref().map_or(0.0, f)).collect::<Vec<f64>>();
    let prefix: Vec<bool> = e.choice.iter().map(|x| x.ty == "Prefix").collect();
    let fill = |s: &Stats| crate::maps::closed(s, &bare);
    let tries: Vec<IdealItem> = [of(&|s| worth(s, &bare)), of(&|s| worth(s, &bare) + if fill(s) >= 1.0 { 1.0 + fill(s) } else { 0.0 })]
        .iter()
        .map(|w| IdealItem { base: base.clone(), affixes: crate::engine::best_stats(w, &prefix).0.into_iter().map(|k| e.choice[k].clone()).collect() })
        .collect();
    let res = lab.measure(on, &tries.iter().map(|i| Change::item(slot, &ideal_text(i, level))).collect::<Vec<_>>())?;
    Ok(tries.into_iter().zip(res).filter_map(|(i, r)| Some((i, r?))).collect())
}
/// Still short, and none of the rares on offer helps: each was chosen for what the character misses today, and where several resistances
/// are equally low they all bring the same ones. So the slots that are left get theirs chosen again, on top of everything so far. The
/// one worth most of those that close something, which goes into `rares` with the character that has it alone. None of `taken`, and
/// with `gentle` only what is `cheap`.
fn closing(lab: &mut Lab, a: &Analysis, on: &Change, now: &Stats, taken: &[String], gentle: bool, rares: &mut BTreeMap<String, (IdealItem, Stats)>) -> anyhow::Result<Option<(String, Target, Change)>> {
    let level = a.level();
    let open: Vec<&String> = a.items.iter().flat_map(|l| &l.slots).filter(|(s, e)| !taken.contains(s) && !lab.no.rare(s) && e.by_itself().map_or(false, |i| i.base.req_level <= level)).map(|x| x.0).collect();
    let mut best: Option<(f64, &String, IdealItem, Stats)> = None;
    for slot in open {
        for (i, r) in rares_for(lab, a, on, slot)? {
            let v = worth(&r, now);
            if v >= 0.03 && best.as_ref().map_or(true, |b| v > b.0) && crate::maps::closes_some(&r, now) && (!gentle || cheap(&r, now)) && !breaks(&r, now) && crate::boss::holds_up(&r, now) {
                best = Some((v, slot, i, r));
            }
        }
    }
    let Some((_, slot, i, r)) = best else { return Ok(None) };
    let raw = ideal_text(&i, level);
    lab.one(on, &Change::item(slot, &raw))?;
    let c = put_on(slot, &raw, lab.off_hand_off.first().copied().unwrap_or(false));
    let want = most_useful(lab, on, slot, &i, &r, level)?;
    if let Some(s) = lab.one(&Change::default(), &c)? {
        rares.insert(slot.clone(), (i.clone(), s));
    }
    Ok(Some((slot.clone(), Target::Rare(i, want), c)))
}
/// In maps each rare was chosen for what the character misses today, so all of them together bring more resistance than counts.
/// Chosen again, one at a time with the others on: where they cover a resistance already, there's room for another stat. What they
/// close together stays closed. Returns the ones that changed, and the character with each of them alone.
fn share_out(lab: &mut Lab, a: &Analysis, st: &State, picks: &mut [(String, Target, Change)]) -> anyhow::Result<BTreeMap<String, (IdealItem, Stats)>> {
    let level = a.level();
    let mut out = BTreeMap::new();
    let mut left: Vec<usize> = (0..picks.len()).filter(|n| matches!(picks[*n].1, Target::Rare(..))).collect();
    loop {
        let mut best: Option<(f64, usize, IdealItem, Stats)> = None;
        for n in left.iter().copied() {
            let (Target::Rare(old, _), slot) = (&picks[n].1, &picks[n].0) else { continue };
            let others = picks.iter().enumerate().filter(|x| x.0 != n).fold(st.on.clone(), |c, x| c.and(&x.1 .2));
            let Some(with) = lab.one(&others, &Change::item(slot, &ideal_text(old, level)))?.filter(|w| crate::maps::wasted(w) >= crate::maps::CLEAR) else { continue };
            for (i, r) in rares_for(lab, a, &others, slot)? {
                let v = worth(&r, &with);
                if v >= 0.01 && best.as_ref().map_or(true, |b| v > b.0) && !breaks(&r, &with) && crate::boss::holds_up(&r, &with) {
                    best = Some((v, n, i, r));
                }
            }
        }
        let Some((_, n, i, r)) = best else { return Ok(out) };
        left.retain(|x| *x != n);
        let (slot, raw) = (picks[n].0.clone(), ideal_text(&i, level));
        let others = picks.iter().enumerate().filter(|x| x.0 != n).fold(st.on.clone(), |c, x| c.and(&x.1 .2));
        let want = most_useful(lab, &others, &slot, &i, &r, level)?;
        picks[n].2.items.insert(slot.clone(), raw.clone());
        picks[n].1 = Target::Rare(i.clone(), want);
        if let Some(s) = lab.one(&Change::default(), &Change::item(&slot, &raw))? {
            out.insert(slot, (i, s));
        }
    }
}

// ───────── putting it together ─────────

struct Draft {
    step: Step,
    change: Change,
    /// keep even if the gain is tiny (points lying around, a requirement fixed)
    keep: bool,
    /// keep even without any gain and in a long plan: it says itself why there's no number
    always: bool,
    /// makes it come earlier (> 1) or later in the plan than its gain says
    weight: f64,
    /// only possible after the step with this id
    after: Option<&'static str>,
    /// what can be turned down about it (see decline.rs)
    about: Vec<Part>,
    /// the rare it looks for. `change` may be what a craft typically gives instead: see gear_ways
    wish: Option<Change>,
    /// what gear_ways has to say about it, for the note
    said: Option<String>,
    /// only there for a resistance that's short: see `earns`, and `cheap` for a rare
    resist: bool,
}
impl Draft {
    /// It still does what it's there for.
    fn earns(&self, after: &Stats, before: &Stats) -> bool {
        !self.resist || (crate::maps::closes_some(after, before) && !crate::maps::raised(after, before).is_empty())
    }
    /// It asks for a rare, which won't be as good as the one it was measured with.
    fn rare(&self) -> bool {
        self.about.iter().any(|p| p.id.starts_with("gear-"))
    }
}
fn draft(id: impl Into<String>, kind: StepKind, cost: Cost, tab: Tab, title: String, why: String, how: Vec<String>, change: Change) -> Draft {
    let id: String = id.into();
    let about = vec![Part::new(&id, &title)];
    Draft { about, step: Step { id, kind, cost, title, why, how, note: None, gain: Delta::default(), after: Stats::default(), nodes: change.add.clone(), slot: None, tab, ways: vec![] }, change, keep: false, always: false, weight: 1.0, after: None, wish: None, said: None, resist: false }
}

static LATEST: Mutex<Option<(String, Arc<BrainPlan>)>> = Mutex::new(None);
/// The last finished plan, if it is for this analysis (for the coach).
pub fn latest(key: Option<&str>) -> Option<Arc<BrainPlan>> {
    LATEST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|l| Some(l.0.as_str()) == key).map(|l| l.1.clone())
}

/// The plan changed after it was made (a price was found).
pub fn set_latest(key: &str, p: &Arc<BrainPlan>) {
    *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = Some((key.to_string(), p.clone()));
}
/// What the last plan was asked for, finished or not.
static ASKED: Mutex<Option<(String, Context)>> = Mutex::new(None);
pub fn asked(key: Option<&str>) -> Option<Context> {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|l| Some(l.0.as_str()) == key).map(|l| l.1.clone())
}

/// The passive tree around the character, as PoB sees it.
fn load_tree(lab: &Lab, a: &Analysis, max_dist: usize) -> anyhow::Result<Tree> {
    let r = lab.ask("treeReach", json!({ "maxDist": max_dist }))?;
    let nodes: Vec<GNode> = crate::model::de_vec(r["nodes"].clone())?;
    let g = Graph::new(nodes);
    let same_class = a.divergence.as_ref().map_or(false, |d| d.class_match);
    let plan = a.plan.as_ref().filter(|_| same_class).map(|p| p.details.node_ids.iter().copied().collect()).unwrap_or_default();
    Ok(Tree { alloc: g.allocated(), g, plan, soft: HashSet::new() })
}

/// Everything settled so far, and the character with it.
struct State {
    on: Change,
    now: Stats,
    /// what you'd be wearing in the slots changed so far
    wears: BTreeMap<String, String>,
}
impl State {
    fn settle(&mut self, lab: &mut Lab, c: &Change) -> anyhow::Result<()> {
        self.on = self.on.and(c);
        if let Some(s) = lab.one(&self.on, &Change::default())? {
            self.now = s;
        }
        Ok(())
    }
}
#[derive(Default)]
struct Drafts {
    free: Vec<Draft>,
    gems: Vec<Draft>,
    gold: Vec<Draft>,
    later: Vec<Draft>,
    find: Vec<Draft>,
    /// see `BrainPlan::rares`
    rares: BTreeMap<String, (IdealItem, Stats)>,
}

/// Search for the best plan. `req` is the request `a` was made from.
pub fn think(svc: &crate::service::Services, req: &crate::assistant::Request, a: &Analysis, ctx: &Context) -> anyhow::Result<BrainPlan> {
    Ok(think_cases(svc, req, a, ctx)?.0)
}
/// The same, given up as soon as `stop` says that nobody wants it any more (an error then).
pub fn think_until(svc: &crate::service::Services, req: &crate::assistant::Request, a: &Analysis, ctx: &Context, stop: &dyn Fn() -> bool) -> anyhow::Result<BrainPlan> {
    Ok(make(svc, req, a, ctx, Some(stop))?.0)
}
/// The points step alone, for the self-test: its title, and what the character is worth after it.
pub fn points_step(svc: &crate::service::Services, a: &Analysis, n: usize) -> anyhow::Result<Option<(String, f64)>> {
    let lab = &mut Lab::new(svc, a)?;
    let none = Change::default();
    let base = lab.one(&none, &none)?.ok_or_else(|| anyhow::anyhow!("PoB gave no numbers"))?;
    let tree = load_tree(lab, a, FAR)?;
    let (mut st, mut out) = (State { on: none, now: base.clone(), wears: BTreeMap::new() }, Drafts::default());
    plan_points(lab, &tree, &mut st, &mut out, n, !tree.plan.is_empty(), "your main skill")?;
    Ok(out.free.pop().map(|d| (d.step.title, worth(&st.now, &base))))
}
/// Also returns what the engine was asked for the final numbers (`Bridge.evalPlan` cases: now, then after each step).
pub fn think_cases(svc: &crate::service::Services, req: &crate::assistant::Request, a: &Analysis, ctx: &Context) -> anyhow::Result<(BrainPlan, Vec<Value>)> {
    let (p, all) = make(svc, req, a, ctx, None)?;
    Ok((p, all.iter().map(|c| c.json(&a.you().details, None)).collect()))
}
/// For the self-test: the plan, and the slot it leaves alone although a rare there would still close a resistance on top of it.
pub fn think_checked(svc: &crate::service::Services, req: &crate::assistant::Request, a: &Analysis, ctx: &Context) -> anyhow::Result<(BrainPlan, Option<String>)> {
    let (p, all) = make(svc, req, a, ctx, None)?;
    let _maps = crate::maps::aim(req.maps);
    crate::maps::look(&p.now);
    let on = all.last().cloned().unwrap_or_default();
    let taken: Vec<String> = on.items.keys().cloned().collect();
    if !crate::maps::on() || crate::maps::gaps(&p.full).is_empty() {
        return Ok((p, None));
    }
    let mut lab = Lab::new(svc, a)?;
    let left = match closing(&mut lab, a, &on, &p.full, &taken, true, &mut BTreeMap::new())? {
        Some((slot, _, c)) => lab.one(&on, &c)?.map(|r| format!("{slot}: {}", crate::assess::summary(&crate::assess::delta(&r, &p.full)))),
        None => None,
    };
    Ok((p, left))
}
fn make(svc: &crate::service::Services, req: &crate::assistant::Request, a: &Analysis, ctx: &Context, stop: Option<&dyn Fn() -> bool>) -> anyhow::Result<(BrainPlan, Vec<Change>)> {
    let mut lab = Lab::new(svc, a)?;
    lab.stop = stop;
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some((lab.key.clone(), ctx.clone()));
    let r = plan(&mut lab, req, a, ctx)?;
    set_latest(&lab.key, &Arc::new(r.0.clone()));
    Ok(r)
}
fn plan(lab: &mut Lab, req: &crate::assistant::Request, a: &Analysis, ctx: &Context) -> anyhow::Result<(BrainPlan, Vec<Change>)> {
    let _aim = crate::boss::aim(ctx.boss.as_ref());
    let _maps = crate::maps::aim(req.maps);
    lab.no = No::new(&ctx.declined);
    lab.luck = ctx.luck.unwrap_or(1.0);
    let none = Change::default();
    let base = lab.one(&none, &none)?.ok_or_else(|| anyhow::anyhow!("PoB gave no numbers"))?;
    crate::maps::look(&base);
    let has_plan = a.plan.is_some() && a.divergence.as_ref().map_or(false, |d| d.class_match);
    let skill = main_group(lab.you).and_then(|g| lab.you.groups[g].active()).map(|g| g.name.clone()).unwrap_or_else(|| "your main skill".into());
    let mut st = State { on: none.clone(), now: base.clone(), wears: BTreeMap::new() };
    let mut out = Drafts::default();
    let trace = std::env::var_os("POE2_TRACE").is_some();
    let mark = |lab: &Lab, what: &str| {
        if trace {
            eprintln!("[brain] {what:<12} {:>7.0} ms {:>5} evals ({} known)", lab.secs() * 1000.0, lab.evals, lab.reused);
        }
    };

    plan_gems(lab, &mut st, &mut out, &skill)?;
    mark(lab, "gems");
    plan_wear(lab, a, ctx, &mut st, &mut out)?;
    mark(lab, "owned items");
    let mut tree = load_tree(lab, a, FAR)?.without(&lab.no);
    let cover = more::load(lab)?;
    let odd = more::odd_items(lab, &ctx.owned);
    let (mut says, mut asides) = (vec![], vec![]);
    more::plan_set_points(lab, &cover, &mut tree, &mut st, &mut out, has_plan, &skill, &mut asides)?;
    let unspent = ctx.unspent.max(0) as usize;
    plan_points(lab, &tree, &mut st, &mut out, unspent, has_plan, &skill)?;
    mark(lab, "points");
    let spare = more::plan_own_jewels(lab, &cover, &tree, &mut st, &mut out, &odd, a.level())?;
    let asc = more::plan_ascend(lab, a, ctx.boss.as_ref(), &cover, &tree, &mut st, &mut out, &skill, &mut says)?;
    mark(lab, "ascendancy");
    plan_supports(lab, req, a, &mut st, &mut out)?;
    mark(lab, "supports");
    let alone = plan_respec_and_next(lab, &mut tree, ctx, &mut st, &mut out, unspent == 0, has_plan, &skill)?;
    mark(lab, "respec, next");
    more::plan_jewels(lab, &cover, &tree, &mut st, &mut out, &spare)?;
    mark(lab, "jewels");
    plan_gear(lab, a, ctx, &st, &mut out)?;
    plan_runes(lab, a, ctx, &st, &mut out)?;
    let mut waits = waiting(lab, a, &Change::default(), &base, &ctx.owned, &mut out.find)?;
    waits.extend(says);
    // (flasks and charms are only known for the synced character)
    if req.character_json.is_some() {
        more::plan_utility(lab, a, &mut out, &odd)?;
    }
    if let Some(f) = &ctx.boss {
        plan_boss_charm(lab, a, ctx, f, &mut out)?;
        // one charm for the slot is enough
        if out.free.iter().any(|d| d.step.id == "boss-charm") {
            out.free.retain(|d| d.step.id != "utility-charm");
            out.find.retain(|d| d.step.id != "utility-charm");
        }
    }
    mark(lab, "gear");

    let (mut plan, all) = assemble(lab, a, &base, out, ctx)?;
    waits.extend(has_to_wait(lab, a, all.last().unwrap_or(&none), &plan)?);
    plan.maps = req.maps;
    luck_note(&mut plan, ctx.luck);
    if let Some(f) = &ctx.boss {
        crate::boss::explain(&mut plan, a, f);
        waits.extend(crate::boss::little_helps(&plan, f));
    }
    mana_notes(&mut plan, &skill);
    plan.insights = insights(a, &plan, &tree, &alone, &skill, waits);
    let room = 4usize.saturating_sub(plan.insights.len());
    plan.insights.extend(asides.into_iter().take(room));
    more::say_ascend(lab.you, asc, &mut plan);
    plan.evals = lab.evals;
    plan.ms = lab.t0.elapsed().as_millis() as u64;
    mark(lab, "done");
    if trace {
        eprintln!("[brain] longest engine call {:.0} ms", lab.longest_ms);
    }
    Ok((plan, all))
}

/// The other way to plan in maps, worked out in full: enough to switch to it without calculating.
#[derive(Clone)]
pub struct Worked {
    pub req: crate::assistant::Request,
    pub analysis: Arc<Analysis>,
    pub plan: Arc<BrainPlan>,
    /// what the plan was asked for
    pub ctx: Context,
}
/// The analysis `p` was made for, with the rares `p` looks for, so all pages name the same ones. That's what is shown from then on.
pub fn show(svc: &crate::service::Services, a: &Arc<Analysis>, p: &BrainPlan) -> Arc<Analysis> {
    let changed = !p.rares.is_empty() || a.items.iter().flat_map(|l| l.slots.values()).any(|e| e.alone.is_some());
    if !changed {
        return a.clone();
    }
    let gd = svc.assistant.gd.read().unwrap().clone();
    let a = Arc::new(crate::engine::with_rares(a, &p.rares, gd.as_deref()));
    svc.assistant.show(&a);
    a
}
/// Analysis and plan of `req` while the pages go on showing the ones of `shown`, which only differ in `Request::maps`. Path of
/// Building keeps the character it holds and answers for both (`Assistant::analyze_aside`), so an item check in between goes as fast
/// as during any plan. The shown plan stays the latest for everybody else (`latest`, `asked`).
/// `stop` is asked before every calculation: true = nobody wants it any more. None = stopped, or something else was calculated in
/// between.
pub fn think_aside(svc: &crate::service::Services, shown: &Analysis, req: &crate::assistant::Request, ctx: &Context, stop: &dyn Fn() -> bool) -> anyhow::Result<Option<Worked>> {
    if stop() {
        return Ok(None);
    }
    let Some(a) = svc.assistant.analyze_aside(shown, req)? else { return Ok(None) };
    let made = {
        let mut lab = Lab::new(svc, &a)?;
        (lab.stop, lab.aside) = (Some(stop), true);
        plan(&mut lab, req, &a, ctx)
    };
    match made {
        Ok((plan, _)) => Ok(Some(Worked { req: req.clone(), analysis: show(svc, &a, &plan), plan: Arc::new(plan), ctx: ctx.clone() })),
        Err(e) if [STOPPED, "stale"].contains(&e.to_string().as_str()) => Ok(None),
        Err(e) => Err(e),
    }
}
/// The pages switched to `w`: from now on it's the latest plan. Takes no longer than an item check, unless Path of Building holds
/// something else by now and has to load the character again (not for the UI thread).
pub fn take_over(svc: &crate::service::Services, w: &Worked) -> anyhow::Result<()> {
    let key = w.req.key();
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some((key.clone(), w.ctx.clone()));
    set_latest(&key, &w.plan);
    svc.assistant.take_over(&w.req, &w.analysis)
}

/// Gem levels: each takes an uncut gem of the new level (they drop all the time, and the gem vendor has them), so not free.
fn plan_gems(lab: &mut Lab, st: &mut State, out: &mut Drafts, skill: &str) -> anyhow::Result<()> {
    let (c, waits) = gem_levels(lab, &st.on, &st.now)?;
    if c.levels.is_empty() {
        return Ok(());
    }
    let you = lab.you;
    let name = |k: &(usize, usize)| &you.groups[k.0].gems[k.1];
    let main = main_group(you);
    let mut ks: Vec<&(usize, usize)> = c.levels.keys().collect();
    ks.sort_by_key(|k| (Some(k.0) != main, **k));
    let mut how: Vec<String> = ks.iter().map(|k| format!("{}: level {:.0} → {:.0}", name(k).name, name(k).level, c.levels[*k])).collect();
    how.extend(waits);
    let n = ks.len();
    let has_main = ks.iter().any(|k| Some(k.0) == main);
    let why = if has_main && n > 1 { format!("You can use higher levels of these gems already, and your main skill {skill} is one of them.") } else { "You can use a higher level already.".to_string() };
    let title = if n == 1 { format!("Level up {}", name(ks[0]).name) } else { format!("Level up {n} gems") };
    let mut d = draft("gems", StepKind::Gems, Cost::Find, Tab::Skills, title, why, how, c.clone());
    d.keep = has_main;
    d.about = ks.iter().map(|k| Part::new(format!("gem-{}", name(k).name), format!("Level up {}", name(k).name))).collect();
    let mut seen = HashSet::new();
    d.about.retain(|p| seen.insert(p.id.clone()));
    st.settle(lab, &c)?;
    out.gems.push(d);
    Ok(())
}

/// Free: items you own.
fn plan_wear(lab: &mut Lab, a: &Analysis, ctx: &Context, st: &mut State, out: &mut Drafts) -> anyhow::Result<()> {
    for (slot, o, c) in wear(lab, &st.on, &st.now, a.level(), &ctx.owned)? {
        let n = o.item.display_name();
        let mut how = vec![match worn(a, st, &slot) {
            Some(x) => format!("Put on {n} ({}) instead of {x}", o.item.base_name),
            None => format!("Put on {n} ({}): that slot is empty", o.item.base_name),
        }];
        how.extend(take_off(a, st, &c));
        how.extend(gives_up(a, &slot));
        let word = slot_word(&slot, Some(&o.item.ty));
        let title = if word == "ring" { format!("Wear {n}, a ring you already have") } else { format!("Wear the {word} you already have") };
        let mut d = draft(format!("wear-{slot}"), StepKind::Wear, Cost::Free, Tab::Gear, title, String::new(), how, c.clone());
        d.about = vec![Part::new(format!("wear-{n}"), format!("Wear {n}"))];
        st.wears.insert(slot.clone(), n);
        d.step.slot = Some(slot);
        st.settle(lab, &c)?;
        out.free.push(d);
    }
    Ok(())
}

/// Free, for a boss: a charm you own. It only works now and then, so it changes none of the plan's numbers.
fn plan_boss_charm(lab: &mut Lab, a: &Analysis, ctx: &Context, f: &BossFight, out: &mut Drafts) -> anyhow::Result<()> {
    let common = out.free.iter().fold(Change::default(), |c, d| c.and(&d.change)).json(lab.you, None);
    if let Some(c) = crate::boss::charm(&|name, args| lab.call(name, args), &common, &ctx.owned, a.level(), f)?.filter(|c| !out.free.iter().any(|d| d.step.title == c.title)) {
        let mut d = draft("boss-charm", StepKind::Utility, Cost::Free, Tab::Gear, c.title, c.why, vec![c.how], Change::default());
        d.step.note = c.note;
        d.keep = true;
        out.free.push(d);
    }
    Ok(())
}

/// What's in a slot once everything settled so far is done.
fn worn(a: &Analysis, st: &State, slot: &str) -> Option<String> {
    match st.on.items.get(slot) {
        Some(raw) if raw.is_empty() => None,
        Some(_) => st.wears.get(slot).cloned(),
        None => a.you().details.items.get(slot).map(|x| x.summary.display_name()),
    }
}
/// "Take off Splintered Tower Shield, because this needs both hands"
fn take_off(a: &Analysis, st: &State, c: &Change) -> Option<String> {
    c.items.get("Weapon 2").filter(|raw| raw.is_empty())?;
    worn(a, st, "Weapon 2").map(|n| format!("Take off {n}: this weapon needs both hands"))
}

/// Passives that can be taken with the next `n` points (the build's keystones included, other keystones not).
fn near(t: &Tree, from: &HashSet<i64>, n: usize) -> HashSet<i64> {
    let any: HashMap<i64, f64> = t.g.nodes.iter().filter(|x| !x.alloc && !x.free && (x.ty != "Keystone" || t.plan.contains(&x.id))).map(|x| (x.id, 0.0)).collect();
    t.g.within(from, &any, n)
}

/// The best way to spend `n` points from `on`, and what's clearly stronger but not in the target build.
fn best_points(lab: &mut Lab, on: &Change, now: &Stats, tree: &Tree, s: &Scores, has_plan: bool, n: usize, note: &mut Option<String>) -> anyhow::Result<Option<Spent>> {
    let mut sp = spend(lab, on, now, tree, &[], s, has_plan, n, Aim::Most, 24)?;
    if has_plan {
        let any = spend(lab, on, now, tree, &[], s, false, n, Aim::Most, 16)?;
        sp = prefer_build(tree, sp, any, now, note);
    }
    Ok(sp)
}

/// The fewest points (at most `n`) after which nothing is short of an attribute any more.
fn enough(lab: &mut Lab, on: &Change, now: &Stats, tree: &Tree, s: &Scores, has_plan: bool, n: usize) -> anyhow::Result<Option<Spent>> {
    let short = |s: &Stats| short_of(s).iter().any(|x| *x > 0.0);
    if !short(now) {
        return Ok(None);
    }
    let from: HashSet<i64> = tree.alloc.iter().chain(&on.add).copied().collect();
    let mut sc = if has_plan { s.on_build(tree) } else { s.solo.clone() };
    s.attr.keys().for_each(|i| *sc.entry(*i).or_default() += 0.1);
    let sets: Vec<Vec<i64>> = tree.g.best_sets(&from, &sc, n, 60).into_iter().skip(1).flat_map(|k| k.into_iter().take(3).map(|x| x.1)).collect();
    let cases: Vec<Change> = sets.iter().map(|x| Change::nodes(x, &[], &tree.g, &s.attr)).collect();
    let res = lab.measure(on, &cases)?;
    let ok = sets.into_iter().zip(cases).zip(res).filter_map(|((x, c), r)| Some((x, c, r.filter(|r| !short(r) && !breaks(r, now))?)));
    let best = ok.min_by(|x, y| x.0.len().cmp(&y.0.len()).then(worth(&y.2, now).total_cmp(&worth(&x.2, now))));
    Ok(best.map(|(order, change, after)| Spent { value: worth(&after, now), order, change, after }))
}

/// Points looked at in one go. More than this only follow once these are spent.
const AT_ONCE: usize = 14;
/// Passives further away than this aren't looked at.
const FAR: usize = 9;

/// Free: points you can spend now.
fn plan_points(lab: &mut Lab, tree: &Tree, st: &mut State, out: &mut Drafts, unspent: usize, has_plan: bool, skill: &str) -> anyhow::Result<()> {
    let n = unspent.min(AT_ONCE);
    if n == 0 {
        return Ok(());
    }
    let _lasting = crate::boss::aim(None); // passives stay after the fight: no point is spent for one boss
    let start = st.now.clone();
    let from: HashSet<i64> = tree.alloc.iter().chain(&st.on.add).copied().collect();
    // with few points, something good can lie a little beyond them
    let look = if n <= 5 { n + 3 } else { n.min(FAR) };
    let s = score_passives(lab, &st.on, &start, tree, &near(tree, &from, look))?;
    let mut off_build = None;
    let Some(sp) = best_points(lab, &st.on, &start, tree, &s, has_plan, n, &mut off_build)? else { return Ok(()) };
    let (mut order, mut change, mut after) = (sp.order, sp.change, sp.after);
    // a skill or item is switched off for lack of an attribute: get enough of it first, then see what else the points can do
    if let Some(first) = enough(lab, &st.on, &start, tree, &s, has_plan, n)? {
        let on = st.on.and(&first.change);
        let from: HashSet<i64> = tree.alloc.iter().chain(&on.add).copied().collect();
        let left = n - first.order.len();
        let mut note = None;
        let rest = if left > 0 {
            let s = score_passives(lab, &on, &first.after, tree, &near(tree, &from, left.min(FAR)))?;
            best_points(lab, &on, &first.after, tree, &s, has_plan, left, &mut note)?
        } else {
            None
        };
        let (o, c, a) = match rest {
            Some(r) => ([first.order, r.order].concat(), first.change.and(&r.change), r.after),
            None => (first.order, first.change, first.after),
        };
        if worth(&a, &start) > sp.value + 0.01 {
            (order, change, after, off_build) = (o, c, a, note);
        }
    }
    // starting towards something good can beat using the points up on small things
    let mut toward: Option<(String, usize)> = None;
    let mut full = order.clone();
    if look > n {
        let big = spend(lab, &st.on, &start, tree, &[], &s, has_plan, look, Aim::PerPoint, 18)?.filter(|b| b.order.len() > n && b.value / b.order.len() as f64 > 1.5 * sp.value / n as f64);
        if let Some((goal, len)) = big.as_ref().and_then(|b| further_goal(tree, &from, &b.order, n, &s)) {
            let whole = big.unwrap().order;
            let c = Change::nodes(&whole[..n], &[], &tree.g, &s.attr);
            if let Some(r) = lab.one(&st.on, &c)?.filter(|r| !breaks(r, &start)) {
                toward = Some((goal, len - n));
                full = whole;
                (order, change, after) = (c.add.clone(), c, r);
            }
        }
    }
    st.on = st.on.and(&change);
    st.now = after;
    let n = order.len();
    let about = goal_parts(tree, &full, &toward.as_ref().map_or_else(|| goals(tree, &order, &s), |t| vec![t.0.clone()]));
    let title = match &toward {
        Some((g, _)) => format!("Spend {} toward {g}", points(n)),
        None => format!("Spend {} on {}", points(n), names(&goals(tree, &order, &s), 2)),
    };
    let mut d = points_draft(tree, &order, &s, &change, &title, Cost::Free);
    d.step.why = match &toward {
        Some((g, more)) => format!("{g} is the best passive close by for {skill}. It takes {} more.", points(*more)),
        None => why_passives(tree, &order, &st.now, &start, has_plan, skill),
    };
    match unspent - n {
        0 => {}
        1 => d.step.why += " The point after that depends on these, so it comes next.",
        k => d.step.why += &format!(" The {} after that depend on these, so they come next.", points(k)),
    }
    // requirements you don't meet yet
    let (was, is) = (short_of(&start), short_of(&st.now));
    for i in (0..3).filter(|i| was[*i] > 0.0 && is[*i] < was[*i]) {
        let left = if is[i] > 0.0 { format!(", still {:.0} short", is[i]) } else { ", which is enough".into() };
        d.step.why += &format!(" {} {:.0} {} and you have {:.0}: this gets you to {:.0}{left}.", needs(lab.you, i).0, start.g(ATTRS[i].1), ATTRS[i].2, start.g(ATTRS[i].0), st.now.g(ATTRS[i].0));
    }
    if toward.is_none() {
        d.step.add_note(off_build);
    }
    d.step.add_note(flask_note(tree, &order));
    d.keep = true;
    d.about = about;
    out.free.push(d);
    Ok(())
}
/// What the points are for, as things to turn down: the passives the title names.
fn goal_parts(t: &Tree, order: &[i64], names: &[String]) -> Vec<Part> {
    let id = |name: &String| order.iter().rev().filter(|i| t.g.get(**i).map_or(false, |n| !n.attr && n.name == *name)).max_by_key(|i| is_big(t, **i));
    let mut out: Vec<Part> = names.iter().take(2).map(|n| match id(n) {
        Some(i) => Part::new(format!("node-{i}"), format!("Points for {n}")),
        None => Part::new("attr", "Points for attributes"),
    }).collect();
    out.dedup();
    out
}
/// The passive worth going for beyond the first `n` points of `order`: its name, and how many points it takes in all.
fn further_goal(t: &Tree, from: &HashSet<i64>, order: &[i64], n: usize, s: &Scores) -> Option<(String, usize)> {
    let far = |i: &i64| order.iter().position(|x| x == i).filter(|p| *p >= n && t.g.path_to(from, *i).map_or(false, |w| w.len() > n));
    goal_ids(t, order, s).iter().filter(|i| is_big(t, **i)).find_map(|i| Some((t.g.get(*i)?.name.clone(), far(i)? + 1)))
}

/// Supports: free if it's only taking one out, otherwise something to get.
fn plan_supports(lab: &mut Lab, req: &crate::assistant::Request, a: &Analysis, st: &mut State, out: &mut Drafts) -> anyhow::Result<()> {
    let Some(s) = supports(lab, req, a, &st.on, &st.now)? else { return Ok(()) };
    let have: Vec<(&str, &str)> = lab.you.groups.iter().filter_map(|g| Some((g.active()?.name.as_str(), &g.gems))).flat_map(|(k, gs)| gs.iter().filter(|x| x.support).map(move |x| (x.name.as_str(), k))).collect();
    let mut how: Vec<String> = vec![];
    let mut rm = s.remove.iter();
    for x in &s.add {
        let get = match have.iter().find(|h| h.0 == x.name) {
            Some((_, k)) => format!("Yours is on {k}, so you need a second one."),
            None if x.tier >= 1.0 => format!("You don't have it yet. Cut it from a level {:.0} Uncut Support Gem.", x.tier),
            None => "You don't have it yet.".into(),
        };
        how.push(match rm.next() {
            Some((r, _)) => format!("Replace {r} with {} ({}). {get}", x.name, support_words(&x.lines)),
            None => format!("Add {} to an empty socket ({}). {get}", x.name, support_words(&x.lines)),
        });
    }
    how.extend(rm.map(|(r, _)| format!("Take out {r}")));
    let lost: Vec<String> = s.remove.iter().filter_map(|(r, u)| u.as_ref().map(|u| format!("Without {r} you lose: {}.", support_words(std::slice::from_ref(u))))).collect();
    let new: Vec<String> = s.add.iter().map(|x| x.name.clone()).collect();
    let about = new.iter().map(|n| Part::new(format!("support-{n}"), format!("{n} on {}", s.skill))).collect();
    let title = match (new.len(), s.remove.len()) {
        (1, 1) => format!("Swap {} for {}", s.remove[0].0, new[0]),
        (1, 0) => format!("Add {} to {}", new[0], s.skill),
        _ => format!("Put {} on {}", list(&new), s.skill),
    };
    let why = format!("Of everything that fits the {} support socket{} on {} at your level, this measured best.", s.slots, if s.slots == 1 { "" } else { "s" }, s.skill);
    if std::env::var_os("POE2_TRACE").is_some() {
        eprintln!("[brain] supports not trusted: {}", s.left_out.iter().map(|x| format!("{} ({})", x.0, x.1)).collect::<Vec<_>>().join(", "));
    }
    let c = Change { supports: Some(s.gems), ..Default::default() };
    st.settle(lab, &c)?;
    let mut d = draft("supports", StepKind::Supports, Cost::Find, Tab::Skills, title, why, how, c);
    d.about = about;
    d.step.add_note((!lost.is_empty()).then(|| lost.join(" ")));
    out.find.push(d);
    Ok(())
}

/// Gold: a respec that pays off. Then the points your next levels bring. Returns what each passive you have does alone.
fn plan_respec_and_next(lab: &mut Lab, tree: &mut Tree, ctx: &Context, st: &mut State, out: &mut Drafts, next: bool, has_plan: bool, skill: &str) -> anyhow::Result<HashMap<i64, f64>> {
    const AHEAD: usize = 5;
    const REACH: usize = 8;
    let _lasting = crate::boss::aim(None); // (see plan_points)
    let from: HashSet<i64> = tree.alloc.iter().chain(&st.on.add).copied().collect();
    let mut s = score_passives(lab, &st.on, &st.now, tree, &near(tree, &from, if next { REACH } else { 6 }))?;
    let (rs, alone) = respec(lab, &st.on, &st.now, tree, &s, has_plan)?;
    if let Some(r) = rs {
        let n = r.gone.len();
        let g = goals(tree, &r.spent.order, &s);
        let mut how = refund_lines(tree, &r.gone);
        how.extend(take_lines(tree, &r.spent.order, &s));
        let why = format!("The {} you'd refund do{} almost nothing for {skill} or for staying alive.", points(n), if n == 1 { "es" } else { "" });
        let mut c = Change { remove: r.gone.clone(), ..r.spent.change.clone() };
        // (what the refunded attribute passives gave, to measure the way back once it's done)
        c.attr.extend(r.gone.iter().filter_map(|i| Some((*i, tree.g.get(*i).filter(|n| n.attr).and_then(|n| ATTRS.iter().find(|a| a.2 == n.name))?.2))));
        let mut d = draft("respec", StepKind::Respec, Cost::Gold(ctx.gold_per_point * n as f64), Tab::Passives, format!("Move {} into {}", points(n), names(&g, 2)), why, how, c.clone());
        d.step.nodes = r.spent.order.clone();
        d.step.add_note(flask_note(tree, &r.spent.order));
        st.settle(lab, &c)?;
        out.gold.push(d);
        // some of what was in reach is taken, the rest is worth something else now
        let from: HashSet<i64> = tree.alloc.iter().chain(&st.on.add).filter(|i| !st.on.remove.contains(i)).copied().collect();
        if next {
            s = score_passives(lab, &st.on, &st.now, tree, &near(tree, &from, REACH))?;
        }
    }
    if next {
        let from: HashSet<i64> = tree.alloc.iter().chain(&st.on.add).filter(|i| !st.on.remove.contains(i)).copied().collect();
        let mut off_build = None;
        let mut sp = spend(lab, &st.on, &st.now, tree, &[], &s, has_plan, REACH, Aim::PerPoint, 18)?;
        if has_plan {
            let any = spend(lab, &st.on, &st.now, tree, &[], &s, false, AHEAD, Aim::PerPoint, 12)?;
            sp = prefer_build(tree, sp, any, &st.now, &mut off_build);
        }
        if let Some(sp) = sp {
            // something good a little further away: start towards it, and count only the points of this step
            let n = sp.order.len().min(AHEAD);
            let goal = if sp.order.len() > n { further_goal(tree, &from, &sp.order, n, &s) } else { None };
            let part = |k: usize| Change::nodes(&sp.order[..k], &[], &tree.g, &s.attr);
            let (change, after) = if sp.order.len() > n { (part(n), lab.one(&st.on, &part(n))?.unwrap_or_else(|| st.now.clone())) } else { (sp.change.clone(), sp.after.clone()) };
            let order = sp.order[..n].to_vec();
            let next = if n == 1 { "Put your next point".to_string() } else { format!("Put your next {n} points") };
            let title = match &goal {
                Some((g, _)) => format!("{next} toward {g}"),
                None => format!("{next} into {}", names(&goals(tree, &order, &s), 2)),
            };
            let mut d = points_draft(tree, &order, &s, &change, &title, Cost::Later);
            d.about = goal_parts(tree, &sp.order, &goal.as_ref().map_or_else(|| goals(tree, &order, &s), |g| vec![g.0.clone()]));
            d.step.why = why_passives(tree, &order, &after, &st.now, has_plan, skill);
            if let Some((g, k)) = goal {
                let with = if k == sp.order.len() { sp.after.clone() } else { lab.one(&st.on, &part(k))?.unwrap_or(sp.after) };
                d.step.why += &format!(" {g} takes {} more after these; with it you'd have {}.", points(k - n), gain_words(&crate::assess::delta(&with, &st.now)));
            }
            d.step.add_note(off_build);
            d.step.add_note(flask_note(tree, &order));
            st.settle(lab, &change)?;
            out.later.push(d);
        }
    }
    Ok(alone)
}

/// Runes for what you wear, where no other step is about that slot: a sure way that needs no luck. Resistances are short for maps: for
/// all armour, also in place of the runes in it now. Otherwise the two items that gain most, where a socket is free or an orb adds one.
fn plan_runes(lab: &mut Lab, a: &Analysis, ctx: &Context, st: &State, out: &mut Drafts) -> anyhow::Result<()> {
    use crate::craftplan as cp;
    let Some(gd) = lab.svc.assistant.gd.read().unwrap().clone() else { return Ok(()) };
    let short = crate::maps::on() && !crate::maps::gaps(&st.now).is_empty();
    let mut found: Vec<Draft> = vec![];
    for slot in ["Weapon 1", "Weapon 2", "Helmet", "Body Armour", "Gloves", "Boots"].into_iter().filter(|s| !short || *s != "Weapon 1") {
        let id = format!("craft-{slot}");
        if lab.no.has(&id) || out.find.iter().any(|d| d.step.slot.as_deref() == Some(slot)) {
            continue;
        }
        let worn = st.on.items.get(slot).or_else(|| a.you().details.items.get(slot).map(|i| &i.raw)).filter(|r| !r.is_empty());
        let ask = cp::Ask { gd: &gd, essences: &[], worn: worn.map(|r| r.as_str()), base: &gd.bases[0], level: a.level(), ssf: ctx.ssf, market: &ctx.market, now: &st.now, with_target: &st.now, cant_buy: true };
        let mut try_on = |t: &[String]| -> anyhow::Result<Vec<Option<Stats>>> {
            let c: Vec<Change> = t.iter().map(|t| Change::item(slot, t)).collect();
            Ok(lab.measure(&st.on, &c)?.into_iter().map(|r| r.filter(|r| !breaks(r, &st.now) && crate::boss::holds_up(r, &st.now))).collect())
        };
        let Some(cp::Found { way, item: Some(text), .. }) = cp::runes_for_worn(&ask, !short, &mut try_on)? else { continue };
        let mut d = draft(id, StepKind::Gear, Cost::Find, Tab::Gear, way.title.clone(), String::new(), way.how.clone(), Change::item(slot, &text));
        d.step.note = Some(STAYS_ON.into());
        (d.step.slot, d.step.ways, d.resist) = (Some(slot.into()), vec![way], short);
        found.push(d);
    }
    if !short {
        let gain = |d: &Draft| d.step.ways[0].gain.as_ref().map_or(0.0, |g| g.value);
        found.sort_by(|x, y| gain(y).total_cmp(&gain(x)));
        found.truncate(2);
    }
    out.find.extend(found);
    Ok(())
}

/// A unique of the build that would be worth having if it didn't cost a resistance maps ask for: say why it isn't in the plan. `on`:
/// everything the plan does.
fn has_to_wait(lab: &mut Lab, a: &Analysis, on: &Change, p: &BrainPlan) -> anyhow::Result<Option<Insight>> {
    if !crate::maps::on() {
        return Ok(None);
    }
    let all: Vec<_> = build_uniques(lab, a).into_iter().filter(|x| !on.items.values().any(|i| *i == x.2)).collect();
    let res = lab.measure(on, &all.iter().map(|x| Change::item(&x.0, &x.2)).collect::<Vec<_>>())?;
    let _off = crate::maps::aim(None);
    let fits = |r: &Stats| !stops(r, &p.full) && crate::boss::holds_up(r, &p.full) && worth(r, &p.full) >= 0.05;
    let best = all.iter().zip(res).filter_map(|(x, r)| Some((&x.1, r.filter(|r| fits(r))?))).max_by(|x, y| worth(&x.1, &p.full).total_cmp(&worth(&y.1, &p.full)));
    Ok(best.and_then(|(u, r)| {
        let (was, is) = (crate::maps::short(&p.full), crate::maps::still_short(&r, &p.full));
        let (gain, name) = (gain_words(&crate::assess::delta(&r, &p.full)), u.display_name());
        let (can, could) = (crate::maps::limits(&p.full), crate::maps::limits(&r));
        // (more resistance elsewhere doesn't help against that)
        if let Some(i) = (0..3).find(|i| could[*i] < can[*i]) {
            return Some(Insight { title: format!("{name} isn't in this plan"), text: format!("With it you can't have more than {:.0}% resistance, and this plan goes for {:.0}%. Otherwise it would give {gain}.", could[i], can[i]) });
        }
        let down: Vec<usize> = (0..3).filter(|i| is[*i] > was[*i] + 0.5).collect();
        let of = |f: &dyn Fn(usize) -> String| list(&down.iter().map(|i| f(*i)).collect::<Vec<_>>());
        let element = ["fire", "cold", "lightning"];
        let to = of(&|i| format!("{} to {:.0}%", element[i], r.g(["FireResist", "ColdResist", "LightningResist"][i])));
        let spare = of(&|i| format!("{:.0}% {} resistance", (is[i] - was[i]).ceil(), element[i]));
        (!down.is_empty()).then(|| Insight { title: format!("{name} has to wait"), text: format!("After this plan it would take {to}. Once you have {spare} to spare, it's worth getting: {gain}.") })
    }))
}

/// Slots to find something for in one plan, and with resistances still short for maps after that.
const MOST_GEAR: usize = 4;
const MOST_GEAR_SHORT: usize = 8;
/// Steps in a plan that still has a resistance to close.
const LONG_PLAN: usize = 12;
const SECOND_RING: &str = "Find a second ring";
/// To find: gear.
fn plan_gear(lab: &mut Lab, a: &Analysis, ctx: &Context, st: &State, out: &mut Drafts) -> anyhow::Result<()> {
    let mut essences = None;
    let (mut on, mut now) = (st.on.clone(), st.now.clone());
    let short = |s: &Stats| crate::maps::on() && !crate::maps::gaps(s).is_empty();
    // alone, with resistances short: what a craft typically gives closes less than the best there could be, so the slots are
    // picked one by one on top of that
    let one_by_one = ctx.ssf && short(&now);
    let mut picks = gear(lab, &on, &now, a, if one_by_one { 1 } else { MOST_GEAR }, &[])?;
    if crate::maps::on() && !one_by_one {
        // still short after those: more slots, as long as they close something
        while picks.len() < MOST_GEAR_SHORT {
            let all = picks.iter().fold(st.on.clone(), |c, p| c.and(&p.2));
            let Some(with) = lab.one(&all, &Change::default())?.filter(short) else { break };
            let taken: Vec<String> = picks.iter().map(|p| p.0.clone()).collect();
            let Some(next) = next_closing(lab, a, &all, &with, &taken, &mut out.rares)? else { break };
            picks.push(next);
        }
        let shared = share_out(lab, a, st, &mut picks)?;
        out.rares.extend(shared);
    }
    let mut picks = std::collections::VecDeque::from(picks);
    let mut taken = vec![];
    while let Some(pick) = picks.pop_front() {
        let mut d = find_step(a, ctx, st, pick);
        // alone, what you can make decides when it comes, not the best there could be
        if ctx.ssf && d.wish.is_some() {
            gear_ways(lab, a, &st.on, &mut d, ctx, &mut essences, false)?;
        }
        if one_by_one {
            taken.extend(d.step.slot.clone());
            on = on.and(&d.change);
            now = lab.one(&on, &Change::default())?.unwrap_or(now);
            if taken.len() < if short(&now) { MOST_GEAR_SHORT } else { MOST_GEAR } {
                let next = if short(&now) { next_closing(lab, a, &on, &now, &taken, &mut out.rares)? } else { None };
                match next {
                    Some(p) => picks.push_back(p),
                    None => picks.extend(gear(lab, &on, &now, a, 1, &taken)?),
                }
            }
        }
        out.find.push(d);
    }
    // a rare that can't be had: what you can make yourself for that slot instead
    let slots: Vec<(String, IdealItem)> = a.items.iter().flat_map(|l| &l.slots).filter(|(s, _)| lab.no.only_craft(s)).filter_map(|(s, e)| Some((s.clone(), e.by_itself().cloned().filter(|i| i.base.req_level <= a.level())?))).collect();
    for (slot, i) in slots {
        if out.find.iter().any(|d| d.step.slot.as_deref() == Some(slot.as_str())) {
            continue; // the build's unique
        }
        let raw = ideal_text(&i, a.level());
        let Some((_, off)) = lab.one(&st.on, &Change::item(&slot, &raw))?.zip(lab.off_hand_off.first().copied()) else { continue };
        let word = slot_word(&slot, Some(&i.base.ty));
        let title = match worn(a, st, &slot) {
            Some(n) if word == "ring" => format!("Craft a better ring than {n}"),
            Some(_) => format!("Craft {} {word}", if plural(&word) { "better" } else { "a better" }),
            None => format!("Craft {}", if plural(&word) { word.clone() } else { article(&word) }),
        };
        let mut how = vec!["The best stats it can have, most useful first:".to_string()];
        how.extend(i.affixes.iter().map(affix_words));
        let wish = put_on(&slot, &raw, off);
        how.extend(take_off(a, st, &wish));
        let mut d = draft(format!("make-{slot}"), StepKind::Gear, Cost::Find, Tab::Gear, title, String::new(), how, wish.clone());
        d.step.add_note(gives_up(a, &slot).filter(|_| !st.wears.contains_key(&slot)).map(|t| t + "."));
        (d.step.slot, d.wish) = (Some(slot.clone()), Some(wish));
        let craft = gear_ways(lab, a, &st.on, &mut d, ctx, &mut essences, false)?;
        let mut on = st.on.clone();
        if let Some(c) = craft {
            on = on.and(&c.change);
            out.find.push(c);
            gear_ways(lab, a, &on, &mut d, ctx, &mut essences, true)?;
        }
        if !lab.no.has(&d.step.id) && crate::craftplan::craft_first(&d.step.ways) {
            let v = match (lab.one(&on, &Change::default())?, lab.one(&on, &d.change)?) {
                (Some(n), Some(t)) => worth(&t, &n),
                _ => 0.0,
            };
            if v >= 0.03 {
                d.wish = None; // (made up its mind: the ways stay as they are)
                out.find.push(d);
            }
        }
    }
    Ok(())
}

/// The next thing to find that closes a resistance: what is on offer anyway, or a rare chosen for what is still missing.
fn next_closing(lab: &mut Lab, a: &Analysis, on: &Change, now: &Stats, taken: &[String], rares: &mut BTreeMap<String, (IdealItem, Stats)>) -> anyhow::Result<Option<(String, Target, Change)>> {
    if let Some(p) = gear(lab, on, now, a, 1, taken)?.pop() {
        if lab.one(on, &p.2)?.map_or(false, |s| crate::maps::closes_some(&s, now)) {
            return Ok(Some(p));
        }
    }
    closing(lab, a, on, now, taken, false, rares)
}
/// The step that asks for a find.
fn find_step(a: &Analysis, ctx: &Context, st: &State, (slot, t, c): (String, Target, Change)) -> Draft {
    let mut how = vec![];
    let ty = match &t {
        Target::Rare(i, want) => {
            how.push(format!("Look for {} with these, most useful first:", if i.base.n.ends_with('s') { i.base.n.clone() } else { article(&i.base.n) }));
            how.extend(want.iter().cloned());
            i.base.ty.clone()
        }
        Target::Unique(u) => {
            how.push(if ctx.ssf { format!("Keep an eye out for {} ({})", u.display_name(), u.base_name) } else { format!("Buy {} ({})", u.display_name(), u.base_name) });
            u.ty.clone()
        }
    };
    how.extend(take_off(a, st, &c));
    let word = slot_word(&slot, Some(&ty));
    let title = match (&t, worn(a, st, &slot)) {
        (Target::Unique(u), _) => format!("Get {}, your build's {word}", u.display_name()),
        // two hands: say which ring
        (_, Some(n)) if word == "ring" => format!("Find a better ring than {n}"),
        (_, Some(_)) => format!("Find {} {word}", if plural(&word) { "better" } else { "a better" }),
        _ if word == "ring" && ["Ring 1", "Ring 2"].iter().any(|s| worn(a, st, s).is_some()) => SECOND_RING.into(),
        _ => format!("Find {}", if plural(&word) { word.clone() } else { article(&word) }),
    };
    let mut d = draft(format!("gear-{slot}"), StepKind::Gear, Cost::Find, Tab::Gear, title, String::new(), how, c.clone());
    match &t {
        Target::Unique(u) => d.about = vec![Part::new(format!("unique-{}", u.display_name()), &d.step.title)],
        Target::Rare(..) => d.wish = Some(c),
    }
    // (what you own and put on first gave it up already)
    d.step.add_note(gives_up(a, &slot).filter(|_| !st.wears.contains_key(&slot)).map(|t| t + "."));
    d.step.slot = Some(slot);
    d
}
/// A resistance for less than a tenth of your damage and tankiness. More is too much for something only luck brings, or for a step that
/// is there for nothing else.
fn cheap(after: &Stats, before: &Stats) -> bool {
    let d = crate::assess::delta(after, before);
    d.dps_pct.min(d.ehp_pct) > -10.0
}
/// No craft for this slot is worth it next to the others, but the rare itself would close resistances: then it's one to watch for, and
/// it counts like every other rare that can't be made, with its best stats. (More damage counts it that way too, so the two ways can
/// be compared.) Only if it's `cheap`.
fn to_find(lab: &mut Lab, on: &Change, now: &Stats, d: &Draft) -> anyhow::Result<Option<Change>> {
    let Some(w) = d.wish.as_ref().filter(|w| w.items != d.change.items) else { return Ok(None) };
    let Some(with) = lab.one(on, w)? else { return Ok(None) };
    let fits = crate::maps::closes_some(&with, now) && cheap(&with, now) && worth(&with, now) >= 0.01;
    Ok(fits.then(|| w.clone()))
}
/// Free steps first, then everything that takes something: the most useful first, with a head start for what is easy to get
/// (uncut gems drop all the time, a good rare takes luck or money). Then the whole sequence is measured once
/// more from scratch, so every gain is on top of the steps before it. Returns the plan, and the changes up to each step.
fn next_points(d: &Draft) -> bool {
    d.step.kind == StepKind::Points && d.step.cost == Cost::Later
}
/// With resistances first: it takes about as much as it gives, or more, so an item like it wouldn't be an upgrade when you check it
/// (`assess::drop_verdict`). A requirement you come closer to counts for the plan, but nobody gives up a third of their speed for that.
fn costs_more(after: &Stats, before: &Stats) -> bool {
    crate::maps::on() && value_of(after, before) + crate::maps::worth_of_maps(after, before) < 0.02
}
/// With resistances first other things count than the numbers shown: gear that only takes away there, or does nothing, has no
/// place in the plan.
fn shows(s: &Step, after: &Stats, before: &Stats) -> bool {
    !crate::maps::on() || s.kind != StepKind::Gear || !crate::assess::phrases(&crate::assess::delta(after, before), true).0.is_empty()
}
fn assemble(lab: &mut Lab, a: &Analysis, base: &Stats, d: Drafts, ctx: &Context) -> anyhow::Result<(BrainPlan, Vec<Change>)> {
    let none = Change::default();
    let mut on = none.clone();
    let mut now = base.clone();
    let mut drafts: Vec<Draft> = vec![];
    let short = crate::maps::on() && !crate::maps::gaps(base).is_empty();
    let ease = |s: &Step| match s.kind {
        StepKind::Gems => 3.0,
        StepKind::Supports => 2.0,
        StepKind::Points | StepKind::Respec => 1.5,
        StepKind::Ascend => if short { 1.0 } else { 3.0 },
        StepKind::Wear => 1.0,
        StepKind::Jewel | StepKind::Utility => 1.0,
        StepKind::Gear if s.id.starts_with("craft-") => 2.0, // a little currency, and no luck
        StepKind::Gear => if ctx.ssf { 0.5 } else { 1.0 },
    };
    let mut rares = d.rares;
    let paid: Vec<Draft> = d.gems.into_iter().chain(d.gold).chain(d.later).chain(d.find).collect();
    for (mut group, max, max_short) in [(d.free, 5, 5), (paid, 8, LONG_PLAN)] {
        group.retain(|d| !lab.no.all(&d.about));
        let mut took = 0;
        // (a long plan still has room for what closes a resistance that is short)
        while !group.is_empty() && took < if short && !crate::maps::gaps(&now).is_empty() { max_short } else { max } {
            let res = lab.measure(&on, &group.iter().map(|d| d.change.clone()).collect::<Vec<_>>())?;
            // (points you have are spent for good, not for a fight)
            let ok = |i: usize, r: &Stats| !breaks(r, &now) && shows(&group[i].step, r, &now) && (took < max || crate::maps::closes_some(r, &now)) && group[i].earns(r, &now) && (crate::boss::holds_up(r, &now) || group[i].step.kind == StepKind::Points);
            let v: Vec<(usize, f64, Stats)> = res.into_iter().enumerate().filter_map(|(i, r)| r.filter(|r| ok(i, r)).map(|r| (i, worth(&r, &now), r))).collect();
            // the next points were chosen for the tree as it is after the respec
            let respec = v.iter().any(|x| group[x.0].step.kind == StepKind::Respec);
            let luck = lab.luck;
            let rank = |x: &(usize, f64, Stats)| x.1 * ease(&group[x.0].step) * group[x.0].weight * if group[x.0].rare() { luck } else { 1.0 };
            let waits = |d: &Draft| d.after.map_or(false, |id| !drafts.iter().any(|x| x.step.id == id));
            let top = v.into_iter().filter(|x| !(respec && next_points(&group[x.0])) && !waits(&group[x.0])).max_by(|x, y| rank(x).total_cmp(&rank(y)).then(y.0.cmp(&x.0)));
            let Some((i, gain, r)) = top else {
                // (what can be crafted has no place next to the others: then the rares themselves)
                let mut found = false;
                for d in group.iter_mut().filter(|_| short && !crate::maps::gaps(&now).is_empty()) {
                    if let Some(w) = to_find(lab, &on, &now, d)? {
                        (d.change, found) = (w, true);
                    }
                }
                if found { continue } else { break }
            };
            let d = group.remove(i);
            // going after a new item for one fight takes a clear gain in it
            let one_fight = d.wish.is_some() && lasting(&r, &now) < 0.01 && !crate::boss::clear_gain(&r, &now);
            if short && (one_fight || gain < 0.01) {
                if let Some(w) = to_find(lab, &on, &now, &d)? {
                    group.push(Draft { change: w, ..d });
                    continue;
                }
            }
            if one_fight {
                continue;
            }
            if gain >= 0.01 || (gain > -0.005 && (d.keep || d.always || fixes(&r, &now))) {
                on = on.and(&d.change);
                now = r;
                drafts.push(d);
                took += 1;
            } else if d.step.kind == StepKind::Respec {
                group.retain(|x| !next_points(x));
            }
        }
        // a long plan has no room for them by their gain, which isn't known
        for d in group.into_iter().filter(|d| d.always) {
            if let Some(r) = lab.one(&on, &d.change)?.filter(|r| !breaks(r, &now) && crate::boss::holds_up(r, &now) && worth(r, &now) > -0.005) {
                on = on.and(&d.change);
                now = r;
                drafts.push(d);
            }
        }
    }
    let mut cum = vec![none.clone()];
    let mut essences = None;
    let mut steps: Vec<Draft> = vec![];
    let mut other = false; // some gear isn't what the order was worked out with any more
    let mut drafts = std::collections::VecDeque::from(drafts);
    let mut tried: Vec<String> = vec![];
    loop {
        let mut d = match drafts.pop_front() {
            Some(d) => d,
            // some of it didn't come to what it was picked for: what is short after all of it is looked for once more
            None if short && steps.len() < LONG_PLAN => {
                let on = cum.last().unwrap().clone();
                let Some(n) = lab.one(&on, &none)?.filter(|n| !crate::maps::gaps(n).is_empty()) else { break };
                let taken: Vec<String> = on.items.keys().chain(&tried).cloned().collect();
                let Some(p) = closing(lab, a, &on, &n, &taken, true, &mut rares)? else { break };
                tried.push(p.0.clone());
                Draft { resist: true, ..find_step(a, ctx, &State { on, now: n, wears: BTreeMap::new() }, p) }
            }
            None => break,
        };
        if d.step.kind == StepKind::Gear {
            if let Some(craft) = gear_ways(lab, a, cum.last().unwrap(), &mut d, ctx, &mut essences, false)? {
                let on = cum.last().unwrap().and(&craft.change);
                let (now, then) = (lab.one(&on, &none)?, lab.one(&on, &d.change)?);
                cum.push(on);
                steps.push(craft);
                // (what you wear just got better: not another one for one fight alone)
                if !matches!((now, then), (Some(n), Some(t)) if worth(&t, &n) >= 0.03 && lasting(&t, &n) >= 0.03 && crate::boss::holds_up(&t, &n) && crate::maps::keeps_caps(&t, &n)) {
                    other |= crate::maps::on(); // (what the new one would have brought, the steps after it may count on)
                    continue;
                }
                gear_ways(lab, a, cum.last().unwrap(), &mut d, ctx, &mut essences, true)?;
            }
        }
        if d.wish.as_ref().map_or(false, |w| w.items != d.change.items) {
            other = true;
            // it was picked for the best there could be: what you can really expect has to be worth it too
            let on = cum.last().unwrap().clone();
            let Some(n) = lab.one(&on, &none)? else { continue };
            if !matches!(lab.one(&on, &d.change)?, Some(t) if worth(&t, &n) >= 0.01 && !breaks(&t, &n) && !costs_more(&t, &n) && (!d.resist || d.earns(&t, &n) && cheap(&t, &n)) && !crate::assess::phrases(&crate::assess::delta(&t, &n), true).0.is_empty()) {
                let rare = if short && !crate::maps::gaps(&n).is_empty() { to_find(lab, &on, &n, &d)? } else { None };
                let Some(w) = rare else { continue };
                d.change = w;
                d.said = Some(WATCH_FOR.into());
                d.step.ways.retain(|w| w.kind != WayKind::CraftNew);
            }
        } else if other && d.step.cost != Cost::Free {
            let on = cum.last().unwrap().clone();
            if !matches!((lab.one(&on, &none)?, lab.one(&on, &d.change)?), (Some(n), Some(t)) if worth(&t, &n) > -0.005 && !breaks(&t, &n) && d.earns(&t, &n) && shows(&d.step, &t, &n)) {
                continue;
            }
        }
        cum.push(cum.last().unwrap().and(&d.change));
        steps.push(d);
    }
    let mut res = lab.measure(&none, &cum)?.into_iter();
    let now = res.next().flatten().unwrap_or_else(|| base.clone());
    let mut plan = BrainPlan { free: now.clone(), now: now.clone(), ..Default::default() };
    let mut before = now;
    for (d, r) in steps.into_iter().zip(res) {
        let mut ask = ask(&d, lab.you);
        let mut s = d.step;
        s.add_note(d.said);
        let r = r.ok_or_else(|| anyhow::anyhow!("step {} can't be measured", s.id))?;
        s.gain = crate::assess::delta(&r, &before);
        // the way this step was measured with gives exactly this
        if s.id.starts_with("craft-") || crate::craftplan::craft_first(&s.ways) {
            s.ways[0].gain = Some(s.gain.clone());
        }
        let resist = if crate::maps::on() { crate::maps::raised(&r, &before) } else { vec![] };
        // (a craft on what you wear says why itself, but not what maps want it for)
        if s.why.is_empty() || (s.kind == StepKind::Gear && !resist.is_empty()) {
            s.why = why_gear(a, s.slot.as_deref(), &r, &before);
        }
        if let Some(t) = price_of_resistance(&resist, &s.gain) {
            s.why = format!("{} {t}", s.why).trim().to_string();
        }
        let (was, is) = (mana_lasts(&before), mana_lasts(&r));
        if is >= was + 1.0 && crate::assess::phrases(&s.gain, true).0.is_empty() {
            s.why = format!("{} It's for your mana: a full pool lasts {is:.0} seconds instead of {:.0}.", s.why, was.max(1.0)).trim().to_string();
        }
        s.add_note(crate::army::change(&a.you().state.army, &r, &before));
        if s.cost == Cost::Free {
            plan.free = r.clone();
        }
        s.after = r.clone();
        before = r;
        let empty_ring = |x: &Step| x.kind == StepKind::Gear && x.slot.as_ref().map_or(false, |k| k.starts_with("Ring ")) && !crate::craftplan::has_item(x);
        if empty_ring(&s) && plan.steps.iter().any(empty_ring) {
            s.title = s.title.replacen(" a ring", " a second ring", 1);
        }
        s.title = crate::craftplan::titled(&s.title, &s.ways);
        (ask.title, ask.gain) = (s.title.clone(), (&s.gain).into());
        plan.asks.push(ask);
        plan.steps.push(s);
    }
    plan.full = before;
    plan.rares = rares.into_iter().filter(|(slot, _)| plan.asks.iter().any(|x| x.rare() && x.items.contains_key(slot))).collect();
    Ok((plan, cum))
}

const WATCH_FOR: &str = "Making one yourself from a white item would rarely beat yours, so watch for it in drops and at vendors.";
const STAYS_ON: &str = "It stays on this item when you replace it later, so don't spend much.";
/// How to get the rare a gear step asks for (`craftplan`), each way measured on top of `on`. When the best way is a sure
/// craft on the item you wear, that is returned as a step of its own to do first: its gain is what you really get. When it's making a
/// new one, `d` is measured with what that typically gives from here on, not with the best there could be.
/// `crafted`: that has happened, only a new item is left to look at.
fn gear_ways(lab: &mut Lab, a: &Analysis, on: &Change, d: &mut Draft, ctx: &Context, essences: &mut Option<Vec<crate::craftplan::Essence>>, crafted: bool) -> anyhow::Result<Option<Draft>> {
    use crate::craftplan as cp;
    let gd = lab.svc.assistant.gd.read().unwrap().clone();
    let (Some(slot), Some(gd), Some(wish)) = (d.step.slot.clone(), gd, d.wish.clone()) else { return Ok(None) };
    let Some(now) = lab.one(on, &Change::default())? else { return Ok(None) };
    d.change = wish.clone();
    // (a unique is found or bought: the step says so)
    let level = a.level();
    let base = a.items.as_ref().and_then(|l| l.slots.get(&slot)?.ideal.as_ref()).and_then(|i| gd.find_base(&i.base.n));
    let (Some(base), Some(with_target)) = (base, lab.one(on, &d.change)?) else { return Ok(None) };
    if essences.is_none() {
        let classes: HashSet<String> = gd.bases.iter().map(cp::essence_class).collect();
        *essences = Some(crate::model::de_vec(lab.ask("essences", json!({ "classes": classes }))?["essences"].clone())?);
    }
    let worn = on.items.get(&slot).or_else(|| a.you().details.items.get(&slot).map(|i| &i.raw)).filter(|r| !r.is_empty());
    let id = format!("craft-{slot}");
    let said_no = |id: &str| ctx.declined.iter().find(|x| x.id == id).map(|x| x.why);
    let ask = cp::Ask {
        gd: &gd,
        essences: essences.as_deref().unwrap_or_default(),
        worn: worn.map(|r| r.as_str()).filter(|_| !crafted && said_no(&id).is_none()),
        base: &gd.bases[base],
        level,
        ssf: ctx.ssf,
        market: &ctx.market,
        now: &now,
        with_target: &with_target,
        cant_buy: d.step.id.starts_with("make-"),
    };
    let mut try_on = |texts: &[String]| -> anyhow::Result<Vec<Option<Stats>>> {
        let c: Vec<Change> = texts.iter().map(|t| Change::item(&slot, t)).collect();
        Ok(lab.measure(on, &c)?.into_iter().map(|r| r.filter(|r| !breaks(r, &now) && crate::boss::holds_up(r, &now))).collect())
    };
    let mut found = cp::find(&ask, &mut try_on)?;
    let sure = found.first_mut().and_then(|f| f.item.take());
    let typical = found.first_mut().and_then(|f| f.typical.take());
    let mut ways: Vec<Way> = found.into_iter().map(|f| f.way).collect();
    let Some(text) = sure else {
        d.said = (ways.is_empty() && level >= 5.0).then(|| WATCH_FOR.into());
        if let Some(t) = typical {
            d.change.items.insert(slot, t);
            d.said = Some(format!("The gain counts with what a good craft typically gives. One with all the best stats would give {}.", crate::assess::summary(&crate::assess::delta(&with_target, &now))));
        }
        d.step.ways = ways;
        return Ok(None);
    };
    ways.retain(|w| w.kind == WayKind::CraftWorn && w.chance.is_none());
    let mut c = draft(id, StepKind::Gear, Cost::Find, Tab::Gear, ways[0].title.clone(), "It makes what you already wear better, and there's no luck in it.".into(), ways[0].how.clone(), Change::item(&slot, &text));
    c.step.note = Some(STAYS_ON.into());
    (c.step.slot, c.step.ways) = (Some(slot), ways);
    Ok(Some(c))
}
/// What a step changes on the character as it is, to tell later whether it was done and what it gave (learn.rs).
fn ask(d: &Draft, you: &Details) -> crate::learn::Ask {
    let c = &d.change;
    let main = c.supports.as_ref().and_then(|_| main_group(you)).map(|g| &you.groups[g]);
    let mine: Vec<&Gem> = main.iter().flat_map(|g| &g.gems).filter(|x| x.support && !x.name.is_empty()).collect();
    let want = c.supports.as_deref().unwrap_or_default();
    crate::learn::Ask {
        id: d.step.id.clone(),
        about: d.about.clone(),
        add: c.add.clone(),
        remove: c.remove.clone(),
        attr: c.attr.iter().map(|(k, v)| (*k, v.to_string())).collect(),
        items: c.items.clone(),
        was: c.items.keys().map(|s| (s.clone(), you.items.get(s).map_or_else(String::new, |i| i.raw.clone()))).collect(),
        name: d.about.iter().find_map(|p| p.id.strip_prefix("unique-").or(p.id.strip_prefix("wear-"))).map(String::from),
        gems: c.levels.iter().map(|(k, to)| crate::learn::GemAsk { skill: you.groups[k.0].active().map_or_else(String::new, |x| x.name.clone()), gem: you.groups[k.0].gems[k.1].name.clone(), from: you.groups[k.0].gems[k.1].level, to: *to }).collect(),
        skill: main.and_then(|g| g.active()).map(|x| x.name.clone()).unwrap_or_default(),
        supports: want.iter().filter(|x| !mine.iter().any(|m| m.name == x.name)).map(|x| x.name.clone()).collect(),
        dropped: mine.into_iter().filter(|m| !want.is_empty() && !want.iter().any(|x| x.name == m.name)).map(|m| (m.name.clone(), m.level, m.quality.unwrap_or(0.0))).collect(),
        ..Default::default()
    }
}
/// Why gear comes later than its numbers say, once, where it's about gear.
fn luck_note(p: &mut BrainPlan, luck: Option<f64>) {
    let rare: Vec<&str> = p.asks.iter().filter(|a| a.rare()).map(|a| a.id.as_str()).collect();
    if let (Some(l), Some(s)) = (luck.filter(|l| *l < 1.0), p.steps.iter_mut().find(|s| rare.contains(&s.id.as_str()))) {
        s.add_note(Some(crate::learn::luck_words(l)));
    }
}

// ───────── for the coach ─────────

/// The plan as text.
pub fn plan_text(p: &BrainPlan) -> String {
    let say = crate::assess::summary;
    let mut l = vec![format!("Now: {}", crate::ai::stat_line(&p.now))];
    for (i, s) in p.steps.iter().enumerate() {
        let cost = match s.cost {
            Cost::Free => "free, now".to_string(),
            Cost::Gold(g) => format!("{g:.0} gold"),
            Cost::Later if s.kind == StepKind::Ascend => "with the next trial".into(),
            Cost::Later => "with the next level-ups".into(),
            Cost::Find => match s.kind {
                StepKind::Gems | StepKind::Supports => "takes uncut gems, from drops or the gem vendor",
                _ => "has to be found, crafted or bought",
            }.into(),
        };
        l.push(format!("{}. {} [{cost}]: {} on top of the steps before. {} How: {} {}", i + 1, s.title, if s.measured() { say(&s.gain) } else { "not in the numbers".into() }, s.why, s.how.join(" | "), s.note.as_deref().unwrap_or("")));
        l.extend(crate::craftplan::ways_text(s));
    }
    if p.steps.is_empty() {
        l.push("Nothing measured better than what the character has now.".into());
    }
    l.push(format!("After the free steps: {}", crate::ai::stat_line(&p.free)));
    l.push(format!("After everything: {}", crate::ai::stat_line(&p.full)));
    l.extend(p.insights.iter().map(|i| format!("Observation: {}: {}", i.title, i.text)));
    l.join("\n")
}

/// Several changes at once, by name: `items` = (slot or "", item text), `supports` = all supports of the main skill
/// (None = as they are). Says what they do together and each part alone.
pub fn what_if(svc: &crate::service::Services, a: &Analysis, passives: &[String], refund: &[String], items: &[(String, String)], supports: Option<&[String]>) -> anyhow::Result<String> {
    let mut lab = Lab::new(svc, a)?;
    let lab = &mut lab;
    let none = Change::default();
    let now = lab.one(&none, &none)?.ok_or_else(|| anyhow::anyhow!("PoB gave no numbers"))?;
    let mut parts: Vec<(String, Change)> = vec![];
    if !passives.is_empty() || !refund.is_empty() {
        let tree = load_tree(lab, a, 60)?;
        let is = |n: &GNode, name: &str| n.name.eq_ignore_ascii_case(name.trim());
        let mut gone: HashSet<i64> = HashSet::new();
        for name in refund {
            let n = tree.g.nodes.iter().filter(|n| n.alloc && !n.free && is(n, name) && !gone.contains(&n.id)).min_by_key(|n| (tree.g.dependents(&tree.alloc, &HashSet::from([n.id])).len(), n.id)).ok_or_else(|| anyhow::anyhow!("The character doesn't have a passive called \"{name}\"."))?;
            gone.insert(n.id);
        }
        gone = tree.g.dependents(&tree.alloc, &gone);
        let mut rm: Vec<i64> = gone.iter().copied().collect();
        rm.sort_unstable();
        if !rm.is_empty() {
            parts.push((format!("refund {} ({})", counted(&tree, &rm), points(rm.len())), Change { remove: rm.clone(), ..Default::default() }));
        }
        let mut have: HashSet<i64> = tree.alloc.difference(&gone).copied().collect();
        let start = have.clone();
        let mut add: Vec<i64> = vec![];
        for name in passives {
            let all: Vec<&GNode> = tree.g.nodes.iter().filter(|n| is(n, name)).collect();
            if all.is_empty() {
                if let Some(p) = more::asc_what_if(lab, name)? {
                    parts.push(p);
                    continue;
                }
                anyhow::bail!("No passive called \"{name}\" can be reached.");
            }
            let path = all.iter().filter(|n| !have.contains(&n.id)).filter_map(|n| tree.g.path_to(&have, n.id)).min_by_key(|p| (p.len(), p.last().copied()));
            let Some(path) = path else { continue }; // has it already
            have.extend(&path);
            add.extend(path);
        }
        if !add.is_empty() {
            let s = Scores { attr: add.iter().map(|i| (*i, "Strength")).collect(), ..Default::default() };
            let ch = Change::nodes(&add, &[], &tree.g, &s.attr);
            // measured with the refund when the path needs it
            parts.push((format!("take {} ({}{})", counted(&tree, &add), points(add.len()), if start.len() < tree.alloc.len() { " after the refund" } else { "" }), ch));
        }
    }
    let mut used: HashSet<String> = HashSet::new();
    for (slot, raw) in items {
        let c = svc.assistant.compare(&lab.key, raw)?;
        if let Some(e) = c.error {
            anyhow::bail!(e);
        }
        let ok: Vec<&crate::model::CompareRow> = c.results.iter().filter(|r| r.valid && !used.contains(&r.slot)).collect();
        let r = ok.iter().find(|r| r.slot.eq_ignore_ascii_case(slot.trim())).or_else(|| ok.iter().max_by(|x, y| worth(&x.stats, &now).total_cmp(&worth(&y.stats, &now)))).ok_or_else(|| anyhow::anyhow!("{} can't be worn there.", c.item.display_name()))?;
        used.insert(r.slot.clone());
        let need = if c.item.req.level > a.level() { format!(", needs level {:.0}", c.item.req.level) } else { String::new() };
        parts.push((format!("wear {} in {}{need}", c.item.display_name(), r.slot), Change::item(&r.slot, raw)));
    }
    if let Some(sup) = supports {
        let g = main_group(lab.you).ok_or_else(|| anyhow::anyhow!("no main skill"))?;
        let cur = &lab.you.groups[g].gems;
        let gems = sup.iter().map(|n| cur.iter().find(|x| x.support && x.name.eq_ignore_ascii_case(n)).cloned().unwrap_or(Gem { name: n.clone(), level: 1.0, support: true, enabled: true, ..Default::default() })).collect();
        parts.push((format!("supports {} instead of {}", list(sup), list(&cur.iter().filter(|x| x.support).map(|x| x.name.clone()).collect::<Vec<_>>())), Change { supports: Some(gems), ..Default::default() }));
    }
    if parts.is_empty() {
        anyhow::bail!("Nothing to change: name passives, items or supports.");
    }
    let all = parts.iter().fold(none.clone(), |c, p| c.and(&p.1));
    let mut cases: Vec<Change> = vec![all];
    if parts.len() > 1 {
        cases.extend(parts.iter().map(|p| p.1.clone()));
    }
    let res = lab.measure(&none, &cases)?;
    let say = |r: &Option<Stats>| r.as_ref().map(|r| crate::assess::summary(&crate::assess::delta(r, &now))).unwrap_or_else(|| "Path of Building couldn't calculate this (check the exact names).".into());
    let mut out = vec![format!("{}{}", if parts.len() > 1 { "All together: " } else { "" }, say(&res[0]))];
    for (i, p) in parts.iter().enumerate() {
        out.push(if parts.len() > 1 { format!("- {}: alone {}", p.0, say(&res[i + 1])) } else { format!("({})", p.0) });
    }
    if let Some(r) = &res[0] {
        out.push(format!("Then: {}", crate::ai::stat_line(r)));
    }
    Ok(out.join("\n"))
}

/// The build's best against the best of the whole tree: stay with the build unless it has nothing; say when something
/// else is clearly stronger right now.
fn prefer_build(t: &Tree, build: Option<Spent>, any: Option<Spent>, now: &Stats, note: &mut Option<String>) -> Option<Spent> {
    let Some(any) = any else { return build };
    let Some(build) = build.filter(|b| b.value >= 0.01 && b.order.iter().any(|i| t.plan.contains(i))) else {
        return Some(any);
    };
    let rate = |s: &Spent| s.value / s.order.len() as f64;
    if rate(&any) > 1.4 * rate(&build) && any.value > build.value + 0.03 {
        let off = any.order.iter().filter(|i| !t.plan.contains(i)).filter_map(|i| t.g.get(*i)).filter(|n| n.ty == "Notable").last();
        if let Some(n) = off {
            *note = Some(format!("Stronger right now, but not in your build: {} ({} for {}). You'd refund it later.", n.name, points(any.order.len()), gain_words(&crate::assess::delta(&any.after, now))));
        }
    }
    Some(build)
}

// ───────── words ─────────

fn points(n: usize) -> String {
    format!("{n} point{}", if n == 1 { "" } else { "s" })
}
fn names(x: &[String], max: usize) -> String {
    list(&x.iter().take(max).cloned().collect::<Vec<_>>())
}
/// "+12% damage and +5% tankiness"
fn gain_words(d: &Delta) -> String {
    let (good, _) = crate::assess::phrases(d, false);
    if good.is_empty() { "a little".into() } else { list(&good) }
}
fn one_line(l: &[String]) -> String {
    l.iter().map(|x| x.replace('\n', " ")).collect::<Vec<_>>().join("; ")
}
fn plural(w: &str) -> bool {
    w == "boots" || w == "gloves"
}
/// What to call the item in a slot: "crossbow", "ring", "boots"
fn slot_word(slot: &str, ty: Option<&str>) -> String {
    match slot {
        "Ring 1" | "Ring 2" => "ring".into(),
        "Weapon 1" | "Weapon 2" => ty.filter(|t| !t.is_empty()).map(|t| t.to_lowercase()).unwrap_or_else(|| "weapon".into()),
        s => s.to_lowercase(),
    }
}
fn is_big(t: &Tree, id: i64) -> bool {
    t.g.get(id).map_or(false, |n| n.ty == "Notable" || n.ty == "Keystone")
}
/// The passives a set is about: the notables worth most (the build's, if it has any), or the best small one.
fn goal_ids(t: &Tree, order: &[i64], s: &Scores) -> Vec<i64> {
    let v = |i: &i64| s.solo.get(i).copied().unwrap_or(0.0);
    let mut big: Vec<i64> = order.iter().copied().filter(|i| is_big(t, *i)).collect();
    if big.iter().any(|i| t.plan.contains(i)) {
        big.retain(|i| t.plan.contains(i));
    }
    big.sort_by(|a, b| v(b).total_cmp(&v(a)));
    if big.len() > 1 {
        let top = v(&big[0]);
        big.retain(|i| v(i) > top * 0.15);
    }
    if big.is_empty() {
        // an attribute only when there is nothing else
        let attr = |i: &&i64| t.g.get(**i).map_or(false, |n| n.attr);
        big = order.iter().filter(|i| !attr(i)).max_by(|a, b| v(a).total_cmp(&v(b))).or(order.first()).into_iter().copied().collect();
    }
    big
}
fn goals(t: &Tree, order: &[i64], s: &Scores) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for n in goal_ids(t, order, s).iter().filter_map(|i| t.g.get(*i)) {
        let name = if n.attr { s.attr.get(&n.id).copied().unwrap_or("Strength").to_string() } else { n.name.clone() };
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}
/// Passives picked for themselves that aren't in the target build: nothing of the build hangs on them.
fn strays(t: &Tree, order: &[i64]) -> Vec<i64> {
    let all: HashSet<i64> = t.alloc.iter().chain(order).copied().collect();
    order.iter().copied().filter(|i| !t.plan.contains(i) && !t.g.dependents(&all, &HashSet::from([*i])).iter().any(|d| t.plan.contains(d) && order.contains(d))).collect()
}
/// PoB counts "if you've used a flask recently" as always true.
fn flask_note(t: &Tree, order: &[i64]) -> Option<String> {
    let on_flask = |n: &&GNode| { let s = n.sd.join(" ").to_lowercase(); s.contains("flask") && ["used a", "in the past", "during", "recently", "while"].iter().any(|w| s.contains(w)) };
    let mut n: Vec<String> = order.iter().filter_map(|i| t.g.get(*i)).filter(on_flask).map(|n| n.name.clone()).collect();
    n.dedup();
    (!n.is_empty()).then(|| format!("{} only work{} while you keep using a flask. The numbers count {} as always on.", list(&n), if n.len() == 1 { "s" } else { "" }, if n.len() == 1 { "it" } else { "them" }))
}
/// "Supported Skills deal 25% more Damage" → "deal 25% more Damage"
fn support_words(l: &[String]) -> String {
    let cut = |x: &str| ["Supported Skills ", "Supported Spells ", "Supported Attacks "].iter().find_map(|p| x.strip_prefix(p)).unwrap_or(x).to_string();
    one_line(&l.iter().map(|x| cut(x)).collect::<Vec<_>>())
}
/// Who asks for an attribute, for the start of a sentence, and whether it's one thing: ("Spark needs", true)
fn needs(you: &Details, i: usize) -> (String, bool) {
    match you.needs.get(ATTRS[i].0) {
        Some(n) if n == "Your support gems" => (format!("{n} need"), false),
        Some(n) => (format!("{n} needs"), true),
        None => ("Your gear and gems need".into(), false),
    }
}
/// A passive's lines in one; a line that starts in lower case continues the one before.
fn stats_text(sd: &[String]) -> String {
    let mut out = String::new();
    for l in sd {
        if !out.is_empty() {
            out += if l.starts_with(|c: char| c.is_lowercase()) { " " } else { "; " };
        }
        out += l;
    }
    out
}
/// "Stun Threshold ×3 and Armour"
fn counted(t: &Tree, ids: &[i64]) -> String {
    let mut c: Vec<(String, usize)> = vec![];
    for n in ids.iter().filter_map(|i| t.g.get(*i)) {
        match c.iter_mut().find(|x| x.0 == n.name) {
            Some(x) => x.1 += 1,
            None => c.push((n.name.clone(), 1)),
        }
    }
    list(&c.into_iter().map(|(n, k)| if k > 1 { format!("{n} ×{k}") } else { n }).collect::<Vec<_>>())
}
/// Which passives to refund, findable on the tree: "Dexterity ×3 (near Rapid Reload)". Small ones share names.
fn refund_lines(t: &Tree, gone: &[i64]) -> Vec<String> {
    let mut left: Vec<i64> = gone.to_vec();
    let mut out = vec![];
    while let Some(first) = left.first().copied() {
        // the connected piece `first` belongs to
        let mut piece = vec![first];
        let mut k = 0;
        while k < piece.len() {
            for l in &t.g.links[t.g.at[&piece[k]]] {
                let id = t.g.nodes[*l].id;
                if left.contains(&id) && !piece.contains(&id) {
                    piece.push(id);
                }
            }
            k += 1;
        }
        left.retain(|i| !piece.contains(i));
        piece.sort_unstable();
        // the closest notable you keep
        let mut seen: HashSet<i64> = piece.iter().copied().collect();
        let mut q: std::collections::VecDeque<i64> = piece.iter().copied().collect();
        let mut near = None;
        while let Some(i) = q.pop_front() {
            for l in &t.g.links[t.g.at[&i]] {
                let n = &t.g.nodes[*l];
                if t.alloc.contains(&n.id) && !gone.contains(&n.id) && seen.insert(n.id) {
                    q.push_back(n.id);
                }
            }
            if !gone.contains(&i) && t.g.get(i).map_or(false, |n| n.ty == "Notable") {
                near = t.g.get(i).map(|n| n.name.clone());
                break;
            }
        }
        out.push(format!("Refund {}{}", counted(t, &piece), near.map(|n| format!(" (near {n})")).unwrap_or_default()));
    }
    out
}
/// One instruction per passive, in order; neighbours with the same name together.
fn take_lines(t: &Tree, order: &[i64], s: &Scores) -> Vec<String> {
    let mut out: Vec<(String, usize)> = vec![];
    const ONE: &str = "Take the attribute passive and choose ";
    for n in order.iter().filter_map(|i| t.g.get(*i)) {
        let text = if n.attr {
            format!("{ONE}{}", s.attr.get(&n.id).copied().unwrap_or("Strength"))
        } else if n.ty == "Notable" || n.ty == "Keystone" {
            format!("Take {} ({})", n.name, stats_text(&n.sd))
        } else {
            format!("Take {}", n.name)
        };
        match out.last_mut().filter(|l| l.0 == text) {
            Some(l) => l.1 += 1,
            None => out.push((text, 1)),
        }
    }
    let say = |(x, k): (String, usize)| match x.strip_prefix(ONE) {
        _ if k == 1 => x,
        Some(a) => format!("Take the next {k} attribute passives and choose {a} on each"),
        None => format!("{x} ×{k}"),
    };
    out.into_iter().map(say).collect()
}
fn points_draft(t: &Tree, order: &[i64], s: &Scores, c: &Change, title: &str, cost: Cost) -> Draft {
    let mut d = draft("points", StepKind::Points, cost, Tab::Passives, title.into(), String::new(), take_lines(t, order, s), c.clone());
    d.step.nodes = order.to_vec();
    d
}
fn why_passives(t: &Tree, order: &[i64], after: &Stats, before: &Stats, has_plan: bool, skill: &str) -> String {
    let d = crate::assess::delta(after, before);
    let what = if d.dps_pct > 0.0 && d.dps_pct >= d.ehp_pct { format!("the biggest gain for {skill}") } else { "the biggest gain in staying alive".to_string() };
    let on = order.iter().filter(|i| t.plan.contains(i)).count();
    let off = strays(t, order);
    let refund = format!("you'd refund {} later", if off.len() == 1 { "it" } else { "them" });
    if !has_plan {
        format!("It's {what} within reach.")
    } else if on == 0 {
        format!("Your build has nothing useful this close. This is {what} within reach for now, and {refund}.")
    } else if !off.is_empty() {
        format!("{} {} not in your build: {refund}. The rest is.", counted(t, &off), if off.len() == 1 { "is" } else { "are" })
    } else if on == order.len() {
        format!("All of it is in your build. Of what your build has close by, it's {what}.")
    } else {
        format!("It leads to your build's passives. Of what your build has close by, it's {what}.")
    }
}
const SHORT_OF: &str = "It raises resistances you're short of:";
/// A step taken for resistances that costs a lot elsewhere says so.
fn price_of_resistance(raised: &[crate::maps::Gap], d: &Delta) -> Option<String> {
    let of: Vec<String> = raised.iter().map(|g| g.element.to_string()).collect();
    let lost: Vec<String> = [(d.dps_pct, "damage"), (d.ehp_pct, "tankiness"), (d.ms_pct, "movement speed")].iter().filter(|x| x.0 <= -9.5).map(|x| format!("{:.0}% {}", -x.0, x.1)).collect();
    (!of.is_empty() && !lost.is_empty()).then(|| format!("It costs {}, which {} resistance {} worth in maps.", list(&lost), list(&of), if of.len() > 1 { "are" } else { "is" }))
}
fn why_gear(a: &Analysis, slot: Option<&str>, after: &Stats, before: &Stats) -> String {
    let d = crate::assess::delta(after, before);
    // something that doesn't work yet comes before everything else
    let (was, is) = (short_of(before), short_of(after));
    if let Some(i) = (0..3).find(|i| was[*i] > 0.0 && is[*i] <= 0.0) {
        return format!("{} {:.0} {}, and with this you have it.", needs(&a.you().details, i).0, after.g(ATTRS[i].1), ATTRS[i].2);
    }
    let (was, is) = (spirit_short(before), spirit_short(after));
    if was > 0.0 && (is <= 0.0 || was - is >= 5.0) {
        return if is <= 0.0 { "It gives you the spirit for the buff that's off.".into() } else { format!("You're {was:.0} spirit short, so a buff is off. This brings it down to {is:.0}.") };
    }
    if crate::maps::on() {
        let up: Vec<String> = crate::maps::raised(after, before).iter().map(|g| format!("{} from {:.0}% to {:.0}%", g.element, g.has, after.g(&format!("{}Resist", crate::assess::cap(g.element))))).collect();
        if !up.is_empty() {
            return format!("{SHORT_OF} {}.", list(&up));
        }
    }
    let res: Vec<String> = ["Fire", "Cold", "Lightning"].iter().map(|e| (e.to_lowercase(), before.g(&format!("{e}Resist")), after.g(&format!("{e}Resist")))).filter(|x| x.2 >= x.1 + 5.0).map(|x| format!("{} from {:.0}% to {:.0}%", x.0, x.1, x.2)).collect();
    if d.dps_pct >= 10.0 && d.dps_pct > d.ehp_pct {
        // how far behind the worn one is says more than repeating the gain
        let worn = slot.and_then(|s| a.you().details.items.get(s)).map(|i| &i.summary);
        match worn.filter(|w| w.req.level > 0.0 && a.level() - w.req.level >= 6.0) {
            Some(w) => format!("{} is an item for level {:.0} and you're {:.0}, so it has fallen behind.", w.display_name(), w.req.level, a.level()),
            None => String::new(), // the gain says it
        }
    } else if !res.is_empty() {
        format!("{SHORT_OF} {}.", list(&res))
    } else if d.life >= 10.0 {
        format!("It gives you {:.0} more life.", d.life)
    } else if d.ehp_pct > 1.0 {
        format!("You'd survive about {:.0}% more damage.", d.ehp_pct)
    } else if d.ms_pct >= 1.0 {
        format!("You'd move {:.0}% faster.", d.ms_pct)
    } else {
        "It's a small step up in several ways.".into()
    }
}
/// Skills that go with the item in a slot when it's replaced.
fn gives_up(a: &Analysis, slot: &str) -> Option<String> {
    let u = a.unique_mods.as_ref()?.slots.get(slot)?;
    (!u.skills.is_empty()).then(|| format!("You give up {}, which comes from {}", list(&u.skills), u.name))
}

// ───────── what holds you back ─────────

/// "Spark uses 53 mana a second and you get 11 back, so a full pool lasts 7 seconds."
fn mana_words(s: &Stats, skill: &str) -> String {
    let n0 = |x: f64| crate::assess::fmt_num(Some(x), 0);
    if by_life(s) {
        return format!("{skill} costs {} life a second and you get {} back, so half of your life is gone after {:.0} seconds.", n0(s.g("LifeCost") * uses(s)), n0(s.g("LifeRegenRecovery")), life_lasts(s).max(1.0));
    }
    format!("{skill} uses {} mana a second and you get {} back, so a full pool lasts {:.0} seconds.", n0(s.g("ManaCost") * uses(s)), n0(s.g("ManaRegenRecovery")), mana_lasts(s).max(1.0))
}
/// What runs out first is life, not mana.
fn by_life(s: &Stats) -> bool {
    life_lasts(s) < 20.0 && life_lasts(s) <= mana_lasts(s)
}
/// More damage often costs more mana: say so at the step that empties the pool.
fn mana_notes(p: &mut BrainPlan, skill: &str) {
    if !dries_up(p) {
        return;
    }
    let secs: Vec<f64> = std::iter::once(&p.now).chain(p.steps.iter().map(|s| &s.after)).map(mana_lasts).collect();
    // where it gets too short, or else where most of it goes
    let at = secs.windows(2).position(|w| w[0] >= DRY && w[1] < DRY).or_else(|| (1..secs.len()).max_by(|a, b| (secs[a - 1] - secs[*a]).total_cmp(&(secs[b - 1] - secs[*b]))).map(|i| i - 1));
    if let Some(s) = at.and_then(|i| p.steps.get_mut(i)) {
        let t = mana_words(&s.after, skill);
        s.add_note(Some(format!("Watch your {}: after this, {t}", if by_life(&s.after) { "life" } else { "mana" })));
    }
}
/// The whole plan leaves too little mana to keep attacking, and clearly less than now.
fn dries_up(p: &BrainPlan) -> bool {
    let (now, full) = (mana_lasts(&p.now), mana_lasts(&p.full));
    full < DRY && full < now * 0.8
}

/// Up to four things to act on or to know, the most important first: what doesn't work at all, then items kept for later (`waits`),
/// then measured observations.
fn insights(a: &Analysis, p: &BrainPlan, t: &Tree, alone: &HashMap<i64, f64>, skill: &str, waits: Vec<Insight>) -> Vec<Insight> {
    let s = &p.now;
    let mut out: Vec<(f64, Insight)> = waits.into_iter().map(|i| (5.0, i)).collect();
    let mut say = |w: f64, title: String, text: String| out.push((w, Insight { title, text }));
    let n0 = |x: f64| crate::assess::fmt_num(Some(x), 0);

    // what doesn't work
    let you = &a.you().details;
    let idle = main_group(you).is_none();
    if idle {
        say(20.0, "No skill gem found".into(), "The plan only looks at staying alive. Put your main skill in, then refresh.".into());
    } else if crate::combat::dps_of(s) < 0.01 {
        say(19.0, format!("The damage of {skill} can't be measured"), "Path of Building has no number for it, so the plan is about staying alive.".into());
    }
    let short = short_of(s);
    for i in (0..3).filter(|i| short[*i] > 0.0) {
        let (who, one) = needs(you, i);
        say(18.0, format!("{who} {:.0} {} and you have {:.0}", s.g(ATTRS[i].1), ATTRS[i].2, s.g(ATTRS[i].0)), format!("{} work until then, but the numbers here count as if {}. Get {} from passives or gear first.", if one { "It doesn't" } else { "They don't" }, if one { "it did" } else { "they did" }, ATTRS[i].2));
    }
    let spirit = spirit_short(s);
    if spirit > 0.0 {
        say(17.0, if a.you().state.army.is_empty() { "One of your buffs is off" } else { "You don't have the spirit for all your minions and buffs" }.into(), format!("They need {spirit:.0} more spirit than you have. Turn one off, or find spirit on body armour, an amulet or a sceptre."));
    }
    let secs = mana_lasts(s);
    if !idle && secs < DRY {
        let then = if dries_up(p) { format!(" After the steps here it's {:.0}.", mana_lasts(&p.full).max(1.0)) } else { String::new() };
        let what = if by_life(s) { "life" } else { "mana" };
        say(16.0, if by_life(s) { "Your skill costs a lot of life".into() } else { "You run out of mana quickly".into() }, format!("{}{then} Look for {what} and {what} regeneration on gear.", mana_words(s, skill)));
    } else if !idle && dries_up(p) {
        let what = if by_life(&p.full) { "life" } else { "mana" };
        say(16.0, format!("You'll need more {what} for this plan"), format!("After all the steps, {} Look for {what} and {what} regeneration on the gear you pick.", mana_words(&p.full, skill)));
    }

    for (w, title, text) in crate::army::insights(&a.you().state.army, s) {
        say(w, title, text);
    }

    // resistances: how much of an elemental hit gets through
    let res = ["Fire", "Cold", "Lightning"].map(|e| (e.to_lowercase(), s.g(&format!("{e}Resist"))));
    let low = res.iter().min_by(|x, y| x.1.total_cmp(&y.1)).unwrap();
    if crate::maps::on() && !crate::maps::gaps(s).is_empty() {
        // (what the whole plan is about, and the pages say it)
    } else if low.1 < 60.0 {
        let all = res.iter().all(|r| r.1 < low.1 + 15.0);
        say(
            (75.0 - low.1) / 75.0,
            if all { "Your elemental resistances are your weak spot".into() } else { format!("Your {} resistance is your weak spot", low.0) },
            format!("At {:.0}% {} resistance, a hit of 100 {} damage takes {:.0} off you. At the 75% cap it would take 25.", low.1, low.0, low.0, 100.0 - low.1),
        );
    } else {
        let hits = ["Physical", "Fire", "Cold", "Lightning", "Chaos"].map(|e| (e.to_lowercase(), s.g(&format!("{e}MaximumHitTaken"))));
        let min = hits.iter().filter(|h| h.1 > 0.0).min_by(|x, y| x.1.total_cmp(&y.1));
        let next = hits.iter().filter(|h| h.1 > 0.0 && Some(*h) != min).min_by(|x, y| x.1.total_cmp(&y.1));
        if let (Some(m), Some(x)) = (min, next) {
            if m.1 < x.1 * 0.8 {
                say(0.45 * (1.0 - m.1 / x.1) + 0.2, format!("{} hits are your weak spot", crate::assess::cap(&m.0)), format!("The biggest {} hit you survive is {}. For every other kind it's at least {}.", m.0, n0(m.1), n0(x.1)));
            }
        }
    }

    // passives that do nothing measurable (attribute passives and links to something useful are fine)
    let leads = |i: &i64| {
        let b = t.g.dependents(&t.alloc, &HashSet::from([*i]));
        b.iter().any(|x| alone.get(x).copied().unwrap_or(0.0) > 5e-4 || t.g.get(*x).map_or(true, |n| n.ty == "Socket"))
    };
    let mut dead: Vec<i64> = alone.iter().filter(|x| x.1.abs() < 5e-4).map(|x| *x.0).filter(|i| t.g.get(*i).map_or(false, |n| !n.attr && n.ty != "Socket") && !leads(i)).collect();
    dead.sort_unstable();
    let spent = alone.len();
    if dead.len() >= 3 {
        let k = dead.len();
        say(0.3 + 0.8 * k as f64 / spent as f64, format!("{k} of your {spent} passive points do nothing for {skill}"), format!("Without {} your damage and tankiness would be exactly the same.", counted(t, &dead)));
    }

    if let Some(c) = a.combat.as_ref().filter(|_| !idle) {
        let d0 = crate::combat::dps_of(&c.base);
        // misses
        let own = s.get("MinionDPS").is_none(); // minions have their own accuracy and crit
        let hit = s.g("HitChance");
        if own && c.profile.flag("attack") && hit > 0.0 && hit < 90.0 {
            say(0.35 + (90.0 - hit) / 60.0, format!("You miss {:.0} of every 100 attacks", 100.0 - hit), format!("Hitting every time would mean {:.0}% more damage. Look for accuracy on gloves, rings and your weapon.", (100.0 / hit - 1.0) * 100.0));
        }
        // crit against the best stat, both as a good roll at this level
        let sv = crate::assess::stat_values(a);
        let best = sv.iter().filter(|x| !x.0.line.contains("Critical")).max_by(|x, y| x.1.dps_pct.total_cmp(&y.1.dps_pct));
        let crit = sv.iter().find(|x| x.0.line.contains("Critical Damage"));
        if let (Some(b), Some(k), true) = (best, crit, own) {
            if b.1.dps_pct >= 3.0 && k.1.dps_pct < b.1.dps_pct * 0.4 && s.g("CritChance") < 25.0 {
                say(0.3, "Critical hits aren't worth chasing yet".into(), format!("You crit {:.0}% of the time, so {} gives you {:.1}% more damage. {} gives {:.0}%.", s.g("CritChance"), k.0.roll_text, k.1.dps_pct, b.0.roll_text, b.1.dps_pct));
            }
        }
        // damage that depends on a situation you have to bring about (a fifth more on shocked enemies is just what shock does)
        let dep = c.situations.iter().filter(|x| x.on && x.your_build && !x.var.contains("Recently")).filter_map(|x| Some((x, crate::combat::dps_of(x.flipped.as_ref()?)))).min_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((x, d)) = dep.filter(|x| d0 > 0.0 && x.1 < d0 * 0.7) {
            let what = x.var.trim_start_matches("conditionEnemy").to_lowercase();
            say(0.25 + 0.5 * (1.0 - d / d0), format!("Your damage counts on {what} enemies"), format!("You do {} damage per second to {what} enemies and {} to others. Save your big hits for when they're {what}.", n0(d0), n0(d)));
        }
        // bosses
        if let Some((packs, boss)) = crate::combat::boss_drop(c) {
            say(0.25 + 0.4 * (1.0 - boss / packs), "Bosses will feel much tougher".into(), format!("Your damage drops from {} to {} on a boss.", n0(packs), n0(boss)));
        }
    }
    out.sort_by(|x, y| y.0.total_cmp(&x.0));
    out.into_iter().take(4).map(|x| x.1).collect()
}

/// A made-up plan for looking at the UI (POE2_DEMO_PLAN=1, `shots` builds only).
#[cfg(feature = "shots")]
pub fn demo(a: &Analysis) -> BrainPlan {
    use crate::assess::delta;
    let now = a.you().state.stats.clone();
    let scaled = |s: &Stats, d: f64, e: f64| {
        let mut t = s.clone();
        for k in ["FullDPS", "CombinedDPS", "TotalDPS"] {
            if let Some(v) = t.get(k) {
                t.0.insert(k.into(), v * d);
            }
        }
        if let Some(v) = t.get("TotalEHP") {
            t.0.insert("TotalEHP".into(), v * e);
        }
        t
    };
    let defs: [(&str, StepKind, Cost, &str, &str, &[&str], f64, f64, Option<&str>, Tab); 6] = [
        ("gems", StepKind::Gems, Cost::Find, "Level up 6 gems", "You already meet the requirements.", &["Permafrost Bolts 9 → 10", "Fragmentation Rounds 9 → 10", "Herald of Ice 5 → 10"], 1.06, 1.0, None, Tab::Skills),
        ("points", StepKind::Points, Cost::Free, "Spend 4 points toward Full Salvo", "It is the strongest damage you can reach from your tree.", &["Reload Speed", "Reload Speed", "Advanced Munitions", "Full Salvo"], 1.24, 1.0, None, Tab::Passives),
        ("supports", StepKind::Supports, Cost::Find, "Swap Ice Bite II for Close Combat II", "You fight close, so the bonus is almost always active.", &["Remove Ice Bite II from Permafrost Bolts", "Socket Close Combat II"], 1.11, 1.0, None, Tab::Skills),
        ("wear-Boots", StepKind::Wear, Cost::Free, "Wear the Lizardscale Boots in your backpack", "They cover your missing cold resistance.", &["Equip Doom Stride, Lizardscale Boots"], 1.0, 1.18, Some("Boots"), Tab::Gear),
        ("respec", StepKind::Respec, Cost::Gold(2592.0), "Move 4 points into Advanced Munitions", "Those passives do nothing for your main skill.", &["Refund Mana Regeneration ×3", "Take Advanced Munitions"], 1.08, 0.99, None, Tab::Passives),
        ("gear-Weapon 1", StepKind::Gear, Cost::Find, "Find a better crossbow", "Your weapon is the biggest single limit on your damage.", &["Bombard Crossbow with 85–109% increased Physical Damage and added Cold Damage"], 1.71, 1.0, Some("Weapon 1"), Tab::Gear),
    ];
    let mut cur = now.clone();
    let (mut steps, mut free) = (vec![], now.clone());
    for (id, kind, cost, title, why, how, d, e, slot, tab) in defs {
        let after = scaled(&cur, d, e);
        let f = cost == Cost::Free;
        steps.push(Step { id: id.into(), kind, cost, title: title.into(), why: why.into(), how: how.iter().map(|x| x.to_string()).collect(), note: None, gain: delta(&after, &cur), after: after.clone(), nodes: vec![], slot: slot.map(String::from), tab, ways: vec![] });
        cur = after;
        if f {
            free = cur.clone();
        }
    }
    BrainPlan {
        now,
        free,
        full: cur,
        steps,
        insights: vec![
            Insight { title: "Elemental resistance is your weakest point".into(), text: format!("At {:.0}% fire resistance, fire hits you about {:.1} times as hard as it should.", a.you().state.stats.g("FireResist"), (100.0 - a.you().state.stats.g("FireResist")) / 25.0) },
            Insight { title: "More crit would be wasted".into(), text: "At 9% critical chance, a full critical damage roll adds only 2% damage. Attack speed adds 13%.".into() },
        ],
        boss: None,
        evals: 1240,
        ms: 3900,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 (start) – 2 – 3 – 4(good) – 5; 1 – 6(ok) – 7; 2 – 8 – 4 (another way, worth more); 9 hangs on 6 and 7
    fn graph(alloc: &[i64]) -> Graph {
        let links: [(i64, &[i64]); 9] = [(1, &[2, 6]), (2, &[3, 8]), (3, &[4]), (4, &[5]), (5, &[]), (6, &[7, 9]), (7, &[9]), (8, &[4]), (9, &[])];
        Graph::new(
            links
                .iter()
                .map(|(id, l)| GNode { id: *id, name: format!("n{id}"), ty: if *id == 1 { "ClassStart" } else if *id == 4 { "Notable" } else { "Normal" }.into(), links: l.to_vec(), alloc: *id == 1 || alloc.contains(id), ..Default::default() })
                .collect(),
        )
    }
    fn scores(x: &[(i64, f64)]) -> HashMap<i64, f64> {
        (2..=9).map(|i| (i, 0.0)).chain(x.iter().copied()).collect()
    }

    #[test]
    fn finds_a_notable_behind_weak_passives() {
        let g = graph(&[]);
        let from = g.allocated();
        let s = scores(&[(4, 1.0), (6, 0.2), (8, 0.05)]);
        let sets = g.best_sets(&from, &s, 3, 10);
        // three points: through 8 (worth more than 3), in an order that can be taken
        assert_eq!(sets[3][0].1, vec![2, 8, 4]);
        assert!((sets[3][0].0 - 1.05).abs() < 1e-9);
        assert_eq!(sets[1][0].1, vec![6]);
        // four points: the notable and the small one on the other side
        let mut four = g.best_sets(&from, &s, 4, 10)[4][0].1.clone();
        four.sort();
        assert_eq!(four, vec![2, 4, 6, 8]);
    }
    #[test]
    fn never_takes_what_is_left_out() {
        let g = graph(&[]);
        let mut s = scores(&[(4, 1.0)]);
        s.remove(&2); // e.g. a keystone in the way
        assert!(g.best_sets(&g.allocated(), &s, 5, 10).iter().flatten().all(|x| !x.1.contains(&4)));
        assert_eq!(g.within(&g.allocated(), &s, 9), HashSet::from([6, 7, 9]));
    }
    #[test]
    fn order_is_connected_and_best_first() {
        let g = graph(&[]);
        let from = g.allocated();
        let s = scores(&[(4, 0.3), (5, 0.9), (6, 0.5)]);
        let o = g.order(&from, &[5, 4, 6, 3, 2], &s);
        assert_eq!(o, vec![6, 2, 3, 4, 5]);
        // passives worth nothing are still in it
        assert_eq!(g.order(&from, &[7, 6], &scores(&[])), vec![6, 7]);
    }
    #[test]
    fn dependents_keep_the_tree_connected() {
        let g = graph(&[2, 3, 4, 6, 7, 9]);
        let a = g.allocated();
        let d = |x: &[i64]| {
            let mut v: Vec<i64> = g.dependents(&a, &x.iter().copied().collect()).into_iter().collect();
            v.sort();
            v
        };
        assert_eq!(d(&[3]), vec![3, 4]);
        assert_eq!(d(&[7]), vec![7]); // 9 still hangs on 6
        assert_eq!(d(&[6]), vec![6, 7, 9]);
        assert_eq!(d(&[3, 7]), vec![3, 4, 7]);
    }
    #[test]
    fn shortest_path_by_name() {
        let g = graph(&[2]);
        assert_eq!(g.path_to(&g.allocated(), 5).unwrap().len(), 3);
        assert_eq!(g.path_to(&g.allocated(), 2), Some(vec![]));
        assert_eq!(g.path_to(&g.allocated(), 99), None);
    }
    #[test]
    fn supports_that_only_look_good() {
        let s = |lines: &[&str], unknown: &[&str]| Support { lines: lines.iter().map(|x| x.to_string()).collect(), unknown: unknown.iter().map(|x| x.to_string()).collect(), ..Default::default() };
        let freezes = Capabilities { freeze: true, chill: true, ..Default::default() };
        let plain = Capabilities::default();
        let biting = s(&["Supported Skills cannot cause Freeze buildup", "Supported Skills Consume Freeze on enemies to deal 40% more Damage"], &[]);
        assert!(trap(&biting, &freezes).is_some());
        let focus = s(&["Supported Skills deal 25% more Elemental Damage", "Supported Skills cannot inflict Elemental Ailments"], &[]);
        assert!(trap(&focus, &freezes).is_some());
        assert!(trap(&focus, &plain).is_none());
        let run = "Supported Skills become usable after you have moved 10 metres";
        assert!(trap(&s(&[run, "Supported Skills have 40% more Skill Speed"], &[run]), &plain).is_some());
        assert!(trap(&s(&["Supported Skills deal 25% more Elemental Attack damage"], &[]), &freezes).is_none());
        assert!(close_range(&s(&["Supported Skills deal 30% more Attack Damage to \nenemies within 1 metre of you"], &[])));
        assert!(utility(&s(&["Supported Skills fire 2 additional Projectiles"], &[])).is_some());
    }
    #[test]
    fn requirements_and_mana_count() {
        let st = |x: &[(&str, f64)]| Stats(x.iter().map(|(k, v)| (k.to_string(), *v)).collect());
        let ok = st(&[("Int", 60.0), ("ReqInt", 57.0), ("CombinedDPS", 100.0), ("Life", 100.0)]);
        let less = st(&[("Int", 50.0), ("ReqInt", 57.0), ("CombinedDPS", 150.0), ("Life", 100.0)]);
        assert!(breaks(&less, &ok));
        assert!(!breaks(&ok, &less) && fixes(&ok, &less));
        // the same shortage as before isn't the step's fault
        assert!(!breaks(&less, &less));
        let dry = st(&[("ManaCost", 10.0), ("Speed", 2.0), ("ManaRegenRecovery", 5.0), ("Mana", 45.0)]);
        assert_eq!(mana_lasts(&dry), 3.0);
        assert_eq!(mana_lasts(&ok), 20.0);
        // paying with life isn't free: half of it is all there is to spend
        let blood = st(&[("LifeCost", 10.0), ("Speed", 2.0), ("Life", 120.0), ("Mana", 45.0)]);
        assert_eq!(mana_lasts(&blood), 3.0);
        assert!(mana_words(&blood, "Spark").contains("costs 20 life a second") && !mana_words(&dry, "Spark").contains("life"));
        // minions that stay for a while aren't made all the time
        let army = st(&[("ManaCost", 10.0), ("Speed", 2.0), ("MinionCasts", 0.5), ("ManaRegenRecovery", 5.0), ("Mana", 45.0)]);
        assert_eq!(mana_lasts(&army), 20.0);
    }
    #[test]
    fn a_resistance_says_what_it_costs() {
        let gap = |element| crate::maps::Gap { element, has: 40.0, limit: 75.0 };
        let d = |dps_pct, ehp_pct| Delta { dps_pct, ehp_pct, ..Default::default() };
        assert_eq!(price_of_resistance(&[gap("cold")], &d(3.0, -23.0)).as_deref(), Some("It costs 23% tankiness, which cold resistance is worth in maps."));
        let slow = Delta { ms_pct: -29.0, ..d(0.0, 6.0) };
        assert_eq!(price_of_resistance(&[gap("cold")], &slow).as_deref(), Some("It costs 29% movement speed, which cold resistance is worth in maps."));
        assert_eq!(price_of_resistance(&[gap("fire"), gap("cold")], &d(-12.0, -10.0)).as_deref(), Some("It costs 12% damage and 10% tankiness, which fire and cold resistance are worth in maps."));
        assert!(price_of_resistance(&[gap("cold")], &d(-9.0, 5.0)).is_none() && price_of_resistance(&[], &d(-20.0, 5.0)).is_none());
    }
    #[test]
    fn an_item_cant_carry_itself() {
        let st = |x: &[(&str, f64)]| Stats(x.iter().map(|(k, v)| (k.to_string(), *v)).collect());
        let now = st(&[("Str", 7.0), ("CombinedDPS", 100.0), ("Life", 100.0)]);
        // boots that ask for 14 Strength and bring 20
        let on = st(&[("Str", 27.0), ("ReqStr", 14.0), ("NeedsStr", 14.0), ("WithoutStr", 7.0), ("CombinedDPS", 100.0), ("Life", 150.0)]);
        assert!(breaks(&on, &now));
        assert_eq!(crate::assess::delta(&on, &now).attr_problems, vec!["it needs 14 Strength and you have 7 without it"]);
    }
    #[test]
    fn running_dry_costs_more_than_a_shorter_fight() {
        let mana = |secs: f64| Stats([("ManaCost", 10.0), ("Speed", 1.0), ("Mana", 10.0 * secs), ("CombinedDPS", 100.0), ("Life", 100.0)].iter().map(|(k, v)| (k.to_string(), *v)).collect());
        let lose = |a: f64, b: f64| -worth(&mana(b), &mana(a));
        assert!((lose(18.0, 14.0) - 0.04).abs() < 1e-9);
        assert!((lose(8.0, 4.0) - 0.16).abs() < 1e-9);
    }
    #[test]
    fn the_goal_is_ahead_and_the_build_comes_first() {
        // the tree of `graph`, with 6 a notable too; the build has 2, 3, 4
        let mut g = graph(&[]);
        let i = g.at[&6];
        g.nodes[i].ty = "Notable".into();
        let t = Tree { alloc: g.allocated(), g, plan: HashSet::from([2, 3, 4]), soft: HashSet::new() };
        let s = Scores { solo: scores(&[(4, 0.3), (6, 0.9)]), ..Default::default() };
        let from = t.alloc.clone();
        assert_eq!(goals(&t, &[6, 2, 3, 4], &s), vec!["n4"]);
        // the best passive of the first two points is no reason to say "toward" it
        assert_eq!(further_goal(&t, &from, &[6, 2, 3, 4], 2, &s), Some(("n4".into(), 4)));
        assert_eq!(further_goal(&t, &from, &[2, 3, 4], 3, &s), None);
        // 4 is three points away: with three points it can be had
        assert_eq!(further_goal(&t, &from, &[6, 2, 3, 4], 3, &s), None);
        // 6 leads to nothing of the build; 8 would lead to 4
        assert_eq!(strays(&t, &[6, 2, 3, 4]), vec![6]);
        assert!(strays(&t, &[2, 8, 4]).is_empty());
    }
    #[test]
    fn attributes_and_flasks_are_named() {
        let n = |id: i64, ty: &str, attr: bool, sd: &str| GNode { id, name: if attr { "Attribute".into() } else { format!("n{id}") }, ty: ty.into(), attr, sd: vec![sd.into()], links: vec![1], ..Default::default() };
        let g = Graph::new(vec![n(1, "ClassStart", false, ""), n(2, "Normal", true, ""), n(3, "Notable", false, "50% increased Damage if you've used a Flask in the past 8 seconds"), n(4, "Normal", false, "10% increased Flask Charges gained")]);
        let t = Tree { alloc: HashSet::from([1]), g, plan: HashSet::new(), soft: HashSet::new() };
        let s = Scores { attr: [(2, "Intelligence")].into(), ..Default::default() };
        assert_eq!(goals(&t, &[2], &s), vec!["Intelligence"]);
        assert_eq!(take_lines(&t, &[2], &s), ["Take the attribute passive and choose Intelligence"]);
        assert_eq!(take_lines(&t, &[4, 2, 2, 2], &s), ["Take n4", "Take the next 3 attribute passives and choose Intelligence on each"]);
        assert_eq!(goals(&t, &[2, 4], &s), vec!["n4"]);
        assert!(flask_note(&t, &[2, 3, 4]).unwrap().starts_with("n3 only works while"));
        assert!(flask_note(&t, &[4]).is_none());
    }
    #[test]
    fn changes_add_up() {
        let a = Change { add: vec![1], items: [("Boots".to_string(), "a".to_string())].into(), ..Default::default() };
        let b = Change { add: vec![1, 2], remove: vec![9], items: [("Boots".to_string(), "b".to_string())].into(), ..Default::default() };
        let c = a.and(&b);
        assert_eq!((c.add, c.remove, c.items["Boots"].as_str()), (vec![1, 2], vec![9], "b"));
    }
    #[test]
    fn passive_text_reads_as_sentences() {
        let sd = ["Bolts have 30% chance to not".to_string(), "expend Ammunition".into(), "+5 to Strength".into()];
        assert_eq!(stats_text(&sd), "Bolts have 30% chance to not expend Ammunition; +5 to Strength");
    }
}
