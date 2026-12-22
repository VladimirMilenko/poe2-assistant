//! What the app says about maps. No numbers are made up here and nothing is decided: `maps` says how you stand, `road` where you
//! are, and these are the sentences.
use crate::assess::{cap, fmt_num, list};
use crate::boss::Boss;
use crate::brain::BrainPlan;
use crate::maps::{Choice, Gap, Loss, Outcome, Outcomes, Ready, Risk, CAP, CLEAR};
use crate::model::{Analysis, Stats};
use crate::road::{Goal, Trail};

const ELEMENTS: [&str; 3] = ["fire", "cold", "lightning"];

fn n0(x: f64) -> String {
    fmt_num(Some(x), 0)
}
/// "-27%". (Adding zero turns a rounded "-0" into "0".)
fn pct(x: f64) -> String {
    format!("{:.0}%", x.round() + 0.0)
}
fn number(e: &str) -> usize {
    ELEMENTS.iter().position(|x| *x == e).unwrap_or(0)
}
/// In the order the game lists them, however low they are.
fn in_order(gaps: &[Gap]) -> Vec<&Gap> {
    let mut v: Vec<&Gap> = gaps.iter().collect();
    v.sort_by_key(|g| number(g.element));
    v
}
/// What a hit does at this resistance, next to what it would do at the limit: "about four times what it would at 75%".
fn worse(has: f64, limit: f64) -> String {
    let (k, at) = ((100.0 - has) / (100.0 - limit), pct(limit));
    if k < 1.75 {
        format!("about {:.0}% more than it would at {at}", ((k - 1.0) * 20.0).round().max(1.0) * 5.0)
    } else if k < 2.5 {
        format!("about twice what it would at {at}")
    } else {
        format!("about {} times what it would at {at}", crate::ui::count(k.round() as usize))
    }
}
/// "fire and cold to 75%"; "fire to 70% and cold to 75%" when your own limits differ.
fn to_limits(gaps: &[Gap]) -> String {
    let v = in_order(gaps);
    if v.iter().all(|g| g.limit == v[0].limit) {
        format!("{} to {}", list(&v.iter().map(|g| g.element.to_string()).collect::<Vec<_>>()), pct(v[0].limit))
    } else {
        list(&v.iter().map(|g| format!("{} to {}", g.element, pct(g.limit))).collect::<Vec<_>>())
    }
}

// ───────── resistances first, or more damage ─────────

/// `o`: None while the numbers aren't there yet.
pub fn choice_title(o: Option<&Outcomes>) -> &'static str {
    match o {
        Some(o) if o.damage_ahead() => "More damage ends up better here, resistances too. Take that one.",
        Some(o) if o.turned() => "The two ways end up differently. Which do you want?",
        Some(o) if o.costs_damage() => "Resistances cost damage here. Which matters more to you?",
        Some(_) => "Resistances cost you no damage right now. Which matters more to you?",
        None => "Resistances or damage: which matters more to you?",
    }
}
pub fn choice_name(c: Choice) -> &'static str {
    match c {
        Choice::Resistances => "Resistances first",
        Choice::Damage => "More damage",
    }
}
/// The line under its name: "Fire 33%, cold 25%, lightning -27%. 1,961 damage, 5,300 tankiness. A lightning hit does about five times
/// what it would at 75%."
pub fn choice_line(o: &Outcome) -> String {
    let res = ELEMENTS.iter().zip(o.resist).map(|(e, r)| format!("{e} {}", pct(r))).collect::<Vec<_>>().join(", ");
    let worst = (0..3).filter(|i| o.limit[*i] - o.resist[*i] >= CLEAR).min_by(|a, b| o.resist[*a].total_cmp(&o.resist[*b]));
    let hit = worst.map(|i| format!(" A {} hit does {}.", ELEMENTS[i], worse(o.resist[i], o.limit[i]))).unwrap_or_default();
    format!("{}. {} damage, {} tankiness.{hit}", cap(&res), n0(o.damage), n0(o.tanky))
}
/// Under the two rows: what both are to be compared with.
pub fn choice_note(o: &Outcomes) -> String {
    let finds = if o.resistances.finds || o.damage.finds { ", if you find items like these" } else { "" };
    format!("Both are after the whole plan{finds}. Right now you have {} damage and {} tankiness.", n0(o.now.0), n0(o.now.1))
}
/// Folded, before the link "Change": "Resistances first, your choice." Whoever chose the damage hears when resistances don't cost any,
/// and whoever chose resistances when more damage ends with more of them.
pub fn choice_made(c: Choice, o: Option<&Outcomes>) -> String {
    let more = match (c, o) {
        (Choice::Resistances, Some(o)) if o.turned() => " More damage ends with less resistance missing right now.",
        (Choice::Damage, Some(o)) if !o.turned() && !o.costs_damage() => " Resistances first gives as much damage right now.",
        _ => "",
    };
    format!("{}, your choice.{more}", choice_name(c))
}

// ───────── Home ─────────

/// Home's sentence and the line under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    /// "1,833 → ", in the quiet colour
    pub was: Option<String>,
    pub says: String,
    pub note: String,
}
/// None = today's: outside maps, for a fight, with more damage chosen, or when nothing is short or thin.
pub fn headline(p: &BrainPlan) -> Option<Head> {
    let m = p.maps.filter(|m| m.caps && p.boss.is_none())?;
    match crate::maps::ready(&p.now, m.level) {
        Some(Ready::Short(gaps)) => Some(resistances(p, &gaps)),
        Some(Ready::Frail { .. } | Ready::Thin { .. }) => surviving(p, m.level),
        _ => None,
    }
}
/// "Get fire and cold resistance to 75%"
fn resistances(p: &BrainPlan, gaps: &[Gap]) -> Head {
    let v = in_order(gaps);
    let same = v.iter().all(|g| g.limit == v[0].limit);
    let says = match v.len() {
        3 if same => format!("Get your resistances to {}", pct(v[0].limit)),
        _ if same => format!("Get {} resistance to {}", list(&v.iter().map(|g| g.element.to_string()).collect::<Vec<_>>()), pct(v[0].limit)),
        _ => format!("Get {}", to_limits(gaps)),
    };
    let now = list(&v.iter().enumerate().map(|(i, g)| format!("{} {}{}", g.element, if i == 0 { "is at " } else { "at " }, pct(g.has))).collect::<Vec<_>>());
    let low = v.iter().min_by(|a, b| a.has.total_cmp(&b.has)).expect("a gap");
    // (everyone else names 75%)
    let own = match v.iter().find(|g| g.limit < CAP) {
        Some(g) if same => format!(" {} is your character's limit.", pct(g.limit)),
        Some(g) => format!(" {} is your character's limit for {}.", pct(g.limit), g.element),
        None => String::new(),
    };
    let note = format!("{}.{own} Right now a {} hit takes {}. {}", cap(&now), low.element, worse(low.has, low.limit), leads(p, &v));
    Head { was: None, says, note }
}
/// How far the steps take the resistances that are short.
fn leads(p: &BrainPlan, gaps: &[&Gap]) -> String {
    let (left, then) = (crate::maps::short(&p.full), |g: &Gap| p.full.g(&format!("{}Resist", cap(g.element))));
    // an item that isn't there yet, and counts as a very good one
    let find = p.steps.iter().any(|s| crate::craftplan::looks_for_rare(s) && gaps.iter().any(|g| s.gain.res[number(g.element)] >= 1.0));
    if gaps.iter().all(|g| left[number(g.element)] < 0.5) {
        return if find { "The steps below can get you there, if you find items like these." } else { "The steps below get you there." }.into();
    }
    if gaps.iter().map(|g| then(g).min(g.limit) - g.has).sum::<f64>() < CLEAR {
        return "Nothing in the plan fixes that yet. Watch for resistance on rings, belt and boots.".into();
    }
    let to = match gaps {
        [g] => format!("it to {}", pct(then(g))),
        _ => list(&gaps.iter().map(|g| format!("{} to {}", g.element, pct(then(g)))).collect::<Vec<_>>()),
    };
    if find { format!("The steps below can take {to}, if you find items like these. Then the app looks again.") } else { format!("The steps below take {to}, and then the app looks again.") }
}
/// "1,833 → 2,260 biggest physical hit you survive", when the plan does something for it. The type is the one you're weakest to now,
/// before and after: two types don't compare.
fn surviving(p: &BrainPlan, level: u32) -> Option<Head> {
    let (_, ty, a) = crate::maps::weakest(&p.now, level)?;
    let b = p.full.get(&format!("{}MaximumHitTaken", cap(ty)))?;
    let most = if p.steps.iter().any(crate::craftplan::looks_for_rare) { "That's at most, if every step works out. " } else { "" };
    (b >= a * 1.03).then(|| Head {
        was: Some(format!("{} → ", n0(a))),
        says: format!("{} biggest {ty} hit you survive", n0(b)),
        note: format!("{most}Surviving counts more in this plan. What helps most for the least trouble comes first."),
    })
}

/// Title and text of the section about what's next. The only place on Home that says how you stand. `plan`: the finished one on
/// screen, if there is one. `at`: now, in ms.
pub fn next_text(g: &Goal, now: &Stats, plan: Option<&BrainPlan>, t: &Trail, hardcore: bool, at: i64) -> (String, String) {
    let stands = |tier| stands(now, tier, plan, t, hardcore);
    let (title, text): (String, Vec<Option<String>>) = match g {
        Goal::First => ("Next: your first map".into(), vec![Some("Doryani in the Ziggurat Refuge gives you a tier 1 waystone.".into()), stands(1).0]),
        Goal::Ask(b) => (format!("Did you beat {}?", b.name), vec![Some(format!("You've been {}. The game's log doesn't say who won.", b.place))]),
        Goal::Done => {
            let again = "The three Citadels, each a tier 15 map, give you another try at the Arbiter of Ash.";
            let died = died(t, 15, at);
            let (says, fine) = stands(15);
            let says = says.filter(|_| !fine || died.is_none());
            ("The story is done".into(), vec![died, Some(again.into()), says])
        }
        Goal::Boss(b) => {
            let (died, (says, fine)) = (died(t, b.tier, at), stands(b.tier));
            // (whoever keeps dying there doesn't want to hear that all is well)
            let says = says.filter(|_| !fine || died.is_none());
            let more = says.clone().filter(|_| fine).and_then(|_| more_life(t.through, b.level));
            // not when a hit was named already, or there's something else to do first, or one hit counts more than all others
            let hits = crate::boss::stand(now, &b.damage).filter(|_| more.is_none() && (fine || says.is_none()) && (b.tier == 0 || b.beware.is_empty()));
            // (after a word about lower tiers "Takes" would be about those)
            let needs = match b.needs.strip_prefix("Takes ") {
                Some(what) if died.is_some() => format!("This place takes {what}"),
                _ => b.needs.clone(),
            };
            let text = vec![
                died,
                Some(needs),
                (b.free_tries && !hardcore).then(|| "You can try as often as you like there, and dying costs nothing.".into()),
                says.map(|s| if fine { format!("{s} The boss hits harder than anything in them.") } else { s }),
                more,
                Some(b.hits_with()),
                hits,
                // on a line of its own: it's the one thing to remember
                Some(b.beware.clone()).filter(|x| !x.is_empty()).map(|x| format!("\n{x}")),
            ];
            (format!("Next: {}, {}", b.name, b.place), text)
        }
    };
    (title, text.into_iter().flatten().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ").replace(" \n", "\n"))
}
fn came_through(t: &Trail, tier: u32) -> bool {
    tier > 0 && t.through >= 64 + tier
}
/// How you stand in maps of a tier, and whether nothing is wrong. Tier 0 is an arena: how hard its boss hits isn't known, so only a
/// resistance that is short is worth a word.
fn stands(s: &Stats, tier: u32, plan: Option<&BrainPlan>, t: &Trail, hardcore: bool) -> (Option<String>, bool) {
    let Some(r) = crate::maps::ready(s, 64 + tier.max(1)) else { return (None, false) };
    let by = "By the app's estimate";
    let hits = |place: &str, ty: &str, hit: f64, share: &str| {
        let dodge = if dodges(s) { " Dodging and blocking aren't counted in that." } else { "" };
        format!("You'd be {place} there: the biggest {ty} hit you survive is {}. {by} the harder-hitting ordinary monsters there can take {share} of that in one hit, and rares hit harder.{dodge}", n0(hit))
    };
    // (in hardcore both start sooner, with less to fear)
    let (frail, thin) = if hardcore { ("a third or more", "a quarter or more") } else { ("more than half", "a third or more") };
    let text = match r {
        // whoever chose the damage knows, and Home says it next to the choice
        Ready::Short(_) if t.choice == Some(Choice::Damage) => return (None, false),
        Ready::Short(gaps) => {
            let plan = if plan.map_or(false, crate::maps::closes) { " The plan above goes for that." } else { "" };
            // (the same rule as for a waystone of this tier: only what's risky has to wait)
            match crate::maps::risk(s, 64 + tier, t.through) {
                Some(Risk::Careful) if tier > 0 => format!("You can go now, but be careful: {}.{plan}", too_little(&gaps)),
                _ => format!("Get {} first.{plan}", to_limits(&gaps)),
            }
        }
        _ if tier == 0 => return (None, false),
        Ready::Frail { .. } if came_through(t, tier) => format!("You've come through tier {tier} maps before, but one or two hits can kill you."),
        Ready::Thin { .. } if came_through(t, tier) => return (Some(format!("You've come through tier {tier} maps before.")), true),
        Ready::Frail { ty, hit } => hits("too thin", ty, hit, frail),
        Ready::Thin { ty, hit } => hits("on the thin side", ty, hit, thin),
        Ready::Fine => return (Some(format!("{by} you're sturdy enough for tier {tier} maps.")), true),
    };
    (Some(text), false)
}
/// It lives from not getting hit, which the hits you survive don't show.
fn dodges(s: &Stats) -> bool {
    s.g("Evasion") > 3.0 * s.g("Armour") || s.g("BlockChance") >= 30.0
}
/// Monsters at `to` against those where you've been. Nothing when that's not known, or no real step up.
fn more_life(through: u32, to: u32) -> Option<String> {
    let k = crate::maps::more_life(Some(through).filter(|t| *t > 0)?, to);
    let more = match k {
        k if k < 1.3 => return None,
        k if k < 1.95 => format!("about {:.0}% more life than", ((k - 1.0) * 20.0).round() * 5.0),
        k if k < 2.5 => "about twice the life of those".into(),
        k => format!("about {} times the life of those", crate::ui::count(k.round() as usize)),
    };
    Some(format!("Monsters there have {more} where you've been, so fights take longer."))
}
/// "You died twice in maps like these lately. …"
fn died(t: &Trail, tier: u32, at: i64) -> Option<String> {
    let n = crate::road::died_lately(t, 64 + tier, at);
    let times = if n == 2 { "twice".into() } else { format!("{} times", crate::ui::count(n)) };
    (tier > 1 && n >= 2).then(|| format!("You died {times} in maps like these lately. A tier lower is a good place to work on the steps above."))
}

// ───────── elsewhere ─────────

/// Over the game, in a map of this level: "Risky for you: fire resistance 32%."
pub fn danger(s: &Stats, level: u32, through: u32) -> Option<String> {
    (crate::maps::risk(s, level, through)? == crate::maps::Risk::Risky).then_some(())?;
    Some(match crate::maps::gaps(s).first() {
        Some(g) => format!("Risky for you: {} resistance {}.", g.element, pct(g.has)),
        None => "Risky for you: you can't take many hits here.".into(),
    })
}
/// Item check: what `maps::drops` found. "Fire drops to 52%. In maps you want 75%, so find it in another slot first."
pub fn drops_line(v: &[Loss]) -> Option<String> {
    let from = |d: &Loss| d.was.map_or(String::new(), |w| format!("from {} ", pct(w)));
    let to = list(&v.iter().enumerate().map(|(i, d)| format!("{} {}{}to {}", d.element, if i == 0 { "drops " } else { "" }, from(d), pct(d.has))).collect::<Vec<_>>());
    let want = v.iter().map(|g| g.limit).max_by(f64::total_cmp)?;
    Some(format!("{}. In maps you want {}, so find {} in another slot first.", cap(&to), pct(want), if v.len() == 1 { "it" } else { "them" }))
}
/// Waystone check: "Your fire and cold resistances are 33% and 25%, and maps ask for 75%."
pub fn short_line(gaps: &[Gap]) -> String {
    format!("{}.", cap(&too_little(gaps)))
}
fn too_little(gaps: &[Gap]) -> String {
    let v = in_order(gaps);
    let of = |f: &dyn Fn(&Gap) -> String| list(&v.iter().map(|g| f(g)).collect::<Vec<_>>());
    let (s, are) = if v.len() == 1 { ("", "is") } else { ("s", "are") };
    let want = if v.iter().all(|g| g.limit >= CAP) { "maps ask for 75%".to_string() } else { format!("you can have {}", if v.iter().all(|g| g.limit == v[0].limit) { pct(v[0].limit) } else { of(&|g| pct(g.limit)) }) };
    format!("your {} resistance{s} {are} {}, and {want}", of(&|g| g.element.into()), of(&|g| pct(g.has)))
}
/// Journey, before a boss: the biggest hit you survive, when that's little even against the ordinary monsters of its tier. Never that
/// it's fine: how hard the boss hits isn't known.
pub fn hits_check(s: &Stats, b: &Boss) -> Option<crate::extras::PrepCheck> {
    match crate::maps::ready(s, b.level).filter(|_| b.tier > 0)? {
        Ready::Frail { ty, hit } | Ready::Thin { ty, hit } => {
            let text = format!("The biggest {ty} hit you survive is {}, which is little for this tier by the app's estimate.", n0(hit));
            Some(crate::extras::PrepCheck { ok: false, label: "Hits you survive", text })
        }
        _ => None,
    }
}
/// Journey, right of a boss: "Tier 5", "Two fragments", "Two key halves"
pub fn takes(b: &Boss) -> &'static str {
    match (b.tier, b.area_id.as_str()) {
        (5, _) => "Tier 5",
        (10, _) => "Tier 10",
        (15, _) => "Tier 15",
        (_, "MapUberBoss_Monolith") => "Two fragments",
        (_, "MapUberBoss_Divinity") => "Two key halves",
        _ => "",
    }
}
/// The block for the coach, with what the player chose; "" outside maps.
pub fn coach_note(a: &Analysis, g: &Goal, t: &Trail, at: i64) -> String {
    let (Some(you), Some(_)) = (&a.you, a.maps) else { return String::new() };
    let s = &you.state.stats;
    let mut l = vec!["\n\n# Maps".to_string(), "The campaign is over. Resistances above already include the -60% of maps.".into()];
    l.push(
        match t.choice {
            Some(Choice::Resistances) => "The player was shown both ways and chose: resistances first, even if that costs damage. The plan follows that.",
            Some(Choice::Damage) => "The player was shown both ways and chose: more damage, even with resistances under 75%. The plan follows that. Respect it: don't tell them to fix resistances first. If they ask what kills them, say plainly what the low resistances do.",
            None => "The plan puts resistances first. The player hasn't said whether they'd rather have more damage: that's theirs to decide, on Home.",
        }
        .into(),
    );
    if t.through > 64 {
        l.push(format!("Highest map tier come through alive (from the log, may be incomplete): {}", t.through - 64));
    }
    match g {
        Goal::First => l.push("Next on the main path: their first map, with a tier 1 waystone from Doryani in the Ziggurat Refuge.".into()),
        Goal::Boss(b) => l.push(format!("Next on the main path: {}, {}. {} {} (estimate). {}", b.name, b.place, b.needs, b.hits_with().trim_end_matches('.'), b.beware).trim_end().to_string()),
        Goal::Ask(b) => l.push(format!("They've been {}, where {} is. Whether they won isn't known.", b.place, b.name)),
        Goal::Done => l.push("The story in maps is done. The Citadels, each a tier 15 map, give another try at the Arbiter of Ash.".into()),
    }
    let gaps = crate::maps::gaps(s);
    if !gaps.is_empty() {
        l.push(format!("Resistances short in maps: {}", in_order(&gaps).iter().map(|g| format!("{} {} ({} is their limit)", g.element, pct(g.has), pct(g.limit))).collect::<Vec<_>>().join(", ")));
    }
    if let Some((_, ty, hit)) = crate::maps::weakest(s, g.level()) {
        l.push(format!("Weakest to {ty} hits: the biggest they survive is {}", n0(hit)));
    }
    let n = crate::road::died_lately(t, u32::MAX, at);
    if n > 0 {
        l.push(format!("Deaths in maps lately: {n}"));
    }
    l.push("The app doesn't know how hard rares and bosses hit: never promise that a tier or a boss is safe.".into());
    l.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::{Cost, Step, StepKind};
    use crate::maps::Maps;

    /// `hit`: the biggest physical one you survive; twice as much of every other type.
    fn stats(res: [f64; 3], hit: f64) -> Stats {
        let mut s = Stats::default();
        for (e, r) in ["Fire", "Cold", "Lightning"].into_iter().zip(res) {
            s.0.insert(format!("{e}Resist"), r);
            s.0.insert(format!("{e}MaximumHitTaken"), hit * 2.0);
        }
        s.0.insert("PhysicalMaximumHitTaken".into(), hit);
        s.0.insert("Armour".into(), 1000.0);
        s
    }
    fn limited(mut s: Stats, e: &str, to: f64) -> Stats {
        s.0.insert(format!("{e}ResistLimit"), to);
        s
    }
    fn step(title: &str, after: &Stats, before: &Stats) -> Step {
        Step { id: "gear-Ring 1".into(), kind: StepKind::Gear, cost: Cost::Find, title: title.into(), why: String::new(), how: vec![], note: None, gain: crate::assess::delta(after, before), after: after.clone(), nodes: vec![], slot: None, tab: crate::assess::Tab::Gear, ways: vec![] }
    }
    /// A plan of one step.
    fn plan(now: &Stats, full: &Stats, title: &str, caps: bool) -> BrainPlan {
        BrainPlan { now: now.clone(), free: now.clone(), full: full.clone(), steps: vec![step(title, full, now)], maps: Some(Maps { level: 69, caps }), ..Default::default() }
    }
    const FIND: &str = "Find a better ring";
    const HAVE: &str = "Put two runes in your boots";
    fn boss(id: &str) -> &'static Boss {
        crate::boss::all().iter().find(|b| b.area_id == id).expect(id)
    }

    #[test]
    fn the_choice() {
        let of = |resist, damage, tanky, finds| Outcome { resist, limit: [75.0; 3], damage, tanky, finds };
        let (r, d) = (of([75.0; 3], 942.3, 6120.4, true), of([33.0, 25.0, -27.2], 1961.0, 5300.0, false));
        let both = |r: &Outcome, d: &Outcome| Outcomes { resistances: r.clone(), damage: d.clone(), now: (439.2, 1736.0) };
        assert_eq!(choice_title(Some(&both(&r, &d))), "Resistances cost damage here. Which matters more to you?");
        // later on resistances first may give as much damage too, and while nothing is known yet
        let free = Outcome { damage: 1961.0, ..r.clone() };
        assert_eq!(choice_title(Some(&both(&free, &d))), "Resistances cost you no damage right now. Which matters more to you?");
        // more damage ends with fewer points missing: with a price, or better on everything
        let (behind, ahead) = (of([30.0, 75.0, -16.0], 345_879.0, 15_475.0, true), of([45.0, 63.0, 2.0], 303_952.0, 23_567.0, true));
        let best = Outcome { damage: 345_879.0, resist: [45.0, 75.0, 2.0], ..ahead.clone() };
        assert_eq!(choice_title(Some(&both(&behind, &ahead))), "The two ways end up differently. Which do you want?");
        assert_eq!(choice_title(Some(&both(&behind, &best))), "More damage ends up better here, resistances too. Take that one.");
        for o in [both(&behind, &ahead), both(&behind, &best)] {
            assert_eq!(choice_made(Choice::Resistances, Some(&o)), "Resistances first, your choice. More damage ends with less resistance missing right now.");
            assert_eq!(choice_made(Choice::Damage, Some(&o)), "More damage, your choice.");
        }
        assert_eq!(choice_made(Choice::Resistances, Some(&both(&r, &d))), "Resistances first, your choice.");
        assert_eq!(choice_title(None), "Resistances or damage: which matters more to you?");
        assert_eq!(choice_name(Choice::Resistances), "Resistances first");
        assert_eq!(choice_line(&r), "Fire 75%, cold 75%, lightning 75%. 942 damage, 6,120 tankiness.");
        assert_eq!(choice_name(Choice::Damage), "More damage");
        assert_eq!(choice_line(&d), "Fire 33%, cold 25%, lightning -27%. 1,961 damage, 5,300 tankiness. A lightning hit does about five times what it would at 75%.");
        assert_eq!(choice_note(&both(&r, &d)), "Both are after the whole plan, if you find items like these. Right now you have 439 damage and 1,736 tankiness.");
        assert_eq!(choice_note(&both(&d, &d)), "Both are after the whole plan. Right now you have 439 damage and 1,736 tankiness.");
        // a few points short, and a limit of one's own
        assert_eq!(choice_line(&of([75.0, 71.0, 75.0], 0.0, 10.0, false)), "Fire 75%, cold 71%, lightning 75%. 0 damage, 10 tankiness.");
        assert_eq!(choice_line(&of([75.0, 70.0, 75.0], 9.0, 10.0, false)), "Fire 75%, cold 70%, lightning 75%. 9 damage, 10 tankiness. A cold hit does about 20% more than it would at 75%.");
        let own = Outcome { limit: [70.0; 3], ..of([70.0, 40.0, 69.0], 9.0, 10.0, false) };
        assert_eq!(choice_line(&own), "Fire 70%, cold 40%, lightning 69%. 9 damage, 10 tankiness. A cold hit does about twice what it would at 70%.");
        assert_eq!(choice_made(Choice::Resistances, None), "Resistances first, your choice.");
        assert_eq!(choice_made(Choice::Damage, Some(&both(&r, &d))), "More damage, your choice.");
        assert_eq!(choice_made(Choice::Damage, Some(&both(&d, &d))), "More damage, your choice. Resistances first gives as much damage right now.");
    }

    #[test]
    fn the_page_asks_for_what_is_short() {
        let of = |now: Stats, full: Stats, title| headline(&plan(&now, &full, title, true)).map(|h| (h.says, h.note)).unwrap_or_default();
        let is = |a: &str, b: &str| (a.to_string(), b.to_string());
        let (three, done) = (stats([-2.0, 7.0, -6.0], 2000.0), stats([75.0; 3], 2000.0));
        assert_eq!(of(three.clone(), done.clone(), FIND), is("Get your resistances to 75%", "Fire is at -2%, cold at 7% and lightning at -6%. Right now a lightning hit takes about four times what it would at 75%. The steps below can get you there, if you find items like these."));
        assert_eq!(of(three.clone(), stats([75.0, 75.0, 53.0], 2000.0), HAVE), is("Get your resistances to 75%", "Fire is at -2%, cold at 7% and lightning at -6%. Right now a lightning hit takes about four times what it would at 75%. The steps below take fire to 75%, cold to 75% and lightning to 53%, and then the app looks again."));
        assert_eq!(of(three.clone(), stats([75.0, 75.0, 53.0], 2000.0), FIND).1.rsplit("75%. ").next(), Some("The steps below can take fire to 75%, cold to 75% and lightning to 53%, if you find items like these. Then the app looks again."));
        assert_eq!(of(three.clone(), three, HAVE).1.rsplit("75%. ").next(), Some("Nothing in the plan fixes that yet. Watch for resistance on rings, belt and boots."));
        // two, and one
        assert_eq!(of(stats([60.0, 45.0, 75.0], 2000.0), done.clone(), HAVE), is("Get fire and cold resistance to 75%", "Fire is at 60% and cold at 45%. Right now a cold hit takes about twice what it would at 75%. The steps below get you there."));
        assert_eq!(of(stats([75.0, 75.0, 62.0], 2000.0), stats([75.0, 75.0, 70.0], 2000.0), HAVE), is("Get lightning resistance to 75%", "Lightning is at 62%. Right now a lightning hit takes about 50% more than it would at 75%. The steps below take it to 70%, and then the app looks again."));
        // your own limits
        let own = |res| limited(stats(res, 2000.0), "Fire", 70.0);
        assert_eq!(of(own([60.0, 75.0, 75.0]), own([70.0, 75.0, 75.0]), HAVE), is("Get fire resistance to 70%", "Fire is at 60%. 70% is your character's limit. Right now a fire hit takes about 35% more than it would at 70%. The steps below get you there."));
        let two = of(own([60.0, 60.0, 75.0]), own([70.0, 75.0, 75.0]), HAVE);
        assert!(two.0 == "Get fire to 70% and cold to 75%" && two.1.starts_with("Fire is at 60% and cold at 60%. 70% is your character's limit for fire. Right now"));
        assert_eq!(of(own([70.0, 75.0, 75.0]), own([70.0, 75.0, 75.0]), HAVE), is("", ""));
        // a point or two isn't worth the page's sentence, and neither is anything once the damage is chosen
        assert_eq!(of(stats([73.0, 75.0, 75.0], 2000.0), done.clone(), HAVE), is("", ""));
        assert_eq!(headline(&plan(&stats([-2.0; 3], 900.0), &done, HAVE, false)), None);
        let fight = BrainPlan { boss: Some(boss("MapUberBoss_Monolith").fight()), ..plan(&stats([-2.0; 3], 900.0), &done, HAVE, true) };
        assert_eq!(headline(&fight), None);
    }

    #[test]
    fn then_for_the_hits_you_survive() {
        let of = |to, title| headline(&plan(&stats([75.0; 3], 1300.0), &stats([75.0; 3], to), title, true));
        let h = of(1595.0, HAVE).unwrap();
        assert_eq!((h.was.as_deref(), h.says.as_str(), h.note.as_str()), (Some("1,300 → "), "1,595 biggest physical hit you survive", "Surviving counts more in this plan. What helps most for the least trouble comes first."));
        assert_eq!(of(1595.0, FIND).unwrap().note, "That's at most, if every step works out. Surviving counts more in this plan. What helps most for the least trouble comes first.");
        // another type is the weakest after it: still the same one before and after
        let chaos = |s: Stats, h: f64| { let mut s = s; s.0.insert("ChaosMaximumHitTaken".into(), h); s };
        let of2 = |a: (f64, f64), b: (f64, f64)| headline(&plan(&chaos(stats([75.0; 3], a.0), a.1), &chaos(stats([75.0; 3], b.0), b.1), HAVE, true)).map(|h| (h.was.unwrap_or_default(), h.says));
        assert_eq!(of2((1400.0, 400.0), (1420.0, 1500.0)), Some(("400 → ".into(), "1,500 biggest chaos hit you survive".into())));
        assert_eq!(of2((1400.0, 600.0), (2100.0, 700.0)), Some(("1,400 → ".into(), "2,100 biggest physical hit you survive".into())));
        // nothing within reach helps: today's sentence
        assert_eq!(of(1320.0, HAVE), None);
        assert_eq!(headline(&plan(&stats([75.0; 3], 2000.0), &stats([75.0; 3], 9000.0), HAVE, true)), None);
    }

    #[test]
    fn what_is_next() {
        let t = Trail::default();
        let of = |g: &Goal, now: &Stats, p: Option<&BrainPlan>, t: &Trail, hc| next_text(g, now, p, t, hc, 1_000_000);
        let is = |a: &str, b: &str| (a.to_string(), b.to_string());
        let (short, fine) = (stats([60.0, 45.0, 75.0], 2000.0), stats([75.0; 3], 2000.0));
        let p = plan(&short, &fine, FIND, true);
        let west = Goal::Boss(boss("MapUniqueReactor_01"));
        assert_eq!(of(&Goal::First, &short, Some(&p), &t, false), is("Next: your first map", "Doryani in the Ziggurat Refuge gives you a tier 1 waystone. You can go now, but be careful: your fire and cold resistances are 60% and 45%, and maps ask for 75%. The plan above goes for that."));
        // what's risky for a waystone has to wait here, too
        let low = stats([60.0, 30.0, 75.0], 2000.0);
        assert!(of(&Goal::Boss(boss("MapUberBoss_IronCitadel_Quest")), &low, None, &t, false).1.contains("or higher. Get fire and cold to 75% first."));
        assert_eq!(of(&Goal::First, &fine, None, &t, false).1, "Doryani in the Ziggurat Refuge gives you a tier 1 waystone. By the app's estimate you're sturdy enough for tier 1 maps.");
        let needs = "Doryani's quest leads there, past a Precursor Tower and the Ancient Gateway. Takes a tier 5 waystone or higher.";
        let hits = "Hits mostly with fire damage, and some physical.";
        assert_eq!(of(&west, &short, None, &t, false), is("Next: Precursor Separator, in the Western Gateway", &format!("{needs} You can go now, but be careful: your fire and cold resistances are 60% and 45%, and maps ask for 75%. {hits}")));
        assert_eq!(of(&west, &fine, Some(&p), &t, false).1, format!("{needs} By the app's estimate you're sturdy enough for tier 5 maps. The boss hits harder than anything in them. {hits} The biggest physical hit you survive is 2,000. That's your weak spot: for every other kind it's at least 4,000."));
        // the damage is chosen: no nagging about resistances here
        let chose = Trail { choice: Some(Choice::Damage), ..t.clone() };
        assert_eq!(of(&west, &short, Some(&p), &chose, false).1, format!("{needs} {hits} The biggest physical hit you survive is 2,000. That's your weak spot: for every other kind it's at least 4,000."));
        // little against the hits there
        let say = |hit, t: &Trail, hc| of(&west, &stats([75.0; 3], hit), None, t, hc).1.replace(needs, "").replace(&format!(" {hits}"), "").trim().to_string();
        assert_eq!(say(850.0, &t, false), "You'd be too thin there: the biggest physical hit you survive is 850. By the app's estimate the harder-hitting ordinary monsters there can take more than half of that in one hit, and rares hit harder.");
        assert_eq!(say(1300.0, &t, false), "You'd be on the thin side there: the biggest physical hit you survive is 1,300. By the app's estimate the harder-hitting ordinary monsters there can take a third or more of that in one hit, and rares hit harder.");
        let been = Trail { through: 69, ..t.clone() };
        assert_eq!(say(850.0, &been, false), "You've come through tier 5 maps before, but one or two hits can kill you.");
        assert!(say(1300.0, &been, false).starts_with("You've come through tier 5 maps before. The boss hits harder than anything in them. The biggest physical hit you survive is 1,300."));
        let mut dodgy = stats([75.0; 3], 850.0);
        dodgy.0.insert("Evasion".into(), 5000.0);
        assert!(of(&west, &dodgy, None, &t, false).1.contains("and rares hit harder. Dodging and blocking aren't counted in that. Hits"));
        // a real step up from where you've been
        let ash = boss("MapUberBoss_Monolith");
        let geonor = of(&Goal::Boss(boss("MapUberBoss_IronCitadel_Quest")), &fine, None, &been, false).1;
        assert_eq!(geonor, "Takes a tier 10 waystone or higher. By the app's estimate you're sturdy enough for tier 10 maps. The boss hits harder than anything in them. Monsters there have about 65% more life than where you've been, so fights take longer. Hits mostly with physical damage, and some cold.");
        // no verdict at the Arbiters, however little you survive; trying again is free, but not in hardcore
        let says = of(&Goal::Boss(ash), &stats([75.0; 3], 500.0), None, &t, false).1;
        assert_eq!(says, "Takes the two fragments from Count Geonor and Doryani. You can try as often as you like there, and dying costs nothing. Hits mostly with fire damage, and some physical. The biggest physical hit you survive is 500. That's your weak spot: for every other kind it's at least 1,000.\nTwo of his fire attacks hit many times harder than the rest: get out of them, don't try to survive them.");
        assert!(!of(&Goal::Boss(ash), &fine, None, &t, true).1.contains("as often as you like"));
        assert!(of(&Goal::Boss(boss("MapMothersoul_Female_Quest")), &fine, None, &t, false).1.ends_with("Hits with physical and cold damage.\nHer gravity slam hits far harder than the rest: get out of it, don't try to survive it."));
        assert_eq!(of(&Goal::Ask(boss("MapUniqueReactor_01")), &fine, None, &t, false), is("Did you beat Precursor Separator?", "You've been in the Western Gateway. The game's log doesn't say who won."));
        assert_eq!(of(&Goal::Done, &fine, None, &t, false), is("The story is done", "The three Citadels, each a tier 15 map, give you another try at the Arbiter of Ash. By the app's estimate you're sturdy enough for tier 15 maps."));
        // no numbers, no verdict
        assert_eq!(of(&Goal::First, &Stats::default(), None, &t, false).1, "Doryani in the Ziggurat Refuge gives you a tier 1 waystone.");
        // deaths
        let died = |n: i64| Trail { deaths: (0..n).map(|i| (999_000 - i, 69)).collect(), ..t.clone() };
        assert!(of(&west, &fine, None, &died(2), false).1.starts_with("You died twice in maps like these lately. A tier lower is a good place to work on the steps above. Doryani's quest"));
        let halls = Trail { deaths: vec![(999_000, 79), (998_000, 79)], ..t.clone() };
        assert!(of(&Goal::Boss(boss("MapMothersoul_Male_Quest")), &fine, None, &halls, false).1.contains("the steps above. This place takes a tier 15 waystone or higher."));
        // and then nobody says that all is well
        assert!(!of(&west, &fine, None, &died(2), false).1.contains("sturdy") && !of(&Goal::Done, &fine, None, &died(2), false).1.contains("sturdy"));
        assert!(of(&west, &fine, None, &died(3), false).1.starts_with("You died three times in maps like these lately."));
        assert!(of(&west, &fine, None, &died(1), false).1.starts_with("Doryani's quest"));
    }

    #[test]
    fn elsewhere() {
        assert_eq!(danger(&stats([32.0, 60.0, 75.0], 3000.0), 72, 0).as_deref(), Some("Risky for you: fire resistance 32%."));
        assert_eq!(danger(&stats([75.0; 3], 700.0), 72, 0).as_deref(), Some("Risky for you: you can't take many hits here."));
        assert_eq!(danger(&stats([75.0; 3], 700.0), 72, 72), None);
        assert_eq!(danger(&stats([75.0; 3], 3000.0), 72, 0), None);
        let gap = |element, has, limit| Gap { element, has, limit };
        let drop = |element, was, has| Loss { element, was, has, limit: 75.0 };
        assert_eq!(drops_line(&[]), None);
        assert_eq!(drops_line(&[drop("lightning", Some(-6.0), -22.0)]).as_deref(), Some("Lightning drops from -6% to -22%. In maps you want 75%, so find it in another slot first."));
        assert_eq!(drops_line(&[drop("fire", None, 52.0)]).as_deref(), Some("Fire drops to 52%. In maps you want 75%, so find it in another slot first."));
        assert_eq!(drops_line(&[drop("fire", None, 52.0), drop("lightning", None, -3.0)]).as_deref(), Some("Fire drops to 52% and lightning to -3%. In maps you want 75%, so find them in another slot first."));
        assert_eq!(short_line(&[gap("lightning", -6.0, 75.0)]), "Your lightning resistance is -6%, and maps ask for 75%.");
        assert_eq!(short_line(&[gap("lightning", -27.0, 75.0), gap("cold", 25.0, 75.0), gap("fire", 33.0, 75.0)]), "Your fire, cold and lightning resistances are 33%, 25% and -27%, and maps ask for 75%.");
        assert_eq!(short_line(&[gap("cold", 25.0, 70.0)]), "Your cold resistance is 25%, and you can have 70%.");
        assert_eq!(crate::road::path().into_iter().map(takes).collect::<Vec<_>>(), ["Tier 5", "Tier 5", "Tier 10", "Tier 10", "Two fragments", "Tier 15", "Tier 15", "Two key halves"]);
        let check = |hit, id| hits_check(&stats([75.0; 3], hit), boss(id)).map(|c| (c.ok, c.text));
        assert_eq!(check(850.0, "MapUniqueReactor_01"), Some((false, "The biggest physical hit you survive is 850, which is little for this tier by the app's estimate.".into())));
        assert_eq!(check(9000.0, "MapUniqueReactor_01"), None);
        assert_eq!(check(850.0, "MapUberBoss_Monolith"), None);
    }

    #[test]
    fn the_coach_knows_the_choice() {
        let mut a: Analysis = Default::default();
        let (g, t) = (Goal::Boss(boss("MapUniqueReactor_01")), Trail { through: 71, deaths: vec![(999_000, 79)], choice: Some(Choice::Damage), ..Default::default() });
        assert_eq!(coach_note(&a, &g, &t, 1_000_000), "");
        let mut you: crate::model::You = Default::default();
        you.state.stats = stats([33.0, 25.0, -27.0], 1595.0);
        (a.you, a.maps) = (Some(you), Some(Maps { level: 69, caps: false }));
        let note = coach_note(&a, &g, &t, 1_000_000);
        assert_eq!(
            note,
            "\n\n# Maps\nThe campaign is over. Resistances above already include the -60% of maps.\nThe player was shown both ways and chose: more damage, even with resistances under 75%. The plan follows that. Respect it: don't tell them to fix resistances first. If they ask what kills them, say plainly what the low resistances do.\nHighest map tier come through alive (from the log, may be incomplete): 7\nNext on the main path: Precursor Separator, in the Western Gateway. Doryani's quest leads there, past a Precursor Tower and the Ancient Gateway. Takes a tier 5 waystone or higher. Hits mostly with fire damage, and some physical (estimate).\nResistances short in maps: fire 33% (75% is their limit), cold 25% (75% is their limit), lightning -27% (75% is their limit)\nWeakest to physical hits: the biggest they survive is 1,595\nDeaths in maps lately: 1\nThe app doesn't know how hard rares and bosses hit: never promise that a tier or a boss is safe."
        );
        assert!(coach_note(&a, &g, &Trail::default(), 0).contains("The player hasn't said whether they'd rather have more damage"));
    }

    /// Nothing here may send a player who found nothing for sale to the trade site, or promise a boss is easy.
    #[test]
    fn no_word_of_trade_and_no_promise_about_a_boss() {
        let now = stats([-2.0, 7.0, -6.0], 900.0);
        let h = headline(&plan(&now, &stats([75.0; 3], 900.0), FIND, true)).unwrap();
        let o = Outcome { finds: true, ..Default::default() };
        let mut all = vec![h.note, choice_note(&Outcomes { resistances: o.clone(), damage: o, now: (0.0, 0.0) })];
        for (b, through) in crate::road::path().into_iter().flat_map(|b| [(b, 0), (b, b.level)]) {
            for hit in [900.0, 1500.0, 9000.0] {
                let t = next_text(&Goal::Boss(b), &stats([75.0; 3], hit), None, &Trail { through, ..Default::default() }, false, 0).1;
                assert!(!t.contains("ready") && !t.contains("sturdy enough") || t.contains(&format!("sturdy enough for tier {} maps. The boss hits harder than anything in them.", b.tier)), "{t}");
                assert!(b.tier > 0 || !t.contains("estimate"), "{t}");
                all.push(t);
            }
        }
        assert!(all.iter().all(|t| !t.contains("trade") && !t.contains("buy")), "{all:?}");
    }
}
