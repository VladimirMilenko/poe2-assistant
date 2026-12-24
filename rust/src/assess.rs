//! Turns Path of Building numbers into verdicts and ranked advice, in plain words a casual player can act on.
//! "value" of a change = 1.0·ln(DPS ratio) + tank_weight·ln(EHP ratio) + 1.5·Δmovement speed  (≈ % gain, scale-free)
use crate::combat::{dps_of, ehp_of, ms_of};
use crate::model::*;

#[derive(Clone, Debug, Default)]
pub struct Delta {
    pub value: f64,
    pub dps_pct: f64,
    pub ehp_pct: f64,
    pub life: f64,
    pub es: f64,
    pub ms_pct: f64,
    pub res: [f64; 4], // fire, cold, lightning, chaos
    pub attr_problems: Vec<String>,
    pub spirit_problem: Option<String>,
    /// getting ready for a boss: its main type that this does most for, and by how many percent the biggest hit of it you survive
    /// grows. In maps: the type that counts most there (`maps::hits_gain`)
    pub fight: Option<(String, f64)>,
}

fn ratio(a: f64, b: f64) -> f64 {
    ((a + 1.0) / (b + 1.0)).ln()
}

/// Change in damage. No damage before and after is no change (PoB can't measure every skill).
fn percent(after: f64, before: f64) -> f64 {
    if after < 0.01 && before < 0.01 { 0.0 } else { ((after / before.max(0.01) - 1.0) * 100.0).min(999.0) }
}

pub fn delta(after: &Stats, before: &Stats) -> Delta {
    let d = |k: &str| after.g(k) - before.g(k);
    let mut attr_problems = vec![];
    for (a, r, label) in [("Str", "ReqStr", "Strength"), ("Dex", "ReqDex", "Dexterity"), ("Int", "ReqInt", "Intelligence")] {
        let (have, need) = (after.g(a), after.g(r));
        let had_ok = before.g(a) >= before.g(r);
        // an item's own attributes don't help to put it on
        if let Some(asks) = after.get(&format!("Needs{a}")) {
            let without = after.g(&format!("Without{a}"));
            attr_problems.push(format!("it needs {} {label} and you have {}{}", asks.round(), without.round(), if have > without { " without it" } else { "" }));
        } else if need > have && had_ok {
            attr_problems.push(if have < before.g(a) {
                format!("{label} would drop to {} but you need {}", have.round(), need.round())
            } else {
                format!("it needs {} {label} and you have {}", need.round(), have.round())
            });
        }
    }
    let spirit_problem = match (after.get("SpiritUnreserved"), before.get("SpiritUnreserved")) {
        (Some(su), sb) if su < 0.0 && !sb.map_or(false, |s| s < 0.0) => Some(format!("you'd be {} spirit short", (-su).round())),
        _ => None,
    };
    Delta {
        value: ratio(dps_of(after), dps_of(before)) + crate::combat::tank_weight() * ratio(ehp_of(after), ehp_of(before)) + 1.5 * (ms_of(after) - ms_of(before)),
        dps_pct: percent(dps_of(after), dps_of(before)),
        ehp_pct: (ehp_of(after) / ehp_of(before).max(1.0) - 1.0) * 100.0,
        life: d("Life"),
        es: d("EnergyShield"),
        ms_pct: (ms_of(after) - ms_of(before)) * 100.0,
        res: [d("FireResist"), d("ColdResist"), d("LightningResist"), d("ChaosResist")],
        attr_problems,
        spirit_problem,
        fight: crate::boss::fight_gain(after, before).or_else(|| crate::maps::hits_gain(after, before)),
    }
}

pub fn signed(x: f64, digits: usize) -> String {
    format!("{}{:.*}", if x >= 0.0 { "+" } else { "" }, digits, x)
}
pub fn impact_text(d: &Delta) -> String {
    let mut parts = vec![];
    if d.dps_pct.abs() >= 0.5 {
        parts.push(format!("damage {}%", signed(d.dps_pct, 0)));
    }
    if d.ehp_pct.abs() >= 0.5 {
        parts.push(format!("tankiness {}%", signed(d.ehp_pct, 0)));
    }
    if d.ms_pct.abs() >= 0.5 {
        parts.push(format!("movement {}%", signed(d.ms_pct, 0)));
    }
    if parts.is_empty() {
        "no real change".into()
    } else {
        parts.join(", ")
    }
}

/// For the lists, with resistances first: they can be all that is better about an item, or a bigger hit survived.
fn impact_in_maps(d: &Delta) -> String {
    let good = phrases(d, true).0;
    let which = |end: &str| good.iter().filter(|t| t.ends_with(end)).cloned().collect::<Vec<_>>();
    let more = Some(which(" resistance")).filter(|v| !v.is_empty()).unwrap_or_else(|| which(" hit you survive"));
    let all: Vec<String> = Some(impact_text(d)).filter(|t| t != "no real change").into_iter().chain(more).collect();
    if all.is_empty() { "no real change".into() } else { all.join(", ") }
}

/// "+34% damage, +8% tankiness" — only the parts that matter.
pub fn phrases(d: &Delta, with_res: bool) -> (Vec<String>, Vec<String>) {
    let (mut good, mut bad) = (vec![], vec![]);
    let mut add = |v: f64, txt: &str, th: f64| {
        if v >= th {
            good.push(txt.replace('#', &format!("+{}", v.round())));
        } else if v <= -th {
            bad.push(txt.replace('#', &format!("{}", v.round())));
        }
    };
    add(d.dps_pct, "#% damage", 1.0);
    add(d.ehp_pct, "#% tankiness", 1.0);
    add(d.ms_pct, "#% movement speed", 1.0);
    // (next to damage and tankiness it would say much the same twice)
    if let Some((ty, v)) = d.fight.as_ref().filter(|f| f.1 > 0.0 && d.dps_pct < 1.0 && d.ehp_pct < 1.0) {
        add(*v, &format!("#% {ty} hit you survive"), 1.0);
    }
    if with_res {
        for (i, e) in ["fire", "cold", "lightning", "chaos"].iter().enumerate() {
            add(d.res[i], &format!("#% {e} resistance"), 3.0);
        }
    }
    if d.dps_pct == 0.0 && d.ehp_pct == 0.0 {
        add(d.life, "# life", 5.0);
    }
    bad.extend(d.attr_problems.iter().cloned());
    if let Some(s) = &d.spirit_problem {
        bad.push(s.clone());
    }
    (good, bad)
}
pub fn summary(d: &Delta) -> String {
    let (g, b) = phrases(d, true);
    let all: Vec<String> = g.into_iter().chain(b).collect();
    if all.is_empty() {
        "no real change".into()
    } else {
        all.join(", ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Red,
    Orange,
    Yellow,
    Gray,
    Teal,
    Green,
    Blue,
    Gold,
    Violet,
}
/// Gear rating = how much a typical level-appropriate rare would improve on it (PoB-measured).
pub fn gear_rating(upgrade: Option<f64>, has_item: bool) -> (&'static str, Tone) {
    if !has_item {
        return ("Empty", Tone::Red);
    }
    match upgrade {
        None => ("OK", Tone::Gray),
        Some(u) if u < 0.03 => ("Great", Tone::Teal),
        Some(u) if u < 0.1 => ("Good", Tone::Green),
        Some(u) if u < 0.25 => ("Okay", Tone::Yellow),
        _ => ("Weak", Tone::Orange),
    }
}

// ───────── per-slot value (PoB): current item vs empty slot vs realistic rare at your level ─────────
pub struct SlotValue {
    pub slot: String,
    pub current: f64,
    pub realistic: Option<f64>,
    pub efficiency: Option<f64>,
    pub upgrade: Option<Delta>,
}
pub fn slot_values(a: &Analysis) -> Vec<SlotValue> {
    let Some(s) = &a.slots else { return vec![] };
    let base = &s.base;
    s.slots
        .iter()
        .map(|(slot, e)| {
            let current = delta(base, &e.empty).value;
            let realistic = e.ideal.as_ref().map(|i| delta(i, &e.empty).value);
            let upgrade = e.ideal.as_ref().map(|i| delta(i, base));
            let efficiency = realistic.filter(|r| *r > 0.005).map(|r| (current / r).clamp(0.0, 1.0));
            SlotValue { slot: slot.clone(), current, realistic, efficiency, upgrade }
        })
        .collect()
}

// ───────── off-build passives: what to refund ─────────
pub struct RefundBranch {
    pub id: i64,
    pub name: String,
    pub ids: Vec<i64>,
    pub points: usize,
    pub loss: Delta,
}
impl RefundBranch {
    /// Worth giving back: it does (almost) nothing for you. The rest is off the build but useful, so it stays for now.
    pub fn give_back(&self) -> bool {
        self.loss.value < 0.02
    }
}
pub struct Connector {
    pub id: i64,
    pub name: String,
    pub keeps: Vec<String>,
}
/// Off-build passives grouped into refundable branches (least valuable first) and connectors you need to keep.
pub fn refund_plan(a: &Analysis) -> (Vec<RefundBranch>, Vec<Connector>) {
    let Some(r) = a.divergence.as_ref().and_then(|d| d.refunds.as_ref()) else { return (vec![], vec![]) };
    let connectors = r.nodes.iter().filter(|n| n.connector).map(|n| Connector { id: n.id, name: n.name.clone(), keeps: n.keeps.clone() }).collect();
    // (campaign reward passives sit on the tree too, but they cost no points and can't be refunded)
    let reward = |id: &i64| crate::journey::QUEST_NODES.iter().any(|q| q.0 == *id);
    let mut cands: Vec<&RefundNode> = r.nodes.iter().filter(|n| !n.connector && n.without.is_some() && n.branch_ids.as_ref().map_or(false, |b| !b.iter().any(reward))).collect();
    cands.sort_by(|x, y| y.branch_ids.as_ref().unwrap().len().cmp(&x.branch_ids.as_ref().unwrap().len()));
    let mut covered = std::collections::HashSet::new();
    let mut branches = vec![];
    for n in cands {
        let ids = n.branch_ids.clone().unwrap();
        if ids.iter().all(|id| covered.contains(id)) {
            continue; // already part of a bigger branch
        }
        covered.extend(ids.iter().copied());
        branches.push(RefundBranch { id: n.id, name: n.name.clone(), points: ids.len(), ids, loss: delta(&r.base, n.without.as_ref().unwrap()) });
    }
    branches.sort_by(|x, y| x.loss.value.partial_cmp(&y.loss.value).unwrap());
    (branches, connectors)
}

// ───────── new drop verdict ─────────
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VerdictKind {
    BigUpgrade,
    Upgrade,
    Sidegrade,
    Downgrade,
    KeepForLater,
    CantUse,
}
impl VerdictKind {
    pub fn code(self) -> &'static str {
        match self {
            VerdictKind::BigUpgrade => "BIG UPGRADE",
            VerdictKind::Upgrade => "UPGRADE",
            VerdictKind::Sidegrade => "SIDEGRADE",
            VerdictKind::Downgrade => "DOWNGRADE",
            VerdictKind::KeepForLater => "KEEP FOR LATER",
            VerdictKind::CantUse => "CAN'T USE",
        }
    }
    pub fn from_code(s: &str) -> Option<Self> {
        Some(match s {
            "BIG UPGRADE" => VerdictKind::BigUpgrade,
            "UPGRADE" => VerdictKind::Upgrade,
            "SIDEGRADE" => VerdictKind::Sidegrade,
            "DOWNGRADE" => VerdictKind::Downgrade,
            "KEEP FOR LATER" => VerdictKind::KeepForLater,
            "CAN'T USE" => VerdictKind::CantUse,
            _ => return None,
        })
    }
    pub fn is_upgrade(self) -> bool {
        matches!(self, VerdictKind::BigUpgrade | VerdictKind::Upgrade)
    }
}
#[derive(Clone)]
pub struct DropVerdict {
    pub kind: VerdictKind,
    pub slot: String,
    pub delta: Delta,
    /// `delta` in a few words, for the lists
    pub impact: String,
    pub reasons: Vec<String>,
    pub vs_plan: Option<f64>,
    pub req_level: f64,
    pub alternatives: Vec<(String, Delta)>,
    /// better, but in maps it takes away resistance the plan puts first: keep it until another slot makes up for it
    pub waits: bool,
    /// better on paper, but not as you are: "something you use would stop working"
    pub blocked: Option<&'static str>,
    /// only better once this is done to it: "a Greater Storm Rune in it"; the numbers are those of the finished item
    pub once: Option<String>,
}
/// The verdict if the character came out with these stats, with something else done to the item.
pub fn verdict_with(c: &CompareResult, a: &Analysis, slot: &str, s: &Stats) -> Option<DropVerdict> {
    let row = c.results.iter().find(|r| r.slot == slot)?.clone();
    drop_verdict(&CompareResult { item: c.item.clone(), base: c.base.clone(), results: vec![CompareRow { stats: s.clone(), ..row }], error: None }, a)
}
/// The verdict with sockets and runes in mind (`Assistant::finish`): an item that is only behind because its sockets are empty is worth
/// finishing, when it's still better than what you wear with the same done to it.
pub fn finished(v: &mut DropVerdict, f: &crate::assistant::Finish, c: &CompareResult, a: &Analysis) {
    let slot = v.slot.clone();
    let of = |s: &Stats| verdict_with(c, a, &slot, s);
    let worn = f.worn.as_ref().and_then(|w| of(&w.stats)).map_or(0.0, |w| w.delta.value.max(0.0));
    let item = f.item.as_ref().and_then(|x| Some((x, of(&x.stats)?)));
    match item {
        Some((x, done)) if matches!(v.kind, VerdictKind::Sidegrade | VerdictKind::Downgrade) && v.blocked.is_none() && done.kind.is_upgrade() && done.delta.value > worn + 0.02 => {
            *v = DropVerdict { kind: VerdictKind::KeepForLater, once: Some(list(&x.with)), alternatives: std::mem::take(&mut v.alternatives), ..done };
        }
        // the other way round: the gain is only what yours is missing
        item if v.kind.is_upgrade() && worn >= item.as_ref().map_or(v.delta.value, |i| i.1.delta.value.max(v.delta.value)) - 0.01 => {
            if let Some(w) = &f.worn {
                v.reasons.push(format!("Careful: with {} what you wear is as good.", list(&w.with)));
            }
        }
        _ => {}
    }
}
/// Why the numbers of this swap don't hold: Path of Building counts what you can't put on or use as if you could.
fn blocked(d: &Delta) -> Option<&'static str> {
    if d.attr_problems.iter().any(|p| p.starts_with("it needs")) {
        Some("you can't put it on yet")
    } else if !d.attr_problems.is_empty() {
        Some("something you use would stop working")
    } else {
        d.spirit_problem.as_ref().map(|_| "you wouldn't have the spirit for all you use")
    }
}
/// "Intelligence would drop to 26 but you need 57", with who needs it when that's known.
fn who_needs(problem: &str, now: &Stats, a: &Analysis) -> String {
    let Some((label, rest)) = problem.split_once(" would drop to ") else { return problem.to_string() };
    let who = a.you().details.needs.get(&label[..3]);
    match (who, rest.split_once(" but you need ")) {
        // (another number: what asked for the most goes away with the swap)
        (Some(who), Some((have, need))) if need == now.g(&format!("Req{}", &label[..3])).round().to_string() => format!("{who} need{} {need} {label}, and you'd have {have}", if who == "Your support gems" { "" } else { "s" }),
        _ => problem.to_string(),
    }
}
pub fn drop_verdict(c: &CompareResult, a: &Analysis) -> Option<DropVerdict> {
    if c.error.is_some() || c.results.is_empty() {
        return None;
    }
    let level = a.level();
    // resistances first: they count here as they do in the plan, so what it asks for is worth wearing
    let _maps = crate::maps::aim(a.maps);
    crate::maps::look(&c.base);
    let in_maps = crate::maps::worth_of_maps;
    let mut scored: Vec<(String, bool, Delta)> = c.results.iter().map(|r| (r.slot.clone(), r.valid, delta(&r.stats, &c.base))).collect();
    scored.iter_mut().zip(&c.results).for_each(|(x, r)| x.2.value += in_maps(&r.stats, &c.base));
    scored.sort_by(|x, y| (y.1 as i32).cmp(&(x.1 as i32)).then(y.2.value.partial_cmp(&x.2.value).unwrap()));
    // resistances first: a slot where it's better and costs none of them comes before one where it does. And so does one where
    // everything keeps working
    let first = a.maps.map_or(false, |m| m.caps);
    let undoes = |slot: &str| first && c.results.iter().any(|r| r.slot == slot && crate::maps::undoes(&r.stats, &c.base));
    let costs = |x: &(String, bool, Delta)| undoes(&x.0) || blocked(&x.2).is_some();
    if let Some(i) = scored.iter().position(|x| x.1 && x.2.value > 0.02 && !costs(x)).filter(|i| *i > 0 && costs(&scored[0])) {
        scored.swap(0, i);
    }
    let best = &scored[0];
    let mut reasons = vec![];
    let req_level = c.item.req.level;
    let v = best.2.value;
    let mut kind = if !best.1 {
        reasons.push("This item type doesn't fit that slot for your character.".to_string());
        VerdictKind::CantUse
    } else if v > 0.08 {
        VerdictKind::BigUpgrade
    } else if v > 0.02 {
        VerdictKind::Upgrade
    } else if v > -0.02 {
        VerdictKind::Sidegrade
    } else {
        VerdictKind::Downgrade
    };
    // (it counts for hits you survive, but no number you see says so: nobody is told to wear what only takes away)
    let (good, bad) = phrases(&best.2, true);
    if first && kind.is_upgrade() && good.is_empty() {
        kind = if bad.is_empty() { VerdictKind::Sidegrade } else { VerdictKind::Downgrade };
    }
    let blocked = blocked(&best.2).filter(|_| kind != VerdictKind::CantUse);
    if blocked.is_some() {
        kind = if kind.is_upgrade() { VerdictKind::KeepForLater } else { VerdictKind::Downgrade };
    }
    if req_level > level && kind != VerdictKind::CantUse {
        reasons.insert(0, format!("Needs level {req_level} (you're {level})."));
        if kind.is_upgrade() {
            kind = VerdictKind::KeepForLater;
        }
    }
    // (better for everything but the resistances it takes, or for the others together: it isn't worse, it comes too early)
    let otherwise = v - c.results.iter().find(|r| r.slot == best.0).map_or(0.0, |r| in_maps(&r.stats, &c.base));
    let waits = best.1 && req_level <= level && (otherwise > 0.02 || kind.is_upgrade()) && undoes(&best.0);
    if waits {
        kind = VerdictKind::KeepForLater;
    }
    reasons.extend(best.2.attr_problems.iter().map(|x| format!("Careful: {}.", who_needs(x, &c.base, a))));
    if let Some(s) = &best.2.spirit_problem {
        reasons.push(format!("Careful: {s}."));
    }
    let mut vs_plan = None;
    if let Some(p) = a.divergence.as_ref().and_then(|d| d.plan_items.get(&best.0)) {
        let gain = delta(&p.stats, &p.base).value + in_maps(&p.stats, &p.base);
        if gain > 0.005 {
            vs_plan = Some(v.max(0.0) / gain);
        }
    }
    Some(DropVerdict {
        kind,
        slot: best.0.clone(),
        impact: if first { impact_in_maps(&best.2) } else { impact_text(&best.2) },
        delta: best.2.clone(),
        reasons,
        vs_plan,
        req_level,
        alternatives: scored.iter().skip(1).map(|s| (s.0.clone(), s.2.clone())).collect(),
        waits,
        blocked: blocked.filter(|_| req_level <= level),
        once: None,
    })
}

// ───────── advice ─────────
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Home,
    Item,
    Combat,
    Gear,
    Skills,
    Passives,
    Journey,
    Coach,
    Stats,
    Setup,
}
impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Item => "Check an item",
            Tab::Combat => "Combat",
            Tab::Gear => "Gear",
            Tab::Skills => "Skills",
            Tab::Passives => "Passive tree",
            Tab::Journey => "Journey",
            Tab::Coach => "Ask the coach",
            Tab::Stats => "Stats",
            Tab::Setup => "Setup",
        }
    }
}
#[derive(Clone, Debug)]
pub struct Advice {
    pub id: String,
    pub area: &'static str,
    pub title: String,
    pub why: Option<String>,
    pub how: Option<String>,
    pub detail: Option<String>,
    pub impact: Option<Delta>,
    pub impact_note: Option<String>,
    pub score: f64,
    pub tab: Tab,
}
impl Advice {
    fn new(id: impl Into<String>, area: &'static str, tab: Tab, score: f64, title: impl Into<String>) -> Self {
        Advice { id: id.into(), area, title: title.into(), why: None, how: None, detail: None, impact: None, impact_note: None, score, tab }
    }
    fn why(mut self, s: impl Into<String>) -> Self {
        self.why = Some(s.into());
        self
    }
    fn how(mut self, s: impl Into<String>) -> Self {
        self.how = Some(s.into());
        self
    }
}

pub fn slot_name(s: &str) -> String {
    match s {
        "Weapon 1" => "weapon".into(),
        "Weapon 2" => "off-hand".into(),
        "Flask 1" => "life flask".into(),
        "Flask 2" => "mana flask".into(),
        _ if s.starts_with("Charm") => "charm".into(),
        "Ring 1" => "left ring".into(),
        "Ring 2" => "right ring".into(),
        _ => s.to_lowercase(),
    }
}
pub fn article(w: &str) -> String {
    let first = w.chars().next().map(|c| c.to_ascii_lowercase()).unwrap_or('x');
    format!("{} {w}", if "aeiou".contains(first) { "an" } else { "a" })
}
pub fn list(xs: &[String]) -> String {
    match xs.len() {
        0 => String::new(),
        1 => xs[0].clone(),
        n => format!("{} and {}", xs[..n - 1].join(", "), xs[n - 1]),
    }
}
pub fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
/// "+(40-59) to maximum Life" → "+40–59 to maximum Life"
pub fn tidy(t: &str) -> String {
    static RANGE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\(([\d.]+)-([\d.]+)\)").unwrap());
    RANGE.replace_all(t, "$1–$2").into_owned()
}

pub fn build_advice(a: &Analysis) -> Vec<Advice> {
    let mut out = vec![];
    let Some(you) = &a.you else { return out };
    let s = &you.state.stats;
    let level = you.state.level;

    // defences
    // (whoever chose the damage in maps knows)
    let known = a.maps.map_or(false, |m| !m.caps);
    let low: Vec<(&str, f64, f64)> = ["Fire", "Cold", "Lightning"].into_iter().filter(|_| !known).zip(res_goal(a)).map(|(e, g)| (e, s.g(&format!("{e}Resist")).round(), g)).filter(|x| x.1 < x.2).collect();
    if !low.is_empty() {
        let gap: f64 = low.iter().map(|x| x.2 - x.1).sum();
        let want = low.iter().map(|x| x.2).fold(0.0, f64::max);
        out.push(
            Advice::new("res", "defence", Tab::Gear, 0.05 + gap / 400.0, format!("Raise your {} resistance", list(&low.iter().map(|x| x.0.to_lowercase()).collect::<Vec<_>>())))
                .why(format!("You're at {}. Elemental hits hurt a lot more below {want}%.", low.iter().map(|x| format!("{} {}%", x.0.to_lowercase(), x.1)).collect::<Vec<_>>().join(", ")))
                .how("Look for resistance rolls on rings, belt, boots and helmet. Socket resistance runes into empty sockets."),
        );
    }
    if s.g("ChaosResist") < 0.0 && level >= 50.0 {
        out.push(
            Advice::new("chaos", "defence", Tab::Gear, 0.04, "Chaos resistance is negative")
                .why(format!("It's {}%. Poison and chaos damage hit hard in later content.", s.g("ChaosResist").round()))
                .how("Pick up chaos resistance on rings, amulet or belt when you can."),
        );
    }
    if let Some(su) = s.get("SpiritUnreserved").filter(|v| *v < 0.0) {
        out.push(
            Advice::new("spirit", "skills", Tab::Skills, 0.2, "One of your buffs is off")
                .why(format!("They need {} more spirit than you have, so at least one of them isn't running.", (-su).round()))
                .how("Turn one of them off, or find spirit on body armour, amulet or sceptre."),
        );
    }
    for (k, r, label) in [("Str", "ReqStr", "Strength"), ("Dex", "ReqDex", "Dexterity"), ("Int", "ReqInt", "Intelligence")] {
        if s.g(r) > s.g(k) {
            out.push(
                Advice::new(format!("attr-{k}"), "attributes", Tab::Stats, 0.25, format!("You need more {label}"))
                    .why(format!("You have {} but your gear or gems need {}. Items or gems below their requirement don't work properly.", s.g(k).round(), s.g(r).round()))
                    .how(format!("Take {label} passives or wear gear with +{label}.")),
            );
        }
    }

    // combat: misses, and the stat that helps your damage most (both measured by PoB on your character)
    if let Some(cb) = &a.combat {
        let hc = cb.profile.ailments.get("HitChance");
        let acc = cb.probes.iter().find(|p| p.line.contains("Accuracy"));
        if let Some(hc) = hc.filter(|h| cb.profile.flag("attack") && *h < 90.0) {
            let mut x = Advice::new("accuracy", "gear", Tab::Gear, 0.05 + (90.0 - hc) / 200.0, format!("You miss {}% of your attacks", (100.0 - hc).round()))
                .why("Every miss is lost damage, and accuracy falls behind as monsters get stronger.")
                .how("Pick up accuracy on gloves, helmet, rings, amulet or the weapon, or accuracy passives.");
            if let Some(acc) = acc {
                x.impact = Some(delta(&acc.stats, &cb.probe_base));
                x.impact_note = Some(acc.line.clone());
            }
            out.push(x);
        }
        let mut best: Vec<(&Probe, Delta)> = cb.probes.iter().map(|p| (p, delta(&p.stats, &cb.probe_base))).filter(|x| x.1.dps_pct > 2.0).collect();
        best.sort_by(|x, y| y.1.dps_pct.partial_cmp(&x.1.dps_pct).unwrap());
        if let Some((p0, _)) = best.first() {
            let name = regex::Regex::new(r"(?i)^\+?\d+%? (to |increased )?").unwrap().replace(&p0.line, "").to_string();
            let name = regex::Regex::new(r"^Adds \d+ to \d+ ").unwrap().replace(&name, "added ").to_string();
            out.push(
                Advice::new("best-stat", "gear", Tab::Gear, 0.04, format!("Your best stat for damage: {name}"))
                    .why(format!("Measured on your character: {}.", best.iter().take(3).map(|(p, d)| format!("{} gives +{:.0}%", p.line, d.dps_pct)).collect::<Vec<_>>().join(", ")))
                    .how("Prefer these when you choose between items. The gear suggestions already do."),
            );
        }
    }

    // gem levels
    let under: Vec<&Gem> = you.details.groups.iter().flat_map(|g| g.to_level()).collect();
    if !under.is_empty() {
        let imp = a.gem_level_impact.as_ref().filter(|g| g.error.is_none()).map(|g| delta(&g.after, &g.before));
        let names: Vec<String> = under.iter().take(4).map(|x| format!("{} ({} → {})", x.name, x.level, x.max_level.unwrap_or(x.level))).collect();
        let mut x = Advice::new(
            "gems",
            "gems",
            Tab::Skills,
            imp.as_ref().map_or(0.05, |d| d.value.max(0.05)),
            format!("Level up {} skill gem{}", under.len(), if under.len() > 1 { "s" } else { "" }),
        )
        .why(format!("{}{} can be higher at your level.", list(&names), if under.len() > 4 { " and more" } else { "" }))
        .how("Use an uncut skill gem of the higher level on each, from drops or the gem vendor.");
        if imp.is_some() {
            x.impact_note = Some("main skill only".into());
        }
        x.impact = imp;
        out.push(x);
    }

    if let Some(dv) = &a.divergence {
        if !dv.class_match || !dv.ascendancy_match {
            let plan_who = a.plan.as_ref().map(|p| p.state.who().to_string()).unwrap_or_default();
            out.push(
                Advice::new("asc", "build", Tab::Setup, 0.5, "Your class doesn't match the target build")
                    .why(format!("You're {}, the build is {}. Most comparisons won't make sense.", you.state.who(), plan_who))
                    .how("Check you picked the right character and build in Setup."),
            );
        }
        // main skill: the best supports that fit your sockets (PoB-measured), not "everything the build uses"
        if let Some(sp) = &dv.support_plan {
            let d = delta(&sp.after, &sp.before);
            let sockets = format!("{} support socket{}", sp.slots, if sp.slots == 1 { "" } else { "s" });
            if !sp.add.is_empty() && d.value > 0.005 {
                let mut steps: Vec<String> = sp.add.iter().enumerate().map(|(i, x)| match sp.remove.get(i) {
                    Some(r) => format!("replace {r} with {x}"),
                    None => format!("add {x}"),
                }).collect();
                for r in sp.remove.iter().skip(sp.add.len()) {
                    steps.push(format!("remove {r}"));
                }
                let mut x = Advice::new("supports", "skills", Tab::Skills, d.value, format!("Better supports for {}", sp.skill))
                    .why(format!("With your {sockets}, this is the strongest combination available at your level."))
                    .how(format!("{}.", cap(&list(&steps))));
                x.impact = Some(d);
                out.push(x);
            }
            if sp.plan_support_count > sp.slots {
                out.push(
                    Advice::new("sockets", "skills", Tab::Skills, 0.04, format!("Add a support socket to {}", sp.skill))
                        .why(format!(
                            "The build runs {} supports on it; you have {sockets}{}. Each extra socket fits one more support.",
                            sp.plan_support_count,
                            if sp.sockets_known { "" } else { " (as far as the app can tell)" }
                        ))
                        .how("Use a Jeweller's Orb on the skill gem."),
                );
            }
            if !sp.later.is_empty() {
                out.push(
                    Advice::new("supports-later", "skills", Tab::Skills, 0.01, format!("Supports for {} that unlock later", sp.skill))
                        .why(format!("{}.", list(&sp.later.iter().map(|x| format!("{} (level {})", x.name, x.level)).collect::<Vec<_>>()))),
                );
            }
        }
        // other skills: only supports you can use now, and only "add" when there's a free socket
        for sk in dv.skills.iter().filter(|x| x.have && !x.in_plan_main && (!x.missing_supports.is_empty() || !x.tier_upgrades.is_empty())) {
            let free = sk.slots.map_or(0, |s| s.saturating_sub(sk.used));
            let mut steps: Vec<String> = sk.tier_upgrades.iter().map(|t| format!("upgrade {} to {}", t.from, t.to)).collect();
            steps.extend(sk.missing_supports.iter().take(free).map(|x| format!("add {x}")));
            if free < sk.missing_supports.len() {
                steps.push(format!("or swap in {}, the sockets are full", list(&sk.missing_supports[free..].to_vec())));
            }
            let mut x = Advice::new(format!("sup-{}", sk.skill), "skills", Tab::Skills, 0.03, format!("Adjust the supports on {}", sk.skill)).how(format!("{}.", cap(&list(&steps))));
            if let Some(s) = sk.slots {
                x.why = Some(format!("{} of {s} support sockets used.", sk.used));
            }
            out.push(x);
        }
        let missing: Vec<String> = dv.skills.iter().filter(|x| !x.have).map(|x| x.skill.clone()).collect();
        if !missing.is_empty() {
            out.push(
                Advice::new("skills-missing", "skills", Tab::Skills, 0.03, format!("The build also uses {} skill{} you don't have yet", missing.len(), if missing.len() > 1 { "s" } else { "" }))
                    .why(format!("{}.", list(&missing)))
                    .how("Add them as you get the gems and enough spirit; some are meant for later."),
            );
        }
        if !dv.off_plan_skills.is_empty() {
            out.push(
                Advice::new("skills-off", "skills", Tab::Skills, 0.01, format!("You use {} skill{} the build doesn't", dv.off_plan_skills.len(), if dv.off_plan_skills.len() > 1 { "s" } else { "" }))
                    .why(format!("{}.", list(&dv.off_plan_skills)))
                    .how("Fine for levelling. Change to the build's when it's stronger."),
            );
        }

        let mut nexts: Vec<(&MissingNode, Delta)> = dv
            .missing_nodes
            .iter()
            .filter(|n| n.path_stats.is_some() && n.path_len.unwrap_or(0.0) > 0.0 && n.node.ascendancy.is_none())
            .map(|n| (n, delta(n.path_stats.as_ref().unwrap(), &dv.base)))
            .filter(|x| x.1.value > 0.005)
            .collect();
        nexts.sort_by(|x, y| (y.1.value / y.0.path_len.unwrap()).partial_cmp(&(x.1.value / x.0.path_len.unwrap())).unwrap());
        nexts.truncate(3);
        if let Some((n0, d0)) = nexts.first() {
            let pl = n0.path_len.unwrap();
            let mut x = Advice::new("passives-next", "passives", Tab::Passives, d0.value / (pl / 4.0).max(1.0), format!("Spend your next passive points toward {}", n0.node.name))
                .why(format!("It's the best-value notable in the build from where your tree is now ({pl} points)."));
            if nexts.len() > 1 {
                x.how = Some(format!("After that: {}.", list(&nexts[1..].iter().map(|(n, _)| format!("{} ({} points)", n.node.name, n.path_len.unwrap())).collect::<Vec<_>>())));
            }
            x.impact = Some(d0.clone());
            out.push(x);
        }
        // off-build passives: refund the ones that give (almost) nothing; mention the useful ones to keep for now
        let (branches, _) = refund_plan(a);
        let (cheap, useful): (Vec<&RefundBranch>, Vec<&RefundBranch>) = branches.iter().partition(|b| b.give_back());
        if !cheap.is_empty() {
            let pts: usize = cheap.iter().map(|b| b.points).sum();
            let names: Vec<String> = cheap.iter().map(|b| if b.points > 1 { format!("{} (+{} on that branch)", b.name, b.points - 1) } else { b.name.clone() }).collect();
            let mut x = Advice::new("passives-off", "passives", Tab::Passives, 0.03 + pts as f64 * 0.01, format!("Give back {pts} passive point{}", if pts > 1 { "s" } else { "" }))
                .why(format!("{}. Not in the build, and they add almost nothing now.", list(&names)))
                .how("It costs gold. Spend the points on what the build takes next.");
            if !useful.is_empty() {
                x.detail = Some(format!("Keep for now (they still help): {}.", list(&useful.iter().map(|b| b.name.clone()).collect::<Vec<_>>())));
            }
            out.push(x);
        }

        for (slot, p) in &dv.plan_items {
            if p.item.req.level > level {
                continue;
            }
            let d = delta(&p.stats, &p.base);
            if d.value > 0.03 {
                let unique = p.item.rarity == "UNIQUE";
                let what = if unique { p.item.display_name() } else { format!("{} like the build's", cap(&article(&p.item.base_name))) };
                let mut x = Advice::new(format!("planitem-{slot}"), "gear", Tab::Gear, d.value, format!("Get the build's {}", slot_name(slot)))
                    .why(format!("{what}. You can already wear it."))
                    .how(if unique { "Buy it on trade or keep an eye out for it." } else { "Craft or buy one with the same kind of stats." });
                x.impact = Some(d);
                out.push(x);
            }
        }
    }

    let mut ups: Vec<SlotValue> = slot_values(a).into_iter().filter(|x| x.upgrade.as_ref().map_or(false, |u| u.value > 0.03)).collect();
    ups.sort_by(|x, y| y.upgrade.as_ref().unwrap().value.partial_cmp(&x.upgrade.as_ref().unwrap().value).unwrap());
    for sv in ups.into_iter().take(4) {
        let up = sv.upgrade.unwrap();
        let mut x = Advice::new(format!("gear-{}", sv.slot), "gear", Tab::Gear, up.value * 0.9, format!("Upgrade your {}", slot_name(&sv.slot)))
            .why(format!("A normal level-{level} rare would be clearly better than what you wear."));
        if let Some(ideal) = a.items.as_ref().and_then(|i| i.slots.get(&sv.slot)).and_then(|e| e.ideal.as_ref()) {
            x.how = Some(format!("Look for {} with {}.", article(&ideal.base.n), list(&ideal.affixes.iter().map(|x| tidy(&x.text).replace(" / ", " with ")).collect::<Vec<_>>())));
        }
        x.impact = Some(up);
        out.push(x);
    }
    out.sort_by(|x, y| y.score.partial_cmp(&x.score).unwrap_or(std::cmp::Ordering::Equal));
    out
}

// ───────── stat values: a good roll of each stat at your level, measured on you ─────────
pub fn stat_values(a: &Analysis) -> Vec<(StatValue, Delta)> {
    let Some(cb) = &a.combat else { return vec![] };
    let mut v: Vec<(StatValue, Delta)> = a
        .stat_values
        .iter()
        .filter_map(|sv| {
            let p = cb.probes.get(sv.probe)?;
            let mut d = delta(&p.stats, &cb.probe_base);
            let k = sv.scale;
            d.value *= k;
            d.dps_pct *= k;
            d.ehp_pct *= k;
            d.ms_pct *= k;
            d.life *= k;
            d.es *= k;
            for r in d.res.iter_mut() {
                *r *= k;
            }
            Some((sv.clone(), d))
        })
        .collect();
    v.sort_by(|x, y| y.1.value.partial_cmp(&x.1.value).unwrap_or(std::cmp::Ordering::Equal));
    v
}

// ───────── plain-language checks ─────────
pub struct Health {
    pub key: &'static str,
    pub label: &'static str,
    pub ok: bool,
    pub text: String,
    pub tab: Tab,
}
/// What to aim for in fire, cold and lightning resistance: 75%, or in maps your own limit when that's lower.
fn res_goal(a: &Analysis) -> [f64; 3] {
    if a.maps.is_some() { crate::maps::limits(&a.you().state.stats) } else { [75.0; 3] }
}
pub fn health_checks(a: &Analysis) -> Vec<Health> {
    let you = a.you();
    let s = &you.state.stats;
    let mut out = vec![];
    let goal = res_goal(a);
    let low: Vec<&str> = ["Fire", "Cold", "Lightning"].into_iter().zip(goal).filter(|(e, g)| s.g(&format!("{e}Resist")) < *g).map(|x| x.0).collect();
    let most = goal.into_iter().fold(0.0, f64::max);
    out.push(Health {
        key: "res",
        label: "Resistances",
        ok: low.is_empty(),
        tab: Tab::Gear,
        text: if low.is_empty() {
            format!("Fire, cold and lightning at the {most}% limit")
        } else {
            format!("{}. Aim for {most}%", low.iter().map(|e| format!("{e} {}%", s.g(&format!("{e}Resist")).round())).collect::<Vec<_>>().join(", "))
        },
    });
    let spirit = s.get("SpiritUnreserved");
    out.push(Health {
        key: "spirit",
        label: "Spirit",
        ok: spirit.map_or(true, |v| v >= 0.0),
        tab: Tab::Skills,
        text: match spirit {
            Some(v) if v < 0.0 => format!("{} short, so one of your buffs isn't running", (-v).round()),
            _ => "Enough for your buffs".into(),
        },
    });
    let attr: Vec<&str> = ["Str", "Dex", "Int"].into_iter().filter(|k| s.g(&format!("Req{k}")) > s.g(k)).collect();
    out.push(Health {
        key: "attr",
        label: "Attributes",
        ok: attr.is_empty(),
        tab: Tab::Stats,
        text: if attr.is_empty() { "All requirements met".into() } else { attr.iter().map(|k| format!("{k} {}/{}", s.g(k).round(), s.g(&format!("Req{k}")).round())).collect::<Vec<_>>().join(", ") },
    });
    let gems = you.details.groups.iter().flat_map(|g| g.to_level()).count();
    out.push(Health {
        key: "gems",
        label: "Gem levels",
        ok: gems == 0,
        tab: Tab::Skills,
        text: if gems > 0 { format!("{gems} gem{} can be levelled up", if gems > 1 { "s" } else { "" }) } else { "All at the level you can use".into() },
    });
    let ms = s.get("EffectiveMovementSpeedMod");
    out.push(Health {
        key: "ms",
        label: "Movement speed",
        ok: ms.unwrap_or(1.0) >= 1.1 || you.state.level < 10.0,
        tab: Tab::Gear,
        text: match ms {
            Some(m) => format!("{}{}%{}", if m >= 1.0 { "+" } else { "" }, ((m - 1.0) * 100.0).round(), if m < 1.1 { ". Boots with movement speed help a lot" } else { "" }),
            None => "–".into(),
        },
    });
    out
}
pub fn glossary(key: &str, in_maps: bool) -> Option<&'static str> {
    Some(match key {
        "res" if in_maps => "Each elemental resistance should be at its limit, usually 75%. In maps they're at their lowest, and nothing lowers them further by itself.",
        "res" => "Each elemental resistance should be 75% (the cap). Later acts lower your resistances, so check this as you progress.",
        "spirit" => "Spirit powers persistent skills (heralds, auras, buffs). If you reserve more than you have, some of them are off.",
        "attr" => "Gear and gems need Strength/Dexterity/Intelligence. Below the requirement, they don't work properly.",
        _ => return None,
    })
}

pub fn fmt_num(x: Option<f64>, digits: usize) -> String {
    match x {
        Some(v) if v.is_finite() => {
            let s = format!("{:.*}", digits, v);
            // thousands separators
            let (int, frac) = match s.split_once('.') {
                Some((i, f)) => (i.to_string(), format!(".{}", f.trim_end_matches('0')).trim_end_matches('.').to_string()),
                None => (s.clone(), String::new()),
            };
            let neg = int.starts_with('-');
            let digits_s: String = int.trim_start_matches('-').to_string();
            let mut out = String::new();
            for (i, ch) in digits_s.chars().enumerate() {
                if i > 0 && (digits_s.len() - i) % 3 == 0 {
                    out.push(',');
                }
                out.push(ch);
            }
            format!("{}{}{}", if neg { "−" } else { "" }, out, frac)
        }
        _ => "–".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(x: &[(&str, f64)]) -> Stats {
        Stats(x.iter().map(|(k, v)| (k.to_string(), *v)).collect())
    }
    #[test]
    fn no_damage_is_no_loss() {
        // a skill PoB has no number for: a step doesn't cost "100% damage"
        let (a, b) = (st(&[("Life", 150.0)]), st(&[("Life", 100.0)]));
        assert_eq!(delta(&a, &b).dps_pct, 0.0);
        assert!((delta(&st(&[("CombinedDPS", 50.0)]), &st(&[("CombinedDPS", 100.0)])).dps_pct + 50.0).abs() < 1e-9);
    }
    #[test]
    fn an_item_is_judged_by_the_way_that_was_chosen() {
        use crate::maps::{Choice, Maps};
        let at = |res: [f64; 3], dps: f64, ehp: f64| st(&[("FireResist", res[0]), ("ColdResist", res[1]), ("LightningResist", res[2]), ("CombinedDPS", dps), ("TotalEHP", ehp)]);
        let row = |slot: &str, stats: Stats| CompareRow { slot: slot.into(), valid: true, stats, current: None };
        let of = |maps, base: &Stats, rows: Vec<CompareRow>| {
            let a = Analysis { maps, you: Some(Default::default()), ..Default::default() };
            drop_verdict(&CompareResult { base: base.clone(), results: rows, ..Default::default() }, &a).map(|v| (v.kind, v.waits, v.slot)).unwrap()
        };
        let (first, damage) = (Some(Maps::new(69, None)), Some(Maps::new(69, Some(Choice::Damage))));
        let (short, full) = (at([75.0, 75.0, -6.0], 100.0, 1000.0), at([75.0; 3], 100.0, 1000.0));
        // +46% damage, and lightning falls from -6% to -22%; or from 75% to 45%
        for (base, then) in [(&short, at([75.0, 75.0, -22.0], 146.0, 980.0)), (&full, at([75.0, 75.0, 45.0], 146.0, 980.0))] {
            let ring = |maps| of(maps, base, vec![row("Ring 1", then.clone())]);
            assert_eq!(ring(first), (VerdictKind::KeepForLater, true, "Ring 1".into()));
            assert!([damage, None].into_iter().all(|m| ring(m) == (VerdictKind::BigUpgrade, false, "Ring 1".into())));
        }
        // with resistances counted it would even be worse, but once they're elsewhere it's an upgrade
        assert_eq!(of(first, &full, vec![row("Ring 1", at([75.0, 75.0, 45.0], 128.0, 870.0))]), (VerdictKind::KeepForLater, true, "Ring 1".into()));
        assert_eq!(of(first, &full, vec![row("Ring 1", at([75.0, 75.0, 45.0], 100.0, 870.0))]).0, VerdictKind::Downgrade);
        // in the other hand it costs nothing: there it goes
        let rows = || vec![row("Ring 1", at([75.0, 75.0, 45.0], 146.0, 980.0)), row("Ring 2", at([75.0; 3], 130.0, 1000.0))];
        assert_eq!(of(first, &full, rows()), (VerdictKind::BigUpgrade, false, "Ring 2".into()));
        assert_eq!(of(damage, &full, rows()).2, "Ring 1");
        // what the plan asks for is worth wearing, although it costs damage
        let boots = |maps| of(maps, &short, vec![row("Boots", at([75.0, 75.0, 30.0], 94.0, 1020.0))]).0;
        assert_eq!((boots(first), boots(damage)), (VerdictKind::BigUpgrade, VerdictKind::Downgrade));
        // it closes more than it takes, but lightning was full: it waits, with more tankiness on top of that or without
        let base = at([-2.0, 68.0, 75.0], 100.0, 1000.0);
        for ehp in [1000.0, 1090.0] {
            assert_eq!(of(first, &base, vec![row("Belt", at([42.0, 75.0, 40.0], 100.0, ehp))]), (VerdictKind::KeepForLater, true, "Belt".into()));
        }
    }
    #[test]
    fn an_upgrade_shows_what_is_better() {
        let at = |fire: f64, dps: f64, ehp: f64, hit: [f64; 2]| Stats([("FireResist", fire), ("ColdResist", 75.0), ("LightningResist", 75.0), ("CombinedDPS", dps), ("TotalEHP", ehp)].into_iter().map(|(k, v)| (k.to_string(), v)).chain(["Physical", "Fire", "Cold", "Lightning"].iter().enumerate().map(|(i, t)| (format!("{t}MaximumHitTaken"), hit[i.min(1)]))).collect());
        let of = |caps, then: Stats| {
            let a = Analysis { maps: Some(crate::maps::Maps { level: 69, caps }), you: Some(Default::default()), ..Default::default() };
            drop_verdict(&CompareResult { base: at(20.0, 100.0, 1000.0, [1000.0, 500.0]), results: vec![CompareRow { slot: "Belt".into(), valid: true, stats: then, current: None }], ..Default::default() }, &a).map(|v| (v.kind, v.impact)).unwrap()
        };
        assert_eq!(of(true, at(55.0, 93.0, 960.0, [1000.0, 500.0])), (VerdictKind::BigUpgrade, "damage -7%, tankiness -4%, +35% fire resistance".into()));
        assert_eq!(of(false, at(55.0, 93.0, 960.0, [1000.0, 500.0])), (VerdictKind::Downgrade, "damage -7%, tankiness -4%".into()));
        assert_eq!(of(true, at(20.0, 100.0, 940.0, [1400.0, 700.0])), (VerdictKind::BigUpgrade, "tankiness -6%, +40% physical hit you survive".into()));
        // the hits together are easier to survive, but the one that counts most isn't: there's nothing to show for it
        assert_eq!(of(true, at(20.0, 100.0, 1000.0, [850.0, 625.0])).0, VerdictKind::Sidegrade);
        assert_eq!(of(true, at(20.0, 100.0, 980.0, [850.0, 625.0])).0, VerdictKind::Downgrade);
    }
    #[test]
    fn empty_sockets_are_no_reason_to_leave_an_item() {
        use crate::assistant::Finish;
        let at = |dps: f64| st(&[("CombinedDPS", dps), ("TotalEHP", 100.0)]);
        let a = Analysis { you: Some(Default::default()), ..Default::default() };
        let done = |dps: Option<f64>| dps.map(|d| crate::craftplan::Finished { with: vec!["a Storm Rune".into()], takes: vec![], lost: vec![], stats: at(d) });
        let of = |now: f64, item: Option<f64>, worn: Option<f64>| {
            let c = CompareResult { base: at(100.0), results: vec![CompareRow { slot: "Weapon 1".into(), valid: true, stats: at(now), current: None }], ..Default::default() };
            let mut v = drop_verdict(&c, &a).unwrap();
            finished(&mut v, &Finish { item: done(item), worn: done(worn) }, &c, &a);
            v
        };
        let v = of(95.0, Some(120.0), None);
        assert_eq!((v.kind, v.once.as_deref(), v.delta.dps_pct.round()), (VerdictKind::KeepForLater, Some("a Storm Rune"), 20.0));
        // yours gains just as much from one
        assert_eq!(of(95.0, Some(120.0), Some(125.0)).kind, VerdictKind::Downgrade);
        assert_eq!(of(80.0, Some(95.0), None).kind, VerdictKind::Downgrade);
        // better as it is: nothing to finish first. But when only the sockets make the difference, that's said
        assert_eq!((of(110.0, Some(130.0), Some(105.0)).kind, of(110.0, Some(130.0), Some(105.0)).reasons.len()), (VerdictKind::BigUpgrade, 0));
        assert_eq!(of(110.0, None, Some(112.0)).reasons, vec!["Careful: with a Storm Rune what you wear is as good."]);
    }
    #[test]
    fn an_item_that_switches_something_off_is_no_upgrade() {
        // an amulet with +60 to all attributes comes off, and Frost Bomb needs the Intelligence
        let at = |int: f64, dps: f64| st(&[("Int", int), ("ReqInt", 57.0), ("CombinedDPS", dps), ("TotalEHP", 100.0)]);
        let mut a = Analysis { you: Some(Default::default()), ..Default::default() };
        a.you.as_mut().unwrap().details.needs.insert("Int".into(), "Frost Bomb".into());
        let of = |rows: Vec<(&str, Stats)>| {
            let results = rows.into_iter().map(|(slot, stats)| CompareRow { slot: slot.into(), valid: true, stats, current: None }).collect();
            drop_verdict(&CompareResult { base: at(86.0, 100.0), results, ..Default::default() }, &a).unwrap()
        };
        let v = of(vec![("Amulet", at(26.0, 150.0))]);
        assert_eq!((v.kind, v.blocked), (VerdictKind::KeepForLater, Some("something you use would stop working")));
        assert_eq!(v.reasons, vec!["Careful: Frost Bomb needs 57 Intelligence, and you'd have 26."]);
        // hardly any gain doesn't make up for it; with enough left it's an upgrade as ever
        assert_eq!(of(vec![("Amulet", at(26.0, 101.0))]).kind, VerdictKind::Downgrade);
        assert_eq!((of(vec![("Amulet", at(60.0, 150.0))]).kind, of(vec![("Amulet", at(60.0, 101.0))]).kind), (VerdictKind::BigUpgrade, VerdictKind::Sidegrade));
        // on the other hand it costs nothing: there it goes
        let v = of(vec![("Ring 1", at(26.0, 150.0)), ("Ring 2", at(86.0, 130.0))]);
        assert_eq!((v.kind, v.slot.as_str(), v.blocked), (VerdictKind::BigUpgrade, "Ring 2", None));
        // one you can't even put on
        let v = of(vec![("Body Armour", st(&[("Int", 86.0), ("ReqInt", 90.0), ("CombinedDPS", 150.0), ("TotalEHP", 100.0)]))]);
        assert_eq!((v.kind, v.blocked), (VerdictKind::KeepForLater, Some("you can't put it on yet")));
    }
    #[test]
    fn a_missed_requirement_says_what_happened() {
        let now = st(&[("Dex", 7.0)]);
        // a coat for someone with too little: nothing "drops"
        assert_eq!(delta(&st(&[("Dex", 7.0), ("ReqDex", 50.0)]), &now).attr_problems, vec!["it needs 50 Dexterity and you have 7"]);
        // taking off a ring with Dexterity
        assert_eq!(delta(&st(&[("Dex", 30.0), ("ReqDex", 50.0)]), &st(&[("Dex", 60.0), ("ReqDex", 50.0)])).attr_problems, vec!["Dexterity would drop to 30 but you need 50"]);
    }
}
