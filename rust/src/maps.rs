//! Maps: what they ask of you, and what that means for the plan. Resistances to 75% come first, then the hits you survive, then the
//! usual balance of damage and tankiness. Unless you'd rather have the damage: closing resistances can cost half of it, so that's
//! your choice (`Choice`), and the app shows where each way leads (`Outcomes`).
//!
//! Resistances are exact. How hard the monsters of an area hit is an estimate from Path of Building's monster table: how much more
//! rares and bosses do isn't known, so nothing here may be said about a boss.
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use std::cell::Cell;
use std::sync::Arc;

use crate::assistant::Request;
use crate::brain::BrainPlan;
use crate::combat::{dps_of, ehp_of, tank_weight};
use crate::model::Stats;

/// What maps want of fire, cold and lightning resistance.
pub const CAP: f64 = 75.0;
/// Points missing before it's worth a headline or a warning. (The plan itself counts every point.)
pub const CLEAR: f64 = 5.0;
/// (key in the stats, word): the order of every `[f64; 3]` here.
const ELEMENTS: [(&str, &str); 3] = [("Fire", "fire"), ("Cold", "cold"), ("Lightning", "lightning")];
/// Points that don't count as missing or as lost: rounding in Path of Building.
const ROUNDING: f64 = 0.5;

// ───────── the player's choice ─────────

/// What matters more to the player where resistances cost damage. Saved in `road::Trail`; none = not chosen yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    Resistances,
    Damage,
}
impl Choice {
    pub fn other(self) -> Choice {
        match self {
            Choice::Resistances => Choice::Damage,
            Choice::Damage => Choice::Resistances,
        }
    }
}

/// The plan is for maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Maps {
    /// area level to be ready for. Nothing is worked out with it when `caps` is off, and an analysis that is used again may have
    /// an older one then: pages ask `road::aim_level`
    pub level: u32,
    /// resistances first. Off: exactly the plan the character would get without this field
    pub caps: bool,
}
impl Maps {
    /// Resistances come first until the player says otherwise.
    pub fn new(level: u32, choice: Option<Choice>) -> Maps {
        Maps { level, caps: choice != Some(Choice::Damage) }
    }
    pub fn choice(self) -> Choice {
        if self.caps { Choice::Resistances } else { Choice::Damage }
    }
}
/// How a request says it (`Request::key`): without the level where it changes nothing, so the next place on the path doesn't
/// calculate the same again.
pub fn in_request<S: Serializer>(m: &Option<Maps>, s: S) -> Result<S::Ok, S::Error> {
    let mut o = s.serialize_map(None)?;
    if let Some(m) = m {
        o.serialize_entry("caps", &m.caps)?;
        if m.caps {
            o.serialize_entry("level", &m.level)?;
        }
    }
    o.end()
}

/// Where one way leads: the character after its whole plan.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// fire, cold, lightning
    pub resist: [f64; 3],
    /// what each of them can reach (`limits`): 75, or less when the character's own limit is lower
    pub limit: [f64; 3],
    /// `dps_of`, in the fight mode the plan was made in, as everywhere on Home
    pub damage: f64,
    /// `ehp_of`
    pub tanky: f64,
    /// the plan has rares to find, and their gain is that of very good ones
    pub finds: bool,
}
impl Outcome {
    pub fn of(p: &BrainPlan) -> Outcome {
        Outcome { resist: resist(&p.full), limit: limits(&p.full), damage: dps_of(&p.full), tanky: ehp_of(&p.full), finds: p.steps.iter().any(crate::craftplan::looks_for_rare) }
    }
    /// What counts of its resistances, in total: nothing past a limit.
    fn total(&self) -> f64 {
        self.resist.iter().zip(self.limit).map(|(r, l)| r.min(l)).sum()
    }
}
/// Both ways, for the same character.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcomes {
    pub resistances: Outcome,
    pub damage: Outcome,
}
impl Outcomes {
    pub fn get(&self, c: Choice) -> &Outcome {
        match c {
            Choice::Resistances => &self.resistances,
            Choice::Damage => &self.damage,
        }
    }
    /// Is there something to decide? A resistance is short by `CLEAR` or more now, and the ways end apart: more damage gives at least
    /// 10% more damage, resistances first at least 5 points more resistance in total. `now`: the character as it is.
    pub fn matter(&self, now: &Stats) -> bool {
        let (r, d) = (&self.resistances, &self.damage);
        !gaps(now).is_empty() && d.damage > 0.0 && d.damage >= 1.1 * r.damage && r.total() - d.total() >= CLEAR
    }
}

// ───────── how you stand ─────────

/// A resistance that is short.
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    /// "fire" | "cold" | "lightning"
    pub element: &'static str,
    pub has: f64,
    /// 75, or the character's own limit when that's lower
    pub limit: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Ready {
    /// by `CLEAR` or more, the lowest first
    Short(Vec<Gap>),
    /// The biggest hit you survive of your weakest type ("physical") is little against what monsters there do.
    Frail { ty: &'static str, hit: f64 },
    Thin { ty: &'static str, hit: f64 },
    Fine,
}
/// From Path of Building's `Data/Misc.lua`: what one hit of a monster of level 64 to 85 does on average, and its life.
const LEVEL: u32 = 64;
const DAMAGE: [f64; 22] = [205.79, 212.36, 219.11, 226.03, 233.12, 240.40, 247.86, 255.52, 263.37, 271.42, 279.68, 288.14, 296.82, 305.72, 314.84, 324.19, 333.78, 343.60, 353.67, 364.0, 374.58, 385.42];
const LIFE: [f64; 22] = [6203.0, 6555.0, 7079.0, 7646.0, 8257.0, 8918.0, 11148.0, 11984.0, 12882.0, 13849.0, 14887.0, 18609.0, 20005.0, 21505.0, 23118.0, 24852.0, 31065.0, 31997.0, 32956.0, 33945.0, 34963.0, 36012.0];
fn at(table: &[f64; 22], level: u32) -> f64 {
    table[(level.max(LEVEL) - LEVEL).min(21) as usize]
}
/// How many of those hits you survive: fewer than the first is frail, fewer than the second thin. Of 284 monsters in maps, 19 in 20
/// have no hit above two and a half times the table, so at the first limit the hard-hitting ones take more than half of you, and at
/// the second about 40%. Estimates, and never shown.
const FEW: [f64; 2] = [4.0, 6.0];
const FEW_HARDCORE: [f64; 2] = [6.0, 9.0];
fn few() -> [f64; 2] {
    if tank_weight() > 1.0 { FEW_HARDCORE } else { FEW }
}
/// (hits survived, type, biggest hit of it) for your weakest type. A type without a number can't kill you; without any number there's
/// nothing to say. Chaos counts for less, as in Path of Building: monsters do less of it.
fn weakest(s: &Stats, level: u32) -> Option<(f64, &'static str, f64)> {
    [("Physical", "physical", 1.0), ("Fire", "fire", 1.0), ("Cold", "cold", 1.0), ("Lightning", "lightning", 1.0), ("Chaos", "chaos", 0.4)]
        .into_iter()
        .filter_map(|(k, ty, share)| s.get(&format!("{k}MaximumHitTaken")).filter(|h| *h > 0.0).map(|h| (h / share / at(&DAMAGE, level), ty, h)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
}
/// For ordinary monsters of an area of this level, never for a boss. None: the stats have no hits.
pub fn ready(s: &Stats, level: u32) -> Option<Ready> {
    let (hits, ty, hit) = weakest(s, level)?;
    let (short, [frail, thin]) = (gaps(s), few());
    Some(match hits {
        _ if !short.is_empty() => Ready::Short(short),
        h if h < frail => Ready::Frail { ty, hit },
        h if h < thin => Ready::Thin { ty, hit },
        _ => Ready::Fine,
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    Good,
    Careful,
    Risky,
}
/// A resistance under this makes a map from level 70 on risky.
const LOW: f64 = 40.0;
/// How risky a map of this level is. `through`: the highest level you came through alive (0 = none seen), which only makes it
/// friendlier.
pub fn risk(s: &Stats, level: u32, through: u32) -> Option<Risk> {
    let r = ready(s, level)?;
    let frail = weakest(s, level)?.0 < few()[0];
    Some(match r {
        Ready::Short(_) if frail || (level >= 70 && resist(s).iter().any(|r| *r < LOW)) => Risk::Risky,
        Ready::Short(_) => Risk::Careful,
        // one or two hits can still kill you there, but you know what it's like
        Ready::Frail { .. } => if through >= level { Risk::Careful } else { Risk::Risky },
        Ready::Thin { .. } => if through >= level { Risk::Good } else { Risk::Careful },
        Ready::Fine => Risk::Good,
    })
}
fn resist(s: &Stats) -> [f64; 3] {
    ELEMENTS.map(|e| s.g(&format!("{}Resist", e.0)))
}
/// What fire, cold and lightning resistance can reach: 75, or your own limit when that's lower.
pub fn limits(s: &Stats) -> [f64; 3] {
    // (the bridge only names a limit under 75)
    ELEMENTS.map(|e| s.get(&format!("{}ResistLimit", e.0)).map_or(CAP, |l| l.min(CAP)))
}
/// Every point missing: fire, cold, lightning.
pub fn short(s: &Stats) -> [f64; 3] {
    let (r, l) = (resist(s), limits(s));
    [0, 1, 2].map(|i| (l[i] - r[i]).max(0.0))
}
/// All the points missing, together.
pub fn missing(s: &Stats) -> f64 {
    short(s).iter().sum()
}
fn listed(s: &Stats, pick: impl Fn(usize) -> bool) -> Vec<Gap> {
    let (r, l) = (resist(s), limits(s));
    let mut v: Vec<Gap> = (0..3).filter(|i| pick(*i)).map(|i| Gap { element: ELEMENTS[i].1, has: r[i], limit: l[i] }).collect();
    v.sort_by(|a, b| a.has.total_cmp(&b.has));
    v
}
/// The ones short by `CLEAR` or more, the lowest first.
pub fn gaps(s: &Stats) -> Vec<Gap> {
    let m = short(s);
    listed(s, |i| m[i] >= CLEAR)
}
/// Resistances at their limit now that a change takes below it, as they'd be then, the lowest first.
pub fn drops(after: &Stats, before: &Stats) -> Vec<Gap> {
    let (a, b) = (short(after), short(before));
    listed(after, |i| b[i] <= ROUNDING && a[i] > ROUNDING)
}
/// The ones that were short and come up by `CLEAR` or more with a change, as they were: the lowest first.
pub fn raised(after: &Stats, before: &Stats) -> Vec<Gap> {
    let (a, b) = (short(after), short(before));
    listed(before, |i| b[i] - a[i] >= CLEAR)
}
/// The plan goes for resistances, some are short by `CLEAR` or more now, and none is after it.
pub fn closes(p: &BrainPlan) -> bool {
    p.maps.map_or(false, |m| m.caps) && !gaps(&p.now).is_empty() && gaps(&p.full).is_empty()
}
/// How many times the life monsters have in an area of level `to`, against `from`.
pub fn more_life(from: u32, to: u32) -> f64 {
    at(&LIFE, to) / at(&LIFE, from)
}

// ───────── what it does to the value of a change ─────────

/// What a missing point of resistance is worth. The gate (`keeps_caps`) does most of the work. This only decides how early a
/// resistance comes, and with strong characters twice as much would cost half of the damage.
const POINT: f64 = 0.008;
/// Surviving hits counts this much next to `tank_weight`, in place of half of the usual tankiness.
const HOLD: f64 = 0.5;
const HOLD_THIN: f64 = 1.0;
/// What monsters in maps hit with, by our estimate.
const HITS: [(&str, f64); 4] = [("Physical", 0.4), ("Fire", 0.2), ("Cold", 0.2), ("Lightning", 0.2)];

#[derive(Clone, Copy)]
struct Goal {
    level: u32,
    thin: bool,
}
thread_local! {
    static AIM: Cell<Option<Goal>> = const { Cell::new(None) };
}
/// While this lives, `brain::worth` and `brain::breaks` on this thread count what maps ask for (like `boss::aim`).
#[must_use]
pub struct Aim(Option<Goal>);
/// None, or `caps` off: nothing is counted.
pub fn aim(m: Option<Maps>) -> Aim {
    Aim(AIM.replace(m.filter(|m| m.caps).map(|m| Goal { level: m.level, thin: false })))
}
impl Drop for Aim {
    fn drop(&mut self) {
        AIM.set(self.0);
    }
}
/// The character as it is, once per analysis or plan, right after `aim`: is it thin for the level?
pub fn look(now: &Stats) {
    if let Some(g) = AIM.get() {
        AIM.set(Some(Goal { thin: weakest(now, g.level).map_or(false, |w| w.0 < few()[1]), ..g }));
    }
}
/// Resistances come first on this thread.
pub fn on() -> bool {
    AIM.get().is_some()
}
/// What `brain::worth` adds; 0 when off.
pub fn worth_of_maps(after: &Stats, before: &Stats) -> f64 {
    let Some(g) = AIM.get() else { return 0.0 };
    let caps = POINT * (missing(before) - missing(after));
    // (getting ready for a boss: that fight says which hits count)
    if crate::boss::aiming() {
        return caps;
    }
    let ln = |a: f64, b: f64| (a / b).ln();
    let hold = match (hits_of(after), hits_of(before)) {
        (Some(a), Some(b)) => ln(a, b).clamp(-2.0, 2.0),
        _ => 0.0,
    };
    caps + tank_weight() * (if g.thin { HOLD_THIN } else { HOLD } * hold - HOLD * ln(ehp_of(after) + 1.0, ehp_of(before) + 1.0))
}
fn hits_of(s: &Stats) -> Option<f64> {
    crate::boss::holds(s, &HITS)
}
/// No resistance at its limit falls below it, and no more points are missing than before. True when off.
pub fn keeps_caps(after: &Stats, before: &Stats) -> bool {
    !on() || (drops(after, before).is_empty() && missing(after) <= missing(before) + ROUNDING)
}

// ───────── self-test ─────────

/// A plan in maps (`p`, just made from `req`) and the other way to plan, worked out as the app does it: next to the shown one, with item
/// checks in between.
pub fn selftest(svc: &crate::service::Services, req: &Request, ctx: &crate::brain::Context, p: &BrainPlan) -> usize {
    use crate::brain::{asked, latest, plan_text, take_over, think, think_aside};
    use std::time::Instant;
    let Some(m) = req.maps else { return 0 };
    let mut fails = 0;
    let mut check = |ok: bool, what: &str| {
        if !ok {
            println!("FAIL maps: {what}");
            fails += 1;
        }
    };
    let mut before = &p.now;
    for s in p.steps.iter().filter(|_| m.caps) {
        check(drops(&s.after, before).is_empty(), &format!("{} costs a resistance", s.id));
        check(missing(&s.after) <= missing(before) + ROUNDING, &format!("{} leaves more resistance missing", s.id));
        let (good, bad) = crate::assess::phrases(&s.gain, true);
        check(!good.is_empty() || bad.is_empty() || !raised(&s.after, before).is_empty(), &format!("{} only takes away", s.id));
        before = &s.after;
    }

    let (key, other) = (req.key(), Request { maps: Some(Maps { caps: !m.caps, ..m }), ..req.clone() });
    let a = match svc.assistant.analyze(req) {
        Ok(a) => a,
        Err(e) => {
            check(false, &format!("{e:#}"));
            return fails;
        }
    };
    let Some(raw) = a.you().details.items.values().next().map(|i| i.raw.clone()) else { return fails };
    let item_check = || {
        let t = Instant::now();
        let ok = svc.assistant.analyze(req).and_then(|a| svc.assistant.compare(a.key.as_deref().unwrap_or(""), &raw)).is_ok();
        (t.elapsed().as_secs_f64() * 1000.0, ok)
    };
    let quiet = item_check();
    let done = std::sync::atomic::AtomicBool::new(false);
    let t = Instant::now();
    let (made, mut waits) = std::thread::scope(|x| {
        let checks = x.spawn(|| {
            let mut v = vec![];
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                v.push(item_check());
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            v
        });
        let made = think_aside(svc, req, &other, ctx, &|| false);
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        (made, checks.join().unwrap_or_default())
    });
    let ms = t.elapsed().as_millis();
    let after = item_check();
    check(quiet.1 && after.1 && waits.iter().all(|w| w.1), "an item check fails while the other way is worked out");
    waits.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!("the other way: {ms} ms on the side. An item check takes {:.0} ms before, {:.0} ms during it ({:.0} at worst, {} checks), {:.0} ms after", quiet.0, waits.get(waits.len() / 2).map_or(0.0, |w| w.0), waits.last().map_or(0.0, |w| w.0), waits.len(), after.0);
    let w = match made {
        Ok(Some(w)) => w,
        Ok(None) => {
            check(false, "the other way was given up");
            return fails;
        }
        Err(e) => {
            check(false, &format!("the other way: {e:#}"));
            return fails;
        }
    };
    // nothing of it shows
    let shown = || svc.assistant.analyze(req).map_or(false, |b| Arc::ptr_eq(&a, &b)) && latest(Some(&key)).map_or(false, |l| plan_text(&l) == plan_text(p)) && asked(Some(&key)).is_some();
    check(shown(), "the shown plan isn't the latest any more");

    let (one, two) = (Outcome::of(p), Outcome::of(&w.plan));
    let both = if m.caps { Outcomes { resistances: one, damage: two } } else { Outcomes { resistances: two, damage: one } };
    let say = |o: &Outcome| format!("{} / {} / {} fire, cold, lightning, {:.0} damage, {:.0} tankiness", o.resist[0], o.resist[1], o.resist[2], o.damage, o.tanky);
    println!("resistances first: {}\n      more damage: {}\n  something to decide: {}{}", say(&both.resistances), say(&both.damage), both.matter(&p.now), if both.get(Choice::Resistances).finds || both.get(Choice::Damage).finds { ", with rares to find" } else { "" });

    // given up at once when it's not wanted any more, and when something else was calculated
    let calls = std::cell::Cell::new(0);
    let count = || { calls.set(calls.get() + 1); calls.get() };
    let t = Instant::now();
    check(matches!(think_aside(svc, req, &other, ctx, &|| count() > 5), Ok(None)) && calls.get() == 6, "it goes on after it was stopped");
    println!("  stopped after 5 calls: {} ms", t.elapsed().as_millis());
    check(shown(), "the shown plan isn't the latest after a stop");
    calls.set(0);
    let elsewhere = Request { act: "5".into(), maps: None, ..req.clone() };
    let butt_in = || { if count() == 5 { let _ = svc.assistant.analyze(&elsewhere); } false };
    check(matches!(think_aside(svc, req, &other, ctx, &butt_in), Ok(None)), "it goes on with another character");
    check(matches!(think_aside(svc, req, &other, ctx, &|| false), Ok(None)), "it starts with another character");
    check(item_check().1, "the shown analysis doesn't come back");

    // the same as asking for it in the first place
    let t = Instant::now();
    check(take_over(svc, &w).is_ok(), "switching");
    println!("  switched in {} ms", t.elapsed().as_millis());
    let there = latest(Some(&other.key())).map_or(false, |l| Arc::ptr_eq(&l, &w.plan)) && svc.assistant.analyze(&other).map_or(false, |b| Arc::ptr_eq(&b, &w.analysis));
    check(there && svc.assistant.compare(&other.key(), &raw).is_ok(), "the other way isn't the latest after switching to it");
    svc.assistant.reset();
    match svc.assistant.analyze(&other).and_then(|b| Ok((think(svc, &other, &b, ctx)?, b))) {
        Ok((q, b)) => {
            let plain = |a: &crate::model::Analysis| { let mut v = serde_json::to_value(a).unwrap_or_default(); v["at"] = 0.into(); v };
            check(plain(&b) == plain(&w.analysis), "its analysis differs from one made from scratch");
            check(plan_text(&q) == plan_text(&w.plan), "its plan differs from one made from scratch");
        }
        Err(e) => check(false, &format!("{e:#}")),
    }
    println!("maps checks: {}", if fails == 0 { "ok" } else { "FAILED" });
    fails
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_only_changes_with_what_counts() {
        let of = |maps| Request { act: "endgame".into(), maps, ..Default::default() };
        // the campaign: not a letter more than before there were maps
        assert_eq!(
            serde_json::to_string(&Request { act: "3".into(), ..Default::default() }).unwrap(),
            r#"{"plan":"","character":"","character_json":null,"gear":{},"level":0.0,"act":"3","combat":{"mode":"","overrides":{}}}"#
        );
        let (first, damage) = (|l| Maps::new(l, None), |l| Maps::new(l, Some(Choice::Damage)));
        assert_eq!(first(69), Maps::new(69, Some(Choice::Resistances)));
        assert_ne!(of(Some(first(69))).key(), of(Some(first(74))).key());
        assert_ne!(of(Some(first(69))).key(), of(Some(damage(69))).key());
        assert_eq!(of(Some(damage(69))).key(), of(Some(damage(74))).key());
    }
}
