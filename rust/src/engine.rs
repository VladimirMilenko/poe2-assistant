//! Item engine (no UI): realistic rares from real PoE2 mod tiers, best bases, runes and vendor search per slot.
//!
//! Model
//!  - Every mod line is reduced to a template ("+# to maximum Life") + value. Works for any mod in the game.
//!  - Game data (exported from Path of Building) tells us, per template, which tiers can roll on which bases at which
//!    item level. A stat's value is normalised against the best roll available on that base at your level.
//!  - Weights w(stat) come from the build: stats on the planner's gear, mod tags that match the build profile, leveling
//!    universals (life, movement speed), blended with PoB-measured weights for this character.
//!  - Resistances use a capped utility: only resistance below the cap counts.
//!  - Slot priority = U(realistic rare at your level) − U(current).
//!  - Path of Building has the last word on the rare to look for: `choose_rares` keeps the few stats it measures as useful.
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use crate::model::{Affix, BaseInfo, EngineSlot, IdealItem, ItemLayer, RuneOpt, SlotEvals, Stats};

macro_rules! re {
    ($s:expr) => {{
        static R: LazyLock<Regex> = LazyLock::new(|| Regex::new($s).unwrap());
        &*R
    }};
}

// ───────────────────────── templates ─────────────────────────

#[derive(Clone, Debug, Default)]
pub struct Templ {
    pub key: String,
    pub value: f64,
    pub lo: f64,
    pub hi: f64,
}

pub fn templ(line: &str) -> Templ {
    let range = re!(r"\((-?\d+(?:\.\d+)?)\s*[-–]\s*(-?\d+(?:\.\d+)?)\)");
    let t = range.replace_all(line, "#");
    let t = re!(r"(\d+(?:\.\d+)?)").replace_all(&t, "#");
    let mut lo = vec![];
    let mut hi = vec![];
    for c in re!(r"\((-?\d+(?:\.\d+)?)\s*[-–]\s*(-?\d+(?:\.\d+)?)\)|(\d+(?:\.\d+)?)").captures_iter(line) {
        if let Some(n) = c.get(3) {
            let v: f64 = n.as_str().parse().unwrap_or(0.0);
            lo.push(v);
            hi.push(v);
        } else {
            lo.push(c[1].parse().unwrap_or(0.0));
            hi.push(c[2].parse().unwrap_or(0.0));
        }
    }
    let key = re!(r"\s+").replace_all(&t, " ").trim().to_lowercase();
    let two = key.contains("# to #");
    let combine = |a: &[f64]| -> f64 {
        if a.is_empty() {
            0.0
        } else if a.len() >= 2 && two {
            (a[0] + a[1]) / 2.0
        } else {
            a[0]
        }
    };
    let mid: Vec<f64> = hi.iter().zip(&lo).map(|(h, l)| (h + l) / 2.0).collect();
    Templ { value: combine(&mid), lo: combine(&lo), hi: combine(&hi), key }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Res {
    pub fire: f64,
    pub cold: f64,
    pub lightning: f64,
    pub chaos: f64,
}
impl Res {
    pub fn get(&self, e: &str) -> f64 {
        match e {
            "fire" => self.fire,
            "cold" => self.cold,
            "lightning" => self.lightning,
            _ => self.chaos,
        }
    }
    fn add(&mut self, e: &str, v: f64) {
        match e {
            "fire" => self.fire += v,
            "cold" => self.cold += v,
            "lightning" => self.lightning += v,
            _ => self.chaos += v,
        }
    }
    fn set(&mut self, e: &str, v: f64) {
        match e {
            "fire" => self.fire = v,
            "cold" => self.cold = v,
            "lightning" => self.lightning = v,
            _ => self.chaos = v,
        }
    }
}
const RES4: [&str; 4] = ["fire", "cold", "lightning", "chaos"];

pub fn res_vector(key: &str, value: f64) -> Option<Res> {
    let c = re!(r"^\+?#% to (all elemental|fire|cold|lightning|chaos)(?: and (fire|cold|lightning|chaos))? resistances?$").captures(key)?;
    let mut v = Res::default();
    if &c[1] == "all elemental" {
        v.fire = value;
        v.cold = value;
        v.lightning = value;
    } else {
        v.add(&c[1], value);
        if let Some(m) = c.get(2) {
            v.add(m.as_str(), value);
        }
    }
    Some(v)
}

// ───────────────────────── game data ─────────────────────────

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RawMod {
    pub id: String,
    pub t: String,
    #[serde(default)]
    pub a: String,
    #[serde(default)]
    pub g: String,
    #[serde(default)]
    pub l: f64,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    pub x: Vec<String>,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    pub w: Vec<(String, f64)>,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    pub tg: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BaseReq {
    #[serde(default)]
    pub l: f64,
    #[serde(default)]
    pub s: f64,
    #[serde(default)]
    pub d: f64,
    #[serde(default)]
    pub i: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Armour {
    #[serde(default)]
    pub a: f64,
    #[serde(default)]
    pub e: f64,
    #[serde(default)]
    pub es: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WeaponBase {
    #[serde(default)]
    pub mn: f64,
    #[serde(default)]
    pub mx: f64,
    #[serde(default)]
    pub cr: f64,
    #[serde(default)]
    pub aps: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Base {
    pub n: String,
    pub ty: String,
    #[serde(default)]
    pub st: String,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    pub tags: Vec<String>,
    #[serde(default)]
    pub imp: String,
    #[serde(default)]
    pub req: BaseReq,
    #[serde(default)]
    pub ar: Option<Armour>,
    #[serde(default)]
    pub wp: Option<WeaponBase>,
    #[serde(skip)]
    pub tag_set: HashSet<String>,
}
impl Base {
    pub fn info(&self) -> BaseInfo {
        BaseInfo { n: self.n.clone(), ty: self.ty.clone(), st: self.st.clone(), req_level: self.req.l, imp: self.imp.clone() }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RawRune {
    pub n: String,
    pub slot: String,
    #[serde(default)]
    pub ty: String,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    pub x: Vec<String>,
    #[serde(default)]
    pub l: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DataMeta {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub built: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RawGameData {
    #[serde(default)]
    pub meta: DataMeta,
    #[serde(default)]
    pub mods: Vec<RawMod>,
    #[serde(default)]
    pub bases: Vec<Base>,
    #[serde(default)]
    pub runes: Vec<RawRune>,
}

pub struct Mod {
    pub raw: RawMod,
    pub lines: Vec<Templ>,
    pub spawnable: bool,
}
struct KeyEntry {
    mi: usize,
    l: f64,
    hi: f64,
}
pub struct Rune {
    pub raw: RawRune,
    pub lines: Vec<Templ>,
}

pub struct GameData {
    pub meta: DataMeta,
    pub mods: Vec<Mod>,
    pub bases: Vec<Base>,
    pub runes: Vec<Rune>,
    by_key: HashMap<String, Vec<KeyEntry>>,
    tags_by_key: HashMap<String, Vec<String>>,
    base_by_name: HashMap<String, usize>,
    base_names_by_len: Vec<String>,
    pub all_keys: Vec<String>,
    token_cache: Mutex<HashMap<String, String>>,
}

impl GameData {
    pub fn new(raw: RawGameData) -> GameData {
        let mut by_key: HashMap<String, Vec<KeyEntry>> = HashMap::new();
        let mut tags_by_key: HashMap<String, Vec<String>> = HashMap::new();
        let mut all_keys = vec![];
        let mods: Vec<Mod> = raw
            .mods
            .into_iter()
            .map(|m| {
                let lines: Vec<Templ> = m.x.iter().map(|x| templ(x)).collect();
                let spawnable = m.w.iter().any(|w| w.1 > 0.0);
                Mod { raw: m, lines, spawnable }
            })
            .collect();
        for (mi, m) in mods.iter().enumerate() {
            for ln in &m.lines {
                let e = by_key.entry(ln.key.clone()).or_insert_with(|| {
                    all_keys.push(ln.key.clone());
                    vec![]
                });
                e.push(KeyEntry { mi, l: m.raw.l, hi: ln.hi });
                let ts = tags_by_key.entry(ln.key.clone()).or_default();
                for t in &m.raw.tg {
                    if !ts.contains(t) {
                        ts.push(t.clone());
                    }
                }
            }
        }
        for v in by_key.values_mut() {
            v.sort_by(|a, b| a.l.partial_cmp(&b.l).unwrap_or(std::cmp::Ordering::Equal));
        }
        let mut bases = raw.bases;
        let mut base_by_name = HashMap::new();
        for (i, b) in bases.iter_mut().enumerate() {
            // (what only the Breach's Genesis Tree puts on rings and belts can't be found, bought or crafted like the rest)
            b.tag_set = b.tags.iter().filter(|t| !t.starts_with("genesis_tree")).cloned().collect();
            base_by_name.entry(b.n.to_lowercase()).or_insert(i);
        }
        let mut base_names_by_len: Vec<String> = base_by_name.keys().cloned().collect();
        base_names_by_len.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
        let runes = raw.runes.into_iter().map(|r| Rune { lines: r.x.iter().map(|x| templ(x)).collect(), raw: r }).collect();
        GameData { meta: raw.meta, mods, bases, runes, by_key, tags_by_key, base_by_name, base_names_by_len, all_keys, token_cache: Mutex::new(HashMap::new()) }
    }

    pub fn weight(&self, m: &Mod, tag_set: &HashSet<String>) -> f64 {
        for (t, w) in &m.raw.w {
            if tag_set.contains(t) {
                return *w;
            }
        }
        0.0
    }
    pub fn tags(&self, key: &str) -> &[String] {
        self.tags_by_key.get(key).map(|v| v.as_slice()).unwrap_or(&[])
    }
    /// Best roll of a template available on a base (tag set) at item level `lvl`. None tag set = any base.
    pub fn max_at(&self, key: &str, tag_set: Option<&HashSet<String>>, lvl: f64) -> Option<f64> {
        let list = self.by_key.get(key)?;
        let mut best: Option<f64> = None;
        for e in list {
            if e.l > lvl {
                break;
            }
            let m = &self.mods[e.mi];
            let ok = match tag_set {
                Some(ts) => self.weight(m, ts) > 0.0,
                None => m.spawnable,
            };
            if ok && best.map_or(true, |b| e.hi > b) {
                best = Some(e.hi);
            }
        }
        best
    }
    /// "P" / "S" for an explicit mod template (first spawnable tier found).
    pub fn affix_type(&self, key: &str) -> Option<&str> {
        self.by_key.get(key)?.iter().map(|e| self.mods[e.mi].raw.t.as_str()).find(|t| *t == "P" || *t == "S")
    }
    pub fn find_base(&self, name: &str) -> Option<usize> {
        let n = name.trim().to_lowercase();
        if n.is_empty() {
            return None;
        }
        if let Some(i) = self.base_by_name.get(&n) {
            return Some(*i);
        }
        self.base_names_by_len.iter().find(|bn| n.contains(bn.as_str())).and_then(|bn| self.base_by_name.get(bn).copied())
    }
}

// ───────────────────────── items ─────────────────────────

pub const SLOTS: [&str; 10] = ["Weapon 1", "Weapon 2", "Helmet", "Body Armour", "Gloves", "Boots", "Amulet", "Ring 1", "Ring 2", "Belt"];
pub fn is_caster(ty: &str) -> bool {
    matches!(ty, "Wand" | "Staff" | "Sceptre")
}
fn is_offhand(ty: &str) -> bool {
    matches!(ty, "Shield" | "Focus" | "Quiver")
}
pub fn is_armour(ty: &str) -> bool {
    matches!(ty, "Helmet" | "Body Armour" | "Gloves" | "Boots" | "Shield")
}
fn class_type(c: &str) -> Option<&'static str> {
    Some(match c {
        "body armours" => "Body Armour",
        "helmets" => "Helmet",
        "gloves" => "Gloves",
        "boots" => "Boots",
        "rings" => "Ring",
        "amulets" => "Amulet",
        "belts" => "Belt",
        "shields" | "bucklers" => "Shield",
        "foci" => "Focus",
        "quivers" => "Quiver",
        "wands" => "Wand",
        "staves" | "quarterstaves" => "Staff",
        "sceptres" => "Sceptre",
        "bows" => "Bow",
        "crossbows" => "Crossbow",
        "spears" => "Spear",
        "talismans" => "Talisman",
        "flails" => "Flail",
        "claws" => "Claw",
        "daggers" => "Dagger",
        "one hand maces" => "One Hand Mace",
        "two hand maces" => "Two Hand Mace",
        "one hand swords" => "One Hand Sword",
        "two hand swords" => "Two Hand Sword",
        "one hand axes" => "One Hand Axe",
        "two hand axes" => "Two Hand Axe",
        _ => return None,
    })
}
fn type_to_slot(ty: &str) -> &'static str {
    match ty {
        "Ring" => "Ring",
        "Helmet" => "Helmet",
        "Body Armour" => "Body Armour",
        "Gloves" => "Gloves",
        "Boots" => "Boots",
        "Amulet" => "Amulet",
        "Belt" => "Belt",
        t if is_offhand(t) => "Weapon 2",
        _ => "Weapon 1",
    }
}

#[derive(Clone, Debug, Default)]
pub struct ItemMod {
    pub text: String,
    pub kind: String,
    pub key: String,
    pub value: f64,
}
#[derive(Clone, Debug, Default)]
pub struct Props {
    pub phys: Option<(f64, f64)>,
    pub ele: Vec<(f64, f64)>,
    pub aps: Option<f64>,
    pub crit: Option<f64>,
}
#[derive(Clone, Debug, Default)]
pub struct Weapon {
    pub dps: f64,
}
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub rarity: String,
    pub name: String,
    pub base: String,
    pub item_class: String,
    pub req_level: Option<f64>,
    pub quality: f64,
    pub sockets: f64,
    pub props: Props,
    pub mods: Vec<ItemMod>,
    pub base_data: Option<usize>,
    pub ty: Option<String>,
    pub rune_count: usize,
    /// summed values per template key, in first-seen order
    pub stats: Vec<(String, f64)>,
    pub weapon: Option<Weapon>,
    /// ids of its prefixes and suffixes, where the text names them (items read from the account)
    pub affixes: Vec<String>,
}
impl Item {
    pub fn stat(&self, k: &str) -> f64 {
        self.stats.iter().find(|(x, _)| x == k).map(|x| x.1).unwrap_or(0.0)
    }
    pub fn has(&self, k: &str) -> bool {
        self.stats.iter().any(|(x, v)| x == k && *v != 0.0)
    }
}

const TAG_WORDS: [&str; 9] = ["implicit", "rune", "enchant", "crafted", "desecrated", "fractured", "augmented", "unmet", "veiled"];

fn resolve_ranges(line: &str, range: Option<f64>) -> String {
    let line = re!(r"(\d)\((-?\d+(?:\.\d+)?)[-–](-?\d+(?:\.\d+)?)\)").replace_all(line, "$1");
    re!(r"\((-?\d+(?:\.\d+)?)[-–](-?\d+(?:\.\d+)?)\)")
        .replace_all(&line, |c: &regex::Captures| {
            let a: f64 = c[1].parse().unwrap_or(0.0);
            let b: f64 = c[2].parse().unwrap_or(0.0);
            let v = a + (b - a) * range.unwrap_or(0.5);
            if c[1].contains('.') || c[2].contains('.') {
                format!("{v:.1}")
            } else {
                format!("{}", v.round() as i64)
            }
        })
        .into_owned()
}

fn build_mod(raw: &str, kind: &str) -> ItemMod {
    let mut tags: Vec<String> = vec![];
    let mut range = None;
    let line = re!(r"\{([^}]*)\}").replace_all(raw.trim(), |c: &regex::Captures| {
        let inner = &c[1];
        let mut p = inner.splitn(2, ':');
        let k = p.next().unwrap_or("");
        if k == "range" {
            range = p.next().and_then(|v| v.trim().parse::<f64>().ok());
        } else if TAG_WORDS.contains(&k) {
            tags.push(k.to_string());
        }
        String::new()
    });
    let line = re!(r"(?i)\s*\((implicit|rune|enchant|crafted|desecrated|fractured|augmented|veiled)\)\s*$")
        .replace(&line, |c: &regex::Captures| {
            tags.push(c[1].to_lowercase());
            String::new()
        })
        .into_owned();
    let line = resolve_ranges(&line, range).replace(['−', '–'], "-").trim().to_string();
    let mut kind = kind.to_string();
    for t in ["implicit", "rune", "enchant"] {
        if tags.iter().any(|x| x == t) {
            kind = t.to_string();
        }
    }
    let t = templ(&line);
    ItemMod { text: line, kind, key: t.key, value: t.value }
}

fn prop_re() -> &'static Regex {
    re!(r"(?i)^(Item Class|Rarity|Quality|Armour|Evasion Rating|Evasion|Energy Shield|Ward|Block chance|Spirit|Physical Damage|Elemental Damage|Fire Damage|Cold Damage|Lightning Damage|Chaos Damage|Critical Hit Chance|Attacks per Second|Reload Time|Weapon Range|Item Level|Requires|Requirements|Level|Str|Dex|Int|Sockets|Stack Size|Charm Slots|Limited to|Radius|Note|Unique ID|LevelReq|Implicits|Selected Variant|Variant|League|Source|Upgrade|Crafted|Prefix|Suffix|Catalyst\w*|Talisman Tier|Has Alt Variant\w*|\w*BasePercentile|Rune|Corrupted|Mirrored|Unidentified|Currently has)\s*:")
}
fn parse_range(s: &str) -> Option<(f64, f64)> {
    let c = re!(r"(\d+)\s*[-–]\s*(\d+)").captures(s)?;
    Some((c[1].parse().ok()?, c[2].parse().ok()?))
}
fn read_prop(item: &mut Item, k: &str, v: &str) {
    let kl = k.to_lowercase();
    let num: f64 = re!(r"[^\d.\-]").replace_all(v, "").parse().unwrap_or(f64::NAN);
    match kl.as_str() {
        "item class" => item.item_class = v.to_string(),
        "rarity" => item.rarity = v.to_uppercase(),
        "quality" => item.quality = if num.is_nan() { 0.0 } else { num },
        "requires" => {
            if let Some(c) = re!(r"(?i)Level\s*(\d+)").captures(v) {
                item.req_level = c[1].parse().ok();
            }
        }
        "level" | "levelreq" => {
            if !num.is_nan() {
                item.req_level = Some(num)
            }
        }
        "sockets" => {
            let s = v.matches('S').count() as f64;
            item.sockets = if s > 0.0 { s } else if num.is_nan() { 0.0 } else { num };
        }
        "physical damage" => item.props.phys = parse_range(v),
        "fire damage" | "cold damage" | "lightning damage" | "chaos damage" | "elemental damage" => {
            item.props.ele.extend(v.split(',').filter_map(parse_range));
        }
        "attacks per second" => item.props.aps = (!num.is_nan()).then_some(num),
        "critical hit chance" => item.props.crit = (!num.is_nan()).then_some(num),
        "rune" if v != "None" => item.rune_count += 1,
        "prefix" | "suffix" => {
            let id = v.rsplit('}').next().unwrap_or(v).trim();
            if !id.is_empty() && id != "None" {
                item.affixes.push(id.to_string());
            }
        }
        _ => {}
    }
}

fn parse_game_item(text: &str) -> Option<Item> {
    let mut item = Item { rarity: "NORMAL".into(), ..Default::default() };
    let sections: Vec<Vec<&str>> = re!(r"\n-{4,}\n?")
        .split(text)
        .map(|s| s.split('\n').map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>())
        .filter(|s: &Vec<&str>| !s.is_empty())
        .collect();
    let head = sections.first()?;
    let mut names = vec![];
    for l in head {
        if let (Some(c), true) = (re!(r"^([^:]+):\s*(.*)$").captures(l), prop_re().is_match(l)) {
            read_prop(&mut item, c[1].trim(), c[2].trim());
        } else {
            names.push(l.to_string());
        }
    }
    item.name = names.first().cloned().unwrap_or_default();
    item.base = names.get(1).or(names.first()).cloned().unwrap_or_default();
    for sec in sections.iter().skip(1) {
        let mut mods = vec![];
        let mut any_digit = false;
        for l in sec {
            if l.starts_with('{') {
                continue;
            }
            if let (Some(c), true) = (re!(r"^([^:]+):\s*(.*)$").captures(l), prop_re().is_match(l)) {
                read_prop(&mut item, c[1].trim(), c[2].trim());
                continue;
            }
            if re!(r"(?i)^(Corrupted|Unidentified|Mirrored|Unmodifiable|Sanctified)$").is_match(l) {
                continue;
            }
            if re!(r"(?i)^(Place into|Can be|Right click|Travel to|Shift click|Use this|This item|Grants Skill:)").is_match(l) {
                continue;
            }
            if l.chars().any(|c| c.is_ascii_digit()) {
                any_digit = true;
            }
            mods.push(build_mod(l, "explicit"));
        }
        if !mods.is_empty() && any_digit {
            item.mods.extend(mods);
        }
    }
    Some(item)
}

fn parse_pob_item(text: &str) -> Option<Item> {
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    let mut item = Item { rarity: "NORMAL".into(), ..Default::default() };
    let mut i = 0;
    if lines.first().map_or(false, |l| l.to_lowercase().starts_with("rarity:")) {
        item.rarity = lines[0].splitn(2, ':').nth(1).unwrap_or("").trim().to_uppercase();
        i = 1;
    }
    let mut names = vec![];
    while i < lines.len() && names.len() < 2 && !prop_re().is_match(lines[i]) && !lines[i].starts_with('{') {
        names.push(lines[i].to_string());
        i += 1;
        if item.rarity == "NORMAL" || item.rarity == "MAGIC" {
            break;
        }
    }
    item.name = names.first().cloned().unwrap_or_default();
    item.base = names.get(1).or(names.first()).cloned().unwrap_or_default();
    let mut implicits = 0i64;
    while i < lines.len() {
        let l = lines[i];
        i += 1;
        if let (Some(c), true) = (re!(r"^([^:]+):\s*(.*)$").captures(l), prop_re().is_match(l)) {
            if c[1].trim().eq_ignore_ascii_case("implicits") {
                implicits = c[2].trim().parse().unwrap_or(0);
                continue;
            }
            read_prop(&mut item, c[1].trim(), c[2].trim());
            continue;
        }
        if re!(r"(?i)^(Corrupted|Mirrored|Sanctified)$").is_match(l) {
            continue;
        }
        if re!(r"(?i)^Grants Skill:").is_match(&re!(r"\{[^}]*\}").replace_all(l, "")) {
            if implicits > 0 {
                implicits -= 1;
            }
            continue;
        }
        let kind = if implicits > 0 { "implicit" } else { "explicit" };
        if implicits > 0 {
            implicits -= 1;
        }
        item.mods.push(build_mod(l, kind));
    }
    Some(item)
}

fn finish_item(mut item: Item, gd: &GameData) -> Item {
    let b = gd.find_base(&item.base).or_else(|| gd.find_base(&item.name));
    item.base_data = b;
    item.ty = match b {
        Some(i) => Some(gd.bases[i].ty.clone()),
        None => class_type(&item.item_class.to_lowercase()).map(String::from),
    };
    item.rune_count = item.rune_count.max(item.mods.iter().filter(|m| m.kind == "rune").count());
    if item.sockets == 0.0 && item.rune_count > 0 {
        item.sockets = item.rune_count as f64;
    }
    let mut stats: Vec<(String, f64)> = vec![];
    for m in &item.mods {
        if m.key.is_empty() {
            continue;
        }
        match stats.iter_mut().find(|(k, _)| *k == m.key) {
            Some(s) => s.1 += m.value,
            None => stats.push((m.key.clone(), m.value)),
        }
    }
    item.stats = stats;
    item.weapon = weapon_stats(&item, b.map(|i| &gd.bases[i]));
    item
}

fn weapon_stats(item: &Item, b: Option<&Base>) -> Option<Weapon> {
    let p = &item.props;
    if let Some(aps) = p.aps {
        if p.phys.is_some() || !p.ele.is_empty() {
            let pd = p.phys.map(|(a, b)| (a + b) / 2.0).unwrap_or(0.0);
            let ed: f64 = p.ele.iter().map(|(a, b)| (a + b) / 2.0).sum();
            return Some(Weapon { dps: r1((pd + ed) * aps) });
        }
    }
    let wp = b?.wp.as_ref()?;
    if wp.aps == 0.0 {
        return None;
    }
    let phys_inc = item.stat("#% increased physical damage");
    let flat_phys = item.stat("adds # to # physical damage");
    let ele: f64 = ["fire", "cold", "lightning", "chaos"].iter().map(|e| item.stat(&format!("adds # to # {e} damage"))).sum();
    let aps = wp.aps * (1.0 + item.stat("#% increased attack speed") / 100.0);
    let phys = ((wp.mn + wp.mx) / 2.0 + flat_phys) * (1.0 + (phys_inc + item.quality) / 100.0);
    Some(Weapon { dps: r1((phys + ele) * aps) })
}
fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

pub fn parse_item(text: &str, gd: &GameData) -> Option<Item> {
    let t = text.replace('\r', "");
    let t = t.trim();
    if t.is_empty() {
        return None;
    }
    let game = re!(r"(?im)^Item Class:").is_match(t) || re!(r"\n-{4,}\n").is_match(t);
    let item = if game { parse_game_item(t) } else { parse_pob_item(t) }?;
    Some(finish_item(item, gd))
}

// ───────────────────────── profile & weights ─────────────────────────

const ELEMENTS: [&str; 5] = ["fire", "cold", "lightning", "chaos", "physical"];
fn generic_tag(t: &str) -> bool {
    matches!(
        t,
        "damage" | "elemental" | "resource" | "defences" | "attribute" | "drop" | "has_attack_mod" | "mutatedunique_vaal" | "blue_herring" | "chaos_warband" | "skill"
            | "resistance" | "elemental_resistance" | "fire_resistance" | "cold_resistance" | "lightning_resistance" | "chaos_resistance"
    )
}
fn skill_words() -> &'static [(Regex, &'static str)] {
    static W: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
        [
            (r"(?i)fire|flame|burn|ignit|incin|solar|ember|volcan|magma|molten|ash|pyre|infern", "fire"),
            (r"(?i)ice|frost|cold|glacial|freez|chill|winter|hail|snow|frozen", "cold"),
            (r"(?i)lightning|spark|\barc\b|storm|shock|thunder|galvanic|volt|electr|tempest|static", "lightning"),
            (r"(?i)chaos|poison|toxic|vile|plague|blight|wither|despair|venom|gas|contagion|essence drain|hex", "chaos"),
            (r"(?i)bone|slam|strike|cleave|bleed|impale|physical|shatter", "physical"),
            (r"(?i)skelet|zombie|minion|spectre|summon|raise|companion|command", "minion"),
        ]
        .into_iter()
        .map(|(r, t)| (Regex::new(r).unwrap(), t))
        .collect()
    });
    &W
}

#[derive(Default, Clone, Copy)]
struct Defence {
    armour: f64,
    evasion: f64,
    es: f64,
}
pub struct Profile {
    pub archetype: String,
    pub elements: Vec<String>,
    tag_profile: HashMap<String, f64>,
    target_all: HashSet<String>,
    target_by_slot: HashMap<String, HashSet<String>>,
    defence: Defence,
}

fn derive_profile(gd: &GameData, targets: &BTreeMap<String, Item>, main: &str, gem_names: &[String], current_weapon: Option<&Item>) -> Profile {
    let mut prof: HashMap<String, f64> = HashMap::new();
    let mut add = |t: &str, v: f64| *prof.entry(t.to_string()).or_insert(0.0) += v;
    let mut target_all = HashSet::new();
    let mut target_by_slot: HashMap<String, HashSet<String>> = HashMap::new();
    for (sl, it) in targets {
        let ts = target_by_slot.entry(sl.clone()).or_default();
        for (k, _) in &it.stats {
            target_all.insert(k.clone());
            ts.insert(k.clone());
            if res_vector(k, 1.0).is_some() {
                continue;
            }
            for t in gd.tags(k) {
                add(t, 1.0);
            }
        }
    }
    for (re, t) in skill_words() {
        if re.is_match(main) {
            add(t, 6.0);
        }
        for g in gem_names {
            if re.is_match(g) {
                add(t, 1.0);
            }
        }
    }
    let w1 = targets.get("Weapon 1").or(current_weapon);
    let w_type = w1.and_then(|w| w.ty.clone());
    let p = |k: &str| prof.get(k).copied().unwrap_or(0.0);
    let mut spell = p("caster") + p("caster_damage");
    let mut attack = p("attack");
    let mut minion = p("minion") * 1.5;
    if let Some(wt) = &w_type {
        let warstaff = w1.and_then(|w| w.base_data).map_or(false, |i| gd.bases[i].st == "Warstaff");
        if is_caster(wt) && !warstaff {
            spell += 4.0
        } else {
            attack += 6.0
        }
    }
    if re!(r"(?i)arrow|shot|strike|slam|bolt(s)? |rounds|volley|palm|cleave|lance|spear|leap").is_match(main) && !re!(r"(?i)frostbolt").is_match(main) {
        attack += 6.0;
    }
    if re!(r"(?i)skelet|zombie|minion|spectre|summon|raise|companion").is_match(main) {
        minion += 10.0;
    }
    let archetype = if minion > spell.max(attack) {
        "minion"
    } else if attack > spell {
        "attack"
    } else if spell > 0.0 {
        "spell"
    } else {
        "generic"
    };
    let mut elems: Vec<(&str, f64)> = ELEMENTS.iter().map(|e| (*e, p(e))).filter(|x| x.1 > 0.0).collect();
    elems.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    let top = elems.first().map(|x| x.1).unwrap_or(0.0);
    let elements: Vec<String> = elems.iter().filter(|x| x.1 >= top * 0.35).map(|x| x.0.to_string()).take(3).collect();
    let max_p = prof.iter().filter(|(t, _)| !generic_tag(t)).map(|(_, v)| *v).fold(1.0, f64::max);
    let tag_profile = prof.iter().map(|(t, v)| (t.clone(), (v / max_p).min(1.0))).collect();
    let mut defence = Defence::default();
    for sl in ["Helmet", "Body Armour", "Gloves", "Boots"] {
        if let Some(ar) = targets.get(sl).and_then(|t| t.base_data).and_then(|i| gd.bases[i].ar.as_ref()) {
            if ar.a > 0.0 {
                defence.armour += 1.0
            }
            if ar.e > 0.0 {
                defence.evasion += 1.0
            }
            if ar.es > 0.0 {
                defence.es += 1.0
            }
        }
    }
    Profile { archetype: archetype.into(), elements, tag_profile, target_all, target_by_slot, defence }
}

fn stat_weight(gd: &GameData, key: &str, slot: &str, p: &Profile, ai: Option<&HashMap<String, f64>>) -> f64 {
    if res_vector(key, 1.0).is_some() {
        return 0.0;
    }
    let tags = gd.tags(key);
    let has = |t: &str| tags.iter().any(|x| x == t);
    let mut w = 0.5;
    if p.target_all.contains(key) {
        w += 4.0;
    }
    let ts = p.target_by_slot.get(slot).or_else(|| match slot {
        "Ring 2" => p.target_by_slot.get("Ring 1"),
        "Ring 1" => p.target_by_slot.get("Ring 2"),
        _ => None,
    });
    if ts.map_or(false, |s| s.contains(key)) {
        w += 2.0;
    }
    let interest: Vec<&String> = tags.iter().filter(|t| !generic_tag(t)).collect();
    if !interest.is_empty() {
        w += 4.0 * interest.iter().map(|t| p.tag_profile.get(*t).copied().unwrap_or(0.0)).sum::<f64>() / interest.len() as f64;
    }
    let a = p.archetype.as_str();
    let key_elems: Vec<&str> = ELEMENTS.iter().filter(|e| has(e)).copied().collect();
    let elem_ok = key_elems.is_empty() || p.elements.is_empty() || key_elems.iter().any(|e| p.elements.iter().any(|x| x == e));
    if a == "spell" && has("gem") && has("caster") && elem_ok {
        w = f64::max(w, 9.0);
    }
    if a == "minion" && has("gem") && has("minion") {
        w = f64::max(w, 9.0);
    }
    let caster = has("caster") || has("caster_damage") || has("caster_speed") || has("caster_critical");
    if caster && a != "spell" && !(a == "minion" && has("minion")) {
        w *= 0.3;
    }
    if has("attack") && a != "attack" && a != "generic" {
        w *= 0.3;
    }
    if has("minion") && a != "minion" {
        w *= 0.2;
    }
    if (has("damage") || has("gem") || has("ailment")) && !elem_ok {
        w *= 0.3;
    }
    match key {
        "+# to maximum life" => w = w.max(8.0),
        "#% increased maximum life" => w = w.max(6.0),
        "#% increased movement speed" => w = w.max(9.0),
        "+# to maximum mana" if a == "spell" => w = w.max(3.0),
        "+# to spirit" if a == "minion" => w = w.max(7.0),
        _ => {}
    }
    let d = p.defence;
    let dsum = d.armour + d.evasion + d.es;
    if dsum > 0.0 {
        if has("energy_shield") && !has("life") {
            w = w.max(1.0 + 5.0 * d.es / dsum);
        }
        if has("armour") && !has("life") {
            w = w.max(1.0 + 3.0 * d.armour / dsum);
        }
        if has("evasion") && !has("life") {
            w = w.max(1.0 + 3.0 * d.evasion / dsum);
        }
    }
    if has("attribute") {
        w = w.max(1.5);
    }
    if has("drop") {
        w = w.min(1.0);
    }
    w = w.min(10.0);
    if let Some(v) = ai.and_then(|ai| ai.get(key)) {
        w = 0.7 * v + 0.3 * w;
    }
    w
}

// ───────────────────────── math ─────────────────────────

const RES_CAP: f64 = 75.0;
const W_ELE_RES: f64 = 9.0;
const PER_RES: f64 = 30.0;

fn res_totals<'a>(gear: impl Iterator<Item = &'a Item>, penalty: f64) -> Res {
    let mut t = Res { fire: -penalty, cold: -penalty, lightning: -penalty, chaos: -penalty };
    for it in gear {
        for (k, v) in &it.stats {
            if let Some(r) = res_vector(k, *v) {
                for e in RES4 {
                    t.add(e, r.get(e));
                }
            }
        }
    }
    t
}
fn res_utility(t: &Res, level: f64) -> f64 {
    let wc = if level >= 40.0 { 3.0 } else { 1.5 };
    let mut u = 0.0;
    for e in ["fire", "cold", "lightning"] {
        let v = t.get(e);
        u += W_ELE_RES * v.min(RES_CAP).max(0.0) / PER_RES + 0.05 * (v - RES_CAP).max(0.0) / PER_RES;
    }
    u + wc * t.chaos.min(RES_CAP).max(0.0) / PER_RES
}

struct Ctx<'a> {
    gd: &'a GameData,
    p: Profile,
    level: f64,
    ai: Option<&'a HashMap<String, f64>>,
    cache: std::cell::RefCell<HashMap<(String, String), f64>>,
}
impl Ctx<'_> {
    fn w(&self, key: &str, slot: &str) -> f64 {
        let k = (slot.to_string(), key.to_string());
        if let Some(v) = self.cache.borrow().get(&k) {
            return *v;
        }
        let w = stat_weight(self.gd, key, slot, &self.p, self.ai);
        self.cache.borrow_mut().insert(k, w);
        w
    }
    fn reference(&self, key: &str, tags: Option<&HashSet<String>>) -> Option<f64> {
        let lvl = self.level.max(1.0);
        self.gd.max_at(key, tags, lvl).or_else(|| self.gd.max_at(key, None, lvl)).or_else(|| self.gd.max_at(key, None, 100.0))
    }
}

fn attack_weapon_item(ctx: &Ctx, item: &Item, slot: &str) -> bool {
    let warstaff = item.base_data.map_or(false, |i| ctx.gd.bases[i].st == "Warstaff");
    (slot == "Weapon 1" && ctx.p.archetype == "attack" && item.ty.as_deref().map_or(false, |t| !is_caster(t))) || (warstaff && ctx.p.archetype == "attack")
}

/// Value of an item's own stats (no resistances), plus a base quality term.
fn item_value(ctx: &Ctx, item: Option<&Item>, slot: &str, ideal_base: Option<usize>) -> f64 {
    let Some(item) = item else { return 0.0 };
    let tags = item.base_data.or(ideal_base).map(|i| &ctx.gd.bases[i].tag_set);
    let aw = attack_weapon_item(ctx, item, slot);
    let mut total = 0.0;
    for (k, v) in &item.stats {
        if res_vector(k, 1.0).is_some() {
            continue;
        }
        let mut w = ctx.w(k, slot);
        if w == 0.0 {
            continue;
        }
        let n = match ctx.reference(k, tags) {
            Some(r) if r != 0.0 => (v / r).min(1.5),
            Some(_) => 0.0,
            None => 0.6,
        };
        if n <= 0.0 {
            continue;
        }
        if aw && re!(r"^(#% increased physical damage|adds # to # \w+ damage|#% increased attack speed)$").is_match(k) {
            w *= 0.3;
        }
        total += w * n;
    }
    total + base_quality(ctx, item, slot, aw)
}

fn best_bases(ctx: &Ctx, slot: &str, ty: &str, sub: Option<&str>) -> Vec<usize> {
    let gd = ctx.gd;
    let mut list: Vec<usize> = (0..gd.bases.len())
        .filter(|&i| {
            let b = &gd.bases[i];
            b.ty == ty && b.req.l <= ctx.level && !re!(r"(?i)Runeforged|Verisium").is_match(&format!("{} {}", b.n, b.tags.join(" ")))
        })
        .collect();
    if let Some(s) = sub {
        let f: Vec<usize> = list.iter().copied().filter(|&i| gd.bases[i].st == s).collect();
        if !f.is_empty() {
            list = f;
        }
    }
    let first = list.first().map(|&i| &gd.bases[i]);
    let score = |i: usize| -> f64 {
        let b = &gd.bases[i];
        if first.map_or(false, |f| f.wp.is_some()) && !is_caster(ty) {
            b.wp.as_ref().map_or(0.0, |w| (w.mn + w.mx) / 2.0 * w.aps)
        } else if is_caster(ty) || ty == "Focus" {
            let blocked = ctx.p.archetype == "spell" && ctx.p.elements.iter().any(|e| b.tag_set.contains(&format!("no_{e}_spell_mods")));
            (if blocked { -100.0 } else { 0.0 }) + b.req.l + implicit_score(ctx, b, slot)
        } else if first.map_or(false, |f| f.ar.is_some()) {
            b.ar.as_ref().map_or(0.0, |a| a.a + a.e + a.es * 2.0) + implicit_score(ctx, b, slot) * 5.0
        } else {
            implicit_score(ctx, b, slot) * 10.0 + b.req.l * 0.01
        }
    };
    let mut scored: Vec<(usize, f64)> = list.into_iter().map(|i| (i, score(i))).collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().map(|x| x.0).collect()
}
fn implicit_score(ctx: &Ctx, b: &Base, slot: &str) -> f64 {
    if b.imp.is_empty() {
        return 0.0;
    }
    let t = templ(&b.imp);
    if let Some(rv) = res_vector(&t.key, t.value) {
        return (rv.fire + rv.cold + rv.lightning) / PER_RES * W_ELE_RES * 0.5;
    }
    let r = ctx.reference(&t.key, None).filter(|r| *r != 0.0).unwrap_or(if t.value != 0.0 { t.value } else { 1.0 });
    ctx.w(&t.key, slot) * (t.value / r).min(1.0)
}

fn base_quality(ctx: &Ctx, item: &Item, slot: &str, attack_weapon: bool) -> f64 {
    let Some(bi) = item.base_data else { return 0.0 };
    let b = &ctx.gd.bases[bi];
    if attack_weapon {
        if let Some(wpn) = &item.weapon {
            let best = best_bases(ctx, slot, &b.ty, Some(&b.st)).first().copied().unwrap_or(bi);
            let wp = ctx.gd.bases[best].wp.clone().unwrap_or_default();
            let best_dps = (wp.mn + wp.mx) / 2.0 * wp.aps * 1.9; // a decent rare roughly doubles base dps
            return 14.0 * (wpn.dps / best_dps.max(1.0)).min(1.5);
        }
    }
    if let (Some(ar), true) = (&b.ar, is_armour(&b.ty)) {
        let Some(bb) = best_bases(ctx, slot, &b.ty, Some(&b.st)).first().copied() else { return 0.0 };
        let top = ctx.gd.bases[bb].ar.as_ref().map_or(0.0, |a| a.a + a.e + a.es);
        let cur = ar.a + ar.e + ar.es;
        return 2.0 * (cur / top.max(1.0)).min(1.2);
    }
    0.0
}

struct Cand {
    mi: usize,
    base_value: f64,
    value: f64,
    res: Vec<Res>,
}

fn res_points(rv: &Res, need: &Res, lvl: f64) -> f64 {
    let mut pts = 0.0;
    for e in RES4 {
        let v = rv.get(e);
        if v == 0.0 {
            continue;
        }
        let useful = v.min(need.get(e)).max(0.0);
        let w = if e == "chaos" { if lvl >= 40.0 { 3.0 } else { 1.5 } } else { W_ELE_RES };
        pts += w * useful / PER_RES + 0.05 * (v - useful) / PER_RES;
    }
    pts
}

/// The stats worth trying on a rare for this slot: the best prefixes and suffixes from the real mod pool at your level.
fn ideal_rare(ctx: &Ctx, slot: &str, base: usize, need: Res) -> (f64, Vec<(usize, f64)>) {
    let gd = ctx.gd;
    let lvl = ctx.level;
    let b = &gd.bases[base];
    let tags = &b.tag_set;
    let mut groups: HashMap<&str, usize> = HashMap::new();
    let mut order: Vec<&str> = vec![];
    for (mi, m) in gd.mods.iter().enumerate() {
        if m.raw.l > lvl || gd.weight(m, tags) <= 0.0 {
            continue;
        }
        let g = m.raw.g.as_str();
        match groups.get(g) {
            Some(&cur) if gd.mods[cur].raw.l >= m.raw.l => {}
            Some(_) => {
                groups.insert(g, mi);
            }
            None => {
                order.push(g);
                groups.insert(g, mi);
            }
        }
    }
    let attack_weapon = slot == "Weapon 1" && ctx.p.archetype == "attack" && (!is_caster(&b.ty) || b.st == "Warstaff");
    let mut cands: Vec<Cand> = order
        .iter()
        .map(|g| {
            let mi = groups[g];
            let m = &gd.mods[mi];
            let mut val = 0.0;
            let mut res = vec![];
            for ln in &m.lines {
                let roll = ln.lo + (ln.hi - ln.lo) * 0.7;
                if let Some(rv) = res_vector(&ln.key, roll) {
                    res.push(rv);
                } else {
                    let mut w = ctx.w(&ln.key, slot);
                    let r = ctx.reference(&ln.key, Some(tags)).filter(|r| *r != 0.0).unwrap_or(if ln.hi != 0.0 { ln.hi } else { 1.0 });
                    if attack_weapon && re!(r"^(#% increased physical damage|#% increased attack speed)$").is_match(&ln.key) {
                        w = w.max(9.0);
                    }
                    if let Some(c) = re!(r"^adds # to # (\w+) damage$").captures(&ln.key) {
                        let el = &c[1];
                        // flat damage on the weapon only matters for elements the build uses (physical always helps attacks)
                        if attack_weapon && (el == "physical" || ctx.p.elements.is_empty() || ctx.p.elements.iter().any(|x| x == el)) {
                            w = w.max(9.0);
                        }
                    }
                    val += w * (roll / r).min(1.5);
                }
            }
            let rp: f64 = res.iter().map(|rv| res_points(rv, &need, lvl)).sum();
            Cand { mi, base_value: val, value: val + rp, res }
        })
        .collect();
    let mut chosen: Vec<(usize, f64)> = vec![];
    for t in ["P", "S"] {
        let mut local_need = need;
        let mut pool: Vec<&mut Cand> = cands.iter_mut().filter(|c| gd.mods[c.mi].raw.t == t).collect();
        for _ in 0..SHORTLIST {
            if pool.is_empty() {
                break;
            }
            // re-score resistances against the remaining need so we don't stack res past the cap
            for c in pool.iter_mut() {
                if !c.res.is_empty() {
                    c.value = c.base_value + c.res.iter().map(|rv| res_points(rv, &local_need, lvl)).sum::<f64>();
                }
            }
            let (bi, _) = pool.iter().enumerate().fold((0usize, f64::MIN), |acc, (i, c)| if c.value > acc.1 { (i, c.value) } else { acc });
            let best = pool.remove(bi);
            if best.value <= 0.05 {
                break;
            }
            for rv in &best.res {
                for e in RES4 {
                    local_need.set(e, (local_need.get(e) - rv.get(e)).max(0.0));
                }
            }
            chosen.push((best.mi, best.value));
        }
    }
    let mut total: f64 = chosen.iter().map(|c| c.1).sum();
    if attack_weapon && b.wp.is_some() {
        total += 14.0; // ideal weapon dps term ≈ 1.0
    } else if b.ar.is_some() && is_armour(&b.ty) {
        total += 2.0;
    }
    (total, chosen)
}

fn rune_options(ctx: &Ctx, item: &Item, slot: &str, need: &Res) -> Vec<RuneOpt> {
    let Some(bi) = item.base_data else { return vec![] };
    let b = &ctx.gd.bases[bi];
    let ty = b.ty.to_lowercase();
    let is_w = slot == "Weapon 1" || (slot == "Weapon 2" && !is_armour(&b.ty) && b.ty != "Focus");
    let mut keys = vec![ty.clone()];
    if is_armour(&b.ty) {
        keys.push("armour".into());
    }
    if is_w {
        keys.push(if is_caster(&b.ty) { "caster".into() } else { "weapon".into() });
    }
    if b.st == "Warstaff" {
        keys.push("quarterstaff".into());
        keys.push("weapon".into());
    }
    let mut best: Vec<(RuneOpt, f64)> = vec![];
    for r in &ctx.gd.runes {
        if r.raw.l > ctx.level || !keys.contains(&r.raw.slot) || (r.raw.ty != "Rune" && r.raw.ty != "SoulCore") {
            continue;
        }
        let mut v = 0.0;
        for ln in &r.lines {
            if let Some(rv) = res_vector(&ln.key, ln.value) {
                for e in RES4 {
                    let x = rv.get(e);
                    if x != 0.0 {
                        v += (if e == "chaos" { 1.5 } else { W_ELE_RES }) * x.min(need.get(e)) / PER_RES;
                    }
                }
            } else {
                let rf = ctx.reference(&ln.key, Some(&b.tag_set)).filter(|r| *r != 0.0).unwrap_or(if ln.value != 0.0 { ln.value } else { 1.0 });
                v += ctx.w(&ln.key, slot) * (ln.value / rf).min(1.5);
            }
        }
        let specific = r.raw.slot == ty;
        let opt = RuneOpt { name: r.raw.n.clone(), text: r.raw.x.join(" / "), level: r.raw.l };
        match best.iter_mut().find(|x| x.0.name == r.raw.n) {
            Some(cur) => {
                if v > cur.1 || (v == cur.1 && specific) {
                    *cur = (opt, v);
                }
            }
            None => best.push((opt, v)),
        }
    }
    best.retain(|x| x.1 > 0.3);
    best.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    best.into_iter().take(3).map(|x| x.0).collect()
}

// ───────────────────────── vendor search tokens ─────────────────────────

fn is_stop(w: &str) -> bool {
    matches!(w, "to" | "of" | "the" | "a" | "an" | "with" | "and" | "for" | "all" | "#")
}
/// Shortest word sequence of the mod text that rarely matches other mods (fewest collisions, then shortest).
fn search_token(gd: &GameData, key: &str) -> String {
    if let Some(t) = gd.token_cache.lock().unwrap().get(key) {
        return t.clone();
    }
    // Words as they appear in game text; a token may not span a number ("adds 1 to 3 lightning" can't match "adds to lightning").
    let k = key.replace('%', " ");
    let words: Vec<&str> = k.split_whitespace().collect();
    let mut best: Option<(String, usize)> = None;
    for len in 1..=words.len().min(4) {
        for i in 0..=(words.len() - len) {
            let seq = &words[i..i + len];
            if seq.iter().any(|w| w.contains('#') || w.contains('+')) {
                continue;
            }
            if is_stop(seq[0]) || is_stop(seq[seq.len() - 1]) {
                continue;
            }
            let c = seq.join(" ");
            if c.len() < 5 || (len == 1 && c.len() < 8) {
                continue;
            }
            let mut coll = 0;
            for other in &gd.all_keys {
                if coll >= 50 {
                    break;
                }
                if other != key && other.contains(&c) {
                    coll += 1;
                }
            }
            let score = coll * 12 + c.len();
            if best.as_ref().map_or(true, |b| score < b.1) {
                best = Some((c, score));
            }
        }
    }
    let tok = best.map(|b| b.0).unwrap_or_else(|| words.iter().filter(|w| !is_stop(w) && !w.contains('#') && !w.contains('+')).copied().collect::<Vec<_>>().join(" "));
    gd.token_cache.lock().unwrap().insert(key.to_string(), tok.clone());
    tok
}
fn vendor_regex(gd: &GameData, keys: &[String], max: usize) -> String {
    let mut toks: Vec<String> = vec![];
    for k in keys {
        let t = search_token(gd, k);
        if !t.is_empty() && !toks.contains(&t) {
            toks.push(t);
        }
    }
    let mut out = String::new();
    for t in toks {
        let n = if out.is_empty() { t.clone() } else { format!("{out}|{t}") };
        if n.len() + 2 <= max {
            out = n;
        }
    }
    if out.is_empty() {
        String::new()
    } else {
        format!("\"{out}\"")
    }
}

// ───────────────────────── analysis ─────────────────────────

fn slot_importance(s: &str) -> f64 {
    match s {
        "Weapon 1" => 1.8,
        "Body Armour" | "Boots" => 1.1,
        "Amulet" => 1.05,
        "Belt" => 0.9,
        _ => 1.0,
    }
}
fn default_type(s: &str) -> Option<&'static str> {
    Some(match s {
        "Helmet" => "Helmet",
        "Body Armour" => "Body Armour",
        "Gloves" => "Gloves",
        "Boots" => "Boots",
        "Amulet" => "Amulet",
        "Ring 1" | "Ring 2" => "Ring",
        "Belt" => "Belt",
        _ => return None,
    })
}
fn profile_sub_type(p: &Profile) -> Option<String> {
    let d = p.defence;
    let mut s = vec![];
    if d.armour > 0.0 {
        s.push("Armour")
    }
    if d.evasion > 0.0 {
        s.push("Evasion")
    }
    if d.es > 0.0 {
        s.push("Energy Shield")
    }
    match s.len() {
        0 => None,
        1 => Some(s[0].into()),
        _ => Some(s[..2].join("/")),
    }
}

/// Prefixes and suffixes to try, each.
const SHORTLIST: usize = 6;
/// A good rare found while levelling has about this many stats that count.
const USEFUL: usize = 4;
/// An item has at most this many prefixes, and as many suffixes.
const PER_KIND: usize = 3;
/// A stat worth less than this (about 0.4% damage) doesn't count.
const COUNTS: f64 = 0.004;

/// Path of Building item text of a rare: rolls at 70% of their range.
pub fn rare_text(base: &BaseInfo, affixes: &[&Affix], level: f64) -> String {
    let mut l = vec!["Rarity: RARE".to_string(), "Realistic Rare".into(), base.n.clone(), format!("Item Level: {}", level.max(1.0) as i64)];
    if !base.imp.is_empty() {
        l.push("Implicits: 1".into());
        l.push(format!("{{range:{}}}{}", implicit_roll(&base.imp, level), base.imp));
    }
    for a in affixes {
        l.extend(a.text.split(" / ").map(|t| format!("{{range:0.7}}{t}")));
    }
    l.join("\n")
}
/// An implicit rolls in the middle; a skill that comes with an item is about as high as the level lets it be.
fn implicit_roll(imp: &str, level: f64) -> f64 {
    const NEEDS: [f64; 19] = [3.0, 6.0, 10.0, 14.0, 18.0, 22.0, 26.0, 31.0, 36.0, 41.0, 46.0, 52.0, 58.0, 64.0, 66.0, 72.0, 78.0, 84.0, 90.0];
    if !imp.starts_with("Grants Skill: Level (1-20)") {
        return 0.5;
    }
    (NEEDS.iter().filter(|n| **n <= level).count() as f64 / 19.0 * 1000.0).round() / 1000.0
}
pub fn ideal_text(i: &IdealItem, level: f64) -> String {
    rare_text(&i.base, &i.affixes.iter().collect::<Vec<_>>(), level)
}
/// The rare without each of its stats in turn.
pub fn without_each(i: &IdealItem, level: f64) -> Vec<String> {
    (0..i.affixes.len()).map(|k| rare_text(&i.base, &i.affixes.iter().enumerate().filter(|x| x.0 != k).map(|x| x.1).collect::<Vec<_>>(), level)).collect()
}
/// The stats of a rare: the ones worth most, as far as they count and fit on one item, best first. And the best one left over.
pub fn best_stats(worth: &[f64], prefix: &[bool]) -> (Vec<usize>, Option<usize>) {
    let mut by: Vec<usize> = (0..worth.len()).collect();
    by.sort_by(|a, b| worth[*b].total_cmp(&worth[*a]));
    let mut keep: Vec<usize> = vec![];
    for i in by.iter().copied() {
        let kind = keep.iter().filter(|k| prefix[**k] == prefix[i]).count();
        if keep.len() < USEFUL && kind < PER_KIND && (keep.is_empty() || worth[i] > COUNTS) {
            keep.push(i);
        }
    }
    let next = by.into_iter().find(|i| !keep.contains(i) && worth[*i] > COUNTS);
    (keep, next)
}

/// Settle the rare to look for in every slot, and measure what you wear, nothing, and that rare. Of the item engine's shortlist
/// it gets the few stats Path of Building says help this character most, the most useful first: what the app tells you to
/// look for is exactly what it measured. `measure`: calls `evaluateSlots` of the bridge.
pub fn choose_rares(measure: &dyn Fn(serde_json::Value) -> anyhow::Result<SlotEvals>, gd: Option<&GameData>, mut layer: Option<&mut ItemLayer>, level: f64, you: &crate::model::Details) -> anyhow::Result<SlotEvals> {
    use crate::brain::worth;
    // (what a bare default attack does is no reason to pick a stat)
    let idle = crate::brain::main_group(you).is_none();
    let clean = |s: Stats| if idle { crate::brain::without_damage(s) } else { s };
    let ask = |slots: serde_json::Map<String, serde_json::Value>| -> anyhow::Result<SlotEvals> {
        let mut r = measure(serde_json::json!({ "slots": slots }))?;
        r.base = clean(r.base);
        for e in r.slots.values_mut() {
            (e.empty, e.ideal) = (clean(std::mem::take(&mut e.empty)), e.ideal.take().map(clean));
            e.tries = std::mem::take(&mut e.tries).into_iter().map(|t| t.map(clean)).collect();
        }
        Ok(r)
    };
    for e in layer.iter_mut().flat_map(|l| l.slots.values_mut()) {
        e.choice = e.ideal.as_ref().map(|i| i.affixes.clone()).unwrap_or_default();
    }
    let mut ideals: Vec<(&str, &mut IdealItem)> = layer.as_mut().map(|l| l.slots.iter_mut().filter_map(|(s, e)| Some((s.as_str(), e.ideal.as_mut()?))).collect()).unwrap_or_default();
    // each stat by itself on the bare base
    let alone = ask(ideals.iter().map(|(s, i)| (s.to_string(), serde_json::json!({ "ideal": rare_text(&i.base, &[], level), "tries": i.affixes.iter().map(|a| rare_text(&i.base, &[a], level)).collect::<Vec<_>>() }))).collect())?;
    let mut sums = BTreeMap::new();
    for (slot, i) in ideals.iter_mut() {
        let Some((bare, tries)) = alone.slots.get(*slot).and_then(|e| Some((e.ideal.as_ref()?, &e.tries))) else { continue };
        let w: Vec<f64> = (0..i.affixes.len()).map(|k| tries.get(k).and_then(|s| s.as_ref()).map_or(0.0, |s| worth(s, bare))).collect();
        let (keep, next) = best_stats(&w, &i.affixes.iter().map(|a| a.ty == "Prefix").collect::<Vec<_>>());
        let next = next.map(|k| i.affixes[k].clone());
        i.affixes = keep.iter().map(|k| i.affixes[*k].clone()).collect();
        sums.insert(slot.to_string(), (bare.clone(), keep.iter().map(|k| w[*k]).sum::<f64>(), next));
    }
    // all of them together
    let mut out = ask(SLOTS.iter().map(|s| (s.to_string(), ideals.iter().find(|x| x.0 == *s).map_or(serde_json::json!({}), |x| serde_json::json!({ "ideal": ideal_text(x.1, level) })))).collect())?;
    // worth clearly less together (resistances past the cap): try the best one left over in place of each, or do with one less
    let mut swaps: BTreeMap<String, Vec<IdealItem>> = BTreeMap::new();
    for (slot, i) in ideals.iter().filter(|x| x.1.affixes.len() > 1) {
        let (Some((bare, sum, next)), Some(all)) = (sums.get(*slot), out.slots.get(*slot).and_then(|e| e.ideal.as_ref())) else { continue };
        if worth(all, bare) < 0.9 * sum {
            let without = |k: usize| i.affixes.iter().enumerate().filter(move |x| x.0 != k).map(|x| x.1).chain(next).cloned().collect::<Vec<_>>();
            let fits = |a: &Vec<Affix>| a.iter().filter(|x| x.ty == "Prefix").count() <= PER_KIND && a.iter().filter(|x| x.ty != "Prefix").count() <= PER_KIND;
            swaps.insert(slot.to_string(), (0..i.affixes.len()).map(without).filter(fits).map(|affixes| IdealItem { base: i.base.clone(), affixes }).collect());
        }
    }
    if !swaps.is_empty() {
        let r = ask(swaps.iter().map(|(s, v)| (s.clone(), serde_json::json!({ "tries": v.iter().map(|i| ideal_text(i, level)).collect::<Vec<_>>() }))).collect())?;
        for (slot, i) in ideals.iter_mut() {
            let (Some(v), Some(e), Some(t)) = (swaps.get(*slot), out.slots.get_mut(*slot), r.slots.get(*slot)) else { continue };
            let Some(now) = e.ideal.clone() else { continue };
            let best = v.iter().zip(&t.tries).filter_map(|(x, s)| Some((x, s.as_ref()?))).max_by(|x, y| worth(x.1, &now).total_cmp(&worth(y.1, &now)));
            // one stat less may cost a little: it hardly counted
            if let Some((x, s)) = best.filter(|b| worth(b.1, &now) > if b.0.affixes.len() < i.affixes.len() { -COUNTS } else { COUNTS }) {
                **i = x.clone();
                e.ideal = Some(s.clone());
            }
        }
    }
    if let (Some(gd), Some(l)) = (gd, layer) {
        for (slot, e) in l.slots.iter_mut() {
            // nothing to look for where PoB says it can't be worn
            e.ideal = e.ideal.take().filter(|_| out.slots.get(slot).map_or(false, |x| x.ideal.is_some()));
            e.regex = rare_regex(gd, e.ideal.as_ref());
        }
    }
    Ok(out)
}
fn rare_regex(gd: &GameData, i: Option<&IdealItem>) -> String {
    let keys: Vec<String> = i.iter().flat_map(|i| &i.affixes).flat_map(|a| a.text.split(" / ").map(|t| templ(t).key)).collect();
    vendor_regex(gd, &keys, 250)
}
/// `a` with the rares a plan in maps looks for (`BrainPlan::rares`), so every page names the same ones. In the other slots it's
/// the rare chosen for each by itself.
pub fn with_rares(a: &crate::model::Analysis, rares: &BTreeMap<String, (IdealItem, Stats)>, gd: Option<&GameData>) -> crate::model::Analysis {
    let mut out = a.clone();
    let (Some(items), Some(evals)) = (&mut out.items, &mut out.slots) else { return out };
    for (slot, e) in &mut items.slots {
        let Some(on) = evals.slots.get_mut(slot).map(|x| &mut x.ideal) else { continue };
        let Some(first) = e.alone.take().or_else(|| e.ideal.clone().zip(on.clone())) else { continue };
        let other = rares.get(slot);
        let (i, s) = other.unwrap_or(&first).clone();
        (e.ideal, *on) = (Some(i), Some(s));
        e.alone = other.is_some().then_some(first);
        if let Some(gd) = gd {
            e.regex = rare_regex(gd, e.ideal.as_ref());
        }
    }
    out
}

pub struct Options<'a> {
    pub level: f64,
    pub res_penalty: f64,
    pub main_skill: String,
    pub gem_names: Vec<String>,
    pub ai_weights: Option<&'a HashMap<String, f64>>,
    /// strength, dexterity, intelligence
    pub attributes: [f64; 3],
}

/// Item layer: per slot the shortlist for the rare to look for (see `choose_rares`), best bases, runes.
pub fn analyze(gd: &GameData, gear: &BTreeMap<String, Item>, targets: &BTreeMap<String, Item>, o: &Options) -> ItemLayer {
    let level = o.level.max(1.0);
    let p = derive_profile(gd, targets, &o.main_skill, &o.gem_names, gear.get("Weapon 1"));
    let ctx = Ctx { gd, p, level, ai: o.ai_weights, cache: Default::default() };
    let res_all = res_totals(gear.values(), o.res_penalty);
    let res_u = res_utility(&res_all, level);
    let mut slots = BTreeMap::new();

    for slot in SLOTS {
        let cur = gear.get(slot);
        let tgt = targets.get(slot).or(if slot == "Ring 2" { targets.get("Ring 1") } else { None });
        if slot == "Weapon 2" && cur.is_none() && targets.get(slot).is_none() {
            let w1 = gear.get("Weapon 1").or(targets.get("Weapon 1"));
            if w1.and_then(|w| w.ty.as_deref()) != Some("Bow") {
                continue;
            }
        }
        let ty = tgt
            .and_then(|t| t.ty.clone())
            .or_else(|| cur.and_then(|c| c.ty.clone()))
            .or_else(|| default_type(slot).map(String::from))
            .or_else(|| (slot == "Weapon 2").then(|| "Quiver".to_string()));
        let Some(ty) = ty else { continue };
        let sub: Option<String> = if let Some(b) = tgt.and_then(|t| t.base_data) {
            Some(gd.bases[b].st.clone())
        } else if let Some(b) = cur.and_then(|c| c.base_data) {
            Some(gd.bases[b].st.clone())
        } else if is_armour(&ty) {
            profile_sub_type(&ctx.p)
        } else {
            None
        };
        let mut bases = best_bases(&ctx, slot, &ty, sub.as_deref());
        // something you can put on, of another kind if need be
        let own = |attr: &str| cur.map_or(0.0, |c| c.stats.iter().filter(|(k, _)| k.starts_with("+# to ") && !k.contains('%') && (k.contains(attr) || k.contains("all attributes"))).map(|x| x.1).sum::<f64>());
        let have = [o.attributes[0] - own("strength"), o.attributes[1] - own("dexterity"), o.attributes[2] - own("intelligence")];
        let fits = |i: &usize| { let r = &gd.bases[*i].req; r.s <= have[0] && r.d <= have[1] && r.i <= have[2] };
        if bases.first().map_or(false, |b| !fits(b)) {
            let mut ok: Vec<usize> = bases.iter().copied().filter(fits).collect();
            if ok.is_empty() {
                ok = best_bases(&ctx, slot, &ty, None).into_iter().filter(fits).collect();
            }
            if !ok.is_empty() {
                bases = ok;
            }
        }
        let best_base = bases.first().copied().or(tgt.and_then(|t| t.base_data)).or(cur.and_then(|c| c.base_data));
        // resistance need if this slot were empty
        let res_without = res_totals(gear.iter().filter(|(s, _)| s.as_str() != slot).map(|x| x.1), o.res_penalty);
        let mut need = Res::default();
        for e in RES4 {
            need.set(e, (RES_CAP - res_without.get(e)).max(0.0));
        }
        if level < 40.0 {
            need.chaos = need.chaos.min(10.0);
        }
        let ideal = best_base.map(|b| (b, ideal_rare(&ctx, slot, b, need)));
        let cur_v = item_value(&ctx, cur, slot, best_base);
        let cur_res = if cur.is_some() { res_u - res_utility(&res_without, level) } else { 0.0 };
        let cur_total = cur_v + cur_res;
        let potential = ideal.as_ref().map_or(0.0, |x| x.1 .0);
        let efficiency = if potential > 0.0 { (cur_total / potential).min(1.0) } else { 1.0 };
        let priority = (potential - cur_total).max(0.0) * slot_importance(slot);

        let mut notes: Vec<String> = vec![];
        if cur.is_none() {
            notes.push("Empty slot.".into());
        }
        if let Some(c) = cur {
            if let Some(rl) = c.req_level {
                if level - rl >= 10.0 {
                    notes.push(format!("Made for level {rl}, {} levels behind you.", level - rl));
                }
            }
            if slot == "Boots" && !c.has("#% increased movement speed") {
                notes.push("No movement speed.".into());
            }
            if let Some(cb) = c.base_data {
                let b = &gd.bases[cb];
                if ctx.p.archetype == "spell" && is_caster(&b.ty) {
                    let blocked: Vec<&String> = ctx.p.elements.iter().filter(|e| b.tag_set.contains(&format!("no_{e}_spell_mods"))).collect();
                    if !blocked.is_empty() {
                        notes.push(format!("{} can never have levels to {} spells. Another kind would.", b.n, blocked.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" or ")));
                    }
                }
                if let Some(bb) = best_base {
                    if bb != cb && gd.bases[bb].req.l > b.req.l + 8.0 {
                        notes.push(format!("You can already use a better kind: {} (level {}).", gd.bases[bb].n, gd.bases[bb].req.l));
                    }
                }
            }
        }
        let runes = match cur {
            Some(c) if c.sockets > c.rune_count as f64 => rune_options(&ctx, c, slot, &need),
            _ => vec![],
        };
        if let (Some(c), Some(r)) = (cur, runes.first()) {
            let free = c.sockets as i64 - c.rune_count as i64;
            notes.push(format!("{} empty socket{}. Best rune: {}, {}.", free, if free == 1 { "" } else { "s" }, r.name, r.text));
        }
        let mut affixes = vec![];
        if let Some((b, (_, chosen))) = &ideal {
            for (mi, _) in chosen {
                let m = &gd.mods[*mi];
                let weights = m
                    .lines
                    .iter()
                    .map(|ln| match res_vector(&ln.key, 1.0) {
                        // resistance is worth a lot until you're capped, then next to nothing
                        Some(rv) => {
                            let short = RES4.iter().any(|e| rv.get(e) > 0.0 && need.get(e) > 0.0);
                            if short { W_ELE_RES / PER_RES } else { 0.01 }
                        }
                        None => {
                            let r = ctx.reference(&ln.key, Some(&gd.bases[*b].tag_set)).filter(|r| *r != 0.0).unwrap_or(if ln.hi != 0.0 { ln.hi } else { 1.0 });
                            ctx.w(&ln.key, slot) / r.abs()
                        }
                    })
                    .collect();
                affixes.push(Affix { ty: if m.raw.t == "P" { "Prefix".into() } else { "Suffix".into() }, affix: m.raw.a.clone(), tier_level: m.raw.l, text: m.raw.x.join(" / "), weights });
            }
        }
        slots.insert(
            slot.to_string(),
            EngineSlot {
                slot: slot.into(),
                notes,
                runes,
                regex: String::new(),
                efficiency,
                priority,
                ideal: ideal.as_ref().map(|(b, _)| IdealItem { base: gd.bases[*b].info(), affixes: affixes.clone() }),
                choice: vec![],
                alone: None,
                best_base: best_base.map(|b| gd.bases[b].info()),
                alt_bases: bases.iter().skip(1).take(2).map(|&b| gd.bases[b].info()).collect(),
                craft: cur.map(|c| crate::craft::advice(gd, c, level, best_base, false)).unwrap_or_default(),
            },
        );
    }
    ItemLayer { slots, archetype: ctx.p.archetype.clone(), elements: ctx.p.elements.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_rare_has_the_few_stats_that_count() {
        assert_eq!(best_stats(&[0.1, 0.2, 0.3, 0.05, 0.4, 0.01], &[true, false, true, false, false, true]), (vec![4, 2, 1, 0], Some(3)));
        // no more than three prefixes fit on an item
        assert_eq!(best_stats(&[0.5, 0.2, 0.3, 0.4, 0.1, 0.05], &[true, true, true, true, false, false]), (vec![0, 3, 2, 4], Some(1)));
        // what does nothing is left out, but something is always asked for
        assert_eq!(best_stats(&[0.1, 0.0, 0.3, 0.001], &[true, false, false, false]), (vec![2, 0], None));
        assert_eq!(best_stats(&[0.0, 0.0], &[true, false]), (vec![0], None));
    }
    #[test]
    fn granted_skills_follow_the_level() {
        assert_eq!(implicit_roll("(20-30)% increased Spirit", 40.0), 0.5);
        let at = |l: f64| 1.0 + 19.0 * implicit_roll("Grants Skill: Level (1-20) Skeletal Warrior Minion", l);
        assert_eq!([at(1.0).round(), at(40.0).round(), at(90.0).round()], [1.0, 10.0, 20.0]);
    }
    #[test]
    fn templates() {
        let t = templ("+(40-59) to maximum Life");
        assert_eq!(t.key, "+# to maximum life");
        assert_eq!(t.lo, 40.0);
        assert_eq!(t.hi, 59.0);
        let t = templ("Adds 3 to 7 Fire Damage");
        assert_eq!(t.key, "adds # to # fire damage");
        assert_eq!(t.value, 5.0);
        assert!(res_vector("+#% to fire and cold resistances", 10.0).is_some());
        let m = build_mod("{range:0.5}+(10-20)% to Cold Resistance", "explicit");
        assert_eq!(m.text, "+15% to Cold Resistance");
    }
    #[test]
    fn runes_and_stat_names_are_read() {
        let i = parse_pob_item("Rarity: UNIQUE\nDouble Vision\nDyad Crossbow\nPrefix: {range:0.6}Life1\nSuffix: None\nSockets: S S S\nRune: Iron Rune\nRune: Iron Rune\nRune: None\nImplicits: 1\n{enchant}{rune}36% increased Physical Damage").unwrap();
        let i = finish_item(i, &GameData::new(RawGameData::default()));
        assert_eq!((i.sockets, i.rune_count, i.affixes), (3.0, 2, vec!["Life1".to_string()]));
    }
}
