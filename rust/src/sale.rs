//! What makes an item worth money to somebody else: the stats people pay for, and how close they are to the best this kind of item can
//! have. Read from the item alone, without asking the trade site. `trade.rs` looks for others like it by these stats.
//!
//! Which stats people pay for is a rule of thumb (`wanted`): it only decides what to search by. What they pay comes from the listings.
use crate::engine::{is_armour, GameData, Item};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    /// template, as in `ItemMod::key`
    pub key: String,
    /// "maximum life"
    pub name: String,
    pub value: f64,
    /// the best roll there is on this kind of item, at any item level
    pub best: f64,
    /// how much people care about it, 0 to 1
    wanted: f64,
}
/// A roll of a unique: every one of them has the stat, and what differs is how much of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Roll {
    pub key: String,
    pub name: String,
    pub value: f64,
    pub from: f64,
    pub to: f64,
}
#[derive(Clone, Debug, Default)]
pub struct Sale {
    /// of a rare or magic item, what people pay most for first
    pub stats: Vec<Stat>,
    /// of a unique
    pub rolls: Vec<Roll>,
}

/// As good as `GOOD` of the best roll is what sets an item apart.
const GOOD: f64 = 0.8;

impl Stat {
    fn share(&self) -> f64 {
        if self.best > 0.0 { (self.value / self.best).min(1.0) } else { 0.0 }
    }
    /// How much of the price it's likely to make.
    pub fn score(&self) -> f64 {
        self.wanted * self.share().powi(2)
    }
    /// Close to the best there is, and something people look for.
    pub fn stands_out(&self) -> bool {
        // (skill levels come in steps: +2 of 3 is a lot)
        self.wanted >= 0.6 && self.share() >= if self.key.contains("to level of") { 0.6 } else { GOOD }
    }
    /// "maximum life 214 (best 250)"
    fn words(&self) -> String {
        if self.key.contains("# to #") {
            return self.name.clone();
        }
        let p = if self.key.contains("#%") { "%" } else { "" };
        format!("{} {}{p} (best {}{p})", self.name, num(self.value), num(self.best.max(self.value)))
    }
}
fn num(x: f64) -> String {
    if x.fract().abs() < 0.05 { format!("{x:.0}") } else { format!("{x:.1}") }
}

/// Do people look for this stat on this kind of item? The first that fits counts.
fn wanted(key: &str, ty: &str) -> f64 {
    const RULES: &[(&str, f64)] = &[
        ("light radius", 0.0),
        ("stun", 0.0),
        ("thorns", 0.0),
        ("attribute requirements", 0.0),
        ("reduced", 0.0),
        ("per enemy killed", 0.0),
        ("regeneration", 0.2),
        ("leech", 0.3),
        ("accuracy", 0.3),
        ("to level of", 1.0),
        ("maximum life", 1.0),
        ("spirit", 0.9),
        ("damage as extra", 0.9),
        ("to maximum fire resistance", 0.9),
        ("to maximum cold resistance", 0.9),
        ("to maximum lightning resistance", 0.9),
        ("to all maximum", 1.0),
        ("all elemental resistances", 0.9),
        ("energy shield", 0.8),
        ("chaos resistance", 0.8),
        ("resistance", 0.6),
        ("rarity of items", 0.8),
        ("critical", 0.8),
        ("attack speed", 0.9),
        ("cast speed", 0.9),
        ("all attributes", 0.7),
        ("damage", 0.7),
        ("projectile", 0.6),
        ("maximum mana", 0.4),
        ("to strength", 0.4),
        ("to dexterity", 0.4),
        ("to intelligence", 0.4),
        ("armour", 0.4),
        ("evasion", 0.4),
    ];
    if key.ends_with("% increased movement speed") {
        return if ty == "Boots" { 1.0 } else { 0.5 };
    }
    RULES.iter().find(|r| key.contains(r.0)).map_or(0.2, |r| r.1)
}

/// "+# to maximum life" → "maximum life"
pub fn name(key: &str) -> String {
    static LEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:adds )?[+-]?#%?(?: to #%?)? (?:(?:increased|to|of) )?").unwrap());
    LEAD.replace(key, "").trim_end_matches(" to attacks").replace("level of all", "levels for all")
}

pub fn read(item: &Item, raw: &str, gd: &GameData) -> Sale {
    if item.rarity == "UNIQUE" {
        return Sale { rolls: rolls(raw), ..Default::default() };
    }
    let Some(b) = item.base_data.map(|b| &gd.bases[b]) else { return Sale::default() };
    let mut stats: Vec<Stat> = vec![];
    for m in item.mods.iter().filter(|m| m.kind == "explicit" && m.value > 0.0) {
        let Some(best) = gd.max_at(&m.key, Some(&b.tag_set), 100.0) else { continue };
        match stats.iter_mut().find(|s| s.key == m.key) {
            Some(s) => s.value += m.value,
            None => stats.push(Stat { key: m.key.clone(), name: name(&m.key), value: m.value, best, wanted: wanted(&m.key, &b.ty) }),
        }
    }
    stats.sort_by(|a, b| b.score().total_cmp(&a.score()));
    Sale { stats, ..Default::default() }
}
/// "+55(50-100) to all Attributes": only the text the game copies says what a unique could have rolled.
fn rolls(raw: &str) -> Vec<Roll> {
    static ROLL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+(?:\.\d+)?)\((-?\d+(?:\.\d+)?)[-–](-?\d+(?:\.\d+)?)\)").unwrap());
    let mut out: Vec<Roll> = vec![];
    let mut implicit = false;
    for l in raw.lines().map(str::trim) {
        if l.starts_with('{') {
            implicit = l.contains("Implicit");
        }
        // (of "20% reduced" less is better, and what comes with the base says little)
        let Some(c) = ROLL.captures(l).filter(|_| !implicit && !l.starts_with('{') && !l.starts_with('-') && !l.contains("reduced") && !l.contains("less ")) else { continue };
        let n = |i: usize| c[i].parse::<f64>().unwrap_or(0.0);
        let (from, to) = (n(2), n(3));
        let key = crate::engine::templ(&ROLL.replace_all(l, "$1")).key;
        if to > from && from >= 0.0 && !key.contains("# to #") && !out.iter().any(|r| r.key == key) {
            out.push(Roll { name: name(&key), key, value: n(1), from, to });
        }
    }
    out
}

impl Sale {
    pub fn stand_outs(&self) -> Vec<&Stat> {
        self.stats.iter().filter(|s| s.stands_out()).collect()
    }
    /// Two stats people look for, both close to the best there is: worth a look at the trade site.
    pub fn could_sell(&self) -> bool {
        self.stand_outs().len() >= 2
    }
    /// What sets it apart, or that nothing does.
    pub fn words(&self) -> Option<String> {
        if !self.rolls.is_empty() {
            let one = |r: &Roll| {
                let p = if r.key.contains("#%") { "%" } else { "" };
                format!("{} {}{p}, where {} to {}{p} is possible", r.name, num(r.value), num(r.from), num(r.to))
            };
            let near = |r: &Roll| (r.value - r.from) / (r.to - r.from);
            let widest = self.rolls.iter().max_by(|a, b| ((a.to - a.from) / a.to).total_cmp(&((b.to - b.from) / b.to)))?;
            let how = if near(widest) >= 0.85 { "A high roll: " } else if near(widest) <= 0.2 { "A low roll: " } else { "Its " };
            return Some(format!("{how}{}.", one(widest)));
        }
        let good = self.stand_outs();
        if self.stats.is_empty() {
            return None;
        }
        Some(match good.len() {
            0 => "Nothing on it is close to the best such an item can have.".into(),
            _ => format!("What sets it apart: {}.", crate::assess::list(&good.iter().take(3).map(|s| s.words()).collect::<Vec<_>>())),
        })
    }
}

/// A total in the item's text ("Energy Shield: 212 (augmented)").
fn total(raw: &str, what: &str) -> Option<f64> {
    raw.lines().find_map(|l| l.trim().strip_prefix(what)?.strip_prefix(':')?.split_whitespace().next()?.parse().ok())
}
/// What others are looked for by.
#[derive(Clone, Debug, PartialEq)]
pub enum By {
    /// a stat: its template and the least of it
    Stat(String, f64),
    /// a total of the item, by the trade site's name for it
    Total(&'static str, f64),
}
/// The few things that make the price, the most important first: (what, in words). At most three: with more, nobody sells one like it.
pub fn search_by(item: &Item, raw: &str, sale: &Sale, gd: &GameData) -> Vec<(By, String)> {
    // a little less is as good to a buyer
    let least = |v: f64| if v >= 10.0 { (v * 0.92).floor() } else { v };
    if item.rarity == "UNIQUE" {
        return sale.rolls.iter().take(4).map(|r| (By::Stat(r.key.clone(), if r.to - r.from < 10.0 { r.value - (r.to - r.from) * 0.1 } else { (r.value - (r.to - r.from) * 0.1).floor() }.max(r.from)), r.name.clone())).collect();
    }
    let ty = item.base_data.map_or("", |b| gd.bases[b].ty.as_str());
    let mut out: Vec<(f64, By, String)> = vec![];
    // an attack weapon is bought for its damage: the stats that make it are in there
    let hits = item.props.aps.zip(item.weapon.as_ref()).filter(|_| !crate::engine::is_caster(ty)).map(|(aps, w)| (item.props.phys.map_or(0.0, |(a, b)| (a + b) / 2.0 * aps), w.dps));
    if let Some((phys, all)) = hits.filter(|h| h.1 > 0.0) {
        out.push(if phys >= 0.7 * all { (2.0, By::Total("pdps", least(phys)), "physical damage per second".into()) } else { (2.0, By::Total("dps", least(all)), "damage per second".into()) });
    }
    let in_damage = |k: &str| k == "#% increased physical damage" || k == "#% increased attack speed" || k.starts_with("adds # to #");
    // the same for the defences of armour
    let defences = [("Energy Shield", "es", "energy shield"), ("Evasion Rating", "ev", "evasion"), ("Armour", "ar", "armour")];
    let in_total = |k: &str| k.starts_with("#% increased") && !k.contains("maximum") && defences.iter().any(|d| k.contains(d.2)) || defences.iter().any(|d| k == format!("+# to {}", d.0.to_lowercase()) || k == format!("+# to maximum {}", d.2));
    let armour = is_armour(ty);
    if let Some(s) = sale.stats.iter().find(|s| armour && in_total(&s.key) && s.share() >= 0.6) {
        if let Some((t, d)) = defences.iter().filter_map(|d| Some((total(raw, d.0)?, d))).max_by(|a, b| a.0.total_cmp(&b.0)) {
            out.push((s.score(), By::Total(d.1, least(t)), d.2.into()));
        }
    }
    for s in sale.stats.iter().filter(|s| s.score() >= 0.2 && !(hits.is_some() && in_damage(&s.key)) && !(armour && in_total(&s.key))) {
        out.push((s.score(), By::Stat(s.key.clone(), least(s.value)), s.name.clone()));
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.truncate(3);
    out.into_iter().map(|(_, by, name)| (by, name)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::parse_item;

    fn data() -> GameData {
        let m = |id: &str, t: &str, g: &str, l: i64, x: &str, on: &str| serde_json::json!({ "id": id, "t": t, "a": "", "g": g, "l": l, "x": [x], "w": [[on, 1], ["default", 0]], "tg": [] });
        GameData::new(
            serde_json::from_value(serde_json::json!({
                "meta": {},
                "mods": [
                    m("L1", "P", "Life", 1, "+(10-19) to maximum Life", "boots"), m("L9", "P", "Life", 60, "+(100-120) to maximum Life", "boots"), m("L10", "P", "Life", 80, "+(200-250) to maximum Life", "body_armour"),
                    m("M", "P", "Move", 82, "35% increased Movement Speed", "boots"), m("F", "S", "Fire", 82, "+(41-45)% to Fire Resistance", "boots"),
                    m("S", "S", "Stun", 80, "+(200-300) to Stun Threshold", "boots"), m("E", "P", "Es", 80, "(80-100)% increased Energy Shield", "boots"),
                    m("P", "P", "Phys", 82, "(170-179)% increased Physical Damage", "weapon"), m("G", "S", "Gem", 81, "+(4-5) to Level of all Projectile Skills", "weapon")
                ],
                "bases": [
                    { "n": "Silk Shoes", "ty": "Boots", "tags": ["boots", "default"] },
                    { "n": "Bombard Crossbow", "ty": "Crossbow", "tags": ["weapon", "default"], "wp": { "mn": 10, "mx": 20, "aps": 1.5, "crit": 5 } }
                ],
                "runes": []
            }))
            .unwrap(),
        )
    }
    fn look(raw: &str) -> (Sale, Vec<(By, String)>) {
        let gd = data();
        let item = parse_item(raw, &gd).unwrap();
        let sale = read(&item, raw, &gd);
        let by = search_by(&item, raw, &sale, &gd);
        (sale, by)
    }
    fn boots(mods: &str) -> String {
        format!("Item Class: Boots\nRarity: Rare\nHate Pace\nSilk Shoes\n--------\nEnergy Shield: 150 (augmented)\n--------\nItem Level: 82\n--------\n{mods}")
    }

    /// `cargo test live_sale -- --ignored --nocapture` with POE2_STATE_DIR set to a folder for tests and POE2_ITEMS to a file of items
    /// with "=====" between them. 2 to 4 requests for each.
    #[test]
    #[ignore]
    fn live_sale() {
        let gd = GameData::new(serde_json::from_str(&std::fs::read_to_string(crate::paths::root().join("data/gamedata.json")).unwrap()).unwrap());
        let league = crate::trade::current_league();
        for raw in std::fs::read_to_string(std::env::var("POE2_ITEMS").unwrap()).unwrap().replace('\r', "").split("=====") {
            let raw = raw.trim();
            let item = parse_item(raw, &gd).unwrap();
            let sale = read(&item, raw, &gd);
            println!("{} ({league}): {:?}", item.name, sale.words());
            println!("  by {:?}", search_by(&item, raw, &sale, &gd));
            match crate::trade::price_check(raw, &gd, &league) {
                Ok(p) => println!("  {} {}: {:?}, cheapest {:?}\n  {}", p.total, p.basis, p.about(), p.prices, p.url),
                Err(e) => println!("  {e:#}"),
            }
        }
    }
    #[test]
    fn what_people_pay_for() {
        let (s, by) = look(&boots("+118 to maximum Life\n35% increased Movement Speed\n+12% to Fire Resistance\n+300 to Stun Threshold"));
        assert!(s.could_sell());
        assert_eq!(s.words().unwrap(), "What sets it apart: movement speed 35% (best 35%) and maximum life 118 (best 120).");
        // what nobody pays for, and a poor roll, aren't looked for
        assert_eq!(by, vec![(By::Stat("#% increased movement speed".into(), 32.0), "movement speed".into()), (By::Stat("+# to maximum life".into(), 108.0), "maximum life".into())]);
        // the best of its kind in what doesn't matter is still nothing
        let (s, _) = look(&boots("+15 to maximum Life\n+300 to Stun Threshold"));
        assert_eq!((s.could_sell(), s.words().unwrap().as_str()), (false, "Nothing on it is close to the best such an item can have."));
    }
    #[test]
    fn armour_and_weapons_by_their_totals() {
        let (_, by) = look(&boots("95% increased Energy Shield\n+110 to maximum Life"));
        assert_eq!(by.iter().map(|b| b.1.as_str()).collect::<Vec<_>>(), ["maximum life", "energy shield"]);
        assert_eq!(by[1].0, By::Total("es", 138.0));
        let (_, by) = look("Item Class: Crossbows\nRarity: Rare\nGrim Core\nBombard Crossbow\n--------\nPhysical Damage: 100-300 (augmented)\nCritical Hit Chance: 5.00%\nAttacks per Second: 1.50\n--------\nItem Level: 82\n--------\n175% increased Physical Damage\n+4 to Level of all Projectile Skills");
        assert_eq!(by, vec![(By::Total("pdps", 276.0), "physical damage per second".into()), (By::Stat("+# to level of all projectile skills".into(), 4.0), "levels for all projectile skills".into())]);
    }
    #[test]
    fn a_unique_by_its_roll() {
        let raw = "Item Class: Amulets\nRarity: Unique\nAstramentis\nStellar Amulet\n--------\nItem Level: 82\n--------\n{ Implicit Modifier - Attribute }\n+5(5-7) to all Attributes\n--------\n{ Unique Modifier - Attribute }\n+55(50-100) to all Attributes\n{ Unique Modifier }\n-4 Physical Damage taken from Attack Hits";
        let (s, by) = look(raw);
        assert_eq!(s.words().unwrap(), "A low roll: all attributes 55, where 50 to 100 is possible.");
        assert_eq!(by, vec![(By::Stat("+# to all attributes".into(), 50.0), "all attributes".into())]);
        let (s, by) = look(&raw.replace("+55(", "+96("));
        assert_eq!((s.words().unwrap().as_str(), &by[0].0), ("A high roll: all attributes 96, where 50 to 100 is possible.", &By::Stat("+# to all attributes".into(), 91.0)));
        // copied without the ranges: nothing is known about the roll
        assert_eq!(look(&raw.replace("(50-100)", "").replace("(5-7)", "")).0.words(), None);
    }
}
