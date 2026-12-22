//! What the app says about maps. No numbers are made up here and nothing is decided: `maps` says how you stand, `road` where you
//! are, and these are the sentences.
use crate::assess::{cap, fmt_num, list};
use crate::boss::Boss;
use crate::brain::BrainPlan;
use crate::maps::{Choice, Gap, Outcome, Outcomes, Ready, CLEAR};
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

pub fn choice_title() -> &'static str {
    "Resistances cost damage here. Which matters more to you?"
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
/// Under the two rows; None when neither plan has items to find.
pub fn choice_note(o: &Outcomes) -> Option<&'static str> {
    (o.resistances.finds || o.damage.finds).then_some("Both are after the whole plan, if you find items like these.")
}
/// Folded, before the link "Change": "Resistances first, your choice."
pub fn choice_made(c: Choice) -> String {
    format!("{}, your choice.", choice_name(c))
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
        Some(Ready::Frail { .. } | Ready::Thin { .. }) => surviving(p),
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
    let note = format!("{}. Right now a {} hit takes {}. {}", cap(&now), low.element, worse(low.has, low.limit), leads(p, &v));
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
    let to = format!("{} to {}", if gaps.len() == 1 { "it" } else { "them" }, list(&gaps.iter().map(|g| pct(then(g))).collect::<Vec<_>>()));
    if find { format!("The steps below can take {to}, if you find items like these. Then the app looks again.") } else { format!("The steps below take {to}, and then the app looks again.") }
}
/// "1,833 → 2,260 biggest hit you survive", when the plan does something for it.
fn surviving(p: &BrainPlan) -> Option<Head> {
    let (a, b) = (weakest(&p.now)?.1, weakest(&p.full)?.1);
    let most = if p.steps.iter().any(crate::craftplan::looks_for_rare) { "That's at most, if every step works out. " } else { "" };
    (b >= a * 1.03).then(|| Head {
        was: Some(format!("{} → ", n0(a))),
        says: format!("{} biggest hit you survive", n0(b)),
        note: format!("{most}Surviving counts more in this plan. What helps most for the least trouble comes first."),
    })
}
/// Your weakest type and the biggest hit of it you survive. Chaos counts for less, as in `maps::ready`.
pub fn weakest(s: &Stats) -> Option<(&'static str, f64)> {
    [("Physical", "physical", 1.0), ("Fire", "fire", 1.0), ("Cold", "cold", 1.0), ("Lightning", "lightning", 1.0), ("Chaos", "chaos", 0.4)]
        .into_iter()
        .filter_map(|(k, ty, share)| s.get(&format!("{k}MaximumHitTaken")).filter(|h| *h > 0.0).map(|h| (h / share, (ty, h))))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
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
            ("The story is done".into(), vec![died(t, 15, at), Some(again.into()), stands(15).0])
        }
        Goal::Boss(b) => {
            let (says, fine) = stands(b.tier);
            let more = says.clone().filter(|_| fine).and_then(|_| more_life(t.through, b.level));
            // (the sentence above already names a hit, or something else to do first)
            let hits = crate::boss::stand(now, &b.damage).filter(|_| more.is_none() && (fine || says.is_none()));
            let text = vec![
                died(t, b.tier, at),
                Some(b.needs.clone()),
                (b.free_tries && !hardcore).then(|| "You can try as often as you like there, and dying costs nothing.".into()),
                says.map(|s| if fine && !came_through(t, b.tier) { format!("{s} The boss hits harder than anything in them.") } else { s }),
                more,
                Some(b.hits_with()),
                hits,
                Some(b.beware.clone()),
            ];
            (format!("Next: {}, {}", b.name, b.place), text)
        }
    };
    (title, text.into_iter().flatten().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" "))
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
        Ready::Short(gaps) => format!("Get {} first.{}", to_limits(&gaps), if plan.map_or(false, crate::maps::closes) { " The plan above goes for that." } else { "" }),
        _ if tier == 0 => return (None, false),
        Ready::Frail { .. } if came_through(t, tier) => format!("You've come through tier {tier} before, but one or two hits can kill you."),
        Ready::Thin { .. } if came_through(t, tier) => return (Some(format!("You've come through tier {tier} before.")), true),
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
    Some(format!("Monsters there have {more} where you've been, so more damage helps most now."))
}
/// "You died twice in maps like these lately. …"
fn died(t: &Trail, tier: u32, at: i64) -> Option<String> {
    let n = crate::road::died_lately(t, 64 + tier, at);
    let times = if n == 2 { "twice".into() } else { format!("{} times", crate::ui::count(n)) };
    (tier > 1 && n >= 2).then(|| format!("You died {times} in maps like these lately. A tier lower is a good place to get the steps above."))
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
pub fn drops_line(d: &[Gap]) -> Option<String> {
    let v = in_order(d);
    let to = list(&v.iter().enumerate().map(|(i, g)| format!("{} {}to {}", g.element, if i == 0 { "drops " } else { "" }, pct(g.has))).collect::<Vec<_>>());
    let want = v.iter().map(|g| g.limit).max_by(f64::total_cmp)?;
    Some(format!("{}. In maps you want {}, so find {} in another slot first.", cap(&to), pct(want), if v.len() == 1 { "it" } else { "them" }))
}
/// Waystone check: "Your fire and cold resistances are 33% and 25%, and maps ask for 75%."
pub fn short_line(gaps: &[Gap]) -> String {
    let v = in_order(gaps);
    let of = |f: &dyn Fn(&Gap) -> String| list(&v.iter().map(|g| f(g)).collect::<Vec<_>>());
    let (s, are) = if v.len() == 1 { ("", "is") } else { ("s", "are") };
    let want = if v.iter().all(|g| g.limit >= crate::maps::CAP) { "maps ask for 75%".to_string() } else { format!("you can have {}", if v.iter().all(|g| g.limit == v[0].limit) { pct(v[0].limit) } else { of(&|g| pct(g.limit)) }) };
    format!("Your {} resistance{s} {are} {}, and {want}.", of(&|g| g.element.into()), of(&|g| pct(g.has)))
}
/// Journey, before a boss: the biggest hit you survive, next to what ordinary monsters of its level do. An arena gets no verdict.
pub fn hits_check(s: &Stats, b: &Boss) -> Option<crate::extras::PrepCheck> {
    let (ty, hit) = weakest(s)?;
    let little = b.tier > 0 && matches!(crate::maps::ready(s, b.level), Some(Ready::Frail { .. } | Ready::Thin { .. }));
    let text = format!("The biggest {ty} hit you survive is {}{}.", n0(hit), if little { ", which is little for this tier by the app's estimate" } else { "" });
    Some(crate::extras::PrepCheck { ok: !little, label: "Hits you survive", text })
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
    if let Some((ty, hit)) = weakest(s) {
        l.push(format!("Weakest to {ty} hits: the biggest they survive is {}", n0(hit)));
    }
    let n = crate::road::died_lately(t, u32::MAX, at);
    if n > 0 {
        l.push(format!("Deaths in maps lately: {n}"));
    }
    l.push("The app doesn't know how hard rares and bosses hit: never promise that a tier or a boss is safe.".into());
    l.join("\n")
}
