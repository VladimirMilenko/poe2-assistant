//! Ways to get what a gear step asks for: currency on the item you wear, a new one made from a white base, or buying.
//! Every result is tried on the character with Path of Building.
//!
//! How often each stat rolls is a secret of the game. Every tier that can roll counts the same here, except that high tiers
//! of damage, speed, crit and skill levels count as rarer (players' measurements agree on both). That's good enough for
//! "roughly 1 in 4", and nothing here is shown as more than that.
use anyhow::Result;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

use crate::assess::{article, delta, tidy, Delta};
use crate::brain::{worth, BrainPlan, Step, StepKind, Way, WayKind};
use crate::engine::{is_armour, is_caster, templ, Base, GameData, Mod};
use crate::model::Stats;
use crate::prices::Prices;

/// What things cost, and what the player wants to spend at most (Exalted Orbs).
#[derive(Clone, Debug, Default)]
pub struct Market {
    pub budget: f64,
    pub prices: Option<Arc<Prices>>,
}
impl Market {
    /// All of it together, when every price is known.
    fn cost(&self, what: &[(&str, f64)]) -> Option<f64> {
        what.iter().map(|(n, k)| Some(self.prices.as_ref()?.of(n)? * k)).sum()
    }
}

/// An essence that makes a magic item rare, by what it gives on each class of item (`Bridge.essences`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Essence {
    pub name: String,
    pub kind: String,
    /// area level it drops from
    pub drop: f64,
    #[serde(default)]
    pub mods: HashMap<String, EssenceMod>,
}
#[derive(Clone, Debug, Default, Deserialize)]
pub struct EssenceMod {
    /// "P", "S", or "" for one that only says what kind of stat it gives
    #[serde(default)]
    pub t: String,
    #[serde(default)]
    pub g: String,
    #[serde(default)]
    pub l: f64,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    pub x: Vec<String>,
}
/// What the essence table calls this kind of item.
pub fn essence_class(b: &Base) -> String {
    let has = |t: &str| b.tag_set.contains(t);
    match b.ty.as_str() {
        "Staff" if b.st == "Warstaff" => "Warstaff",
        "Shield" if has("buckler") => "Buckler",
        "Shield" if has("targe") => "Targe",
        "Shield" if has("crest") => "CrestShield",
        "Shield" => "TowerShield",
        t => t,
    }
    .into()
}

// ───────── what can roll ─────────

/// One tier of a stat.
#[derive(Clone, Debug, Default)]
struct Aff {
    prefix: bool,
    /// an item has only one stat of a group
    group: String,
    /// item level it needs
    lvl: f64,
    lines: Vec<String>,
    /// how often it comes up, against the others
    weight: f64,
    /// middle of the first line's range
    mid: f64,
}

/// Stats whose high tiers are rarer. All others come up equally often in every tier.
fn thins_out(m: &Mod) -> bool {
    m.raw.tg.iter().any(|t| matches!(t.as_str(), "damage" | "attack" | "speed" | "critical" | "gem" | "caster")) || m.raw.x.iter().any(|x| ["to Level of", "Spell Damage", "Spirit"].iter().any(|w| x.contains(w)))
}
/// Everything that can roll on a base at this item level.
fn pool(gd: &GameData, b: &Base, ilvl: f64) -> Vec<Aff> {
    let mut by: Vec<&Mod> = gd.mods.iter().filter(|m| m.raw.l <= ilvl && gd.weight(m, &b.tag_set) > 0.0).collect();
    by.sort_by(|x, y| x.raw.g.cmp(&y.raw.g).then(x.raw.l.total_cmp(&y.raw.l)).then(x.raw.id.cmp(&y.raw.id)));
    let mut below = 0;
    (0..by.len())
        .map(|i| {
            let m = by[i];
            below = if i > 0 && by[i - 1].raw.g == m.raw.g { below + 1 } else { 0 };
            Aff {
                prefix: m.raw.t == "P",
                group: m.raw.g.clone(),
                lvl: m.raw.l,
                lines: m.raw.x.clone(),
                weight: if thins_out(m) { 0.7_f64.powi(below) } else { 1.0 },
                mid: m.lines.first().map_or(0.0, |l| (l.lo + l.hi) / 2.0),
            }
        })
        .collect()
}

/// Even, repeatable random numbers.
struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}
/// The stat a roll of `u` (0..1) lands on, with this many prefixes and suffixes free and these groups taken.
fn land(pool: &[Aff], free: (usize, usize), taken: &[&str], u: f64) -> Option<usize> {
    let ok: Vec<usize> = (0..pool.len()).filter(|i| (if pool[*i].prefix { free.0 } else { free.1 }) > 0 && !taken.contains(&pool[*i].group.as_str())).collect();
    let mut left = u * ok.iter().map(|i| pool[*i].weight).sum::<f64>();
    ok.iter().copied().find(|i| { left -= pool[*i].weight; left < 0.0 }).or(ok.last().copied())
}
/// `n` made-up results of `k` random stats, at most `side` prefixes and as many suffixes. The first stat of each is spread
/// evenly over everything that can roll, so few results already give a steady picture.
fn results(pool: &[Aff], k: usize, side: usize, n: usize) -> Vec<Vec<usize>> {
    let mut dice = Dice(0x5EED);
    (0..n)
        .map(|i| {
            let mut got: Vec<usize> = vec![];
            for j in 0..k {
                let u = if j == 0 { (i as f64 + dice.roll()) / n as f64 } else { dice.roll() };
                let p = got.iter().filter(|g| pool[**g].prefix).count();
                let taken: Vec<&str> = got.iter().map(|g| pool[*g].group.as_str()).collect();
                let Some(x) = land(pool, (side - p, side - (got.len() - p)), &taken, u) else { break };
                got.push(x);
            }
            got
        })
        .collect()
}

/// Item text of a new rare with these stats, in the middle of their ranges.
fn new_text(b: &Base, ilvl: f64, affs: &[&Aff]) -> String {
    let mut l = vec!["Rarity: RARE".to_string(), "Crafted Rare".into(), b.n.clone(), format!("Item Level: {ilvl:.0}")];
    if !b.imp.is_empty() {
        l.push("Implicits: 1".into());
        l.push(format!("{{range:0.5}}{}", b.imp));
    }
    l.extend(affs.iter().flat_map(|a| &a.lines).map(|x| format!("{{range:0.5}}{x}")));
    l.join("\n")
}

// ───────── the item you wear ─────────

struct Worn<'a> {
    raw: &'a str,
    name: String,
    base: &'a Base,
    rarity: String,
    /// 0 = not known
    ilvl: f64,
    /// its stats (none when they aren't all known)
    affixes: Vec<&'a Mod>,
    /// (template, text) of its lines
    lines: Vec<(String, String)>,
    quality: f64,
    runes: Vec<String>,
    sockets: usize,
    /// the stat an essence adds before anything else is done
    grown: Option<Aff>,
    /// the random one that came with it: a prefix?
    filled: Option<bool>,
}
/// It can't be changed any more.
pub fn locked(raw: &str) -> bool {
    let is = |l: &str| ["Corrupted", "Mirrored", "Sanctified", "Unmodifiable"].iter().any(|w| l.strip_prefix(w).map_or(false, |r| r.is_empty() || r.trim() == ": true"));
    raw.lines().any(|l| is(l.trim()))
}
impl<'a> Worn<'a> {
    /// None for what can't be changed any more, or isn't recognised.
    fn read(gd: &'a GameData, raw: &'a str) -> Option<Worn<'a>> {
        if locked(raw) {
            return None;
        }
        let item = crate::engine::parse_item(raw, gd)?;
        let base = &gd.bases[item.base_data?];
        let affixes: Vec<&Mod> = item.affixes.iter().filter_map(|id| gd.mods.iter().find(|m| m.raw.id == *id)).collect();
        let runes: Vec<String> = raw.lines().filter_map(|l| l.trim().strip_prefix("Rune:")).map(|r| r.trim().to_string()).filter(|r| r != "None").collect();
        // (its stats say there's something in it, and nobody knows what: that isn't an empty socket)
        let runes = if runes.is_empty() && raw.lines().any(|l| l.contains("{rune}") || l.trim_end().ends_with("(rune)")) { vec![HIDDEN.to_string(); (item.sockets as usize).max(1)] } else { runes };
        Some(Worn {
            raw,
            name: if item.name.is_empty() { base.n.clone() } else { item.name.clone() },
            base,
            rarity: item.rarity.clone(),
            ilvl: raw.lines().find_map(|l| l.trim().strip_prefix("Item Level:")?.trim().parse().ok()).unwrap_or(0.0),
            affixes: if affixes.len() == item.affixes.len() { affixes } else { vec![] },
            lines: item.mods.iter().map(|m| (m.key.clone(), m.text.clone())).collect(),
            quality: item.quality,
            sockets: (item.sockets as usize).max(runes.len()),
            runes,
            grown: None,
            filled: None,
        })
    }
    /// (prefixes, suffixes) that fit on top of what it has, with room for `side` of each.
    fn room(&self, side: usize) -> (usize, usize) {
        let p = self.affixes.iter().filter(|m| m.raw.t == "P").count();
        let (gp, gs) = self.grown.as_ref().map_or((0, 0), |g| if g.prefix { (1, 0) } else { (0, 1) });
        let (fp, fs) = self.filled.map_or((0, 0), |p| if p { (1, 0) } else { (0, 1) });
        (side.saturating_sub(p + gp + fp), side.saturating_sub(self.affixes.len() - p + gs + fs))
    }
    /// It with more stats.
    fn plus(&self, a: &Aff) -> String {
        with_lines(self.raw.trim_end(), &a.lines)
    }
    /// It with other values for these header lines.
    fn with(&self, keys: &[&str], lines: &[String]) -> Option<String> {
        let mut out: Vec<String> = self.raw.lines().filter(|l| !keys.iter().any(|k| l.trim().starts_with(k))).map(String::from).collect();
        let at = out.iter().position(|l| l.trim().starts_with("Item Level:"))? + 1;
        out.splice(at..at, lines.iter().cloned());
        Some(out.join("\n"))
    }
    fn with_runes(&self, runes: &[String]) -> Option<String> {
        let lines: Vec<String> = std::iter::once(format!("Sockets: {}", vec!["S"; runes.len()].join(" "))).chain(runes.iter().map(|r| format!("Rune: {r}"))).collect();
        self.with(&["Sockets:", "Rune:"], &lines)
    }
}
/// A rune that isn't known by name.
const HIDDEN: &str = "?";
/// Is it known what all of these do? Only then can anything be said to be better.
fn known(gd: &GameData, runes: &[String]) -> bool {
    runes.iter().all(|n| gd.runes.iter().any(|r| r.raw.n == *n))
}
/// Said where new runes go in place of others: "Replaces 2 × Lesser Iron Rune, already in it."
pub fn replaces(lost: &[String]) -> Option<String> {
    let what = match lost {
        [] => return None,
        l => {
            let mut kinds: Vec<&String> = l.iter().collect();
            kinds.sort();
            kinds.dedup();
            crate::assess::list(&kinds.iter().map(|k| match l.iter().filter(|r| r == k).count() { 1 => k.to_string(), n => format!("{n} × {k}") }).collect::<Vec<_>>())
        }
    };
    Some(format!("Replaces {what}, already in it."))
}
/// Rune sockets Artificer's Orbs can bring an item to.
fn socket_limit(b: &Base) -> usize {
    match b.ty.as_str() {
        "Ring" | "Amulet" | "Belt" | "Quiver" => 0,
        "Body Armour" => 2,
        _ if b.tag_set.contains("twohand") || b.tag_set.contains("two_hand_weapon") => 2,
        _ => 1,
    }
}
/// The runes everybody finds, in the best tier for this level: (name, what it does here). Left out: what neither damage nor
/// tankiness shows, and attributes you have enough of.
fn runes_for<'g>(gd: &'g GameData, b: &Base, level: f64, now: &Stats) -> Vec<(&'g str, String)> {
    let mut best: Vec<(&str, f64, &str, String)> = vec![];
    for (family, l, n, does) in rune_tiers(gd, b, level, now) {
        match best.iter_mut().find(|x| x.0 == family) {
            Some(x) if x.1 < l => *x = (family, l, n, does),
            Some(_) => {}
            None => best.push((family, l, n, does)),
        }
    }
    let mut v: Vec<(&str, String)> = best.into_iter().map(|x| (x.2, x.3)).collect();
    v.sort();
    v
}
/// The same in every tier: (family, level, name, what it does here).
fn rune_tiers<'g>(gd: &'g GameData, b: &Base, level: f64, now: &Stats) -> Vec<(&'g str, f64, &'g str, String)> {
    let enough = |a: &str| now.g(a) >= now.g(&format!("Req{a}"));
    let ty = b.ty.to_lowercase();
    let kind = if is_armour(&b.ty) || b.ty == "Focus" { "armour" } else if is_caster(&b.ty) && b.st != "Warstaff" { "caster" } else { "weapon" };
    let mut out = vec![];
    for r in gd.runes.iter().map(|r| &r.raw).filter(|r| r.ty == "Rune" && r.l <= level && (r.slot == kind || r.slot == ty)) {
        let Some(plain) = r.n.strip_suffix(" Rune") else { continue };
        let family = plain.strip_prefix("Lesser ").or(plain.strip_prefix("Greater ")).unwrap_or(plain);
        let skip = match family {
            "Masterwork" | "Rebirth" | "Stone" | "Charging" => true,
            "Robust" => enough("Str"),
            "Adept" => enough("Dex"),
            "Resolve" => enough("Int"),
            f => f.contains(' '),
        };
        if skip {
            continue;
        }
        out.push((family, r.l, r.n.as_str(), r.x.join(", ")));
    }
    out
}
fn quality_currency(b: &Base) -> Option<&'static str> {
    if is_armour(&b.ty) {
        Some("Armourer's Scrap")
    } else if is_caster(&b.ty) && b.st != "Warstaff" {
        Some("Arcanist's Etcher")
    } else {
        b.wp.is_some().then_some("Blacksmith's Whetstone")
    }
}

// ───────── essences ─────────

/// "27-42% increased Armour, Evasion and Energy Shield" is what the essence says; an item gets the ones its base has.
fn own_defences(b: &Base, line: &str) -> Option<String> {
    let range = line.strip_suffix("% increased Armour, Evasion and Energy Shield")?;
    let a = b.ar.as_ref()?;
    let what = match (a.a > 0.0, a.e > 0.0, a.es > 0.0) {
        (true, false, false) => "Armour",
        (false, true, false) => "Evasion Rating",
        (false, false, true) => "Energy Shield",
        (true, true, false) => "Armour and Evasion",
        (true, false, true) => "Armour and Energy Shield",
        (false, true, true) => "Evasion and Energy Shield",
        _ => return None,
    };
    Some(format!("{range}% increased {what}"))
}
/// What an essence puts on this base. None: it doesn't fit, or it isn't clear what exactly it gives.
fn essence_gives(gd: &GameData, e: &Essence, b: &Base) -> Option<Aff> {
    let m = e.mods.get(&essence_class(b))?;
    let (mut prefix, mut group, mut lvl, mut lines) = (m.t == "P", m.g.clone(), m.l, m.x.clone());
    if m.t.is_empty() {
        lines = vec![own_defences(b, m.x.first()?)?];
        let t = templ(&lines[0]);
        let real: Vec<&Mod> = gd.mods.iter().filter(|x| x.lines.len() == 1 && x.lines[0].key == t.key && gd.weight(x, &b.tag_set) > 0.0 && x.lines[0].hi >= t.lo && x.lines[0].lo <= t.hi).collect();
        (prefix, group) = (real.first()?.raw.t == "P", real[0].raw.g.clone());
        lvl = real.iter().map(|x| x.raw.l).fold(0.0, f64::max);
    }
    let mid = templ(lines.first()?).value;
    Some(Aff { prefix, group, lvl, lines, weight: 1.0, mid })
}
/// An item asks for at least this level once a stat that needs item level `lvl` is on it.
fn asks(lvl: f64) -> f64 {
    (lvl * 0.8).floor()
}
/// Essences you can get and wear the result of: per kind the strongest one. (Whether an essence works below the item level
/// of its stat is unknown, so those are left out.)
fn usable<'e>(q: &Ask<'e>, b: &Base, ilvl: f64) -> Vec<(&'e Essence, Aff)> {
    let mut out: Vec<(&Essence, Aff)> = vec![];
    for e in q.essences.iter().filter(|e| !q.ssf || e.drop <= q.level + 2.0) {
        let Some(a) = essence_gives(q.gd, e, b).filter(|a| a.lvl <= ilvl && asks(a.lvl) <= q.level) else { continue };
        match out.iter_mut().find(|x| x.0.kind == e.kind) {
            Some(x) if x.1.lvl < a.lvl => *x = (e, a),
            Some(_) => {}
            None => out.push((e, a)),
        }
    }
    out
}

// ───────── the ways ─────────

/// The gear step the ways are for.
pub struct Ask<'a> {
    pub gd: &'a GameData,
    pub essences: &'a [Essence],
    /// what's in the slot at this point of the plan, as PoB item text (None: empty, or not to be crafted on)
    pub worn: Option<&'a str>,
    /// the base to look for
    pub base: &'a Base,
    pub level: f64,
    /// solo self-found: only what drops at this level, and no buying
    pub ssf: bool,
    pub market: &'a Market,
    /// the character at this point of the plan, and with the item the step is about
    pub now: &'a Stats,
    pub with_target: &'a Stats,
    /// buying didn't work out before: only other ways
    pub cant_buy: bool,
}
impl Ask<'_> {
    /// (alone, nothing has a price)
    fn cost(&self, what: &[(&str, f64)]) -> Option<f64> {
        if self.ssf { None } else { self.market.cost(what) }
    }
    fn value(&self, s: &Option<Stats>) -> f64 {
        s.as_ref().map_or(f64::MIN, |s| worth(s, self.now))
    }
}
/// A way, and the item it is sure to give (None: that's up to luck, or to what's for sale).
pub struct Found {
    pub way: Way,
    pub item: Option<String>,
    /// a new one you make: what a typical good result looks like
    pub typical: Option<String>,
}
/// Tries item texts in the slot. None = can't be worn, or it stops something else from working.
pub type Try<'a> = dyn FnMut(&[String]) -> Result<Vec<Option<Stats>>> + 'a;

/// "Better than what you wear" starts here: about 1% damage.
const BETTER: f64 = 0.01;
/// Results looked at for a craft of several random stats.
const TRIES: usize = 24;
/// A craft that works out less often than this isn't worth its currency.
const LEAST: f64 = 0.1;
/// What raises quality: how many it takes is only known roughly.
pub const QUALITY: [&str; 3] = ["Armourer's Scrap", "Arcanist's Etcher", "Blacksmith's Whetstone"];
/// How many of what, by name.
fn uses(what: &[(&str, f64)]) -> Vec<(String, f64)> {
    what.iter().filter(|x| x.1 > 0.0).map(|(n, k)| (n.to_string(), *k)).collect()
}
pub const BUY: &str = "Buy on the trade site";

/// The ways to get the step done, best first.
pub fn find(q: &Ask, try_on: &mut Try) -> Result<Vec<Found>> {
    let mut out: Vec<Found> = vec![];
    if let Some(w) = q.worn.and_then(|r| Worn::read(q.gd, r)) {
        out.extend(upkeep(q, &w, try_on)?);
        out.extend(add_to_worn(q, &w, try_on)?);
        out.extend(one_tier_up(q, &w, try_on)?);
    }
    out.extend(make_new(q, try_on)?);
    let budget = q.market.budget;
    out.sort_by(|x, y| score(&y.way, budget).total_cmp(&score(&x.way, budget)));
    let how = vec!["Search the trade site for the stats above, and see which ones are really better for you.".into()];
    let way = Way { kind: WayKind::Buy, title: BUY.into(), how, chance: None, estimate: true, gain: Some(delta(q.with_target, q.now)), price: None, takes: vec![], on: String::new() };
    // "better" for reasons no number shows, next to a loss that one does: nobody could tell why to do it
    out.retain(|f| f.way.gain.as_ref().map_or(true, |g| { let (good, bad) = crate::assess::phrases(g, true); !good.is_empty() || bad.is_empty() }));
    let v = if q.ssf || q.cant_buy { 0.0 } else { score(&way, budget) };
    let top = out.first().map_or(0.0, |f| score(&f.way, budget)).max(v);
    out.retain(|f| score(&f.way, budget) >= 0.1 * top);
    out.truncate(3);
    if !q.ssf && !q.cant_buy {
        let at = out.iter().position(|f| score(&f.way, budget) < v).unwrap_or(out.len());
        out.insert(at, Found { way, item: None, typical: None });
    }
    Ok(out)
}
/// What a way is worth doing: how much it gives, how often, for how much trouble and money.
pub fn score(w: &Way, budget: f64) -> f64 {
    let b = budget.max(1.0);
    let (ease, unknown) = match w.kind {
        WayKind::CraftWorn if w.chance.is_none() => (1.0, 1.0),
        WayKind::CraftWorn => (0.9, 1.0),
        // a base to find first, and usually more than one try
        WayKind::CraftNew => (0.8, 1.0),
        WayKind::Buy => (0.9, b / 2.0),
    };
    w.gain.as_ref().map_or(0.0, |g| g.value.max(0.0)) * w.chance.unwrap_or(1.0) * ease * b / (b + w.price.unwrap_or(unknown))
}
/// A sure thing on the item you wear.
fn sure(q: &Ask, on: &Worn, title: String, how: Vec<String>, s: &Stats, takes: &[(&str, f64)], item: String) -> Found {
    Found { way: Way { kind: WayKind::CraftWorn, title, how, chance: None, estimate: false, gain: Some(delta(s, q.now)), price: q.cost(takes), takes: uses(takes), on: on.name.clone() }, item: Some(item), typical: None }
}

/// Runes and quality.
fn upkeep(q: &Ask, w: &Worn, try_on: &mut Try) -> Result<Vec<Found>> {
    let quality = more_quality(q, w, try_on)?;
    Ok(quality.into_iter().chain(new_runes(q, w, true, None, try_on)?).collect())
}
fn more_quality(q: &Ask, w: &Worn, try_on: &mut Try) -> Result<Option<Found>> {
    let quality = quality_currency(w.base).filter(|_| w.quality < 20.0).and_then(|c| Some((c, w.with(&["Quality:"], &["Quality: 20".into()])?)));
    if let Some((c, t)) = quality {
        // each one gives 5% on a white item, 2% on a magic one and 1% on the rest (from player guides, so only "about")
        let uses = ((20.0 - w.quality) / match w.rarity.as_str() { "NORMAL" => 5.0, "MAGIC" => 2.0, _ => 1.0 }).ceil();
        if let Some(s) = try_on(std::slice::from_ref(&t))?.pop().flatten().filter(|s| worth(s, q.now) >= BETTER) {
            let how = format!("Use {c}s on it until its quality is 20%. That takes about {uses:.0}.{}", if uses > 5.0 { " Each one adds little to an item like this." } else { "" });
            return Ok(Some(sure(q, w, format!("Raise the quality of your {}", called(&w.name)), vec![how], &s, &[(c, uses)], t)));
        }
    }
    Ok(None)
}
/// The best runes for something you wear, on their own. `free`: only where nothing is lost, so not in place of other runes.
pub fn runes_for_worn(q: &Ask, free: bool, try_on: &mut Try) -> Result<Option<Found>> {
    match q.worn.and_then(|r| Worn::read(q.gd, r)).filter(|w| if free { w.rarity != "NORMAL" && w.runes.len() < socket_limit(w.base).max(w.sockets) } else { is_armour(&w.base.ty) }) {
        Some(w) => new_runes(q, &w, !free, None, try_on),
        None => Ok(None),
    }
}
/// The free sockets, or all of them when that's clearly better: the runes that are in already are lost then (`lose`: they may be).
/// `budget`: only what's worth its price at that, in lower tiers too.
fn new_runes(q: &Ask, w: &Worn, lose: bool, budget: Option<f64>, try_on: &mut Try) -> Result<Option<Found>> {
    let limit = if socket_limit(w.base) == 0 { 0 } else { socket_limit(w.base).max(w.sockets) };
    let gives = |f: &Option<Found>| f.as_ref().and_then(|f| f.way.gain.as_ref()).map_or(0.0, |g| g.value);
    let add = if w.runes.len() < limit { rune_set(q, w, limit, w.runes.clone(), budget, try_on)? } else { None };
    let swap = if lose && !w.runes.is_empty() && limit > 0 && known(q.gd, &w.runes) { rune_set(q, w, limit, vec![], budget, try_on)? } else { None };
    Ok(if gives(&swap) >= gives(&add) + 3.0 * BETTER { swap } else { add })
}
fn rune_set(q: &Ask, w: &Worn, limit: usize, keep: Vec<String>, budget: Option<f64>, try_on: &mut Try) -> Result<Option<Found>> {
    let fill = limit - keep.len().min(limit);
    let runes = match budget {
        Some(_) => rune_tiers(q.gd, w.base, q.level, q.now).into_iter().map(|x| (x.2, x.3)).collect(),
        None => runes_for(q.gd, w.base, q.level, q.now),
    };
    let orbs = limit.saturating_sub(w.sockets);
    let pays = |names: &[(&str, f64)], s: &Option<Stats>| budget.map_or(true, |b| affordable(q.cost(&[&[("Artificer's Orb", orbs as f64)][usize::from(orbs == 0)..], names].concat()), q.value(s), b));
    let sets: Vec<(&(&str, String), String)> = runes.iter().filter_map(|r| Some((r, w.with_runes(&[keep.clone(), vec![r.0.to_string(); fill]].concat())?))).collect();
    let res = try_on(&sets.iter().map(|s| s.1.clone()).collect::<Vec<_>>())?;
    let replaces = keep.is_empty() && !w.runes.is_empty();
    let best = sets.into_iter().zip(res).filter(|x| pays(&[(x.0.0.0, fill as f64)], &x.1)).max_by(|x, y| q.value(&x.1).total_cmp(&q.value(&y.1)));
    let Some((((name, does), text), Some(s))) = best.filter(|b| q.value(&b.1) >= if replaces { 3.0 * BETTER } else { BETTER }) else { return Ok(None) };
    // two different ones may do more than two of the same: the second fire resistance rune can be one too many
    let mut mixed = None;
    if fill == 2 {
        let pairs: Vec<(&(&str, String), String)> = runes.iter().filter(|r| r.0 != *name).filter_map(|r| Some((r, w.with_runes(&[keep.clone(), vec![name.to_string(), r.0.to_string()]].concat())?))).collect();
        let res = try_on(&pairs.iter().map(|p| p.1.clone()).collect::<Vec<_>>())?;
        let top = pairs.into_iter().zip(res).filter(|x| pays(&[(*name, 1.0), (x.0.0.0, 1.0)], &x.1)).filter_map(|(p, r)| Some((p, r?))).max_by(|x, y| worth(&x.1, q.now).total_cmp(&worth(&y.1, q.now)));
        mixed = top.filter(|t| worth(&t.1, q.now) > worth(&s, q.now) + 0.5 * BETTER);
    }
    let mut how = vec![];
    match orbs {
        0 => {}
        1 => how.push("Use an Artificer's Orb on it for a rune socket.".to_string()),
        _ => how.push(format!("Use {} Artificer's Orbs on it, one for each rune socket.", number(orbs))),
    }
    if let Some((((other, gives), text), s)) = mixed {
        how.push(format!("The {name} gives: {}.", tidy(does)));
        how.push(format!("The {other} gives: {}.", tidy(gives)));
        how.extend(self::replaces(&w.runes).filter(|_| replaces));
        let takes = [("Artificer's Orb", orbs as f64), (*name, 1.0), (*other, 1.0)];
        return Ok(Some(sure(q, w, format!("Put {} and {} in your {}", article(name), article(other), called(&w.name)), how, &s, &takes[usize::from(orbs == 0)..], text)));
    }
    let put = if fill > 1 { format!("{} {name}s", number(fill)) } else { article(name) };
    how.push(format!("{}: {}.", if fill > 1 { "Each rune gives" } else { "The rune gives" }, tidy(does)));
    if replaces {
        how.extend(self::replaces(&w.runes));
    }
    let takes = [("Artificer's Orb", orbs as f64), (*name, fill as f64)];
    Ok(Some(sure(q, w, format!("Put {put} in your {}", called(&w.name)), how, &s, &takes[usize::from(orbs == 0)..], text)))
}

/// An item with everything done to it that is sure and cheap: a rune in every free socket, Artificer's Orbs for the sockets it can
/// still get, and the last few percent of quality.
#[derive(Clone, Debug)]
pub struct Finished {
    /// "a Greater Storm Rune", "an Artificer's Orb", "20% quality": what it takes, in words
    pub with: Vec<String>,
    /// the same by name, in the order to use them, with how many of each
    pub takes: Vec<(String, f64)>,
    /// the runes that are in it now and go
    pub lost: Vec<String>,
    pub stats: Stats,
}
/// `q.worn` is the item, as PoB text; `q.now` your character. None: there's nothing to do, or it doesn't help.
pub fn finish(q: &Ask, try_on: &mut Try) -> Result<Option<Finished>> {
    let Some(raw) = q.worn else { return Ok(None) };
    let Some(w) = Worn::read(q.gd, raw).filter(|w| w.rarity != "NORMAL" && socket_limit(w.base) > 0 && (is_armour(&w.base.ty) || is_caster(&w.base.ty) || w.base.ty == "Focus" || w.base.wp.is_some())) else { return Ok(None) };
    let Some(mut stats) = try_on(&[raw.to_string()])?.pop().flatten() else { return Ok(None) };
    let (mut text, mut with, mut takes) = (raw.to_string(), vec![], vec![]);
    // (more than a few are too many for an item you may soon replace)
    let uses = ((20.0 - w.quality) / if w.rarity == "MAGIC" { 2.0 } else { 1.0 }).ceil();
    if let Some((c, t)) = quality_currency(w.base).filter(|_| uses > 0.0 && uses <= 5.0).and_then(|c| Some((c, w.with(&["Quality:"], &["Quality: 20".into()])?))) {
        if let Some(s) = try_on(std::slice::from_ref(&t))?.pop().flatten().filter(|s| worth(s, &stats) > 0.002) {
            (stats, text) = (s, t);
            with.push("20% quality".to_string());
            takes.push((c.to_string(), uses));
        }
    }
    let limit = socket_limit(w.base).max(w.sockets);
    let runes = runes_for(q.gd, w.base, q.level, q.now);
    // one by one: with fire resistance full, the second rune is another one
    let mut fill = |mut into: Vec<String>, mut stats: Stats| -> Result<(Vec<String>, Stats)> {
        let Some(item) = Worn::read(q.gd, &text) else { return Ok((into, stats)) };
        while into.len() < limit {
            let sets: Vec<(&str, String)> = runes.iter().filter_map(|r| Some((r.0, item.with_runes(&[into.clone(), vec![r.0.to_string()]].concat())?))).collect();
            let res = try_on(&sets.iter().map(|s| s.1.clone()).collect::<Vec<_>>())?;
            let best = sets.into_iter().zip(res).filter_map(|(s, r)| Some((s.0, r?))).map(|(n, r)| (worth(&r, &stats), n, r)).max_by(|x, y| x.0.total_cmp(&y.0));
            // (into an item without its old runes the first new one may still give less than they did)
            let Some((_, name, s)) = best.filter(|b| b.0 > 0.002 || into.len() + 1 < limit && !w.runes.is_empty()) else { break };
            into.push(name.to_string());
            stats = s;
        }
        Ok((into, stats))
    };
    let had = w.runes.len();
    let (mut into, mut then) = fill(w.runes.clone(), stats.clone())?;
    let mut put = into.split_off(had.min(into.len()));
    let mut lost = false;
    if had > 0 && known(q.gd, &w.runes) {
        let (all, s) = fill(vec![], stats.clone())?;
        // the runes in it are lost, so that has to be clearly better
        if all.len() >= had && worth(&s, &then) >= 3.0 * BETTER {
            (put, then, lost) = (all, s, true);
        }
    }
    if !put.is_empty() {
        stats = then;
        let orbs = (put.len() + if lost { 0 } else { had }).saturating_sub(w.sockets);
        put.sort_unstable();
        let mut kinds: Vec<(String, usize)> = vec![];
        for n in put {
            match kinds.last_mut().filter(|k| k.0 == n) {
                Some(k) => k.1 += 1,
                None => kinds.push((n, 1)),
            }
        }
        takes.extend((orbs > 0).then(|| ("Artificer's Orb".to_string(), orbs as f64)));
        takes.extend(kinds.iter().map(|(n, k)| (n.clone(), *k as f64)));
        let mut words: Vec<String> = kinds.into_iter().map(|(n, k)| if k > 1 { format!("{} {n}s", number(k)) } else { article(&n) }).collect();
        if lost {
            *words.last_mut().unwrap() += if had > 1 { " in place of the runes in it" } else { " in place of the rune in it" };
        }
        if orbs > 0 {
            words.push(if orbs > 1 { format!("{} Artificer's Orbs", number(orbs)) } else { "an Artificer's Orb".into() });
        }
        with = [words, with].concat();
    }
    Ok((!with.is_empty()).then_some(Finished { with, takes, lost: if lost { w.runes.clone() } else { vec![] }, stats }))
}

/// One more stat on the item you wear: an essence (sure) or an orb (luck). Neither takes anything off it.
fn add_to_worn(q: &Ask, w: &Worn, try_on: &mut Try) -> Result<Vec<Found>> {
    let sure = essence_on(q, w, None, try_on)?.map(|x| x.0);
    Ok(sure.into_iter().chain(orb_on(q, w, try_on)?).collect())
}
/// It has stats, all of them known, and more can be added.
fn takes_more(w: &Worn) -> bool {
    w.ilvl > 0.0 && !w.affixes.is_empty() && matches!(w.rarity.as_str(), "MAGIC" | "RARE")
}
/// The essence that does most for a magic item, and the stat it gives. `budget`: only one that's worth its price at that.
fn essence_on(q: &Ask, w: &Worn, budget: Option<f64>, try_on: &mut Try) -> Result<Option<(Found, Aff)>> {
    if takes_more(w) && w.rarity == "MAGIC" {
        let taken: Vec<&str> = w.affixes.iter().map(|m| m.raw.g.as_str()).collect();
        let free = w.room(1);
        let es: Vec<(&Essence, Aff)> = usable(q, w.base, w.ilvl).into_iter().filter(|(_, a)| !taken.contains(&a.group.as_str())).collect();
        let texts: Vec<String> = es.iter().map(|(_, a)| w.plus(a)).collect();
        let res = try_on(&texts)?;
        let augment = [("Orb of Augmentation", 1.0)];
        let pays = |e: &Essence, s: &Option<Stats>| budget.map_or(true, |b| affordable(q.cost(&[&augment[usize::from(free == (0, 0))..], &[(e.name.as_str(), 1.0)]].concat()), q.value(s), b));
        let best = es.iter().zip(texts).zip(res).filter(|x| pays(x.0.0.0, &x.1)).max_by(|x, y| q.value(&x.1).total_cmp(&q.value(&y.1)));
        if let Some((((e, a), text), Some(s))) = best.filter(|b| q.value(&b.1) >= BETTER) {
            let (mut how, mut takes) = (vec![], vec![(e.name.as_str(), 1.0)]);
            if free != (0, 0) {
                takes.insert(0, ("Orb of Augmentation", 1.0));
                how.push("First use an Orb of Augmentation on it: it has room for one more stat.".to_string());
            }
            how.push(format!("Use {} on it. It becomes rare, keeps its stats, and always gets: {}.", article(&e.name), stat(a)));
            return Ok(Some((sure(q, w, format!("Use {} on your {}", article(&e.name), called(&w.name)), how, &s, &takes, text), a.clone())));
        }
    }
    Ok(None)
}
/// One more stat at random.
fn orb_on(q: &Ask, w: &Worn, try_on: &mut Try) -> Result<Option<Found>> {
    if w.rarity == "NORMAL" && w.ilvl > 0.0 && q.level >= 5.0 {
        return rare_from_white(q, w, try_on);
    }
    if !takes_more(w) {
        return Ok(None);
    }
    let magic = w.rarity == "MAGIC";
    let taken: Vec<&str> = w.affixes.iter().map(|m| m.raw.g.as_str()).chain(w.grown.as_ref().map(|g| g.group.as_str())).collect();
    let free = w.room(if magic { 1 } else { 3 });
    let (orb, free, what) = match (magic, free) {
        (true, (0, 0)) => ("Regal Orb", w.room(3), "It becomes rare, keeps its stats and gets one more at random."),
        (true, f) => ("Orb of Augmentation", f, "It keeps its stat and gets a second one at random."),
        (false, (0, 0)) => return Ok(None),
        (false, f) => ("Exalted Orb", f, "It keeps its stats and gets one more at random."),
    };
    let all: Vec<Aff> = pool(q.gd, w.base, w.ilvl).into_iter().filter(|a| (if a.prefix { free.0 } else { free.1 }) > 0 && !taken.contains(&a.group.as_str())).collect();
    // with a stat for a higher level than yours you couldn't wear it any more
    if all.is_empty() || all.iter().any(|a| asks(a.lvl) > q.level) {
        return Ok(None);
    }
    if let Some((chance, gain)) = one_more(q, &all, try_on, &|a| w.plus(a))?.filter(|x| x.0 >= LEAST) {
        let how = vec![format!("{what} At worst that's a stat that does nothing for you.")];
        return Ok(Some(Found { way: Way { kind: WayKind::CraftWorn, title: format!("Use {} on your {}", article(orb), called(&w.name)), how, chance: Some(chance), estimate: true, gain: Some(gain), price: q.cost(&[(orb, 1.0)]), takes: uses(&[(orb, 1.0)]), on: w.name.clone() }, item: None, typical: None }));
    }
    Ok(None)
}

/// Everything worth doing to an item you wear.
#[derive(Clone, Debug)]
pub struct Improved {
    /// in order, each with what it gives on top of the ones before it
    pub sure: Vec<Way>,
    /// what may help after that
    pub luck: Option<Way>,
    /// would help, but costs more than it's worth
    pub dear: Vec<Way>,
    /// the item with the sure ones done, and you with it on
    pub item: String,
    pub stats: Stats,
}
/// Is it worth its price? A few percent may cost all you want to spend, one percent a quarter of it.
fn affordable(price: Option<f64>, value: f64, budget: f64) -> bool {
    price.map_or(true, |p| p <= budget.max(1.0) * (value / 0.04).min(1.0))
}
fn fair(w: &Way, budget: f64) -> bool {
    affordable(w.price, w.gain.as_ref().map_or(0.0, |g| g.value), budget)
}
/// What a step of `improve` was.
enum Did {
    Quality,
    Runes,
    /// the stat it gives, and the side of the random one that came before it
    Essence(Aff, Option<bool>),
    Tier,
}
/// `ask.worn` is the item, `ask.now` you. None: it can't be changed, or isn't recognised.
pub fn improve(ask: &Ask, try_on: &mut Try) -> Result<Option<Improved>> {
    let Some(raw) = ask.worn.filter(|r| Worn::read(ask.gd, r).is_some()) else { return Ok(None) };
    let budget = ask.market.budget;
    let mut out = Improved { sure: vec![], luck: None, dear: vec![], item: raw.to_string(), stats: ask.now.clone() };
    let mut grown: Option<(Aff, Option<bool>)> = None;
    // (once each: new runes would go in place of the ones just bought, and the bench step isn't seen in the item's text)
    let (mut runes_in, mut tier_up) = (false, false);
    // (each kind comes up once, so this is more than enough)
    for _ in 0..6 {
        let (text, had) = (out.item.clone(), grown.clone());
        let now = out.stats.clone();
        let q = Ask { gd: ask.gd, essences: ask.essences, worn: Some(&text), base: ask.base, level: ask.level, ssf: ask.ssf, market: ask.market, now: &now, with_target: &now, cant_buy: true };
        let Some(mut w) = Worn::read(q.gd, &text) else { break };
        if let Some((stat, filled)) = had {
            w.rarity = "RARE".into();
            (w.grown, w.filled) = (Some(stat), filled);
        }
        // quality takes fewer on a magic item than on a rare one, so an essence comes after it
        let mut found: Vec<(Found, Did)> = more_quality(&q, &w, try_on)?.into_iter().map(|f| (f, Did::Quality)).collect();
        if !runes_in {
            let best = new_runes(&q, &w, true, None, try_on)?;
            // the best ones are too dear: lesser ones may do
            let lesser = if best.as_ref().map_or(false, |f| !fair(&f.way, budget)) { new_runes(&q, &w, true, Some(budget), try_on)? } else { None };
            found.extend(best.into_iter().chain(lesser).map(|f| (f, Did::Runes)));
        }
        if !found.iter().any(|f| fair(&f.0.way, budget)) {
            let (p, s) = w.room(1);
            let filled = (p + s > 0).then_some(p > 0);
            let best = essence_on(&q, &w, None, try_on)?;
            let other = if best.as_ref().map_or(false, |f| !fair(&f.0.way, budget)) { essence_on(&q, &w, Some(budget), try_on)? } else { None };
            found.extend(best.into_iter().chain(other).map(|(f, a)| (f, Did::Essence(a, filled))));
            if !tier_up {
                found.extend(one_tier_up(&q, &w, try_on)?.map(|f| (f, Did::Tier)));
            }
        }
        let (good, dear): (Vec<_>, Vec<_>) = found.into_iter().partition(|f| fair(&f.0.way, budget));
        // (what's too dear now may not be later, and the other way round: the last word counts)
        out.dear = dear.into_iter().map(|f| f.0.way).filter(|w| w.gain.as_ref().map_or(false, |g| g.value >= 2.0 * BETTER)).collect();
        let Some((best, did)) = good.into_iter().max_by(|x, y| score(&x.0.way, budget).total_cmp(&score(&y.0.way, budget))) else {
            out.luck = orb_on(&q, &w, try_on)?.map(|f| f.way).filter(|x| x.price.map_or(true, |p| p <= budget.max(1.0)));
            let (p, s) = w.room(3);
            if let Some(l) = out.luck.as_mut().filter(|_| w.rarity == "RARE" && p + s > 1) {
                l.how.push(format!("It has room for {} more, one orb each.", number(p + s)));
            }
            break;
        };
        let Some(item) = best.item else { break };
        let Some(stats) = try_on(std::slice::from_ref(&item))?.pop().flatten() else { break };
        (out.item, out.stats) = (item, stats);
        match did {
            Did::Quality => {}
            Did::Runes => runes_in = true,
            Did::Essence(stat, filled) => grown = Some((stat, filled)),
            Did::Tier => tier_up = true,
        }
        out.sure.push(best.way);
    }
    Ok(Some(out))
}
/// The item you wear has no stats yet: there's nothing on it to lose.
fn rare_from_white(q: &Ask, w: &Worn, try_on: &mut Try) -> Result<Option<Found>> {
    let all = pool(q.gd, w.base, w.ilvl);
    if all.iter().any(|a| asks(a.lvl) > q.level) {
        return Ok(None);
    }
    let texts: Vec<String> = results(&all, 4, 3, TRIES).iter().map(|s| s.iter().fold(w.raw.trim_end().to_string(), |t, i| with_lines(&t, &all[*i].lines))).collect();
    let res = try_on(&texts)?;
    let good = odds(&res.iter().map(|s| q.value(s)).collect::<Vec<_>>(), &vec![1.0; res.len()]).filter(|o| o.0 >= LEAST);
    Ok(good.map(|(chance, i)| {
        let how = vec!["It becomes rare with four random stats. It has none now, so there's nothing to lose.".into()];
        Found { way: Way { kind: WayKind::CraftWorn, title: format!("Use an Orb of Alchemy on your {}", called(&w.name)), how, chance: Some(chance), estimate: true, gain: res[i].as_ref().map(|s| delta(s, q.now)), price: q.cost(&[("Orb of Alchemy", 1.0)]), takes: uses(&[("Orb of Alchemy", 1.0)]), on: w.name.clone() }, item: None, typical: None }
    }))
}
fn with_lines(raw: &str, lines: &[String]) -> String {
    lines.iter().fold(raw.to_string(), |t, l| format!("{t}\n{{range:0.5}}{l}"))
}
/// Acts 1 and 2 only: the Reforging Bench raises a stat of your choice by one tier.
fn one_tier_up(q: &Ask, w: &Worn, try_on: &mut Try) -> Result<Option<Found>> {
    // (not on items above item level 35)
    if q.level > 32.0 || w.ilvl <= 0.0 || w.ilvl > 35.0 || w.affixes.is_empty() {
        return Ok(None);
    }
    let tool = match w.base.ty.as_str() {
        "Ring" | "Amulet" => "Sanguar Oil",
        "Belt" | "Focus" => "Sanguar Thread",
        t if is_armour(t) => "Sanguar Thread",
        _ => "Sanguar Resin",
    };
    let all = pool(q.gd, w.base, w.ilvl);
    let mut ups: Vec<(&Aff, String)> = vec![];
    for m in &w.affixes {
        let Some(next) = all.iter().find(|a| a.group == m.raw.g && a.lvl > m.raw.l && asks(a.lvl) <= q.level) else { continue };
        let more: Option<Vec<String>> = next.lines.iter().map(|l| { let key = templ(l).key; raised(&w.lines.iter().find(|x| x.0 == key)?.1, l) }).collect();
        if let Some(more) = more {
            ups.push((next, format!("{}\n{}", w.raw.trim_end(), more.join("\n"))));
        }
    }
    let res = try_on(&ups.iter().map(|u| u.1.clone()).collect::<Vec<_>>())?;
    let Some(((next, text), Some(s))) = ups.into_iter().zip(res).max_by(|x, y| q.value(&x.1).total_cmp(&q.value(&y.1))).filter(|b| q.value(&b.1) >= BETTER) else { return Ok(None) };
    let how = vec![format!("Use {} on it and pick the stat that becomes: {}.", article(tool), stat(next)), "Then upgrade it at the Reforging Bench. Sanguar only drops in acts 1 and 2.".into()];
    Ok(Some(sure(q, w, format!("Raise a stat on your {} with {}", called(&w.name), article(tool)), how, &s, &[(tool, 1.0)], text)))
}
/// The line that makes up the difference between a stat's value now and the middle of a higher tier.
fn raised(now: &str, tier: &str) -> Option<String> {
    static NUMBER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\((\d+(?:\.\d+)?)-(\d+(?:\.\d+)?)\)|(\d+(?:\.\d+)?)").unwrap());
    let value = |c: &regex::Captures| -> f64 {
        let n = |i| c.get(i).and_then(|m| m.as_str().parse::<f64>().ok());
        n(3).unwrap_or_else(|| (n(1).unwrap_or(0.0) + n(2).unwrap_or(0.0)) / 2.0)
    };
    let have: Vec<f64> = NUMBER.captures_iter(now).map(|c| value(&c)).collect();
    let (mut i, mut ok) = (0, true);
    let line = NUMBER
        .replace_all(tier, |c: &regex::Captures| {
            let d = value(c) - have.get(i).copied().unwrap_or(f64::MAX);
            i += 1;
            ok &= d >= 0.0;
            format!("{}", (d * 100.0).round() / 100.0)
        })
        .into_owned();
    (ok && i == have.len()).then_some(line)
}
/// One random stat: every kind that can come up is tried in its best tier, the lower ones count in proportion.
/// Returns how often it's better than now, and what a typical good one gives.
fn one_more(q: &Ask, all: &[Aff], try_on: &mut Try, text: &dyn Fn(&Aff) -> String) -> Result<Option<(f64, Delta)>> {
    // (`all` lists the tiers of a group from low to high)
    let mut top: Vec<usize> = vec![];
    for (i, a) in all.iter().enumerate() {
        match top.iter_mut().find(|t| all[**t].group == a.group) {
            Some(t) => *t = i,
            None => top.push(i),
        }
    }
    let res = try_on(&top.iter().map(|i| text(&all[*i])).collect::<Vec<_>>())?;
    let of: HashMap<&str, (f64, f64)> = top.iter().zip(&res).map(|(i, s)| (all[*i].group.as_str(), (s.as_ref().map_or(0.0, |s| worth(s, q.now)), all[*i].mid))).collect();
    let value = |a: &Aff| {
        let (v, mid) = of[a.group.as_str()];
        if mid.abs() > 1e-9 { v * (a.mid / mid).clamp(0.0, 1.0) } else { v }
    };
    let Some((chance, typical)) = odds(&all.iter().map(value).collect::<Vec<_>>(), &all.iter().map(|a| a.weight).collect::<Vec<_>>()) else { return Ok(None) };
    let s = try_on(&[text(&all[typical])])?.pop().flatten();
    Ok(s.map(|s| (chance, delta(&s, q.now))))
}
/// The share of the weight that is better than now, and the one in the middle of that share.
fn odds(values: &[f64], weights: &[f64]) -> Option<(f64, usize)> {
    let mut good: Vec<usize> = (0..values.len()).filter(|i| values[*i] >= BETTER).collect();
    good.sort_by(|a, b| values[*a].total_cmp(&values[*b]));
    let sum: f64 = good.iter().map(|i| weights[*i]).sum();
    let mut left = sum / 2.0;
    let middle = good.iter().copied().find(|i| { left -= weights[*i]; left <= 1e-9 })?;
    Some((sum / weights.iter().sum::<f64>(), middle))
}
fn stat(a: &Aff) -> String {
    a.lines.iter().map(|l| tidy(l)).collect::<Vec<_>>().join(" and ")
}

/// A new item from a white base: four random stats at once, or two and the one of an essence.
fn make_new(q: &Ask, try_on: &mut Try) -> Result<Vec<Found>> {
    let (b, ilvl) = (q.base, q.level.max(1.0));
    let all = pool(q.gd, b, ilvl);
    // boots and gloves are "them"
    let many = b.n.ends_with('s');
    let (one, it, becomes) = if many { (format!("white {}", b.n), "them", "They become rare") } else { (format!("a white {}", b.n), "it", "It becomes rare") };
    let get = format!("Get {one}, item level {ilvl:.0} or a little more. White means no stats yet.");
    let again = if many { "Not good enough? Try again with another pair." } else { "Not good enough? Try again with another one." }.to_string();
    let two_orbs = format!("Use an Orb of Transmutation on {it}, then an Orb of Augmentation. That gives {it} two random stats.");
    let mut out = vec![];
    let mut judge = |sets: Vec<Vec<&Aff>>, title: String, how: Vec<String>, orbs: &[(&str, f64)], try_on: &mut Try| -> Result<()> {
        let texts: Vec<String> = sets.iter().map(|s| new_text(b, ilvl, s)).collect();
        let res = try_on(&texts)?;
        let v: Vec<f64> = res.iter().map(|s| q.value(s)).collect();
        if let Some((chance, i)) = odds(&v, &vec![1.0; v.len()]).filter(|o| o.0 >= LEAST) {
            out.push(Found { way: Way { kind: WayKind::CraftNew, title, how, chance: Some(chance), estimate: true, gain: res[i].as_ref().map(|s| delta(s, q.now)), price: q.cost(orbs), takes: uses(orbs), on: b.n.clone() }, item: None, typical: Some(texts[i].clone()) });
        }
        Ok(())
    };
    // (Orbs of Alchemy drop from level 5)
    if q.level >= 5.0 {
        let sets = results(&all, 4, 3, TRIES).iter().map(|s| s.iter().map(|i| &all[*i]).collect()).collect();
        judge(sets, "Craft with an Orb of Alchemy".into(), vec![get.clone(), format!("Use an Orb of Alchemy on {it}. {becomes} with four random stats."), again.clone()], &[("Orb of Alchemy", 1.0)], try_on)?;
    }
    let two = results(&all, 2, 1, TRIES);
    let es = usable(q, b, ilvl);
    let mut tries = try_on(&es.iter().map(|(_, a)| new_text(b, ilvl, &[a])).chain([new_text(b, ilvl, &[])]).collect::<Vec<_>>())?;
    let bare = tries.pop().flatten();
    let helps = |s: &Option<Stats>| s.as_ref().map_or(false, |s| bare.as_ref().map_or(true, |b| worth(s, b) >= BETTER));
    let best = es.iter().zip(&tries).filter(|x| helps(x.1)).max_by(|x, y| q.value(x.1).total_cmp(&q.value(y.1)));
    if let Some(((e, a), _)) = best {
        // (the essence can't add what is on the item already)
        let with = |s: &Vec<usize>| s.iter().map(|i| &all[*i]).chain((!s.iter().any(|i| all[*i].group == a.group)).then_some(a)).collect();
        let how = vec![get, two_orbs, format!("Use {} on {it}. {becomes}, {} both, and always {}: {}.", article(&e.name), if many { "keep" } else { "keeps" }, if many { "get" } else { "gets" }, stat(a)), again];
        judge(two.iter().map(with).collect(), format!("Craft with {}", article(&e.name)), how, &[("Orb of Transmutation", 1.0), ("Orb of Augmentation", 1.0), (&e.name, 1.0)], try_on)?;
    } else if q.level < 12.0 {
        judge(two.iter().map(|s| s.iter().map(|i| &all[*i]).collect()).collect(), "Craft with two cheap orbs".into(), vec![get, two_orbs, again], &[("Orb of Transmutation", 1.0), ("Orb of Augmentation", 1.0)], try_on)?;
    }
    Ok(out)
}

// ───────── words, and what the trade site said ─────────
/// "The Smiling Knight" → "your Smiling Knight".
fn called(name: &str) -> &str {
    name.strip_prefix("The ").unwrap_or(name)
}

fn number(n: usize) -> String {
    ["no", "one", "two", "three", "four"].get(n).map(|s| s.to_string()).unwrap_or_else(|| n.to_string())
}
/// "roughly 1 in 4 times"
pub fn chance_words(p: f64) -> String {
    match p {
        p if p >= 0.88 => "almost always".into(),
        p if p >= 0.71 => "roughly 3 in 4 times".into(),
        p if p >= 0.58 => "roughly 2 in 3 times".into(),
        p if p >= 0.42 => "roughly every second time".into(),
        p if p >= 0.095 => format!("roughly 1 in {:.0} times", 1.0 / p),
        _ => "less than 1 in 10 times".into(),
    }
}
/// How likely a way is, and what it costs: "Better than yours roughly 1 in 4 times. About 2 exalted a try." `worn`: there's
/// something in the slot now.
pub fn odds_and_price(w: &Way, worn: bool) -> String {
    let mut l = vec![];
    match w.chance {
        Some(p) => l.push(format!("{} {}.", if !worn { "Helps you" } else if w.kind == WayKind::CraftWorn { "Makes it better" } else { "Better than yours" }, chance_words(p))),
        None if w.kind != WayKind::Buy => l.push("A sure gain.".into()),
        None => {}
    }
    if let Some(p) = w.price {
        l.push(format!("Costs {}{}.", crate::prices::about(p), if w.kind == WayKind::CraftNew { " a try, plus the item" } else { "" }));
    }
    l.join(" ")
}
/// For the coach: one line per way.
pub fn ways_text(s: &Step) -> Vec<String> {
    let gain = |w: &Way| w.gain.as_ref().map(|g| format!("{} {}.", match w.kind { WayKind::Buy if w.estimate => "These stats would give", _ if w.chance.is_some() => "A typical good result gives", _ => "Gives" }, crate::assess::summary(g))).unwrap_or_default();
    s.ways.iter().enumerate().map(|(i, w)| format!("   Way {}: {}. {} {}{} {}", i + 1, w.title, odds_and_price(w, has_item(s)), gain(w), if w.estimate { " (An estimate.)" } else { "" }, w.how.join(" "))).collect()
}
/// A step about crafting on the item you wear (not about finding another).
pub fn on_worn(s: &Step) -> bool {
    s.id.starts_with("craft-")
}
/// A step that asks for a rare which isn't there yet: its own gain is that of an ideal one.
pub fn looks_for_rare(s: &Step) -> bool {
    s.kind == StepKind::Gear && !on_worn(s) && (s.title.starts_with("Find") || only_craft(s))
}
/// One you said you can't get: what's left is to make it.
pub fn only_craft(s: &Step) -> bool {
    s.id.starts_with("make-")
}
/// The slot of a gear step isn't empty.
pub fn has_item(s: &Step) -> bool {
    !(s.title.starts_with("Find") || s.title.starts_with("Craft")) || s.title.contains("better")
}
/// Making a new one comes before looking for one.
pub fn craft_first(ways: &[Way]) -> bool {
    ways.first().map_or(false, |w| w.kind == WayKind::CraftNew)
}

/// What the trade search found, put into the plan: the buy way gets its price, what that item gives you, and its place.
pub fn with_offer(p: &mut BrainPlan, f: &crate::shop::SlotFind) {
    let Some(s) = p.steps.iter_mut().find(|s| s.kind == StepKind::Gear && s.slot.as_deref() == Some(f.slot.as_str()) && s.ways.iter().any(|w| w.kind == WayKind::Buy)) else { return };
    let Some(w) = s.ways.iter_mut().find(|w| w.kind == WayKind::Buy) else { return };
    match f.buys.first() {
        Some(b) => {
            w.how = vec![format!("{} is for sale for {}. On your character as it is now: {}.", b.name, b.price_words(), b.impact)];
            (w.price, w.gain, w.estimate) = (Some(b.price), Some(b.delta.clone()), false);
        }
        None => {
            w.how = vec![format!("Nothing better was for sale for up to {:.0} exalted.", f.budget)];
            (w.price, w.gain) = (None, None);
        }
    }
    s.ways.sort_by(|x, y| score(y, f.budget).total_cmp(&score(x, f.budget)));
    s.title = titled(&s.title, &s.ways);
}
/// "Find a better ring", or "Find or craft a better ring" when making it yourself is the best way.
pub fn titled(title: &str, ways: &[Way]) -> String {
    let plain = title.replacen("Find or craft ", "Find ", 1);
    if craft_first(ways) { plain.replacen("Find ", "Find or craft ", 1) } else { plain }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::RawGameData;
    use serde_json::json;

    fn game() -> GameData {
        let m = |id: &str, t: &str, g: &str, l: i64, x: &str, w: &str, tg: &str| json!({ "id": id, "t": t, "g": g, "l": l, "x": [x], "w": [[w, 1], ["default", 0]], "tg": [tg] });
        let raw: RawGameData = serde_json::from_value(json!({
            "mods": [
                m("Life1", "P", "Life", 1, "+(10-19) to maximum Life", "ring", "life"),
                m("Life2", "P", "Life", 16, "+(30-39) to maximum Life", "ring", "life"),
                m("Life3", "P", "Life", 60, "+(100-119) to maximum Life", "ring", "life"),
                m("Cold1", "P", "Cold", 1, "Adds (1-2) to (3-5) Cold damage to Attacks", "ring", "damage"),
                m("Cold2", "P", "Cold", 20, "Adds (3-4) to (7-9) Cold damage to Attacks", "ring", "damage"),
                m("Fire1", "S", "FireRes", 1, "+(6-10)% to Fire Resistance", "ring", "resistance"),
                m("Str1", "S", "Str", 1, "+(5-8) to Strength", "ring", "attribute"),
                m("Tree1", "S", "Tree", 1, "Minions deal (1-2)% increased Damage", "genesis_tree_minion", "minion"),
                m("Boots1", "P", "Speed", 1, "10% increased Movement Speed", "boots", "speed"),
                m("Es1", "P", "Defences", 2, "(15-26)% increased Energy Shield", "int_armour", "defences"),
                m("Es2", "P", "Defences", 16, "(27-42)% increased Energy Shield", "int_armour", "defences"),
                m("Es3", "P", "Defences", 33, "(43-55)% increased Energy Shield", "int_armour", "defences"),
            ],
            "bases": [
                { "n": "Iron Ring", "ty": "Ring", "tags": ["ring", "default", "genesis_tree_minion"], "req": { "l": 1 } },
                { "n": "Torn Gloves", "ty": "Gloves", "st": "Energy Shield", "tags": ["gloves", "int_armour", "default"], "ar": { "es": 9 }, "req": { "l": 1 } },
                { "n": "Tense Crossbow", "ty": "Crossbow", "tags": ["crossbow", "twohand", "weapon"], "wp": { "mn": 5, "mx": 10, "aps": 1.6 }, "req": { "l": 1 } },
            ],
            "runes": [
                { "n": "Lesser Storm Rune", "slot": "weapon", "ty": "Rune", "x": ["Adds 1 to 10 Lightning Damage"], "l": 1 },
                { "n": "Storm Rune", "slot": "weapon", "ty": "Rune", "x": ["Adds 1 to 20 Lightning Damage"], "l": 15 },
                { "n": "Greater Storm Rune", "slot": "weapon", "ty": "Rune", "x": ["Adds 1 to 30 Lightning Damage"], "l": 30 },
                { "n": "Old Rune", "slot": "weapon", "ty": "SoulCore", "x": ["Adds 1 to 2 Lightning Damage"], "l": 1 },
                { "n": "Masterwork Rune", "slot": "weapon", "ty": "Rune", "x": ["Upgrades a socketed Rune"], "l": 1 },
                { "n": "Storm Rune", "slot": "armour", "ty": "Rune", "x": ["+14% to Lightning Resistance"], "l": 15 },
            ]
        }))
        .unwrap();
        GameData::new(raw)
    }
    fn base<'a>(gd: &'a GameData, n: &str) -> &'a Base {
        gd.bases.iter().find(|b| b.n == n).unwrap()
    }
    const RING: &str = "Rarity: RARE\nGolem Grasp\nIron Ring\nCrafted: true\nPrefix: {range:0}Life1\nPrefix: None\nPrefix: None\nSuffix: {range:1}Fire1\nSuffix: None\nSuffix: None\nItem Level: 25\nLevelReq: 12\nImplicits: 0\n{prefix}{range:0}+(10-19) to maximum Life\n{suffix}{range:1}+(6-10)% to Fire Resistance";

    #[test]
    fn only_what_can_roll_is_counted() {
        let gd = game();
        let ids = |l: f64| pool(&gd, base(&gd, "Iron Ring"), l).iter().map(|a| (a.group.clone(), a.lvl)).collect::<Vec<_>>();
        // nothing of the Genesis Tree, nothing for boots, nothing above the item level
        assert_eq!(ids(20.0), [("Cold".into(), 1.0), ("Cold".into(), 20.0), ("FireRes".into(), 1.0), ("Life".into(), 1.0), ("Life".into(), 16.0), ("Str".into(), 1.0)]);
        assert_eq!(ids(1.0).len(), 4);
        // high tiers of damage are rarer, those of life are not
        let w: Vec<f64> = pool(&gd, base(&gd, "Iron Ring"), 20.0).iter().map(|a| a.weight).collect();
        assert_eq!(w, [1.0, 0.7, 1.0, 1.0, 1.0, 1.0]);
    }
    #[test]
    fn made_up_items_follow_the_rules() {
        let gd = game();
        let p = pool(&gd, base(&gd, "Iron Ring"), 70.0);
        for (k, side) in [(4, 3), (2, 1), (6, 3)] {
            for r in results(&p, k, side, 200) {
                let mut g: Vec<&str> = r.iter().map(|i| p[*i].group.as_str()).collect();
                let n = g.len();
                g.sort();
                g.dedup();
                assert_eq!(g.len(), n, "one stat of a group");
                assert!(r.iter().filter(|i| p[**i].prefix).count() <= side && r.iter().filter(|i| !p[**i].prefix).count() <= side);
                assert_eq!(n, k.min(4)); // (the ring has four groups)
            }
        }
        assert_eq!(results(&p, 4, 3, 30), results(&p, 4, 3, 30));
        // a single stat comes up as often as its share of the weight
        let life = results(&p, 1, 1, 400).iter().filter(|r| p[r[0]].group == "Life").count() as f64 / 400.0;
        assert!((life - 3.0 / 6.7).abs() < 0.02, "{life}");
        assert!((0..50).all(|i| !p[land(&p, (0, 1), &["Str"], i as f64 / 50.0).unwrap()].prefix));
        assert_eq!(land(&p, (0, 1), &["Str", "FireRes"], 0.3), None);
    }
    #[test]
    fn reads_the_worn_item() {
        let gd = game();
        let w = Worn::read(&gd, RING).unwrap();
        assert_eq!((w.name.as_str(), w.ilvl, w.affixes.len(), w.room(3)), ("Golem Grasp", 25.0, 2, (2, 2)));
        // an essence's suffix, and the random prefix before it
        let mut grown = Worn::read(&gd, RING).unwrap();
        (grown.grown, grown.filled) = (Some(Aff { prefix: false, ..Default::default() }), Some(true));
        assert_eq!(grown.room(3), (1, 1));
        assert!(w.plus(&Aff { lines: vec!["+(5-8) to Strength".into()], ..Default::default() }).ends_with("Resistance\n{range:0.5}+(5-8) to Strength"));
        assert!(Worn::read(&gd, &format!("{RING}\nCorrupted")).is_none());
        // a stat the data doesn't know: it isn't clear what fits
        assert!(Worn::read(&gd, &RING.replace("Fire1", "Other9")).unwrap().affixes.is_empty());
    }
    #[test]
    fn runes_and_quality_go_in_the_header() {
        let gd = game();
        let raw = "Rarity: UNIQUE\nDouble Vision\nTense Crossbow\nItem Level: 22\nQuality: 0\nSockets: S S\nRune: Greater Iron Rune\nRune: None\nLevelReq: 30\nImplicits: 1\n{enchant}{rune}18% increased Physical Damage\nAdds 18 to 29 Physical Damage";
        let w = Worn::read(&gd, raw).unwrap();
        assert_eq!((w.sockets, w.runes.clone(), socket_limit(w.base)), (2, vec!["Greater Iron Rune".to_string()], 2));
        let t = w.with_runes(&["A".into(), "B".into()]).unwrap();
        assert_eq!(t.lines().filter(|l| l.starts_with("Rune:") || l.starts_with("Sockets:")).collect::<Vec<_>>(), ["Sockets: S S", "Rune: A", "Rune: B"]);
        assert!(t.contains("{enchant}{rune}18%"), "Path of Building makes those lines again itself");
        assert!(w.with(&["Quality:"], &["Quality: 20".into()]).unwrap().contains("Item Level: 22\nQuality: 20\nSockets"));
        // the best tier for the level, and only the plain ones
        assert_eq!(runes_for(&gd, w.base, 20.0, &Stats::default()), [("Storm Rune", "Adds 1 to 20 Lightning Damage".to_string())]);
        assert_eq!(runes_for(&gd, base(&gd, "Torn Gloves"), 40.0, &Stats::default()), [("Storm Rune", "+14% to Lightning Resistance".to_string())]);
        assert_eq!((socket_limit(base(&gd, "Iron Ring")), quality_currency(base(&gd, "Iron Ring"))), (0, None));
    }
    #[test]
    fn essences_give_what_the_base_can_have() {
        let gd = game();
        let e = |t: &str, x: &str| Essence { name: "Lesser Essence of Enhancement".into(), mods: [("Gloves".to_string(), EssenceMod { t: t.into(), g: "X".into(), l: 1.0, x: vec![x.into()] })].into(), ..Default::default() };
        let a = essence_gives(&gd, &e("", "(27-42)% increased Armour, Evasion and Energy Shield"), base(&gd, "Torn Gloves")).unwrap();
        assert_eq!((a.lines, a.group.as_str(), a.lvl, a.prefix), (vec!["(27-42)% increased Energy Shield".to_string()], "Defences", 16.0, true));
        // "one of three" isn't something to promise
        assert!(essence_gives(&gd, &e("", "+(9-12) to Strength, Dexterity or Intelligence"), base(&gd, "Torn Gloves")).is_none());
        assert!(essence_gives(&gd, &e("P", "+5 to maximum Life"), base(&gd, "Iron Ring")).is_none());
        assert_eq!((asks(46.0), asks(54.0)), (36.0, 43.0));
    }
    #[test]
    fn a_higher_tier_is_the_difference() {
        assert_eq!(raised("+14 to maximum Life", "+(30-39) to maximum Life").as_deref(), Some("+20.5 to maximum Life"));
        assert_eq!(raised("Adds 1 to 4 Cold damage to Attacks", "Adds (3-4) to (7-9) Cold damage to Attacks").as_deref(), Some("Adds 2.5 to 4 Cold damage to Attacks"));
        assert_eq!(raised("+40 to maximum Life", "+(30-39) to maximum Life"), None);
    }
    #[test]
    fn odds_are_shares_of_the_weight() {
        let (p, i) = odds(&[0.0, 0.2, 0.05, -0.1, 0.3], &[1.0, 1.0, 2.0, 1.0, 1.0]).unwrap();
        assert!((p - 4.0 / 6.0).abs() < 1e-9);
        assert_eq!(i, 2);
        assert!(odds(&[0.0, 0.009], &[1.0, 1.0]).is_none());
        assert_eq!(
            [0.95, 0.75, 0.66, 0.5, 0.34, 0.25, 0.1, 0.05].map(chance_words),
            ["almost always", "roughly 3 in 4 times", "roughly 2 in 3 times", "roughly every second time", "roughly 1 in 3 times", "roughly 1 in 4 times", "roughly 1 in 10 times", "less than 1 in 10 times"]
        );
    }

    fn stats(life: f64) -> Stats {
        Stats([("Life", life), ("TotalEHP", life * 10.0), ("CombinedDPS", 100.0)].iter().map(|(k, v)| (k.to_string(), *v)).collect())
    }
    /// A character that only cares for life.
    fn by_life(texts: &[String]) -> Result<Vec<Option<Stats>>> {
        let life = |t: &String| t.lines().filter(|l| l.contains("maximum Life")).map(|l| if l.contains("{prefix}") { 10.0 } else { templ(l.rsplit('}').next().unwrap()).value }).sum::<f64>();
        Ok(texts.iter().map(|t| Some(stats(100.0 + life(t)))).collect())
    }
    #[test]
    fn an_item_is_finished() {
        let gd = game();
        let market = Market::default();
        // a character with 60% lightning resistance that wants 75%, and damage
        let now = Stats::default();
        let count = |raw: &str| -> f64 { raw.lines().filter(|l| *l == "Rune: Storm Rune").count() as f64 + 0.2 * raw.lines().filter(|l| *l == "Rune: Old Rune").count() as f64 };
        let mut tries = |t: &[String]| -> Result<Vec<Option<Stats>>> { Ok(t.iter().map(|t| Some(Stats([("CombinedDPS".to_string(), 100.0 * (1.0 + 0.1 * count(t))), ("TotalEHP".to_string(), 100.0)].into_iter().collect()))).collect()) };
        let bow = |sockets: &str| format!("Rarity: RARE\nDoom Core\nTense Crossbow\nItem Level: 22\nQuality: 20\n{sockets}LevelReq: 30\nImplicits: 0\nAdds 18 to 29 Physical Damage");
        let mut with = |raw: String| {
            let q = Ask { gd: &gd, essences: &[], worn: Some(&raw), base: &gd.bases[0], level: 20.0, ssf: true, market: &market, now: &now, with_target: &now, cant_buy: true };
            finish(&q, &mut tries).unwrap().map(|f| {
                // the socket comes before the rune that goes in it
                assert!(f.takes.iter().skip(1).all(|t| t.0 != "Artificer's Orb") && !f.takes.is_empty(), "{:?}", f.takes);
                f.with.join(", ")
            })
        };
        assert_eq!(with(bow("")).as_deref(), Some("two Storm Runes, two Artificer's Orbs"));
        assert_eq!(with(bow("Sockets: S S\nRune: Storm Rune\nRune: None\n")).as_deref(), Some("a Storm Rune"));
        assert_eq!(with(bow("Sockets: S S\nRune: Storm Rune\nRune: Storm Rune\n")), None);
        assert_eq!(with(bow("Sockets: S S\nRune: Old Rune\nRune: Old Rune\n")).as_deref(), Some("two Storm Runes in place of the runes in it"));
        assert_eq!(with(bow("Sockets: S S\n") + "\nCorrupted"), None);
        // something is in it, by its stats, and nobody knows what: not an empty socket
        assert_eq!(with(bow("Sockets: S S\nRune: None\nRune: None\n") + "\n{enchant}{rune}Something new"), None);
        assert_eq!(with(bow("Sockets: S S\nRune: Rune of Tomorrow\nRune: Rune of Tomorrow\n")), None);
        let l = |v: &[&str]| replaces(&v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(l(&["Iron Rune", "Iron Rune"]).as_deref(), Some("Replaces 2 × Iron Rune, already in it."));
        assert_eq!(l(&["Storm Rune", "Iron Rune"]).as_deref(), Some("Replaces Iron Rune and Storm Rune, already in it."));
        assert_eq!(l(&[]), None);
    }
    #[test]
    fn ways_are_honest() {
        let gd = game();
        let (now, better) = (stats(110.0), stats(135.0));
        let market = Market { budget: 10.0, prices: Some(Arc::new(Prices { ex: [("orb of alchemy".to_string(), 1.5)].into(), ..Default::default() })) };
        let ask = |worn: Option<&'static str>, level: f64, ssf: bool, cant_buy: bool| Ask { gd: &gd, essences: &[], worn, base: base(&gd, "Iron Ring"), level, ssf, market: &market, now: &now, with_target: &better, cant_buy };
        let f = find(&ask(Some(RING), 25.0, false, false), &mut |t| by_life(t)).unwrap();
        let alch = &f.iter().find(|x| x.way.title.contains("Alchemy")).unwrap().way;
        // with four stats of four kinds, life is on every ring. How much of it isn't
        assert!(alch.estimate && alch.chance.unwrap() > 0.5 && alch.price == Some(1.5), "{alch:?}");
        // only a sure result comes with a finished item to count on
        assert!(f.iter().all(|x| x.item.is_some() == (x.way.chance.is_none() && x.way.kind != WayKind::Buy)));
        // an Exalted Orb could only add cold damage or strength, and that does nothing here
        assert!(!f.iter().any(|x| x.way.title.contains("Exalted")));
        // life goes up a tier for sure in the first acts
        let up = f.iter().find(|x| x.way.title.contains("Sanguar Oil")).unwrap();
        assert!(up.way.chance.is_none() && up.way.how[0].contains("+30–39 to maximum Life"), "{:?}", up.way);

        // alone there's no buying, and none when it didn't work out
        let kinds = |q: Ask| find(&q, &mut |t| by_life(t)).unwrap().iter().map(|x| x.way.kind).collect::<Vec<_>>();
        let alone = kinds(ask(Some(RING), 25.0, true, false));
        assert!(!alone.is_empty() && !alone.contains(&WayKind::Buy));
        assert_eq!(kinds(ask(Some(RING), 25.0, false, true)), alone);
        // a new one comes with what it typically looks like
        assert!(f.iter().all(|x| x.typical.is_some() == (x.way.kind == WayKind::CraftNew)));
        // an empty slot
        assert!(kinds(ask(None, 40.0, true, false)).contains(&WayKind::CraftNew));
    }
    #[test]
    fn a_found_price_moves_the_buy_way() {
        let way = |kind, value: f64, chance| Way { kind, title: format!("{kind:?}"), how: vec![], chance, estimate: chance.is_some(), gain: Some(Delta { value, ..Default::default() }), price: None, takes: vec![], on: String::new() };
        let at = |price: f64| score(&Way { price: Some(price), ..way(WayKind::Buy, 0.5, None) }, 10.0);
        let unknown = score(&way(WayKind::Buy, 0.5, None), 10.0);
        assert!(at(1.0) > unknown && at(10.0) < unknown);
        assert_eq!(titled("Find a better ring", &[way(WayKind::CraftNew, 0.5, Some(0.5))]), "Find or craft a better ring");
        assert_eq!(titled("Find or craft a better ring", &[way(WayKind::Buy, 0.5, None)]), "Find a better ring");
        assert_eq!(titled("Put a rune in your bow", &[way(WayKind::CraftWorn, 0.5, None)]), "Put a rune in your bow");

        let mut step = Step { id: "gear-Belt".into(), kind: StepKind::Gear, cost: crate::brain::Cost::Find, title: "Find a better belt".into(), why: String::new(), how: vec![], note: None, gain: Delta::default(), after: Stats::default(), nodes: vec![], slot: Some("Belt".into()), tab: crate::assess::Tab::Gear, ways: vec![way(WayKind::Buy, 0.5, None), way(WayKind::CraftNew, 0.3, Some(0.5))] };
        let mut p = BrainPlan { steps: vec![step.clone()], ..Default::default() };
        let nothing = crate::shop::SlotFind { slot: "Belt".into(), budget: 10.0, ..Default::default() };
        with_offer(&mut p, &nothing);
        assert_eq!((p.steps[0].title.as_str(), p.steps[0].ways[0].kind, p.steps[0].ways[1].how[0].as_str()), ("Find or craft a better belt", WayKind::CraftNew, "Nothing better was for sale for up to 10 exalted."));
        // a craft on what you wear has nothing to buy
        step.id = "craft-Belt".into();
        step.ways = vec![way(WayKind::CraftWorn, 0.01, None)];
        p.steps.insert(0, step);
        let buy = crate::shop::Buy { slot: "Belt".into(), name: "Corpse Lash".into(), raw: String::new(), price: 3.0, asked: None, value: 0.4, delta: Delta { value: 0.4, ..Default::default() }, impact: "tankiness +30%".into(), kind: crate::assess::VerdictKind::Upgrade, whisper: String::new(), seller: String::new(), url: String::new(), seller_url: String::new(), hideout_token: None, whisper_token: None, listing: String::new(), fee: None, in_person: false, again: false, exact: Default::default() };
        with_offer(&mut p, &crate::shop::SlotFind { buys: vec![buy], ..nothing });
        let w = &p.steps[1].ways[0];
        assert_eq!((p.steps[1].title.as_str(), w.kind, w.price, w.estimate), ("Find a better belt", WayKind::Buy, Some(3.0), false));
        assert_eq!(w.how[0], "Corpse Lash is for sale for 3 exalted. On your character as it is now: tankiness +30%.");
    }
}
