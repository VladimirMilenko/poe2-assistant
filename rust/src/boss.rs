//! The next boss: who it is, what it hits with, and what getting ready for that one fight means for the plan.
//!
//! Who deals what comes from assets/bosses.json (put together from the game's data and guides). The shares are estimates, so they
//! only steer the plan and are never shown as numbers. How big a boss's hits are isn't known at all: the app only says what
//! you survive, which Path of Building measures.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::LazyLock;

use crate::assess::{fmt_num, list};
use crate::brain::{BossFight, BrainPlan, Insight, StepKind};
use crate::combat::{ehp_of, tank_weight};
use crate::model::{Analysis, Stats};
use crate::road::Goal;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Boss {
    pub name: String,
    pub area_id: String,
    pub area: String,
    /// "in the Titan Grotto"
    pub place: String,
    pub act: u32,
    pub level: u32,
    /// (type, share), the biggest first; empty = not known
    pub damage: Vec<(String, f64)>,
    /// the types are well established
    pub sure: bool,
    /// what to watch out for
    pub about: String,
    /// ends its act
    #[serde(default)]
    pub last: bool,
    /// lowest waystone tier that opens its area; 0 = none needed
    #[serde(default)]
    pub tier: u32,
    /// maps: how you get to it. "Takes a tier 10 waystone or higher."
    #[serde(default)]
    pub needs: String,
    /// dying there costs nothing and you can try again
    #[serde(default)]
    pub free_tries: bool,
    /// the hit nobody should try to survive, for Home: "Her gravity slam hits far harder than the rest: get out of it, …"
    #[serde(default)]
    pub beware: String,
}
impl Boss {
    /// Some bosses are met twice, in different areas.
    pub fn key(&self) -> String {
        format!("{}:{}", self.area_id, self.name)
    }
    pub fn fight(&self) -> BossFight {
        BossFight { name: self.name.clone(), area: self.area.clone(), area_level: self.level as f64, damage: self.damage.clone() }
    }
    /// Trials can be done in any act from their own on.
    fn trial(&self) -> bool {
        self.area_id.starts_with("Sanctum")
    }
    /// "Hits mostly with physical damage, and some fire."
    pub fn hits_with(&self) -> String {
        let Some(top) = self.damage.first() else { return "What it hits with isn't known.".into() };
        // one type stands out, or two or three share it
        let main = if top.1 >= 0.6 { vec![top.0.as_str()] } else { main_types(&self.damage) };
        let some: Vec<&str> = self.damage.iter().map(|d| (d.0.as_str(), d.1)).filter(|d| d.1 >= 0.08 && !main.contains(&d.0)).map(|d| d.0).collect();
        let words = |t: &[&str]| list(&t.iter().map(|x| x.to_lowercase()).collect::<Vec<_>>());
        format!(
            "{}{} with {} damage{}.",
            if self.sure { "Hits" } else { "Probably hits" },
            if main.len() == 1 && top.1 < 0.9 { " mostly" } else { "" },
            words(&main),
            if some.is_empty() { String::new() } else { format!(", and some {}", words(&some)) }
        )
    }
}

pub fn all() -> &'static [Boss] {
    static ALL: LazyLock<Vec<Boss>> = LazyLock::new(|| serde_json::from_str(include_str!("../assets/bosses.json")).expect("bosses.json"));
    &ALL
}
/// Campaign rewards you only have once the boss is dead.
const REWARDS: &[(&str, &str)] = &[
    ("a1-beira", "Beira of the Rotten Pack"),
    ("a1-crowbell", "The Crowbell"),
    ("a1-candlemass", "Candlemass, the Living Rite"),
    ("a2-kabala", "Kabala, Constrictor Queen"),
    ("a3-silverfist", "Mighty Silverfist"),
    ("a3-ignagduk", "Ignagduk, the Bog Witch"),
    ("a3-blackjaw", "Blackjaw, the Remnant"),
    ("a4-yama", "Yama The White"),
    ("a4-shark", "Great White One"),
    ("a5-veronica", "Thrax, Cyclops of Trarthus"),
    ("a5-armando", "Armando, the Showman"),
    ("a5-blight", "Heart of the Blight"),
    ("a6-oriana", "Oriana, the Fractured"),
];

/// Where one character is among the bosses. Saved with the app's state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Progress {
    /// the area you're in: "G1_15", as the game's log calls it
    pub area: String,
    /// areas with a boss that you've been in and not moved past, with their level
    pub seen: Vec<(String, u32)>,
    /// bosses behind you
    pub past: BTreeSet<String>,
    /// the boss the plan gets you ready for
    pub aim: Option<String>,
    /// maps: how far you've come, and what matters more to you there (road.rs)
    pub trail: crate::road::Trail,
}
impl Progress {
    /// You entered an area. The log doesn't say when a boss dies, so a boss counts as passed once you've been in its area and
    /// then go on to one of a higher level. Towns, hideouts and going back change nothing.
    pub fn enter(&mut self, code: &str, level: u32) {
        let id = code.strip_prefix("C_").unwrap_or(code);
        self.area = id.to_string();
        // (maps are another matter: levels go up and down there. See road.rs)
        let has_boss = all().iter().any(|b| b.act < 7 && b.area_id == id);
        if id.ends_with("_town") || !(has_boss || crate::extras::act_of_area(id).is_some()) {
            return;
        }
        let (past, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut self.seen).into_iter().partition(|s| s.0 != id && s.1 < level);
        self.past.extend(all().iter().filter(|b| past.iter().any(|p| p.0 == b.area_id)).map(Boss::key));
        self.seen = stay;
        if has_boss && !self.seen.iter().any(|s| s.0 == id) {
            self.seen.push((id.to_string(), level));
        }
    }
    /// `done`: campaign rewards you have.
    fn is_past(&self, b: &Boss, act: u32, done: &BTreeSet<String>) -> bool {
        (act >= 7 && b.act < 7) || (b.act < act && !b.trial()) || self.past.contains(&b.key()) || REWARDS.iter().any(|r| r.1 == b.name && done.contains(r.0))
    }
    /// The boss of the area you're in, or else the one that ends the act. In maps: the next one on the main path.
    pub fn next(&self, act: u32, done: &BTreeSet<String>) -> Option<&'static Boss> {
        if act >= 7 {
            return match crate::road::goal(self) {
                Goal::Boss(b) | Goal::Ask(b) => Some(b),
                Goal::First | Goal::Done => None,
            };
        }
        let open = |b: &&Boss| b.act < 7 && !self.is_past(b, act, done);
        all().iter().find(|b| b.area_id == self.area && open(b)).or_else(|| all().iter().filter(|b| b.last && open(b)).min_by_key(|b| b.act))
    }
    /// The boss the plan aims at.
    pub fn aimed(&self) -> Option<&'static Boss> {
        let k = self.aim.as_ref()?;
        all().iter().find(|b| b.key() == *k)
    }
    /// Stop aiming at a boss you're past. Says which one it was.
    pub fn leave(&mut self, act: u32, done: &BTreeSet<String>) -> Option<&'static Boss> {
        let b = self.aimed().filter(|b| self.is_past(b, act, done))?;
        self.aim = None;
        Some(b)
    }
}

// ───────── what the fight does to the value of a change ─────────

/// Half of the usual weight of being tanky stays (dodging, blocking and everything else in the arena still count), and
/// surviving this boss's kinds of damage counts once in full on top. In a duel, twice the damage and twice the hits you can take
/// are worth the same, and with this the two are about even.
const GENERAL: f64 = 0.5;
const HOLD: f64 = 1.0;

thread_local! {
    static AIM: RefCell<Option<BossFight>> = const { RefCell::new(None) };
}
/// While this lives, `brain::worth` on this thread also counts surviving `fight`. (Not a parameter: it's asked in dozens of places,
/// and an item check on another thread must not notice.)
#[must_use]
pub struct Aim(Option<BossFight>);
pub fn aim(fight: Option<&BossFight>) -> Aim {
    Aim(AIM.with(|a| a.replace(fight.cloned())))
}
impl Drop for Aim {
    fn drop(&mut self) {
        let before = self.0.take();
        AIM.with(|a| a.replace(before));
    }
}
/// There's a fight to get ready for on this thread.
pub fn aiming() -> bool {
    AIM.with(|a| a.borrow().is_some())
}
/// What `brain::worth` adds for the fight; 0 when there is none.
pub fn worth_of_fight(after: &Stats, before: &Stats) -> f64 {
    AIM.with(|a| a.borrow().as_ref().map_or(0.0, |f| fight_value(after, before, f)))
}
/// Getting ready for a fight, a change that makes you easier to kill by what the boss hits with is no help, however much damage it
/// gives. True when there's no fight.
pub fn holds_up(after: &Stats, before: &Stats) -> bool {
    AIM.with(|a| a.borrow().as_ref().map_or(true, |f| hold_change(after, before, f) > -0.01))
}
/// Enough against this boss to be worth getting something for it alone: about 10%.
pub fn clear_gain(after: &Stats, before: &Stats) -> bool {
    AIM.with(|a| a.borrow().as_ref().map_or(false, |f| hold_change(after, before, f) >= 0.095))
}
/// ("fire", 34.0): what a change does to the biggest hit you survive, of the boss's main type that moves most.
pub fn fight_gain(after: &Stats, before: &Stats) -> Option<(String, f64)> {
    AIM.with(|a| moved(after, before, &a.borrow().as_ref()?.damage).map(|(t, x, y)| (t.to_lowercase(), (y / x - 1.0) * 100.0)))
}
fn fight_value(after: &Stats, before: &Stats, f: &BossFight) -> f64 {
    let ehp = ((ehp_of(after) + 1.0) / (ehp_of(before) + 1.0)).ln();
    tank_weight() * (HOLD * hold_change(after, before, f) + (GENERAL - 1.0) * ehp)
}
/// How much more of this boss you can take: ln of the ratio. When its types aren't known: of any damage.
fn hold_change(after: &Stats, before: &Stats, f: &BossFight) -> f64 {
    match (holds(after, &f.damage), holds(before, &f.damage)) {
        (Some(a), Some(b)) => (a / b).ln().clamp(-2.0, 2.0),
        _ => ((ehp_of(after) + 1.0) / (ehp_of(before) + 1.0)).ln(),
    }
}
/// The biggest hit of a type you survive. None: PoB has no limit for it (immune), or no numbers at all.
fn hit(s: &Stats, ty: &str) -> Option<f64> {
    s.get(&format!("{ty}MaximumHitTaken")).filter(|h| *h > 0.0)
}
/// Hits of this mix that you survive: each type takes its share of the damage divided by the biggest hit of that type you survive,
/// so your weakest of its main types counts most.
pub fn holds<T: AsRef<str>>(s: &Stats, damage: &[(T, f64)]) -> Option<f64> {
    TYPES.iter().any(|t| hit(s, t).is_some()).then_some(())?;
    (!damage.is_empty()).then(|| 1.0 / damage.iter().map(|(t, share)| hit(s, t.as_ref()).map_or(0.0, |h| share / h)).sum::<f64>().max(1e-9))
}

const TYPES: [&str; 5] = ["Physical", "Fire", "Cold", "Lightning", "Chaos"];
/// The types that matter in the fight, the biggest first.
fn main_types(damage: &[(String, f64)]) -> Vec<&str> {
    damage.iter().enumerate().filter(|(i, d)| *i == 0 || d.1 >= 0.2).map(|x| x.1 .0.as_str()).collect()
}
fn n0(x: f64) -> String {
    fmt_num(Some(x), 0)
}
/// How you stand against it, measured: the biggest hit of its types you survive, next to your other types. Nothing about a type when
/// its types aren't known.
pub fn stand(s: &Stats, damage: &[(String, f64)]) -> Option<String> {
    if damage.is_empty() {
        return TYPES.iter().filter_map(|t| hit(s, t)).min_by(f64::total_cmp).map(|h| format!("You survive any single hit of up to {}, whatever its kind.", n0(h)));
    }
    let of = main_types(damage);
    let low = of.iter().filter_map(|t| Some((*t, hit(s, t)?))).min_by(|a, b| a.1.total_cmp(&b.1));
    let Some((ty, h)) = low else {
        return TYPES.iter().any(|t| hit(s, t).is_some()).then(|| format!("Path of Building finds no {} hit that would kill you.", of[0].to_lowercase()));
    };
    let rest: Vec<f64> = TYPES.iter().filter(|t| **t != ty).filter_map(|t| hit(s, t)).collect();
    let (min, max) = (rest.iter().copied().fold(f64::MAX, f64::min), rest.iter().copied().fold(0.0, f64::max));
    let start = format!("The biggest {} hit you survive is {}", ty.to_lowercase(), n0(h));
    Some(if rest.is_empty() {
        format!("{start}.")
    } else if h * 1.1 < min {
        format!("{start}. That's your weak spot: for every other kind it's at least {}.", n0(min))
    } else if h > max * 1.1 {
        format!("{start}, more than of any other kind.")
    } else if min * 1.15 >= h && max <= h * 1.15 {
        format!("{start}, about the same as for the other kinds.")
    } else {
        format!("{start}. For the other kinds it's between {} and {}.", n0(min), n0(max))
    })
}

// ───────── words for the plan ─────────

/// Its main type that a change does most for (or against): (type, before, after).
fn moved<'a>(after: &Stats, before: &Stats, damage: &'a [(String, f64)]) -> Option<(&'a str, f64, f64)> {
    let share = |t: &str| damage.iter().find(|d| d.0 == t).map_or(0.0, |d| d.1);
    let by = |x: &(&str, f64, f64)| (share(x.0) * (x.2 / x.1).ln()).abs();
    main_types(damage).into_iter().filter_map(|t| Some((t, hit(before, t)?, hit(after, t)?))).max_by(|x, y| by(x).total_cmp(&by(y))).filter(|x| (x.2 / x.1 - 1.0).abs() >= 0.03)
}
fn moved_words((ty, a, b): (&str, f64, f64)) -> String {
    format!("The biggest {} hit you survive {} from {} to {}.", ty.to_lowercase(), if b > a { "goes" } else { "drops" }, n0(a), n0(b))
}
/// The biggest hit you survive, before and after, of the main type you're weakest against each time: ("930", "1,240", "biggest fire
/// hit you survive"), and by how much (0.33). Naming only the type that gained most would sound readier than you are.
pub fn headline(after: &Stats, before: &Stats, f: &BossFight) -> Option<(String, String, String, f64)> {
    let of = main_types(&f.damage);
    let low = |s: &Stats| of.iter().filter_map(|t| hit(s, t)).min_by(f64::total_cmp);
    let (a, b) = (low(before)?, low(after)?);
    let what = if of.len() == 1 { format!("biggest {} hit you survive", of[0].to_lowercase()) } else { "biggest hit of its kinds you survive".into() };
    (b >= a * 1.03).then(|| (n0(a), n0(b), what, b / a - 1.0))
}
/// Say at each step what it does in the fight, and which ones are only for it.
pub fn explain(p: &mut BrainPlan, a: &Analysis, f: &BossFight) {
    let mut before = p.now.clone();
    for s in &mut p.steps {
        if let Some(m) = moved(&s.after, &before, &f.damage) {
            s.why = format!("{} {}", s.why, moved_words(m)).trim().to_string();
        }
        let lasting = {
            let _none = aim(None);
            crate::brain::worth(&s.after, &before)
        };
        // (passives and gems stay, and so does what your build wants anyway)
        let for_now = matches!(s.kind, StepKind::Gear | StepKind::Wear | StepKind::Utility) && !p.asks.iter().any(|a| a.id == s.id && a.about.iter().any(|x| x.id.starts_with("unique-")));
        if for_now && lasting < 0.005 && hold_change(&s.after, &before, f) > 0.01 {
            let back = s.slot.as_ref().and_then(|x| a.you().details.items.get(x)).map(|i| format!(" Put {} back on afterwards.", i.summary.display_name())).unwrap_or_default();
            let t = format!("Only worth it for this fight.{back}");
            s.note = Some(match s.note.take() { Some(x) => format!("{t} {x}"), None => t });
        }
        before = s.after.clone();
    }
    p.boss = Some(f.clone());
}
/// Nothing in the plan makes a real difference to its hits: better said than left to find out.
pub fn little_helps(p: &BrainPlan, f: &BossFight) -> Option<Insight> {
    if f.damage.is_empty() || hold_change(&p.full, &p.now, f) >= 0.03 {
        return None;
    }
    let of = list(&main_types(&f.damage).iter().map(|t| t.to_lowercase()).collect::<Vec<_>>());
    Some(Insight { title: format!("Little helps against {} hits right now", of), text: format!("Nothing you can get at your level makes a real difference to the hits of {} you survive. Not getting hit counts more in this fight.", f.name) })
}

// ───────── charms ─────────

/// A charm you own for the fight.
pub struct CharmPick {
    pub title: String,
    pub how: String,
    pub why: String,
    pub note: Option<String>,
}
#[derive(Deserialize)]
struct WornCharm {
    #[serde(default)]
    base: String,
    #[serde(default)]
    raw: String,
}
/// These save you from what kills in most boss fights and don't show in any number: they stay.
const KEEP: [&str; 2] = ["Stone Charm", "Thawing Charm"];
/// The charm you own that does most against this boss's damage, if it's worth a slot. Measured by Path of Building as while it works.
pub fn charm(call: &dyn Fn(&str, Value) -> anyhow::Result<Value>, common: &Value, owned: &[String], level: f64, f: &BossFight) -> anyhow::Result<Option<CharmPick>> {
    let named = |raw: &str| raw.lines().take(4).any(|l| l.split(|c: char| !c.is_alphabetic()).any(|w| w == "Charm" || w == "Charms"));
    let mut mine: Vec<(String, crate::model::ItemSummary)> = vec![];
    for raw in owned.iter().filter(|r| named(r)) {
        let r = call("parseItem", json!({ "raw": raw }))?;
        if let Ok(i) = serde_json::from_value::<crate::model::ItemSummary>(r) {
            if i.ty == "Charm" && i.req.level <= level && !mine.iter().any(|m| m.0 == *raw) {
                mine.push((raw.clone(), i));
            }
        }
    }
    if mine.is_empty() || f.damage.is_empty() {
        return Ok(None);
    }
    let w = call("charms", json!({}))?;
    let worn: Vec<WornCharm> = crate::model::de_vec(w["worn"].clone())?;
    let slots = w["limit"].as_f64().unwrap_or(0.0) as usize;
    if slots == 0 {
        return Ok(None);
    }
    let on = |raw: &str| json!({ "items": { "Charm 1": raw } });
    let cases: Vec<Value> = std::iter::once(json!({})).chain(mine.iter().map(|m| on(&m.0))).chain(worn.iter().map(|x| on(&x.raw))).collect();
    let r = call("evalPlan", json!({ "common": common, "cases": cases, "charmsOn": true }))?;
    let res: Vec<Option<Stats>> = r["results"].as_array().into_iter().flatten().map(|v| serde_json::from_value(v.clone()).ok()).collect();
    let Some(Some(now)) = res.first() else { return Ok(None) };
    let gain = |i: usize| res.get(i).and_then(|r| r.as_ref()).map_or(0.0, |s| hold_change(s, now, f));
    let Some((i, g)) = (0..mine.len()).filter(|i| !worn.iter().any(|w| w.base == mine[*i].1.base_name)).map(|i| (i, gain(i + 1))).max_by(|x, y| x.1.total_cmp(&y.1)).filter(|x| x.1 >= 0.05) else { return Ok(None) };
    let name = mine[i].1.base_name.clone();
    let (how, note) = if worn.len() < slots {
        (format!("Put {name} in your empty charm slot"), None)
    } else {
        // the one that does least here
        let out = (0..worn.len()).filter(|k| !KEEP.contains(&worn[*k].base.as_str())).map(|k| (k, gain(1 + mine.len() + k))).min_by(|x, y| x.1.total_cmp(&y.1)).filter(|x| x.1 + 0.05 <= g);
        let Some((k, _)) = out else { return Ok(None) };
        (format!("Put {name} in place of {}", worn[k].base), Some(format!("Only worth it for this fight. Put {} back afterwards.", worn[k].base)))
    };
    let Some(m) = res[i + 1].as_ref().and_then(|s| moved(s, now, &f.damage)) else { return Ok(None) };
    Ok(Some(CharmPick { title: format!("Wear the {name} you already have"), how, note, why: format!("{} That's while it works: it sets itself off for a few seconds at a time, so it isn't in the other numbers.", moved_words(m)) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(x: &[(&str, f64)]) -> Stats {
        Stats(x.iter().map(|(k, v)| (k.to_string(), *v)).collect())
    }
    /// physical, fire, cold, lightning, chaos
    fn hits(h: [f64; 5]) -> Stats {
        let mut s = stats(&[("CombinedDPS", 100.0), ("TotalEHP", 1000.0)]);
        TYPES.iter().zip(h).for_each(|(t, v)| { s.0.insert(format!("{t}MaximumHitTaken"), v); });
        s
    }
    fn boss(name: &str) -> &'static Boss {
        all().iter().find(|b| b.name.contains(name)).unwrap()
    }
    fn next(p: &Progress, act: u32) -> &'static str {
        p.next(act, &Default::default()).map_or("", |b| b.name.as_str())
    }

    #[test]
    fn the_list_is_sound() {
        for b in all() {
            let sum: f64 = b.damage.iter().map(|d| d.1).sum();
            assert!(b.damage.is_empty() || (sum - 1.0).abs() < 1e-6, "{} adds up to {sum}", b.name);
            assert!(b.damage.iter().all(|d| TYPES.contains(&d.0.as_str())) && b.damage.windows(2).all(|w| w[0].1 >= w[1].1), "{}", b.name);
            assert!(!b.about.contains('—') && (1..=7).contains(&b.act));
            // in maps the waystone sets the level, and every place says how to get there
            assert!((b.tier == 0 || b.level == 64 + b.tier && b.needs.contains("or higher")) && b.needs.is_empty() == (b.act < 7), "{}", b.name);
        }
        assert_eq!((1..=7).map(|a| all().iter().filter(|b| b.last && b.act == a).count()).collect::<Vec<_>>(), [1, 1, 1, 1, 1, 1, 0]);
        let keys: BTreeSet<String> = all().iter().map(Boss::key).collect();
        assert_eq!(keys.len(), all().len());
        assert!(REWARDS.iter().all(|r| all().iter().any(|b| b.name == r.1) && crate::journey::CAMPAIGN.iter().any(|c| c.id == r.0)));
    }
    #[test]
    fn next_is_the_one_here_or_the_end_of_the_act() {
        let mut p = Progress::default();
        assert_eq!(next(&p, 1), "Count Geonor");
        p.enter("G1_2", 2);
        assert_eq!(next(&p, 1), "Beira of the Rotten Pack");
        p.enter("G1_town", 1);
        assert_eq!(next(&p, 1), "Count Geonor");
        // going back before moving on: still there
        p.enter("G1_2", 2);
        assert_eq!(next(&p, 1), "Beira of the Rotten Pack");
        p.enter("G1_4", 4);
        assert_eq!(next(&p, 1), "The Brambleghast");
        // Clearfell again, on the way somewhere: Beira doesn't come back
        p.enter("G1_2", 2);
        assert_eq!(next(&p, 1), "Count Geonor");
        // two in one area, one after the other
        p.enter("G1_15", 15);
        assert_eq!(next(&p, 1), "Candlemass, the Living Rite");
        assert_eq!(p.next(1, &BTreeSet::from(["a1-candlemass".to_string()])).unwrap().name, "Count Geonor");
        p.enter("G2_1", 16);
        assert_eq!(next(&p, 2), "Rathbreaker");
        p.enter("HideoutFelled", 65);
        assert_eq!(next(&p, 2), "Jamanra, the Abomination");
        assert_eq!(next(&p, 7), "Precursor Separator");
    }
    #[test]
    fn a_boss_in_maps_stays_the_aim_until_its_beaten() {
        let west = all().iter().find(|b| b.name == "Precursor Separator").unwrap();
        let mut p = Progress { aim: Some(west.key()), ..Default::default() };
        let none = BTreeSet::new();
        p.enter("MapUniqueReactor_01", 69);
        p.enter("MapLoftySummit", 80);
        assert!(p.leave(7, &none).is_none());
        crate::road::beat(&mut p, west);
        assert_eq!(p.leave(7, &none).unwrap().name, "Precursor Separator");
        // Geonor of act 1 is past, the one in maps isn't
        let of = |id: &str| all().iter().find(|b| b.name == "Count Geonor" && b.area_id == id).unwrap();
        assert!(p.is_past(of("G1_15"), 7, &none) && !p.is_past(of("MapUberBoss_IronCitadel_Quest"), 7, &none));
    }
    #[test]
    fn trials_wait_and_areas_of_one_level_stay_open() {
        let mut p = Progress::default();
        p.enter("Sanctum_1", 22);
        assert_eq!(next(&p, 3), "Rattlecage, the Earthbreaker");
        p.enter("G3_1", 33);
        p.enter("Sanctum_1", 22);
        assert_eq!(next(&p, 3), "Doryani, Royal Thaumaturge");
        // act 4's islands are done in any order
        let mut p = Progress::default();
        p.enter("G4_1_2", 47);
        p.enter("G4_7", 46);
        p.enter("G4_1_2", 47);
        assert_eq!(next(&p, 4), "Krutog, Lord of Kin");
    }
    #[test]
    fn the_aim_goes_off_once_past() {
        let mut p = Progress { aim: Some(boss("Geonor").key()), ..Default::default() };
        let none = BTreeSet::new();
        p.enter("G1_15", 15);
        p.enter("G1_town", 1);
        assert!(p.leave(1, &none).is_none());
        assert_eq!(p.aimed().unwrap().name, "Count Geonor");
        assert!(p.clone().leave(2, &none).is_some());
        p.enter("G2_1", 16);
        assert_eq!(p.leave(1, &none).unwrap().name, "Count Geonor");
        assert!(p.aim.is_none() && p.leave(1, &none).is_none());
        // beaten by your own word: the next act's
        let p = Progress { past: BTreeSet::from([boss("Geonor").key()]), ..Default::default() };
        assert_eq!(next(&p, 1), "Jamanra, the Abomination");
    }
    #[test]
    fn its_types_count() {
        let before = hits([900.0, 900.0, 900.0, 900.0, 900.0]);
        let fire = hits([900.0, 1300.0, 900.0, 900.0, 900.0]);
        let phys = hits([1300.0, 900.0, 900.0, 900.0, 900.0]);
        let v = |after: &Stats, b: &str| fight_value(after, &before, &boss(b).fight());
        // fire resistance against the fire boss and the physical one
        assert!(v(&fire, "Ketzuli") > 0.2 && v(&fire, "Silverfist").abs() < 1e-9);
        assert!(v(&phys, "Silverfist") > 0.28 && v(&phys, "Ketzuli") < 0.05);
        // a mix: the weaker of the two types is the one to raise
        let f = BossFight { damage: vec![("Fire".into(), 0.5), ("Cold".into(), 0.5)], ..Default::default() };
        let low_fire = hits([900.0, 500.0, 900.0, 900.0, 900.0]);
        let up = |t: usize| { let mut h = [900.0, 500.0, 900.0, 900.0, 900.0]; h[t] *= 1.2; fight_value(&hits(h), &low_fire, &f) };
        assert!(up(1) > 1.5 * up(2));
        // unknown damage: being tanky in general, and nothing about a type
        let u = boss("Heart of the Blight").fight();
        assert_eq!(fight_value(&fire, &before, &u), 0.0);
        let mut tank = before.clone();
        tank.0.insert("TotalEHP".into(), 1500.0);
        assert!(fight_value(&tank, &before, &u) > 0.1);
        assert!(moved(&fire, &before, &u.damage).is_none());
        // nobody loaded, or immune to its only type
        assert_eq!(fight_value(&stats(&[]), &stats(&[]), &boss("Ketzuli").fight()), 0.0);
        let mut immune = before.clone();
        immune.0.remove("PhysicalMaximumHitTaken");
        assert!(v(&immune, "Silverfist").is_finite());
    }
    #[test]
    fn worth_only_changes_while_aiming() {
        let (a, b) = (hits([900.0, 1300.0, 900.0, 900.0, 900.0]), hits([900.0; 5]));
        let plain = crate::brain::worth(&a, &b);
        {
            let f = boss("Ketzuli").fight();
            let _aim = aim(Some(&f));
            assert!(crate::brain::worth(&a, &b) > plain + 0.2);
            {
                let _none = aim(None);
                assert_eq!(crate::brain::worth(&a, &b), plain);
            }
            assert!(crate::brain::worth(&a, &b) > plain + 0.2);
            assert_eq!(std::thread::spawn(move || crate::brain::worth(&a, &b)).join().unwrap(), plain);
        }
        assert_eq!(worth_of_fight(&hits([1.0; 5]), &hits([2.0; 5])), 0.0);
    }
    #[test]
    fn a_step_for_the_fight_never_makes_it_harder() {
        let (now, less, more) = (hits([900.0; 5]), hits([850.0, 1500.0, 900.0, 900.0, 900.0]), hits([1000.0, 900.0, 900.0, 900.0, 900.0]));
        assert!(holds_up(&less, &now) && !clear_gain(&more, &now) && crate::assess::delta(&more, &now).fight.is_none());
        let _aim = aim(Some(&boss("Silverfist").fight()));
        assert!(!holds_up(&less, &now) && holds_up(&more, &now) && clear_gain(&more, &now));
        // it says so when nothing else about the change does
        assert_eq!(crate::assess::summary(&crate::assess::delta(&more, &now)), "+11% physical hit you survive");
        let plan = |full: &Stats| BrainPlan { now: now.clone(), full: full.clone(), ..Default::default() };
        let f = boss("Silverfist").fight();
        assert!(little_helps(&plan(&more), &f).is_none());
        assert_eq!(little_helps(&plan(&less), &f).unwrap().title, "Little helps against physical hits right now");
    }
    #[test]
    fn says_what_it_hits_with() {
        let says = |n: &str| boss(n).hits_with();
        assert_eq!(says("Geonor"), "Hits mostly with physical damage, and some cold.");
        assert_eq!(says("Silverfist"), "Hits with physical damage.");
        assert_eq!(says("Rattlecage"), "Hits with physical and fire damage.");
        assert_eq!(says("Abomination"), "Probably hits with lightning and physical damage.");
        assert_eq!(says("Ketzuli"), "Hits with fire damage, and some physical.");
        assert_eq!(says("Devourer"), "Hits mostly with physical damage, and some chaos.");
        assert_eq!(says("Heart of the Blight"), "What it hits with isn't known.");
    }
    #[test]
    fn the_headline_is_about_the_weakest_type() {
        let f = boss("Rattlecage").fight(); // physical and fire
        let before = hits([900.0; 5]);
        assert!(headline(&hits([900.0, 3000.0, 900.0, 900.0, 900.0]), &before, &f).is_none());
        let (a, b, what, _) = headline(&hits([1200.0, 3000.0, 900.0, 900.0, 900.0]), &before, &f).unwrap();
        assert_eq!((a.as_str(), b.as_str(), what.as_str()), ("900", "1,200", "biggest hit of its kinds you survive"));
        assert!(headline(&hits([2000.0; 5]), &before, &boss("Heart of the Blight").fight()).is_none());
    }
    #[test]
    fn says_how_you_stand() {
        let d = &boss("Ketzuli").damage;
        assert_eq!(stand(&hits([900.0, 600.0, 900.0, 800.0, 950.0]), d).unwrap(), "The biggest fire hit you survive is 600. That's your weak spot: for every other kind it's at least 800.");
        assert_eq!(stand(&hits([900.0, 930.0, 960.0, 940.0, 890.0]), d).unwrap(), "The biggest fire hit you survive is 930, about the same as for the other kinds.");
        assert_eq!(stand(&hits([900.0, 2000.0, 960.0, 940.0, 890.0]), d).unwrap(), "The biggest fire hit you survive is 2,000, more than of any other kind.");
        assert_eq!(stand(&hits([600.0, 900.0, 960.0, 1500.0, 890.0]), d).unwrap(), "The biggest fire hit you survive is 900. For the other kinds it's between 600 and 1,500.");
        // no types known: your weakest of all
        assert_eq!(stand(&hits([900.0, 930.0, 960.0, 940.0, 500.0]), &[]).unwrap(), "You survive any single hit of up to 500, whatever its kind.");
        assert_eq!(stand(&stats(&[]), d), None);
    }
}
