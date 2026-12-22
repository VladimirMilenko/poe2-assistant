//! The brain: one ordered plan for this character. Every step is measured by Path of Building *on top of the steps before
//! it*, so the numbers add up (three separate "+30%" tips rarely make +90%). Free things you can do now come first.
//!
//! The UI only reads `BrainPlan`; `think` does the searching (see `think` for how).
use crate::assess::Delta;
use crate::model::{Analysis, Stats};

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
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cost {
    /// can be done right now for nothing
    Free,
    /// gold (respec)
    Gold(f64),
    /// has to be found, crafted or bought first
    Find,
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
    /// measured gain on top of the previous steps
    pub gain: Delta,
    /// whole character after this step
    pub after: Stats,
    /// passives to highlight on the tree, in the order to take them
    pub nodes: Vec<i64>,
    /// equipment slot, for Wear / Gear
    pub slot: Option<String>,
    pub tab: crate::assess::Tab,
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
    /// Path of Building calculations run for this plan, and how long it took
    pub evals: usize,
    pub ms: u64,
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
}

/// Search for the best plan. `req` is the request `a` was made from.
pub fn think(_svc: &crate::service::Services, _req: &crate::assistant::Request, _a: &Analysis, _ctx: &Context) -> anyhow::Result<BrainPlan> {
    anyhow::bail!("not implemented")
}

/// A made-up plan for looking at the UI (POE2_DEMO_PLAN=1, `shots` builds only).
#[cfg(feature = "shots")]
pub fn demo(a: &Analysis) -> BrainPlan {
    use crate::assess::{delta, Tab};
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
        ("gems", StepKind::Gems, Cost::Free, "Level up 6 gems", "You already meet the requirements, and it costs nothing.", &["Permafrost Bolts 9 → 10", "Fragmentation Rounds 9 → 10", "Herald of Ice 5 → 10"], 1.06, 1.0, None, Tab::Skills),
        ("points", StepKind::Points, Cost::Free, "Spend 4 points toward Full Salvo", "It is the strongest damage you can reach from your tree.", &["Reload Speed", "Reload Speed", "Advanced Munitions", "Full Salvo"], 1.24, 1.0, None, Tab::Passives),
        ("supports", StepKind::Supports, Cost::Free, "Swap Ice Bite II for Close Combat II", "You fight close, so the bonus is almost always active.", &["Remove Ice Bite II from Permafrost Bolts", "Socket Close Combat II"], 1.11, 1.0, None, Tab::Skills),
        ("wear-Boots", StepKind::Wear, Cost::Free, "Wear the Lizardscale Boots in your backpack", "They cover your missing cold resistance.", &["Equip Doom Stride, Lizardscale Boots"], 1.0, 1.18, Some("Boots"), Tab::Gear),
        ("respec", StepKind::Respec, Cost::Gold(2592.0), "Move 4 points into Advanced Munitions", "Those passives do nothing for your main skill.", &["Refund Mana Regeneration ×3", "Take Advanced Munitions"], 1.08, 0.99, None, Tab::Passives),
        ("gear-Weapon 1", StepKind::Gear, Cost::Find, "Find a better crossbow", "Your weapon is the biggest single limit on your damage.", &["Bombard Crossbow with 85–109% increased Physical Damage and added Cold Damage"], 1.71, 1.0, Some("Weapon 1"), Tab::Gear),
    ];
    let mut cur = now.clone();
    let (mut steps, mut free) = (vec![], now.clone());
    for (id, kind, cost, title, why, how, d, e, slot, tab) in defs {
        let after = scaled(&cur, d, e);
        let f = cost == Cost::Free;
        steps.push(Step { id: id.into(), kind, cost, title: title.into(), why: why.into(), how: how.iter().map(|x| x.to_string()).collect(), gain: delta(&after, &cur), after: after.clone(), nodes: vec![], slot: slot.map(String::from), tab });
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
        evals: 1240,
        ms: 3900,
    }
}
