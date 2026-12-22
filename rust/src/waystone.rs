//! Waystone (map) check: Ctrl+C a waystone and every mod is rated against *your* numbers — resistances per element,
//! the biggest hit you survive per damage type (PoB), life, flasks and charms — plus the area level vs. yours.
use std::sync::LazyLock as Lazy;
use regex::Regex;

use crate::assess::Tone;
use crate::maps::{Ready, Risk};
use crate::model::Stats;

const ELEMENTS: [&str; 3] = ["fire", "cold", "lightning"];
/// Resistance above the limit that a curse on you can take without it hurting much.
const SPARE: f64 = 30.0;

#[derive(Clone, Debug, Default)]
pub struct Waystone {
    pub name: String,
    pub tier: Option<u32>,
    /// (label, value) for quantity / rarity / pack size / rare monsters …
    pub rewards: Vec<(String, String)>,
    pub mods: Vec<String>,
    pub corrupted: bool,
}

#[derive(Clone, Debug)]
pub struct ModRisk {
    pub text: String,
    pub tone: Tone,
    /// why, for you
    pub why: String,
}

#[derive(Clone, Debug)]
pub struct WayReport {
    pub way: Waystone,
    /// "Run it" / "Run it carefully" / "Risky for you"
    pub verdict: String,
    pub tone: Tone,
    pub summary: String,
    pub area_level: Option<u32>,
    pub risks: Vec<ModRisk>,
}

pub fn is_waystone(raw: &str) -> bool {
    raw.lines().take(4).any(|l| l.starts_with("Item Class: Waystone")) || raw.contains("Waystone Tier:") || raw.lines().take(4).any(|l| l.trim_start().starts_with("Waystone (Tier"))
}

static TIER: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)waystone tier:\s*(\d+)|waystone \(tier (\d+)\)").unwrap());
static PROP: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(Item Quantity|Item Rarity|Monster Pack Size|Pack Size|Rare Monsters|Magic Monsters|Revives Available|Waystone Drop Chance|Gold Found)[^:]*:\s*(.+?)(?:\s*\(augmented\))?$").unwrap());

pub fn parse(raw: &str) -> Waystone {
    let mut w = Waystone::default();
    let raw = raw.replace('\r', "");
    let sections: Vec<Vec<&str>> = raw.split("--------").map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).collect()).collect();
    if let Some(head) = sections.first() {
        let names: Vec<&&str> = head.iter().filter(|l| !l.starts_with("Item Class") && !l.starts_with("Rarity")).collect();
        static TIER_SUFFIX: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s*\(Tier \d+\)").unwrap());
        w.name = TIER_SUFFIX.replace_all(&names.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(" "), "").trim().to_string();
    }
    if let Some(c) = TIER.captures(&raw) {
        w.tier = c.get(1).or(c.get(2)).and_then(|m| m.as_str().parse().ok());
    }
    let mut after_ilvl = false;
    for (i, sec) in sections.iter().enumerate() {
        if i == 0 {
            continue;
        }
        let is_ilvl = sec.iter().any(|l| l.starts_with("Item Level:"));
        for l in sec {
            if let Some(c) = PROP.captures(l) {
                w.rewards.push((c[1].to_string(), c[2].trim().to_string()));
                continue;
            }
            if *l == "Corrupted" {
                w.corrupted = true;
                continue;
            }
            if after_ilvl && !l.contains(':') && !l.starts_with("Can be used") && !l.starts_with("Place into") && !l.starts_with("Travel to") && !l.ends_with("(implicit)") {
                w.mods.push(l.trim_end_matches(" (enchant)").to_string());
            }
        }
        if is_ilvl {
            after_ilvl = true;
        }
    }
    w
}

fn num(re: &Regex, t: &str) -> Option<(f64, String)> {
    let c = re.captures(t)?;
    Some((c.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0), c.get(2).map(|m| m.as_str().to_lowercase()).unwrap_or_default()))
}

/// Rate a waystone for this character. `charms`: equipped charm base names. `through`: the highest area level of a map you came
/// through alive (0 = none seen). `home_fixes`: the plan on Home closes the resistances that are short (`maps::closes`).
pub fn assess(w: Waystone, s: &Stats, level: f64, charms: &[String], through: u32, home_fixes: bool) -> WayReport {
    static EXTRA: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)(\d+)% of damage as extra (fire|cold|lightning|chaos)").unwrap());
    static PEN: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)penetrates? (\d+)% (elemental )?resistances?").unwrap());
    static MAXRES: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)-?(\d+)% (?:to )?(?:all )?maximum (?:player )?(?:elemental )?resistances|maximum (?:player )?resistances?.*?(\d+)%").unwrap());
    static GROUND: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)patches of (ignited|chilled|shocked|burning|desecrated)").unwrap());
    static AILMENT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)(\d+)% chance to (ignite|freeze|shock|poison|bleed|chill)|(ignite|freeze|shock|poison|bleed)").unwrap());
    let has_charm = |n: &str| charms.iter().any(|c| c == n);
    let res = |el: &str| s.g(&format!("{}Resist", cap(el)));
    let hit = |el: &str| s.g(&format!("{}MaximumHitTaken", cap(el)));
    let life = s.g("Life") + s.g("EnergyShield");
    let squishy = life < 8.0 * level + 100.0;
    let limits = crate::maps::limits(s);
    let limit = |el: &str| ELEMENTS.iter().position(|e| *e == el).map_or(0.0, |i| limits[i]);
    let lowest_ele = ELEMENTS.into_iter().map(|e| (e, res(e))).min_by(|a, b| a.1.partial_cmp(&b.1).unwrap()).unwrap();

    let mut risks = vec![];
    for m in &w.mods {
        let t = m.to_lowercase();
        let (tone, why): (Tone, String) = if let Some((p, el)) = num(&EXTRA, m) {
            let r = res(&el);
            let cap_ = limit(&el);
            let h = hit(&el);
            if r < cap_ - 30.0 {
                (Tone::Red, format!("Your {el} resistance is {r:.0}%, so {el} hits already hurt, and every hit gets {p:.0}% more. The biggest you survive is {h:.0}."))
            } else if r < cap_ {
                (Tone::Orange, format!("Your {el} resistance is {r:.0}%, below the {cap_:.0}% limit. Hits get {p:.0}% extra {el}."))
            } else {
                (Tone::Green, format!("Your {el} resistance is at the limit ({r:.0}%). You can take it."))
            }
        } else if let Some((p, _)) = num(&PEN, m) {
            let (e, r) = lowest_ele;
            let eff = r - p;
            if eff < 40.0 {
                (Tone::Red, format!("Your {e} resistance would act like {eff:.0}% against their hits."))
            } else {
                (Tone::Orange, format!("Your resistances act {p:.0}% lower ({e}: {eff:.0}%)."))
            }
        } else if t.contains("maximum") && t.contains("resistance") && (t.contains("player") || t.contains("less") || t.starts_with('-')) {
            let p = num(&MAXRES, m).map(|x| x.0).unwrap_or(10.0);
            let (e, r) = lowest_ele;
            if r < limit(e) { (Tone::Orange, format!("Lowers the resistance limit by {p:.0}%, and your {e} is only {r:.0}%.")) } else { (Tone::Orange, format!("Your resistances drop to {:.0}%. Elemental hits hurt more.", limit(e) - p)) }
        } else if t.contains("cursed with elemental weakness") {
            let (e, r) = lowest_ele;
            // at the limit, what's above it is lost first
            let (spare_of, spare) = ELEMENTS.into_iter().map(|e| (e, s.g(&format!("{}ResistOverCap", cap(e))))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            if ELEMENTS.iter().any(|e| res(e) < limit(e)) {
                (if r < 60.0 { Tone::Red } else { Tone::Orange }, format!("Lowers your resistances, and your {e} is already {r:.0}%."))
            } else if spare >= SPARE {
                (Tone::Yellow, format!("Lowers your resistances. You have {spare:.0}% to spare above the limit, which softens it."))
            } else {
                (Tone::Orange, format!("Lowers your resistances, and your {spare_of} has {} to spare.", if spare < 0.5 { "nothing".into() } else { format!("only {spare:.0}%") }))
            }
        } else if t.contains("less recovery") || t.contains("reduced recovery") || t.contains("no life regeneration") || t.contains("reduced flask") || t.contains("less flask") {
            (if squishy { Tone::Red } else { Tone::Orange }, "Your flasks and regeneration heal less.".into())
        } else if t.contains("critical") && t.starts_with("monsters") {
            (if squishy { Tone::Orange } else { Tone::Yellow }, if squishy { format!("Big critical hits against your {life:.0} life. One can kill you.") } else { "Critical hits hurt more.".into() })
        } else if (t.contains("monsters deal") && (t.contains("increased damage") || t.contains("more damage"))) || t.contains("monster damage") {
            (if squishy { Tone::Orange } else { Tone::Yellow }, "Monsters hit harder.".into())
        } else if let Some(c) = GROUND.captures(m) {
            let g = c[1].to_lowercase();
            let el = match g.as_str() { "ignited" | "burning" => "fire", "chilled" => "cold", "shocked" => "lightning", _ => "chaos" };
            let r = res(el);
            (if r < 50.0 { Tone::Orange } else { Tone::Yellow }, format!("{} ground. Keep moving, your {el} resistance is {r:.0}%.", cap(&g)))
        } else if t.contains("freeze") || t.contains("chill") {
            if has_charm("Thawing Charm") { (Tone::Green, "Your Thawing Charm breaks freezes.".into()) } else { (Tone::Orange, "Freezes lock you in place. A Thawing Charm helps.".into()) }
        } else if t.contains("stun") || t.contains("heavy stun") {
            if has_charm("Stone Charm") { (Tone::Green, "Your Stone Charm covers stuns.".into()) } else { (Tone::Yellow, "More stuns. A Stone Charm helps.".into()) }
        } else if t.contains("poison") || (t.contains("chaos") && t.starts_with("monsters")) {
            let r = res("chaos");
            (if r < 0.0 { Tone::Orange } else { Tone::Yellow }, format!("Chaos and poison damage. Your chaos resistance is {r:.0}%."))
        } else if AILMENT.is_match(m) && t.starts_with("monsters") {
            (Tone::Yellow, "More ailments on you.".into())
        } else if t.contains("additional projectile") || t.contains("attack speed") || t.contains("cast speed") || t.contains("movement speed") && t.starts_with("monsters") {
            (Tone::Yellow, "Faster attacks, harder to dodge.".into())
        } else if t.contains("armour") || t.contains("evasion") || t.contains("energy shield") || t.contains("life") && t.starts_with("monsters") || t.contains("resistance") && t.starts_with("monsters") {
            (Tone::Gray, "Tougher monsters, so it takes longer.".into())
        } else if t.contains("players") && (t.contains("less") || t.contains("reduced")) {
            (Tone::Yellow, "Weakens you a bit.".into())
        } else {
            (Tone::Gray, "No special risk for you.".into())
        };
        risks.push(ModRisk { text: m.clone(), tone, why });
    }
    // dangerous first
    let rank = |t: Tone| match t { Tone::Red => 0, Tone::Orange => 1, Tone::Yellow => 2, Tone::Green => 4, _ => 3 };
    risks.sort_by_key(|r| rank(r.tone));

    let area_level = w.tier.map(|t| 64 + t);
    let reds = risks.iter().filter(|r| r.tone == Tone::Red).count();
    let oranges = risks.iter().filter(|r| r.tone == Tone::Orange).count();
    let been = area_level.map_or(false, |al| through >= al);
    // (your level against the map's says nothing new once you've come through one like it)
    let under = area_level.filter(|_| !been).map_or(0.0, |al| al as f64 - level);
    let risk = area_level.and_then(|al| crate::maps::risk(s, al, through)).unwrap_or(Risk::Good);
    let you = area_level.and_then(|al| you_there(s, al, been, home_fixes));
    let (verdict, tone) = if reds > 0 || under >= 8.0 || risk == Risk::Risky {
        ("Risky for you", Tone::Red)
    } else if oranges >= 2 || under >= 4.0 || risk == Risk::Careful {
        ("Run it carefully", Tone::Orange)
    } else {
        ("Run it", Tone::Green)
    };
    let mut summary = vec![];
    if let Some(al) = area_level {
        if under >= 4.0 {
            summary.push(format!("Area level {al} is {under:.0} above you."));
        } else {
            summary.push(format!("Area level {al}."));
        }
    }
    let all_well = you.is_none();
    summary.extend(you);
    match reds {
        0 if oranges == 0 && !all_well => {}
        0 if oranges == 0 => summary.push("Nothing here targets your weak spots.".into()),
        0 => summary.push(format!("{oranges} mod{} to respect.", if oranges == 1 { "" } else { "s" })),
        n => summary.push(format!("{n} of its mods hit{} your weak spots. Fix them first, or skip it.", if n == 1 { "s" } else { "" })),
    }
    WayReport { way: w, verdict: verdict.into(), tone, summary: summary.join(" "), area_level, risks }
}

/// What maps like this one ask of you and you don't have yet, whatever its mods are.
fn you_there(s: &Stats, area_level: u32, been: bool, home_fixes: bool) -> Option<String> {
    let before = format!("You've come through tier {} before", area_level.saturating_sub(64));
    Some(match crate::maps::ready(s, area_level)? {
        Ready::Short(gaps) => format!("{}{}", crate::mapwords::short_line(&gaps), if home_fixes { " The plan on Home goes for that." } else { "" }),
        Ready::Frail { .. } if been => format!("{before}, but one or two hits can kill you."),
        Ready::Thin { .. } if been => format!("{before}."),
        Ready::Frail { .. } => "You're too thin for this tier, by the app's estimate.".into(),
        Ready::Thin { .. } => "You're on the thin side for this tier, by the app's estimate.".into(),
        Ready::Fine => return None,
    })
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    const WAY: &str = "Item Class: Waystones\nRarity: Rare\nGloom Paths\nWaystone (Tier 5)\n--------\nWaystone Tier: 5\nItem Quantity: +32% (augmented)\nItem Rarity: +18% (augmented)\nMonster Pack Size: +12% (augmented)\n--------\nItem Level: 70\n--------\nMonsters deal 30% of Damage as Extra Fire\nMonsters have 40% increased Critical Hit Chance\nArea has patches of Chilled Ground\nMonsters have 25% increased Armour\n--------\nCorrupted";
    #[test]
    fn reads_and_rates_a_waystone() {
        assert!(is_waystone(WAY));
        let w = parse(WAY);
        assert_eq!(w.tier, Some(5));
        assert_eq!(w.mods.len(), 4, "{:?}", w.mods);
        assert!(w.corrupted);
        assert_eq!(w.rewards[0], ("Item Quantity".to_string(), "+32%".to_string()));
        let mut s = Stats::default();
        s.0.insert("FireResist".into(), 10.0);
        s.0.insert("ColdResist".into(), 75.0);
        s.0.insert("LightningResist".into(), 75.0);
        s.0.insert("Life".into(), 900.0);
        let r = assess(w, &s, 66.0, &[], 0, false);
        assert_eq!(r.area_level, Some(69));
        assert_eq!(r.risks[0].tone, Tone::Red);
        assert!(r.risks[0].text.contains("Extra Fire"));
        assert_eq!(r.tone, Tone::Red);
    }

    fn stats(res: [f64; 3], over: f64, hit: f64) -> Stats {
        let mut s = Stats::default();
        for (e, r) in ["Fire", "Cold", "Lightning"].into_iter().zip(res) {
            s.0.insert(format!("{e}Resist"), r);
            s.0.insert(format!("{e}ResistOverCap"), over);
        }
        for t in ["Physical", "Fire", "Cold", "Lightning", "Chaos"] {
            s.0.insert(format!("{t}MaximumHitTaken"), hit);
        }
        s.0.insert("Life".into(), 2500.0);
        s
    }
    fn way(tier: u32, mods: &str) -> Waystone {
        parse(&format!("Item Class: Waystones\nRarity: Rare\nGloom Paths\nWaystone (Tier {tier})\n--------\nWaystone Tier: {tier}\n--------\nItem Level: 70\n--------\n{mods}"))
    }
    #[test]
    fn a_plain_waystone_is_judged_by_what_its_tier_asks() {
        let of = |tier, s: &Stats, through, fixes| {
            let r = assess(way(tier, ""), s, 78.0, &[], through, fixes);
            (r.verdict, r.summary)
        };
        let is = |v: &str, t: &str| (v.to_string(), t.to_string());
        let short = stats([75.0, 75.0, -6.0], 0.0, 9000.0);
        assert_eq!(of(1, &short, 0, true), is("Run it carefully", "Area level 65. Your lightning resistance is -6%, and maps ask for 75%. The plan on Home goes for that."));
        // more damage chosen, or nothing in the plan for it: still said, without the promise
        assert_eq!(of(6, &short, 0, false), is("Risky for you", "Area level 70. Your lightning resistance is -6%, and maps ask for 75%."));
        let (thin, frail) = (stats([75.0; 3], 0.0, 1500.0), stats([75.0; 3], 0.0, 900.0));
        assert_eq!(of(9, &thin, 0, false), is("Run it carefully", "Area level 73. You're on the thin side for this tier, by the app's estimate."));
        assert_eq!(of(9, &thin, 73, false), is("Run it", "Area level 73. You've come through tier 9 before."));
        assert_eq!(of(9, &frail, 0, false), is("Risky for you", "Area level 73. You're too thin for this tier, by the app's estimate."));
        assert_eq!(of(15, &frail, 79, false), is("Run it carefully", "Area level 79. You've come through tier 15 before, but one or two hits can kill you."));
        assert_eq!(of(9, &stats([75.0; 3], 0.0, 9000.0), 0, false), is("Run it", "Area level 73. Nothing here targets your weak spots."));
    }
    #[test]
    fn a_curse_eats_what_is_above_the_limit_first() {
        let of = |s: &Stats| {
            let r = assess(way(1, "Players are periodically Cursed with Elemental Weakness"), s, 78.0, &[], 0, false).risks.remove(0);
            (r.tone, r.why)
        };
        assert_eq!(of(&stats([75.0; 3], 43.0, 9000.0)), (Tone::Yellow, "Lowers your resistances. You have 43% to spare above the limit, which softens it.".into()));
        assert_eq!(of(&stats([75.0; 3], 6.0, 9000.0)), (Tone::Orange, "Lowers your resistances, and your fire has only 6% to spare.".into()));
        assert_eq!(of(&stats([75.0; 3], 0.0, 9000.0)), (Tone::Orange, "Lowers your resistances, and your fire has nothing to spare.".into()));
        assert_eq!(of(&stats([75.0, 50.0, 75.0], 0.0, 9000.0)), (Tone::Red, "Lowers your resistances, and your cold is already 50%.".into()));
    }
}
