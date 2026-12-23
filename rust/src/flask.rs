//! Flasks and charms, compared with everything on them. Damage and tankiness (Path of Building's numbers) don't change with them, so
//! they have a measure of their own: for a flask, how much it gives back when you need it at once and over a whole fight; for a charm
//! of the same kind as one you wear, how long it protects you over a fight. The amounts are what the game shows on the item
//! (`Bridge.parseItem` has Path of Building's, and the self-test compares them). How much each of them counts is a rule of thumb.
use std::sync::LazyLock;

use crate::assess::{cap, fmt_num, signed, VerdictKind};
use crate::extras::{api_item_text, character_json, Misc, UtilityBase};
use crate::model::{Analysis, ItemSummary};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Life,
    Mana,
    Charm,
}
impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Life => "life",
            Kind::Mana => "mana",
            Kind::Charm => "charm",
        }
    }
    fn other(self) -> &'static str {
        if self == Kind::Life { "mana" } else { "life" }
    }
}

/// A flask or charm as it is: base, quality and modifiers together.
#[derive(Clone, Debug, PartialEq)]
pub struct Flask {
    pub kind: Kind,
    pub base: String,
    pub unique: bool,
    /// what one use gives back
    pub amount: f64,
    /// how long that takes; for a charm, how long it works
    pub secs: f64,
    /// the part of it that comes at once, 0 to 1
    pub instant: f64,
    pub charges: f64,
    pub per_use: f64,
    /// more charges from kills, 0.3 = 30%
    gained: f64,
    /// chance of one more charge for a kill
    on_kill: f64,
    per_sec: f64,
    /// more of it while you're low, 0.5 = 50%
    pub low: f64,
    /// this part of what it gives is taken from the other pool
    pub takes: f64,
    /// charms: at once, when it goes off
    life: f64,
    mana: f64,
    guard: f64,
    /// what else is on it: not in the numbers
    pub also: Vec<String>,
}

/// A hard stretch without a well (seconds), and how fast charges and kills come in meanwhile: nobody knows, so a careful guess.
const FIGHT: f64 = 60.0;
const CHARGES: f64 = 0.3;
const KILLS: f64 = 0.6;
/// What helps "at once" has to be there by then.
const AT_ONCE: f64 = 2.0;

impl Flask {
    /// From an item's text, copied in the game or made from the account's or the trade site's data. None: it's neither, or an unknown base.
    pub fn read(raw: &str, misc: &Misc) -> Option<Flask> {
        static ROLL: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(\d)\(-?[\d.]+(?:[-–]-?[\d.]+)?\)").unwrap());
        static TAG: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\s*\((?:enchant|implicit|crafted|rune|augmented|desecrated|fractured)\)$|^(?:\{[^}]*\})+").unwrap());
        static NUM: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\d+(?:\.\d+)?").unwrap());
        let raw = raw.replace('\r', "");
        let head: Vec<&str> = raw.lines().map(str::trim).take_while(|l| !l.starts_with("---") && !l.starts_with("Item Level")).collect();
        let b: &UtilityBase = misc.utility.iter().filter(|b| head.iter().any(|l| l.contains(&b.name))).max_by_key(|b| b.name.len())?;
        let kind = match (b.ty.as_str(), b.life, b.mana) {
            ("Charm", ..) => Kind::Charm,
            (_, Some(_), _) => Kind::Life,
            (_, _, Some(_)) => Kind::Mana,
            _ => return None,
        };
        let mut f = Flask {
            kind,
            base: b.name.clone(),
            unique: head.iter().any(|l| l.eq_ignore_ascii_case("Rarity: Unique")),
            amount: 0.0,
            secs: 0.0,
            instant: 0.0,
            charges: 0.0,
            per_use: 0.0,
            gained: 0.0,
            on_kill: 0.0,
            per_sec: 0.0,
            low: 0.0,
            takes: 0.0,
            life: 0.0,
            mana: 0.0,
            guard: 0.0,
            also: vec![],
        };
        let quality = raw.lines().find_map(|l| l.trim().strip_prefix("Quality: ")).and_then(|q| NUM.find(q)?.as_str().parse::<f64>().ok()).unwrap_or(0.0);
        let (mut more, mut rate, mut max, mut used, mut lasts, mut less) = (0.0, 0.0, 0.0, 0.0, 0.0, 1.0);
        // (its stats come after the item level, wherever the text is from; what's above says the same once more)
        let from = raw.lines().position(|l| l.trim().starts_with("Item Level")).map_or(head.len(), |i| i + 1);
        for l in raw.lines().skip(from).map(str::trim) {
            let l = ROLL.replace_all(l, "$1");
            let l = TAG.replace_all(&l, "");
            let l = l.trim();
            let skip = ["---", "{", "Implicits:", "LevelReq", "Requires", "Quality", "Right click", "Used automatically", "Used when", "Corrupted", "Mirrored", "Note:", "Prefix:", "Suffix:", "Crafted:", "Unique ID", "Sockets", "Charm Slots", "Limited to"];
            if l.is_empty() || b.implicit.as_deref() == Some(l) || skip.iter().any(|s| l.starts_with(s)) {
                continue;
            }
            let n: f64 = NUM.find(l).and_then(|x| x.as_str().parse().ok()).unwrap_or(0.0);
            let low = l.to_lowercase();
            let has = |t: &str| low.contains(t);
            let part = if has("reduced") { -n } else { n } / 100.0;
            if has("increased amount recovered") || has("reduced amount recovered") || has("increased life recovered") || has("increased mana recovered") || has("reduced life recovered") || has("reduced mana recovered") {
                more += part;
            } else if has("recovery rate") {
                rate += part;
            } else if has("maximum charges") {
                max += part;
            } else if has("charges per use") {
                used += part;
            } else if has("charges gained") {
                f.gained += part;
            } else if has("gain a charge when you kill") {
                f.on_kill += n / 100.0;
            } else if has("charges per second") {
                f.per_sec += n;
            } else if has("more recovery if used while on low") {
                f.low += n / 100.0;
            } else if has("applied instantly") {
                f.instant += n / 100.0;
            } else if low == "instant recovery" {
                f.instant = 1.0;
            } else if low.starts_with("removes") && has("recovered from") {
                f.takes += n / 100.0;
            } else if has("less duration") {
                less *= 1.0 - n / 100.0;
            } else if has("increased duration") || has("reduced duration") {
                lasts += part;
            } else if low.starts_with("recover") && has("life when used") {
                f.life += n;
            } else if low.starts_with("recover") && has("mana when used") {
                f.mana += n;
            } else if low.starts_with("also grants") && has("guard") {
                f.guard += n;
            } else {
                f.also.push(l.to_string());
            }
        }
        f.instant = f.instant.min(1.0);
        f.amount = b.life.or(b.mana).unwrap_or(0.0) * (1.0 + quality / 100.0) * (1.0 + more).max(0.0);
        let q = if kind == Kind::Charm { 1.0 + quality / 100.0 } else { 1.0 };
        f.secs = (b.duration.unwrap_or(3.0) * (1.0 + lasts) * less * q / (1.0 + rate).max(0.1) * 10.0).round() / 10.0;
        f.charges = (b.charges_max? * (1.0 + max)).floor();
        f.per_use = (b.charges_used? * (1.0 + used)).floor().max(1.0);
        Some(f)
    }

    /// With all its charges.
    pub fn uses(&self) -> f64 {
        (self.charges / self.per_use).floor()
    }
    /// Uses that come back in a fight.
    fn refill(&self) -> f64 {
        FIGHT * (CHARGES * (1.0 + self.gained).max(0.0) + KILLS * self.on_kill + self.per_sec) / self.per_use
    }
    /// What it's worth, to be compared with another one of its kind. `life`, `mana`: yours when full (0: not known).
    fn worth(&self, life: f64, mana: f64) -> f64 {
        let times = self.uses() + self.refill();
        if self.kind == Kind::Charm {
            let part = |x: f64, of: f64| if of > 1.0 { (x / of).min(1.0) } else { 0.0 };
            return (self.secs * times).max(0.01).powf(0.7) * self.secs.max(0.01).powf(0.3) * (1.0 + 0.5 * part(self.life + self.guard, life) + 0.2 * part(self.mana, mana));
        }
        let pool = if self.kind == Kind::Life { life } else { mana };
        // more than you can hold still helps while you're losing or spending it, but much less
        let fits = |x: f64| if pool > 1.0 { x.min(pool) + 0.25 * (x - pool).max(0.0) } else { x };
        // (you often drink when you're low, but not always)
        let one = self.amount * (1.0 + 0.5 * self.low);
        let quick = one * self.at_once();
        let (now, long) = if self.kind == Kind::Life { (0.6, 0.4) } else { (0.35, 0.65) };
        fits(quick).max(0.01).powf(now) * (fits(one) * times).max(0.01).powf(long) * (1.0 - 0.3 * self.takes)
    }
    /// The part of it that's there after two seconds.
    fn at_once(&self) -> f64 {
        self.instant + (1.0 - self.instant) * (AT_ONCE / self.secs.max(0.1)).min(1.0)
    }
    /// "1,221 life over 5 seconds, 7 times when full"
    pub fn says(&self) -> String {
        let n = |x: f64| fmt_num(Some(x.round()), 0);
        let secs = format!("{} second{}", self.secs, if self.secs == 1.0 { "" } else { "s" });
        let times = match self.uses() {
            0.0 => "never, for lack of charges".to_string(),
            1.0 => "once when full".to_string(),
            u => format!("{u} times when full"),
        };
        if self.kind == Kind::Charm {
            let extra: Vec<String> = [(self.life, "life"), (self.mana, "mana"), (self.guard, "guard")].iter().filter(|x| x.0 > 0.0).map(|x| format!("{} {}", n(x.0), x.1)).collect();
            let extra = if extra.is_empty() { String::new() } else { format!(" and {}", crate::assess::list(&extra)) };
            return format!("{secs}{extra}, {times}");
        }
        let (what, at) = (self.kind.word(), self.amount * self.instant);
        let gives = if self.instant >= 1.0 {
            format!("{} {what} at once", n(self.amount))
        } else if at > 0.0 {
            format!("{} {what}, {} of it at once and the rest over {secs}", n(self.amount), n(at))
        } else {
            format!("{} {what} over {secs}", n(self.amount))
        };
        format!("{gives}, {times}")
    }
}

/// A flask or charm that was checked. `kind` None: it can't be said which is better.
pub struct FlaskCheck {
    pub kind: Option<VerdictKind>,
    pub line: String,
    /// how much better or worse all in all: (83.0, "mana recovery")
    pub overall: Option<(f64, &'static str)>,
    /// what differs most: (35.0, "life in the first 2 seconds")
    pub changes: Vec<(f64, String)>,
    /// what to know before you use it
    pub notes: Vec<String>,
}
impl FlaskCheck {
    fn unsure(line: String) -> FlaskCheck {
        FlaskCheck { kind: None, line, overall: None, changes: vec![], notes: vec![] }
    }
    /// As stored for the lists: "mana recovery +83%"
    pub fn impact(&self) -> String {
        self.overall.map(|(p, what)| format!("{what} {}%", signed(p, 0))).unwrap_or_else(|| "no real change".into())
    }
}

/// The flasks and charms you have on you.
pub fn worn(misc: &Misc) -> Vec<Flask> {
    let Some(ch) = character_json() else { return vec![] };
    ch["equipment"].as_array().into_iter().flatten().filter(|i| i["inventoryId"] == "Flask").filter_map(|i| Flask::read(&api_item_text(i)?, misc)).collect()
}
/// Your life and mana when full.
fn pools(a: &Analysis) -> (f64, f64) {
    let s = &a.you().state.stats;
    let of = |k: &str| s.get(&format!("{k}Unreserved")).filter(|x| *x > 0.0).unwrap_or(s.g(k));
    (of("Life"), of("Mana"))
}
/// How many times as good `new` is.
fn ratio(new: &Flask, have: &Flask, (life, mana): (f64, f64)) -> f64 {
    new.worth(life, mana) / have.worth(life, mana).max(1e-6)
}

/// None when it's neither a flask nor a charm.
pub fn check(item: &ItemSummary, raw: &str, a: &Analysis, misc: Option<&Misc>) -> Option<FlaskCheck> {
    let is = |t: &str| item.ty == t || item.base_name.ends_with(t);
    if !is("Charm") && !is("Flask") {
        return None;
    }
    let Some((misc, new)) = misc.and_then(|m| Some((m, Flask::read(raw, m)?))) else {
        return Some(FlaskCheck::unsure("This one can't be compared yet. Try again in a moment.".into()));
    };
    let level = (item.req.level > a.level()).then_some(item.req.level);
    Some(compare(&new, &worn(misc), pools(a), level, misc))
}
/// `level`: what it needs, when that's more than you have.
fn compare(new: &Flask, worn: &[Flask], pools: (f64, f64), level: Option<f64>, misc: &Misc) -> FlaskCheck {
    let charm = new.kind == Kind::Charm;
    let mut notes = vec![];
    if new.takes > 0.0 {
        notes.push(format!("Each use takes {} of your {}.", fmt_num(Some((new.amount * new.takes).round()), 0), new.kind.other()));
    }
    // (a unique's own text is on the item)
    if !new.also.is_empty() && !new.unique {
        notes.push(format!("Not counted: {}.", new.also.join(", ")));
    }
    let does = || {
        let t = misc.utility.iter().find(|b| b.name == new.base).map(|b| b.buff_text()).filter(|t| !t.is_empty());
        t.map_or("It works by itself".into(), |t| format!("It works by itself: {t}"))
    };
    let mine: Vec<&Flask> = worn.iter().filter(|w| w.kind == new.kind && (!charm || w.base == new.base)).collect();
    // (two life flasks: the weaker one is the one to replace)
    let Some(have) = mine.into_iter().min_by(|x, y| x.worth(pools.0, pools.1).total_cmp(&y.worth(pools.0, pools.1))) else {
        let line = if charm {
            let names: Vec<String> = worn.iter().filter(|w| w.kind == Kind::Charm).map(|w| w.base.clone()).collect();
            let yours = if names.is_empty() { "You don't wear a charm that the app knows of".into() } else { format!("You wear {}", crate::assess::list(&names)) };
            format!("{}, for {}. {yours}, so it's about which danger bothers you more.", does(), new.says())
        } else {
            format!("It gives {}. Connect your account in Setup and the app compares it with yours.", new.says())
        };
        return FlaskCheck { notes, ..FlaskCheck::unsure(line) };
    };
    let verb = if charm { "It protects you for" } else { "It gives" };
    let mut line = format!("{verb} {}. Yours: {}.", new.says(), have.says());
    for (f, who) in [(new, "This one"), (have, "Yours")] {
        if f.low > 0.0 {
            line += &format!(" {who} gives {:.0}% more while you're low on {}.", f.low * 100.0, f.kind.word());
        }
    }
    let pool = if new.kind == Kind::Life { pools.0 } else { pools.1 };
    if !charm && pool > 1.0 && new.amount.min(have.amount) >= pool {
        line += &format!(" Either one fills all your {}.", new.kind.word());
    }
    if new.kind == Kind::Life && pools.0 > 0.0 && pools.0 <= 1.0 {
        return FlaskCheck::unsure("You have 1 life, so a life flask does nothing for you.".into());
    }
    if new.unique || have.unique {
        line += if new.unique { " What else a unique one does isn't in these numbers." } else { " What else yours does isn't in these numbers, because it's unique." };
        return FlaskCheck { notes, ..FlaskCheck::unsure(line) };
    }
    let pct = |x: f64, y: f64| if y > 0.0 { (x / y - 1.0) * 100.0 } else { 0.0 };
    let what = new.kind.word();
    let mut changes: Vec<(f64, String)> = if charm {
        vec![(pct(new.secs, have.secs), "duration".into())]
    } else {
        vec![(pct(new.amount * new.at_once(), have.amount * have.at_once()), format!("{what} in the first 2 seconds")), (pct(new.amount, have.amount), format!("{what} for each use"))]
    };
    changes.push((pct(new.uses(), have.uses()), "uses when full".into()));
    changes.push((pct(new.refill(), have.refill()), "refill speed".into()));
    changes.retain(|c| c.0.abs() >= 3.0);
    // (both the same number: once is enough)
    changes.dedup_by(|b, a| (a.0 - b.0).abs() < 0.5 && b.1.ends_with("for each use"));
    changes.sort_by(|x, y| y.0.abs().total_cmp(&x.0.abs()));
    changes.truncate(3);
    let r = ratio(new, have, pools);
    let kind = match r {
        r if r > 1.05 && level.is_some() => {
            line += &format!(" You need level {} for it.", level.unwrap_or_default());
            VerdictKind::KeepForLater
        }
        r if r > 1.05 => VerdictKind::Upgrade,
        r if r < 0.95 => VerdictKind::Downgrade,
        _ => VerdictKind::Sidegrade,
    };
    let overall = (kind != VerdictKind::Sidegrade).then(|| ((r - 1.0) * 100.0, match new.kind { Kind::Life => "life recovery", Kind::Mana => "mana recovery", Kind::Charm => "protection" }));
    FlaskCheck { kind: Some(kind), line, overall, changes, notes }
}

/// A base you can use now that beats a flask of yours, even without a single modifier.
#[derive(Clone, Debug)]
pub struct Bigger {
    pub kind: Kind,
    pub have: String,
    pub better: String,
    /// "gives 710 life over 5 seconds, 7 times when full. Yours: …"
    pub why: String,
    /// how many times as good
    pub times: f64,
}
pub fn bigger(a: &Analysis, misc: &Misc) -> Vec<Bigger> {
    better_bases(&worn(misc), pools(a), a.level(), misc)
}
fn better_bases(worn: &[Flask], pools: (f64, f64), level: f64, misc: &Misc) -> Vec<Bigger> {
    let mut out = vec![];
    for f in worn.iter().filter(|f| f.kind != Kind::Charm && !f.unique) {
        // (Anemic is only the base of a unique)
        let plain = misc.utility.iter().filter(|b| b.ty == "Flask" && b.req <= level && b.name != "Anemic Flask").filter_map(|b| Flask::read(&b.name, misc)).filter(|x| x.kind == f.kind);
        if let Some((x, r)) = plain.map(|x| { let r = ratio(&x, f, pools); (x, r) }).max_by(|x, y| x.1.total_cmp(&y.1)).filter(|x| x.1 > 1.1) {
            out.push(Bigger { kind: f.kind, have: f.base.clone(), better: x.base.clone(), why: format!("gives {}, even without modifiers. Yours: {}", x.says(), f.says()), times: r });
        }
    }
    out
}
/// What to look for on one, in a sentence.
pub fn good_on(kind: Kind) -> String {
    let t = match kind {
        Kind::Life => "more amount recovered, or part of the recovery applied instantly",
        Kind::Mana => "more amount recovered, more charges, or fewer charges per use",
        Kind::Charm => "a longer duration, or fewer charges per use",
    };
    format!("{} is good on it.", cap(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn misc() -> Misc {
        serde_json::from_value(serde_json::json!({ "utility": [
            { "name": "Giant Life Flask", "type": "Flask", "life": 340.0, "duration": 4.0, "req": 23.0, "chargesUsed": 10.0, "chargesMax": 75.0 },
            { "name": "Colossal Life Flask", "type": "Flask", "life": 450.0, "duration": 4.0, "req": 30.0, "chargesUsed": 10.0, "chargesMax": 75.0 },
            { "name": "Gargantuan Life Flask", "type": "Flask", "life": 710.0, "duration": 5.0, "req": 40.0, "chargesUsed": 10.0, "chargesMax": 75.0 },
            { "name": "Gargantuan Mana Flask", "type": "Flask", "mana": 185.0, "duration": 2.0, "req": 40.0, "chargesUsed": 10.0, "chargesMax": 75.0 },
            { "name": "Thawing Charm", "type": "Charm", "implicit": "Used when you become Frozen", "buff": ["Immune to Freeze"], "duration": 3.0, "req": 12.0, "chargesUsed": 40.0, "chargesMax": 40.0 },
            { "name": "Stone Charm", "type": "Charm", "duration": 3.0, "req": 12.0, "chargesUsed": 20.0, "chargesMax": 40.0 },
        ] })).unwrap()
    }
    fn item(name: &str, mods: &str) -> Flask {
        Flask::read(&format!("Rarity: Magic\n{name}\n--------\nItem Level: 40\n--------\n{mods}"), &misc()).unwrap()
    }
    fn verdict(new: &Flask, have: &Flask) -> FlaskCheck {
        compare(new, std::slice::from_ref(have), (1500.0, 400.0), None, &misc())
    }

    #[test]
    fn reads_what_the_game_shows() {
        // as copied in the game; the numbers are the game's own
        let f = Flask::read("Item Class: Life Flasks\r\nRarity: Magic\r\nAbundant Colossal Life Flask\r\n--------\r\nRecovers 720 (augmented) Life over 4 Seconds\r\nConsumes 10 of 75 Charges on use\r\nCurrently has 0 Charges\r\n--------\r\nRequires: Level 30\r\n--------\r\nItem Level: 39\r\n--------\r\n{ Prefix Modifier \"Abundant\" (Tier: 5) }\r\n60(56-60)% increased Amount Recovered\r\n--------\r\nRight click to drink. Can only hold charges while in belt. Refill at Wells or by killing monsters.", &misc()).unwrap();
        assert_eq!((f.amount.round(), f.secs, f.uses(), f.also.len()), (720.0, 4.0, 7.0, 0));
        // from the account: quality, and more charges
        let f = Flask::read("Rarity: Magic\nGargantuan Mana Flask of the Wide\n--------\nFlask\nQuality: +7%\n--------\nRequires: Level 40\n--------\nItem Level: 40\n--------\n23% increased maximum Charges\n", &misc()).unwrap();
        assert_eq!((f.amount.round(), f.secs, f.charges, f.uses()), (198.0, 2.0, 92.0, 9.0));
        let f = item("Dizzying Gargantuan Life Flask", "72% increased Life Recovered\nRemoves 15% of Life Recovered from Mana when used");
        assert_eq!((f.amount.round(), f.takes), (1221.0, 0.15));
        let f = Flask::read("Item Class: Charms\nRarity: Magic\nMistbound Thawing Charm of the Apprentice\n--------\nLasts 3 Seconds\nConsumes 33 (augmented) of 40 Charges on use\nCurrently has 0 Charges\nGrants Immunity to Freeze\n--------\nRequires: Level 20\n--------\nItem Level: 38\n--------\n{ Implicit Modifier }\nUsed when you become Frozen\n--------\n{ Prefix Modifier \"Mistbound\" (Tier: 6) }\nRecover 73(55-75) Mana when Used\n{ Suffix Modifier \"of the Apprentice\" (Tier: 6) }\n16(17-15)% reduced Charges per use\n--------\nUsed automatically when condition is met.", &misc()).unwrap();
        assert_eq!((f.kind, f.secs, f.per_use, f.mana, f.also.len()), (Kind::Charm, 3.0, 33.0, 73.0, 0));
        let f = item("Giant Life Flask", "50% increased Recovery rate\n26% of Recovery applied Instantly\nGrants 55% of Life Recovery to Minions");
        assert_eq!((f.secs, f.instant, f.also.len()), (2.7, 0.26, 1));
        assert!(Flask::read("Rarity: Rare\nDoom Loop\nIron Ring\n", &misc()).is_none());
    }
    #[test]
    fn modifiers_decide() {
        use VerdictKind::*;
        let plain = item("Colossal Life Flask", "");
        // the same base: only the modifiers differ
        let c = verdict(&item("Colossal Life Flask", "60% increased Amount Recovered"), &plain);
        assert_eq!((c.kind, c.changes.clone(), c.impact()), (Some(Upgrade), vec![(60.00000000000001, "life in the first 2 seconds".to_string())], "life recovery +60%".into()));
        assert_eq!(c.line, "It gives 720 life over 4 seconds, 7 times when full. Yours: 450 life over 4 seconds, 7 times when full.");
        // a bigger base without modifiers doesn't beat a good smaller one that heals faster
        assert_eq!(verdict(&item("Gargantuan Life Flask", ""), &item("Colossal Life Flask", "60% increased Amount Recovered\n30% reduced Charges per use")).kind, Some(Downgrade));
        // every modifier counts, and none of them for nothing
        for m in ["70% increased Recovery rate", "30% of Recovery applied Instantly", "60% increased maximum Charges", "30% reduced Charges per use", "Gains 0.25 Charges per Second", "35% Chance to gain a charge when you kill an enemy", "60% more Recovery if used while on Low Life"] {
            assert_eq!(verdict(&item("Colossal Life Flask", m), &plain).kind, Some(Upgrade), "{m}");
        }
        assert_eq!(verdict(&plain, &plain).kind, Some(Sidegrade));
        // what it takes is said, and what isn't counted too
        let c = verdict(&item("Gargantuan Life Flask", "72% increased Life Recovered\nRemoves 15% of Life Recovered from Mana when used\nRemoves Curses on use"), &plain);
        assert_eq!(c.notes, ["Each use takes 183 of your mana.", "Not counted: Removes Curses on use."]);
        // more mana than you have is worth little: more uses win
        let few = compare(&item("Gargantuan Mana Flask", "60% increased maximum Charges"), &[item("Gargantuan Mana Flask", "60% increased Amount Recovered")], (900.0, 120.0), None, &misc());
        assert!(few.kind == Some(Upgrade) && few.line.ends_with("Either one fills all your mana."), "{}", few.line);
        let c = compare(&item("Gargantuan Life Flask", ""), &[item("Giant Life Flask", "")], (1500.0, 400.0), Some(40.0), &misc());
        assert!(c.kind == Some(KeepForLater) && c.line.ends_with("You need level 40 for it."));
    }
    #[test]
    fn charms_of_the_same_kind() {
        let plain = item("Stone Charm", "");
        assert_eq!(verdict(&item("Stone Charm", "35% increased Duration"), &plain).kind, Some(VerdictKind::Upgrade));
        assert_eq!(verdict(&plain, &item("Stone Charm", "Recover 300 Life when Used")).kind, Some(VerdictKind::Downgrade));
        // another danger: your call
        let c = verdict(&item("Thawing Charm", ""), &plain);
        assert_eq!((c.kind, c.line.as_str()), (None, "It works by itself: Immune to Freeze, for 3 seconds, once when full. You wear Stone Charm, so it's about which danger bothers you more."));
    }
    #[test]
    fn a_bigger_base_has_to_beat_your_modifiers() {
        let up = |have: Flask| better_bases(&[have], (1500.0, 400.0), 45.0, &misc()).into_iter().map(|b| b.better).next();
        assert_eq!(up(item("Giant Life Flask", "")).as_deref(), Some("Gargantuan Life Flask"));
        assert_eq!(up(item("Colossal Life Flask", "70% increased Amount Recovered")), None);
    }
}
