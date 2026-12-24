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
    /// what each of them can reach (`limits`): 75, or less when the character's own limit is lower. As it was before the plan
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
        Outcome { resist: resist(&p.full), limit: limits(&p.now), damage: dps_of(&p.full), tanky: ehp_of(&p.full), finds: p.steps.iter().any(crate::craftplan::looks_for_rare) }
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
    /// (damage, tankiness) of the character as it is
    pub now: (f64, f64),
}
impl Outcomes {
    /// `shown`: the plan on screen, made for `m`. `other`: the one for the other way.
    pub fn of(m: Maps, shown: &BrainPlan, other: &BrainPlan) -> Outcomes {
        let (this, that) = (Outcome::of(shown), Outcome::of(other));
        let (resistances, damage) = if m.caps { (this, that) } else { (that, this) };
        Outcomes { resistances, damage, now: (dps_of(&shown.now), ehp_of(&shown.now)) }
    }
    /// More damage does give more: resistances have a price here.
    pub fn costs_damage(&self) -> bool {
        self.damage.damage > 1.02 * self.resistances.damage
    }
    pub fn get(&self, c: Choice) -> &Outcome {
        match c {
            Choice::Resistances => &self.resistances,
            Choice::Damage => &self.damage,
        }
    }
    /// Is there something to decide? A resistance is short by `CLEAR` or more now, and the ways end apart: more damage gives at least
    /// 10% more damage, resistances first at least 5 points more resistance in total. Or the names don't hold, which the player has to
    /// hear (`turned`). `now`: the character as it is.
    pub fn matter(&self, now: &Stats) -> bool {
        let (r, d) = (&self.resistances, &self.damage);
        !gaps(now).is_empty() && (self.turned() || d.damage > 0.0 && d.damage >= 1.1 * r.damage && r.total() - d.total() >= CLEAR)
    }
    /// More damage ends with clearly fewer points of resistance missing than resistances first. Rare: each step is chosen for what it
    /// gives by itself, and alone what can be crafted decides which slots are in the plan.
    pub fn turned(&self) -> bool {
        self.damage.total() - self.resistances.total() >= CLEAR
    }
    /// More damage isn't behind in any number the two rows show.
    pub fn damage_ahead(&self) -> bool {
        let shown = |o: &Outcome| o.resist.into_iter().chain([o.damage, o.tanky]).map(f64::round).collect::<Vec<_>>();
        self.turned() && shown(&self.damage).iter().zip(shown(&self.resistances)).all(|(d, r)| *d >= r)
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
    if crate::combat::hardcore() { FEW_HARDCORE } else { FEW }
}
/// (hits survived, type, biggest hit of it) for your weakest type. A type without a number can't kill you; without any number there's
/// nothing to say. Chaos counts for less, as in Path of Building: monsters do less of it.
pub fn weakest(s: &Stats, level: u32) -> Option<(f64, &'static str, f64)> {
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
    still_short(s, s)
}
/// Every point missing after a change, against what the character could have before it: an item that lowers the limit takes
/// resistance away like any other loss.
pub fn still_short(after: &Stats, before: &Stats) -> [f64; 3] {
    let (r, l) = (resist(after), limits(before));
    [0, 1, 2].map(|i| (l[i] - r[i]).max(0.0))
}
/// All the points missing, together.
pub fn missing(s: &Stats) -> f64 {
    short(s).iter().sum()
}
/// How many fewer are missing after a change.
pub fn closed(after: &Stats, before: &Stats) -> f64 {
    missing(before) - still_short(after, before).iter().sum::<f64>()
}
/// Clearly fewer points are missing than before.
pub fn closes_some(after: &Stats, before: &Stats) -> bool {
    closed(after, before) >= CLEAR
}
/// Points past a limit, which do nothing.
pub fn wasted(s: &Stats) -> f64 {
    ELEMENTS.iter().map(|e| s.g(&format!("{}ResistOverCap", e.0))).sum()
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
/// A resistance that a change takes away from what maps ask for.
#[derive(Clone, Debug, PartialEq)]
pub struct Loss {
    pub element: &'static str,
    /// None: it was at its limit
    pub was: Option<f64>,
    pub has: f64,
    /// what the character could have before the change
    pub limit: f64,
}
/// Resistances at their limit now that a change takes below it. And the ones that are short already and fall by `CLEAR` or more,
/// unless the others make up for it. In the order the game lists them.
pub fn drops(after: &Stats, before: &Stats) -> Vec<Loss> {
    let (a, b, r, l) = (still_short(after, before), short(before), [resist(after), resist(before)], limits(before));
    let worse = closed(after, before) <= -CLEAR;
    let falls = |i: &usize| if b[*i] <= ROUNDING { a[*i] > ROUNDING } else { worse && a[*i] - b[*i] >= CLEAR };
    (0..3).filter(falls).map(|i| Loss { element: ELEMENTS[i].1, was: (b[i] > ROUNDING).then_some(r[1][i]), has: r[0][i], limit: l[i] }).collect()
}
/// A change that undoes what comes first: it takes a resistance clearly below its limit, or leaves clearly more missing.
pub fn undoes(after: &Stats, before: &Stats) -> bool {
    closed(after, before) <= -CLEAR || drops(after, before).iter().any(|d| d.was.is_none() && d.limit - d.has >= CLEAR)
}
/// The ones that were short and come up by `CLEAR` or more with a change, as they were: the lowest first.
pub fn raised(after: &Stats, before: &Stats) -> Vec<Gap> {
    let (a, b) = (still_short(after, before), short(before));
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
    let caps = POINT * closed(after, before);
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
/// ("physical", 12.0): what a change does to the biggest hit you survive, of the type it counts most for. It can go up while tankiness
/// goes down, and is why such a step is in the plan. None when off, or when no type moves by 3% or more.
pub fn hits_gain(after: &Stats, before: &Stats) -> Option<(String, f64)> {
    if !on() || crate::boss::aiming() {
        return None;
    }
    let hit = |s: &Stats, ty: &str| s.get(&format!("{ty}MaximumHitTaken")).filter(|h| *h > 0.0);
    let by = HITS.iter().filter_map(|(ty, share)| Some((*ty, *share, hit(after, ty)? / hit(before, ty)?)));
    let (ty, _, by) = by.max_by(|a, b| (a.1 * a.2.ln()).abs().total_cmp(&(b.1 * b.2.ln()).abs()))?;
    ((by - 1.0).abs() >= 0.03).then(|| (ty.to_lowercase(), (by - 1.0) * 100.0))
}
/// No resistance at its limit falls below it, and no more points are missing than before. True when off.
pub fn keeps_caps(after: &Stats, before: &Stats) -> bool {
    !on() || (drops(after, before).iter().all(|d| d.was.is_some()) && closed(after, before) >= -ROUNDING)
}

// ───────── self-test ─────────

/// What a plan with resistances first must never do.
fn steps_hold(p: &BrainPlan, check: &mut dyn FnMut(bool, &str)) {
    let mut before = &p.now;
    // (against the limits it starts with, whatever an item does to them)
    let limit = limits(&p.now);
    let left = |s: &Stats| (0..3).map(|i| (limit[i] - resist(s)[i]).max(0.0)).sum::<f64>();
    for s in &p.steps {
        let (is, was) = (resist(&s.after), resist(before));
        check((0..3).all(|i| was[i] < limit[i] - ROUNDING || is[i] >= limit[i] - ROUNDING), &format!("{} costs a resistance", s.id));
        check(left(&s.after) <= left(before) + ROUNDING, &format!("{} leaves more resistance missing", s.id));
        let (up, (good, bad)) = (raised(&s.after, before), crate::assess::phrases(&s.gain, true));
        check(!good.is_empty() || bad.is_empty(), &format!("{} only takes away", s.id));
        check(up.is_empty() || s.gain.dps_pct.min(s.gain.ehp_pct) > -10.0 || s.why.contains("It costs"), &format!("{} doesn't say what it costs", s.id));
        before = &s.after;
    }
    // (in hardcore surviving is worth that)
    check(dps_of(&p.full) >= 0.9 * dps_of(&p.now) || crate::combat::hardcore(), "the plan ends with less damage than now");
}
fn say(both: &Outcomes, now: &Stats) -> String {
    let one = |o: &Outcome| format!("{} / {} / {} fire, cold, lightning, {:.0} damage, {:.0} tankiness", o.resist[0], o.resist[1], o.resist[2], o.damage, o.tanky);
    let (r, d) = (&both.resistances, &both.damage);
    format!("resistances first: {}\n      more damage: {}\n  something to decide: {}{}", one(r), one(d), both.matter(now), if r.finds || d.finds { ", with rares to find" } else { "" })
        + &if both.matter(now) { format!("\n  Home asks: {}", crate::mapwords::choice_title(Some(both))) } else { String::new() }
}
/// The characters in maps of test/fixtures (`--selftest --maps`; `POE2_FIXTURES`: where the files are), each both ways, with and without
/// trading, also in hardcore. The first three follow the target build when it's there, the others are guide builds.
pub fn over_fixtures(svc: &crate::service::Services, plan: &str) -> usize {
    use crate::brain::{think_aside, think_checked, Context};
    let dir = std::env::var_os("POE2_FIXTURES").map(std::path::PathBuf::from).unwrap_or_else(|| crate::paths::root().join("test").join("fixtures"));
    let mut files: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "xml") && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("maps-"))).collect();
    files.sort();
    let mut fails = usize::from(files.is_empty());
    for (file, hardcore, ssf) in files.iter().flat_map(|f| [(f, false, false), (f, false, true), (f, true, false), (f, true, true)]) {
        let name = format!("{}{}{}", file.file_stem().unwrap_or_default().to_string_lossy(), if hardcore { ", hardcore" } else { "" }, if ssf { ", without trading" } else { "" });
        // (surviving counts for more there, also for which rares to look for)
        crate::combat::set_hardcore(hardcore);
        svc.assistant.reset();
        let mut check = |ok: bool, what: &str| {
            if !ok {
                println!("FAIL maps: {name}: {what}");
                fails += 1;
            }
        };
        let ours = ["maps-65", "maps-75", "maps-88"].iter().any(|n| file.ends_with(format!("{n}.xml")));
        let req = Request { plan: if ours { plan.into() } else { String::new() }, character: std::fs::read_to_string(file).unwrap_or_default(), act: "endgame".into(), maps: Some(Maps::new(69, None)), ..Default::default() };
        let other = Request { maps: Some(Maps::new(69, Some(Choice::Damage))), ..req.clone() };
        let ctx = Context { ssf, market: crate::craftplan::Market { budget: 10.0, prices: None }, ..Default::default() };
        let made = svc.assistant.analyze(&req).and_then(|a| Ok((think_checked(svc, &req, &a, &ctx)?, think_aside(svc, &a, &other, &ctx, &|| false)?)));
        let ((p, left_open), w) = match made {
            Ok((p, Some(w))) => (p, w),
            Ok(_) => {
                check(false, "the other way was given up");
                continue;
            }
            Err(e) => {
                check(false, &format!("{e:#}"));
                continue;
            }
        };
        steps_hold(&p, &mut check);
        check(!ours || ssf || plan.is_empty() || missing(&p.full) <= ROUNDING, "resistances don't get to 75%");
        if let Some(slot) = left_open {
            check(false, &format!("a resistance stays short, and a rare could close it for a slot the plan leaves alone ({slot})"));
        }
        // (alone, more slots are looked at until nothing is short)
        check(p.evals as f64 <= if ssf { 2.0 } else { 1.25 } * w.plan.evals as f64, "it takes many more calculations");
        let both = Outcomes::of(Maps::new(69, None), &p, &w.plan);
        let left = |o: &Outcome| (0..3).map(|i| (o.limit[i] - o.resist[i]).max(0.0)).sum::<f64>();
        // (the one it can happen to, alone: then the choice has to be there, with a title that fits)
        let told = file.ends_with("maps-99-deadeye.xml") && both.turned() && both.matter(&p.now) && !crate::mapwords::choice_title(Some(&both)).contains("Which matters more");
        check(left(&both.resistances) <= left(&both.damage) + ROUNDING || told, "resistances first closes less than more damage");
        println!("{name}: {:?} for tier 1, {:?} for tier 15; {} and {} calculations, {} and {} ms\n{}", ready(&p.now, 65), ready(&p.now, 79), p.evals, w.plan.evals, p.ms, w.plan.ms, say(&both, &p.now));
        for s in &p.steps {
            println!("    {}: {}. {}", s.title, crate::assess::summary(&s.gain), s.why);
        }
        p.insights.iter().filter(|i| ["has to wait", "isn't in this plan"].iter().any(|t| i.title.ends_with(t))).for_each(|i| println!("    ! {}: {}", i.title, i.text));
    }
    crate::combat::set_hardcore(false);
    println!("characters in maps: {}", if fails == 0 { "ok" } else { "FAILED" });
    fails
}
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
    if m.caps {
        steps_hold(p, &mut check);
    }
    let (key, other) = (req.key(), Request { maps: Some(Maps { caps: !m.caps, ..m }), ..req.clone() });
    let a = match svc.assistant.analyze(req) {
        Ok(a) => a,
        Err(e) => {
            check(false, &format!("{e:#}"));
            return fails;
        }
    };
    // what you wear with more on it, so there's something to say about it
    let Some(raw) = a.you().details.items.values().next().map(|i| format!("{}\n+60 to maximum Life\n+12% to Fire Resistance\n", i.raw.trim_end())) else { return fails };
    let answer = |r: &Request| svc.assistant.analyze(r).and_then(|a| svc.assistant.compare(a.key.as_deref().unwrap_or(""), &raw)).ok().and_then(|c| serde_json::to_value(c).ok());
    let item_check = || {
        let t = Instant::now();
        let got = answer(req);
        (t.elapsed().as_secs_f64() * 1000.0, got)
    };
    let quiet = item_check();
    let right = quiet.1.clone().filter(|c| c["results"].as_array().is_some_and(|r| r.iter().any(|r| r["stats"] != c["base"])));
    check(right.is_some(), "an item check says nothing");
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
        let made = think_aside(svc, &a, &other, ctx, &|| false);
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        (made, checks.join().unwrap_or_default())
    });
    let ms = t.elapsed().as_millis();
    let after = item_check();
    check(after.1 == right && waits.iter().all(|w| w.1 == right), "an item check answers something else while the other way is worked out, or after it");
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

    println!("{}", say(&Outcomes::of(m, p, &w.plan), &p.now));

    // given up at once when it's not wanted any more, and when something else was calculated
    let calls = std::cell::Cell::new(0);
    let count = || { calls.set(calls.get() + 1); calls.get() };
    let t = Instant::now();
    check(matches!(think_aside(svc, &a, &other, ctx, &|| count() > 5), Ok(None)) && calls.get() == 6, "it goes on after it was stopped");
    println!("  stopped after 5 calls: {} ms", t.elapsed().as_millis());
    check(shown(), "the shown plan isn't the latest after a stop");
    calls.set(0);
    let elsewhere = Request { act: "5".into(), maps: None, ..req.clone() };
    let butt_in = || { if count() == 5 { let _ = svc.assistant.analyze(&elsewhere); } false };
    check(matches!(think_aside(svc, &a, &other, ctx, &butt_in), Ok(None)), "it goes on with another character");
    check(matches!(think_aside(svc, &a, &other, ctx, &|| false), Ok(None)), "it starts with another character");
    check(item_check().1 == right, "the shown analysis doesn't come back");

    // the same as asking for it in the first place
    let t = Instant::now();
    check(take_over(svc, &w).is_ok(), "switching");
    println!("  switched in {} ms", t.elapsed().as_millis());
    let there = latest(Some(&other.key())).map_or(false, |l| Arc::ptr_eq(&l, &w.plan)) && svc.assistant.analyze(&other).map_or(false, |b| Arc::ptr_eq(&b, &w.analysis));
    check(there, "the other way isn't the latest after switching to it");
    check(answer(&other) == right, "an item check answers something else after switching"); // (it's the same character)
    svc.assistant.reset();
    match svc.assistant.analyze(&other).and_then(|b| Ok((think(svc, &other, &b, ctx)?, b))) {
        Ok((q, b)) => {
            let plain = |a: &crate::model::Analysis| { let mut v = serde_json::to_value(a).unwrap_or_default(); v["at"] = 0.into(); v };
            check(plain(&crate::brain::show(svc, &b, &q)) == plain(&w.analysis), "its analysis differs from one made from scratch");
            check(plan_text(&q) == plan_text(&w.plan), "its plan differs from one made from scratch");
        }
        Err(e) => check(false, &format!("{e:#}")),
    }
    let _ = svc.assistant.analyze(req); // as it was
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

    fn st(res: [f64; 3], hits: [f64; 5]) -> Stats {
        let mut s = Stats([("CombinedDPS".to_string(), 1000.0), ("TotalEHP".to_string(), 5000.0)].into());
        ELEMENTS.iter().zip(res).for_each(|(e, r)| drop(s.0.insert(format!("{}Resist", e.0), r)));
        ["Physical", "Fire", "Cold", "Lightning", "Chaos"].iter().zip(hits).filter(|x| x.1 > 0.0).for_each(|(t, h)| drop(s.0.insert(format!("{t}MaximumHitTaken"), h)));
        s
    }
    fn with(mut s: Stats, k: &str, v: f64) -> Stats {
        s.0.insert(k.into(), v);
        s
    }
    const HIT: [f64; 5] = [2000.0; 5];

    #[test]
    fn the_tables_are_path_of_buildings() {
        let Ok(t) = std::fs::read_to_string(crate::paths::pob_src().join("Data").join("Misc.lua")) else { return };
        for (name, ours) in [("data.monsterDamageTable = {", DAMAGE), ("data.monsterLifeTable = {", LIFE)] {
            let all: Vec<f64> = t.split_once(name).unwrap().1.split_once('}').unwrap().0.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            for (i, x) in ours.iter().enumerate() {
                assert!((all[LEVEL as usize - 1 + i] - x).abs() < 0.01, "{name} level {}", LEVEL as usize + i);
            }
        }
        assert!((more_life(65, 65), more_life(1, 200)) == (1.0, 36012.0 / 6203.0));
    }
    #[test]
    fn how_you_stand() {
        // short comes before thin, the lowest first, and a point or two isn't worth a word
        let gap = |element, has| Gap { element, has, limit: 75.0 };
        assert_eq!(ready(&st([58.0, 75.0, -6.0], [100.0; 5]), 69), Some(Ready::Short(vec![gap("lightning", -6.0), gap("fire", 58.0)])));
        assert_eq!(ready(&st([71.0, 75.0, 75.0], HIT), 69), Some(Ready::Fine));
        assert_eq!(short(&st([71.0, 80.0, 75.0], HIT)), [4.0, 0.0, 0.0]);
        // 240.4 at level 69: under 961.6 is frail, under 1,442.4 is thin
        let hit = |h: f64| ready(&st([75.0; 3], [h, 5000.0, 5000.0, 5000.0, 5000.0]), 69);
        assert_eq!(hit(961.0), Some(Ready::Frail { ty: "physical", hit: 961.0 }));
        assert_eq!(hit(1442.0), Some(Ready::Thin { ty: "physical", hit: 1442.0 }));
        assert_eq!(hit(1443.0), Some(Ready::Fine));
        // chaos counts for 0.4, and an immune one not at all
        assert_eq!(ready(&st([75.0; 3], [2000.0, 2000.0, 2000.0, 2000.0, 380.0]), 69), Some(Ready::Frail { ty: "chaos", hit: 380.0 }));
        assert_eq!(ready(&st([75.0; 3], [2000.0, 2000.0, 2000.0, 2000.0, 0.0]), 69), Some(Ready::Fine));
        assert_eq!(ready(&st([0.0; 3], [0.0; 5]), 69), None);
        // your own limit is lower: 70 is all there is
        let limited = with(st([70.0, 60.0, 75.0], HIT), "FireResistLimit", 70.0);
        assert_eq!((limits(&limited), short(&limited)), ([70.0, 75.0, 75.0], [0.0, 15.0, 0.0]));
    }
    #[test]
    fn how_risky_a_map_is() {
        let hit = |h: f64| st([75.0; 3], [h; 5]);
        assert_eq!([2000.0, 1300.0, 900.0].map(|h| risk(&hit(h), 69, 0)), [Some(Risk::Good), Some(Risk::Careful), Some(Risk::Risky)]);
        // you've come through this level
        assert_eq!([1300.0, 900.0].map(|h| risk(&hit(h), 69, 69)), [Some(Risk::Good), Some(Risk::Careful)]);
        assert_eq!([1300.0, 900.0].map(|h| risk(&hit(h), 69, 68)), [Some(Risk::Careful), Some(Risk::Risky)]);
        // resistances aren't forgiven, but a few points don't count
        assert_eq!([(30.0, 65), (30.0, 74), (50.0, 74), (72.0, 74)].map(|(r, l)| risk(&st([r, 75.0, 75.0], HIT), l, 79)), [Some(Risk::Careful), Some(Risk::Risky), Some(Risk::Careful), Some(Risk::Good)]);
        assert_eq!(risk(&st([30.0; 3], [0.0; 5]), 74, 0), None);
    }
    #[test]
    fn only_counts_while_its_on() {
        use crate::brain::worth;
        let (now, more) = (st([40.0, 75.0, 75.0], HIT), st([60.0, 75.0, 75.0], HIT));
        let plain = worth(&more, &now);
        {
            let _damage = aim(Some(Maps::new(69, Some(Choice::Damage))));
            assert!(!on() && worth(&more, &now) == plain);
        }
        let _on = aim(Some(Maps::new(69, None)));
        assert!((worth(&more, &now) - plain - 20.0 * POINT).abs() < 1e-9);
        {
            let _off = aim(None);
            assert!(!on() && worth(&more, &now) == plain && keeps_caps(&now, &more));
        }
        assert!(on());
        let (a, b) = (more.clone(), now.clone());
        assert!(std::thread::spawn(move || !on() && worth(&a, &b) == plain).join().unwrap());
        // a resistance at its limit stays there; between two short ones it may move, as long as less is missing in the end
        assert!(!keeps_caps(&st([75.0, 60.0, 75.0], HIT), &now) && keeps_caps(&more, &now));
        assert!(keeps_caps(&st([20.0, 50.0, 75.0], HIT), &st([40.0, 20.0, 75.0], HIT)) && !keeps_caps(&st([20.0, 35.0, 75.0], HIT), &st([40.0, 20.0, 75.0], HIT)));
        assert_eq!(drops(&st([75.0, 60.0, 75.0], HIT), &now).iter().map(|g| g.element).collect::<Vec<_>>(), ["cold"]);
        assert_eq!(raised(&more, &now).iter().map(|g| (g.element, g.has)).collect::<Vec<_>>(), [("fire", 40.0)]);
        // thin: hits you survive count double
        let tougher = st([40.0, 75.0, 75.0], [2600.0; 5]);
        look(&st([75.0; 3], HIT));
        let fine = worth(&tougher, &now);
        look(&st([75.0; 3], [1200.0; 5]));
        assert!((worth(&tougher, &now) - fine - 0.5 * tank_weight() * 1.3f64.ln()).abs() < 1e-9);
        // getting ready for a boss: that fight says which hits count, resistances stay
        let _boss = crate::boss::aim(Some(&crate::brain::BossFight { damage: vec![("Fire".into(), 1.0)], ..Default::default() }));
        assert_eq!((worth_of_maps(&tougher, &now), worth_of_maps(&more, &now)), (0.0, 20.0 * POINT));
    }
    #[test]
    fn an_item_that_lowers_the_limit_costs_resistance() {
        // The Brass Dome: -10% to all maximum elemental resistances
        let dome = |r| ["Fire", "Cold", "Lightning"].iter().fold(st([r; 3], [3000.0; 5]), |s, e| with(s, &format!("{e}ResistLimit"), 65.0));
        let full = st([75.0; 3], HIT);
        let is = |element, was, has| Loss { element, was, has, limit: 75.0 };
        assert_eq!(drops(&dome(65.0), &full), [is("fire", None, 65.0), is("cold", None, 65.0), is("lightning", None, 65.0)]);
        assert!(undoes(&dome(65.0), &full) && closed(&dome(65.0), &full) == -30.0);
        // on the character as it stands it's the limit that counts, and taking it off again costs nothing
        assert!(gaps(&dome(65.0)).is_empty() && drops(&st([65.0; 3], HIT), &dome(65.0)).is_empty() && !undoes(&full, &dome(65.0)));
        let _on = aim(Some(Maps::new(69, None)));
        assert!(!keeps_caps(&dome(65.0), &full) && keeps_caps(&full, &dome(65.0)) && keeps_caps(&st([65.0; 3], HIT), &dome(65.0)));
        assert!((worth_of_maps(&dome(65.0), &full) - worth_of_maps(&st([65.0; 3], [3000.0; 5]), &full)).abs() < 1e-9);
    }
    #[test]
    fn what_undoes_the_plan() {
        let now = st([40.0, 75.0, -6.0], HIT);
        // short already, and lower still
        assert_eq!(drops(&st([40.0, 75.0, -22.0], HIT), &now), [Loss { element: "lightning", was: Some(-6.0), has: -22.0, limit: 75.0 }]);
        assert!(undoes(&st([40.0, 75.0, -22.0], HIT), &now) && !undoes(&st([40.0, 75.0, -9.0], HIT), &now));
        // another one makes up for it
        let swap = st([70.0, 75.0, -22.0], HIT);
        assert!(drops(&swap, &now).is_empty() && !undoes(&swap, &now));
        // but not for one at its limit, unless it's a point or two
        assert!(undoes(&st([75.0, 60.0, -6.0], HIT), &now) && !undoes(&st([75.0, 73.0, -6.0], HIT), &now));
    }
    #[test]
    fn a_step_for_the_hits_you_survive_says_so() {
        let mut after = st([75.0; 3], [2300.0, 2000.0, 2000.0, 2000.0, 2000.0]);
        let mut before = st([75.0; 3], [2000.0; 5]);
        (after.0.insert("TotalEHP".into(), 9300.0), before.0.insert("TotalEHP".into(), 10_000.0));
        let words = || crate::assess::phrases(&crate::assess::delta(&after, &before), true);
        assert_eq!(words(), (vec![], vec!["-7% tankiness".to_string()]));
        let _on = aim(Some(Maps::new(69, None)));
        assert_eq!(words(), (vec!["+15% physical hit you survive".to_string()], vec!["-7% tankiness".to_string()]));
        assert_eq!(hits_gain(&before, &before), None);
    }
    #[test]
    fn when_theres_something_to_decide() {
        let way = |resist, damage| Outcome { resist, limit: [75.0; 3], damage, ..Default::default() };
        let both = |r: Outcome, d: Outcome| Outcomes { resistances: r, damage: d, now: (439.0, 1736.0) };
        let short = st([-2.0, 7.0, -6.0], HIT);
        let o = both(way([75.0; 3], 942.0), way([33.0, 25.0, -27.0], 1961.0));
        assert!(o.matter(&short) && !o.matter(&st([75.0; 3], HIT)));
        assert!(!both(way([75.0; 3], 942.0), way([33.0; 3], 1000.0)).matter(&short));
        assert!(!both(way([75.0; 3], 942.0), way([75.0, 80.0, 71.0], 1961.0)).matter(&short));
        // the damage can't be measured, or resistances first gives more of it as well
        assert!(!both(way([75.0; 3], 0.0), way([33.0; 3], 0.0)).matter(&short) && !both(way([75.0; 3], 1961.0), way([33.0; 3], 942.0)).matter(&short));
        // the names don't hold: more damage ends with fewer points missing. Whatever the damage does, that has to be said
        let deadeye = both(way([30.0, 75.0, -16.0], 345_879.0), way([45.0, 63.0, 2.0], 303_952.0));
        assert!(deadeye.turned() && deadeye.matter(&short) && !deadeye.damage_ahead());
        assert!(!deadeye.matter(&st([75.0; 3], HIT)) && !o.turned() && !o.damage_ahead());
        for (points, is) in [(4.0, false), (5.0, true)] {
            let b = both(way([40.0; 3], 0.0), way([40.0, 40.0 + points, 40.0], 0.0));
            assert_eq!((b.turned(), b.matter(&short), b.damage_ahead()), (is, is, is));
        }
        // past a limit it doesn't count
        assert!(!both(way([75.0, 75.0, 60.0], 942.0), way([75.0, 81.0, 60.0], 942.0)).turned());
        // one number behind is enough to leave it open
        let tough = |o: Outcome, tanky| Outcome { tanky, ..o };
        let (r, d) = (tough(way([20.0, 60.0, 20.0], 900.0), 5000.4), way([50.0, 60.0, 20.0], 900.0));
        assert!(both(r.clone(), tough(d.clone(), 5000.0)).damage_ahead() && !both(r.clone(), tough(d.clone(), 4999.0)).damage_ahead());
        assert!(!both(r.clone(), tough(Outcome { damage: 899.0, ..d.clone() }, 6000.0)).damage_ahead());
        assert!(!both(r, tough(Outcome { resist: [70.0, 59.0, 20.0], ..d }, 6000.0)).damage_ahead());
    }
}
