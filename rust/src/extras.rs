//! Levelling helpers beyond gear: respec plan (gold cost from the game's own price table), charms and flasks, the
//! weapon swap set, pace (acts and XP), boss prep, and reading items out of the synced character (backpack).
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

use crate::assess::{delta, refund_plan, Delta};
use crate::model::Analysis;

// ───────── PoB game data (bridge `misc`) ─────────

#[derive(Clone, Debug, Default, Deserialize)]
pub struct UtilityBase {
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "type")]
    pub ty: String,
    #[serde(default)]
    pub implicit: Option<String>,
    #[serde(default)]
    pub req: f64,
    #[serde(default)]
    pub buff: Value,
    #[serde(default)]
    pub life: Option<f64>,
    #[serde(default)]
    pub mana: Option<f64>,
    #[serde(default)]
    pub duration: Option<f64>,
}
impl UtilityBase {
    pub fn buff_text(&self) -> String {
        match &self.buff {
            Value::Array(a) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "),
            Value::String(s) => s.clone(),
            _ => String::new(),
        }
    }
}
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Misc {
    /// gold per refunded passive, by character level (index 0 = level 1)
    #[serde(default)]
    pub respec: Vec<f64>,
    #[serde(default)]
    pub utility: Vec<UtilityBase>,
}
impl Misc {
    pub fn gold_per_point(&self, level: f64) -> f64 {
        let i = (level.max(1.0) as usize).saturating_sub(1);
        self.respec.get(i).or(self.respec.last()).copied().unwrap_or(0.0)
    }
    fn base(&self, name: &str) -> Option<&UtilityBase> {
        self.utility.iter().find(|b| b.name == name)
    }
}

// ───────── respec plan ─────────

pub struct RespecStep {
    pub id: i64,
    pub name: String,
    pub points: usize,
    pub ascendancy_points: usize,
    pub gold: f64,
    pub loss: Delta,
}
pub struct SpendOn {
    pub id: i64,
    pub name: String,
    pub points: f64,
    pub gain: Delta,
}
pub struct RespecPlan {
    pub steps: Vec<RespecStep>,
    pub points: usize,
    pub gold: f64,
    pub gold_per_point: f64,
    pub spend: Vec<SpendOn>,
}

/// Off-build branches that are cheap to lose (least value first), what refunding them costs in gold at your level
/// (ascendancy points cost 5×, as in game), and the build notables to put the points into.
pub fn respec_plan(a: &Analysis, misc: &Misc) -> Option<RespecPlan> {
    let dv = a.divergence.as_ref()?;
    let asc: std::collections::HashSet<i64> = dv.refunds.as_ref()?.nodes.iter().filter(|n| n.ascendancy.is_some()).map(|n| n.id).collect();
    let per = misc.gold_per_point(a.level());
    let (branches, _) = refund_plan(a);
    let steps: Vec<RespecStep> = branches
        .into_iter()
        .filter(|b| b.give_back())
        .map(|b| {
            let na = b.ids.iter().filter(|i| asc.contains(i)).count();
            let n = b.points - na;
            RespecStep { id: b.id, name: b.name, points: n, ascendancy_points: na, gold: per * (n as f64 + 5.0 * na as f64), loss: b.loss }
        })
        .collect();
    let points: usize = steps.iter().map(|s| s.points).sum();
    let gold = steps.iter().map(|s| s.gold).sum();
    // spend: best value per point first, until the refunded points run out
    let mut wins: Vec<SpendOn> = dv
        .missing_nodes
        .iter()
        .filter(|n| n.node.ascendancy.is_none() && n.path_len.unwrap_or(0.0) > 0.0)
        .filter_map(|n| Some(SpendOn { id: n.node.id, name: n.node.name.clone(), points: n.path_len?, gain: delta(n.path_stats.as_ref()?, &dv.base) }))
        .collect();
    wins.sort_by(|x, y| (y.gain.value / y.points).partial_cmp(&(x.gain.value / x.points)).unwrap_or(std::cmp::Ordering::Equal));
    let mut left = points as f64;
    let spend = wins
        .into_iter()
        .filter(|w| {
            let ok = w.points <= left && w.gain.value > 0.0;
            if ok {
                left -= w.points;
            }
            ok
        })
        .collect();
    (!steps.is_empty()).then_some(RespecPlan { steps, points, gold, gold_per_point: per, spend })
}

// ───────── synced character (account JSON) ─────────

/// The synced character. Read again only when the file changes: pages ask for it in every frame.
pub fn character_json() -> Option<std::sync::Arc<Value>> {
    type Read = (std::time::SystemTime, u64, Option<std::sync::Arc<Value>>);
    static LAST: std::sync::Mutex<Option<Read>> = std::sync::Mutex::new(None);
    let m = std::fs::metadata(crate::paths::state_dir().join("character.json")).ok()?;
    let is = (m.modified().ok()?, m.len());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, v)) = last.as_ref().filter(|l| (l.0, l.1) == is) {
        return v.clone();
    }
    let v = crate::config::stored_character().and_then(|c| serde_json::from_str::<Value>(&c.json).ok()).map(|mut v| std::sync::Arc::new(if v["character"].is_object() { v["character"].take() } else { v }));
    *last = Some((is.0, is.1, v.clone()));
    v
}

fn clean(s: &str) -> String {
    // "[Charges|Frenzy Charge]" → "Frenzy Charge"; "[Guard]" → "Guard"
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\[(?:[^|\]]*\|)?([^\]]*)\]").unwrap());
    TAG.replace_all(s, "$1").to_string()
}
fn mods(it: &Value, key: &str) -> Vec<String> {
    it[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m.as_str().map(String::from).or_else(|| m["description"].as_str().map(String::from)))
        .map(|m| clean(&m))
        .collect()
}

/// Game-style item text (what Ctrl+C copies) from an account API item, so it can go through the normal item check.
pub fn api_item_text(it: &Value) -> Option<String> {
    let base = it["baseType"].as_str().or(it["typeLine"].as_str())?.to_string();
    let rarity = match it["frameType"].as_i64().unwrap_or(0) {
        1 => "Magic",
        2 => "Rare",
        3 => "Unique",
        _ => "Normal",
    };
    let name = it["name"].as_str().unwrap_or("");
    let type_line = it["typeLine"].as_str().unwrap_or(&base);
    let mut t = format!("Rarity: {rarity}\n");
    if !name.is_empty() {
        t += &format!("{}\n", clean(name));
    }
    t += &format!("{}\n--------\n", clean(type_line));
    for p in it["properties"].as_array().into_iter().flatten() {
        let n = clean(p["name"].as_str().unwrap_or(""));
        let vals: Vec<&str> = p["values"].as_array().into_iter().flatten().filter_map(|v| v[0].as_str()).collect();
        if n.is_empty() || n.contains('{') {
            continue;
        }
        if vals.is_empty() {
            t += &format!("{n}\n");
        } else {
            t += &format!("{n}: {}\n", vals.join(", "));
        }
    }
    if let Some(l) = it["requirements"].as_array().and_then(|r| r.iter().find(|x| x["name"].as_str().map_or(false, |n| n.contains("Level")))) {
        if let Some(v) = l["values"][0][0].as_str() {
            t += &format!("--------\nRequires: Level {v}\n");
        }
    }
    let sockets = it["sockets"].as_array().into_iter().flatten().filter(|s| s["type"] == "rune").count();
    if sockets > 0 {
        t += &format!("--------\nSockets:{}\n", " S".repeat(sockets));
    }
    if let Some(il) = it["ilvl"].as_i64() {
        t += &format!("--------\nItem Level: {il}\n");
    }
    for (key, tag) in [("enchantMods", " (enchant)"), ("runeMods", " (rune)"), ("implicitMods", " (implicit)")] {
        let m = mods(it, key);
        if !m.is_empty() {
            t += "--------\n";
            for l in m {
                t += &format!("{l}{tag}\n");
            }
        }
    }
    let ex: Vec<String> = mods(it, "explicitMods").into_iter().chain(mods(it, "desecratedMods")).chain(mods(it, "fracturedMods")).collect();
    if !ex.is_empty() {
        t += "--------\n";
        for l in ex {
            t += &format!("{l}\n");
        }
    }
    if it["corrupted"].as_bool() == Some(true) {
        t += "--------\nCorrupted\n";
    }
    Some(t)
}

/// What it says on an item from the site, line by line as in the game, its own stats first.
pub fn api_item_stats(it: &Value) -> Vec<String> {
    let own = ["explicitMods", "desecratedMods", "fracturedMods", "implicitMods"].iter().flat_map(|k| mods(it, k));
    own.chain(mods(it, "runeMods").into_iter().map(|m| format!("{m} (rune)"))).map(|m| m.replace('\n', ", ")).collect()
}
/// What it's called in the game: "Doom Bolt", or "Seething Tense Crossbow" for one without a name of its own.
pub fn api_item_name(it: &Value) -> String {
    let own = it["name"].as_str().filter(|n| !n.is_empty()).or(it["typeLine"].as_str());
    clean(own.unwrap_or_default())
}

/// Items in the character's backpack, when the account API includes it.
pub fn backpack_items() -> Vec<String> {
    let Some(ch) = character_json() else { return vec![] };
    ["inventory", "rucksack"].iter().flat_map(|k| ch[*k].as_array().cloned().unwrap_or_default()).filter(|it| it["inventoryId"].as_str().map_or(true, |i| i == "MainInventory" || i == "Rucksack" || i.is_empty())).filter_map(|it| api_item_text(&it)).collect()
}

/// What the seller asks, when the text was copied from a trade listing ("Note: ~b/o 30 divine" → "30 divine"). Such an item
/// isn't yours. (Or it's in your own shop, and then you don't mean to wear it either.)
pub fn asking_price(raw: &str) -> Option<String> {
    let note = raw.lines().find_map(|l| l.trim().strip_prefix("Note:"))?.trim();
    let p = ["~b/o", "~price"].iter().find_map(|k| note.strip_prefix(k))?.trim();
    (!p.is_empty()).then(|| p.to_string())
}

/// Several pasted items → one text each (each Ctrl+C copy starts with "Item Class:" or "Rarity:").
pub fn split_items(text: &str) -> Vec<String> {
    let text = text.replace('\r', "");
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    let mut prev_header = false;
    for line in text.lines() {
        let header = line.starts_with("Item Class:") || (line.starts_with("Rarity:") && !prev_header);
        if header && !cur.trim().is_empty() {
            out.push(std::mem::take(&mut cur).trim().to_string());
        }
        prev_header = line.starts_with("Item Class:");
        cur += line;
        cur.push('\n');
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out.retain(|t| crate::service::looks_like_item(t));
    out
}

/// What's on an item you wear, as rolled (Path of Building only knows the range of each stat): (kind, text).
pub fn worn_lines(name: &str) -> Option<Vec<(String, String)>> {
    let ch = character_json()?;
    let it = ch["equipment"].as_array()?.iter().find(|i| [&i["name"], &i["typeLine"]].iter().any(|n| n.as_str().map_or(false, |n| !n.is_empty() && clean(n) == name)))?.clone();
    let mut out = vec![];
    for (kind, keys) in [("explicit", &["fracturedMods", "explicitMods", "desecratedMods"][..]), ("implicit", &["implicitMods"][..]), ("enchant", &["enchantMods"][..]), ("rune", &["runeMods"][..])] {
        out.extend(keys.iter().flat_map(|k| mods(&it, k)).map(|t| (kind.to_string(), t.replace('\n', " "))));
    }
    (!out.is_empty()).then_some(out)
}
/// `text` with a range, as it was rolled on the item you wear.
pub fn rolled(text: &str, worn: &[(String, String)]) -> Option<String> {
    let bare = |t: &str| t.to_lowercase().chars().filter(|c| c.is_alphabetic()).collect::<String>();
    worn.iter().find(|w| bare(&w.1) == bare(text)).map(|w| w.1.clone())
}

/// The name line of a copied item, for when nothing else could be read.
pub fn item_title(raw: &str) -> String {
    let lines: Vec<&str> = raw.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let after = lines.iter().position(|l| l.starts_with("Rarity:")).map_or(0, |i| i + 1);
    lines.iter().skip(after).find(|l| !l.starts_with("---") && !l.starts_with("Item Class:")).map(|l| l.chars().take(80).collect()).unwrap_or_else(|| "This item".into())
}

// ───────── charms and flasks ─────────

pub struct Equipped {
    pub name: String,
    pub base: String,
    pub kind: &'static str,
    pub mods: Vec<String>,
}
pub struct UtilityAdvice {
    pub flasks: Vec<Equipped>,
    pub charms: Vec<Equipped>,
    /// charm slots: belt + campaign bonus (at least the charms you have equipped)
    pub charm_slots: Option<usize>,
    /// slots the belt gives
    pub belt_slots: Option<usize>,
    /// (charm, what it does, why you want it)
    pub suggest: Vec<(String, String, String)>,
    /// better flask bases you can use now: (have, better, why)
    pub flask_upgrades: Vec<(String, String, String)>,
}

/// `campaign_slots` = charm slots from campaign rewards you've ticked (Act 2 relics).
pub fn utility_advice(a: &Analysis, misc: &Misc, campaign_slots: usize) -> Option<UtilityAdvice> {
    let ch = character_json()?;
    let level = a.level();
    let eq = ch["equipment"].as_array()?;
    let mut flasks = vec![];
    let mut charms = vec![];
    for it in eq.iter().filter(|i| i["inventoryId"] == "Flask") {
        let base = it["baseType"].as_str().unwrap_or("").to_string();
        let is_charm = base.ends_with("Charm");
        let e = Equipped { name: clean(it["name"].as_str().filter(|n| !n.is_empty()).or(it["typeLine"].as_str()).unwrap_or(&base)), base: base.clone(), kind: if is_charm { "charm" } else { "flask" }, mods: mods(it, "explicitMods") };
        if is_charm {
            charms.push(e);
        } else {
            flasks.push(e);
        }
    }
    static SLOTS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"Has (\d+) Charm Slot").unwrap());
    let belt_slots = eq.iter().find(|i| i["inventoryId"] == "Belt").and_then(|b| mods(b, "implicitMods").iter().chain(mods(b, "explicitMods").iter()).find_map(|m| SLOTS.captures(m).and_then(|c| c[1].parse::<usize>().ok())));
    let charm_slots = belt_slots.map(|b| (b + campaign_slots).max(charms.len()));

    // charms: counter what threatens you most
    let s = &a.you().state.stats;
    let mut want: Vec<(&str, String)> = vec![];
    let mut res: Vec<(&str, f64)> = [("Fire", "Ruby Charm"), ("Cold", "Sapphire Charm"), ("Lightning", "Topaz Charm")].iter().map(|(e, _)| (*e, s.g(&format!("{e}Resist")))).collect();
    res.sort_by(|x, y| x.1.partial_cmp(&y.1).unwrap());
    let charm_for = |e: &str| match e {
        "Fire" => "Ruby Charm",
        "Cold" => "Sapphire Charm",
        _ => "Topaz Charm",
    };
    if res[0].1 < 75.0 {
        want.push((charm_for(res[0].0), format!("your {} resistance is your lowest ({}%)", res[0].0.to_lowercase(), res[0].1.round())));
    }
    want.push(("Thawing Charm", "being frozen is the most common levelling death".into()));
    want.push(("Stone Charm", "stuns interrupt your attacks and kill you in boss fights".into()));
    if s.g("ChaosResist") < 0.0 {
        want.push(("Amethyst Charm", format!("your chaos resistance is {}%", s.g("ChaosResist").round())));
    }
    want.push(("Grounding Charm", "shock makes you take more damage".into()));
    let have: Vec<&str> = charms.iter().map(|c| c.base.as_str()).collect();
    let suggest = want
        .into_iter()
        .filter(|(n, _)| !have.contains(n))
        .filter_map(|(n, why)| {
            let b = misc.base(n)?;
            (b.req <= level).then(|| (n.to_string(), format!("{}, {}", b.buff_text(), b.implicit.clone().unwrap_or_default().to_lowercase()), why))
        })
        .take(3)
        .collect();

    // flasks: the biggest base you can use
    let mut flask_upgrades = vec![];
    for f in &flasks {
        let Some(cur) = misc.base(&f.base) else { continue };
        let (amount, kind) = match (cur.life, cur.mana) {
            (Some(l), _) => (l, "life"),
            (_, Some(m)) => (m, "mana"),
            _ => continue,
        };
        let best = misc.utility.iter().filter(|b| b.ty == "Flask" && b.req <= level).filter_map(|b| Some((b, if kind == "life" { b.life? } else { b.mana? }))).max_by(|x, y| x.1.partial_cmp(&y.1).unwrap());
        if let Some((b, v)) = best {
            if v > amount * 1.15 {
                flask_upgrades.push((f.base.clone(), b.name.clone(), format!("recovers {} {kind} instead of {}", v.round(), amount.round())));
            }
        }
    }
    Some(UtilityAdvice { flasks, charms, charm_slots, belt_slots, suggest, flask_upgrades })
}

/// A flask or charm that was checked. Damage and tankiness don't change with them, so flasks are compared by how much they
/// give back; charms can't be measured (`kind` None). None when it's neither.
pub struct FlaskCheck {
    pub kind: Option<crate::assess::VerdictKind>,
    pub line: String,
    /// how much more (or less) it gives back: (83.0, "mana")
    pub change: Option<(f64, &'static str)>,
}
impl FlaskCheck {
    /// As stored for the lists: "mana +83%"
    pub fn impact(&self) -> String {
        self.change.map(|(p, what)| format!("{what} {}%", crate::assess::signed(p, 0))).unwrap_or_else(|| "no real change".into())
    }
}
pub fn flask_check(item: &crate::model::ItemSummary, level: f64, misc: Option<&Misc>) -> Option<FlaskCheck> {
    use crate::assess::VerdictKind as V;
    let base = item.base_name.as_str();
    if item.ty == "Charm" || base.ends_with("Charm") {
        let does = misc.and_then(|m| m.base(base)).map(|b| b.buff_text()).filter(|t| !t.is_empty());
        let line = does.map(|t| format!("It works by itself: {t}. The app can't measure charms, so go by what you need.")).unwrap_or_else(|| "Charms work by themselves. The app can't measure them, so go by what you need.".into());
        return Some(FlaskCheck { kind: None, line, change: None });
    }
    if item.ty != "Flask" && !base.ends_with("Flask") {
        return None;
    }
    let kind = if base.contains("Mana") { "mana" } else { "life" };
    let amount = |b: &str| misc.and_then(|m| m.base(b)).and_then(|b| if kind == "mana" { b.mana } else { b.life });
    let worn = character_json().and_then(|ch| {
        ch["equipment"].as_array()?.iter().filter(|i| i["inventoryId"] == "Flask").filter_map(|i| i["baseType"].as_str()).find(|b| b.to_lowercase().contains(&format!("{kind} flask"))).map(String::from)
    });
    let (Some(new), Some(have)) = (amount(base), worn.as_deref().and_then(amount)) else {
        return Some(FlaskCheck { kind: None, line: "Flasks can't be compared yet. Connect your account in Setup and the app knows which ones you carry.".into(), change: None });
    };
    let worn = worn.unwrap_or_default();
    let both = format!("A {base} gives back {} {kind}, your {worn} {}.", new.round(), have.round());
    let what = kind;
    let (kind, line) = if new > have * 1.05 {
        if item.req.level > level { (V::KeepForLater, format!("{both} You need level {} for it.", item.req.level)) } else { (V::Upgrade, both) }
    } else if new < have * 0.95 {
        (V::Downgrade, both)
    } else {
        (V::Sidegrade, format!("It gives back as much {kind} as yours. Only the extra stats differ."))
    };
    Some(FlaskCheck { kind: Some(kind), line, change: (kind != V::Sidegrade).then(|| ((new / have - 1.0) * 100.0, what)) })
}

// ───────── weapon swap ─────────

pub struct SwapSet {
    /// (slot label, item name, base)
    pub items: Vec<(String, String, String)>,
    /// what the build puts in its second weapon set
    pub plan: Vec<(String, String)>,
}
pub fn swap_set(a: &Analysis) -> SwapSet {
    let mut items = vec![];
    if let Some(ch) = character_json() {
        for it in ch["equipment"].as_array().into_iter().flatten() {
            let slot = match it["inventoryId"].as_str().unwrap_or("") {
                "Weapon2" => "Weapon",
                "Offhand2" => "Off hand",
                _ => continue,
            };
            let base = it["baseType"].as_str().unwrap_or("").to_string();
            items.push((slot.to_string(), clean(it["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&base)), base));
        }
    }
    let plan = a
        .plan
        .as_ref()
        .map(|p| p.details.items.iter().filter(|(k, _)| k.contains("Swap")).map(|(k, v)| (k.replace("Weapon 1 Swap", "Weapon").replace("Weapon 2 Swap", "Off hand"), v.summary.display_name())).collect())
        .unwrap_or_default();
    SwapSet { items, plan }
}

// ───────── pace ─────────

/// Campaign act from the game's area id ("G1_4" → 1, "G3_town" → 3); maps and hideouts → None.
pub fn act_of_area(code: &str) -> Option<u32> {
    static RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(?:C_)?G(\d+)_").unwrap());
    RE.captures(code).and_then(|c| c[1].parse().ok()).filter(|a| (1..=10).contains(a))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ActMark {
    pub character: String,
    pub act: u32,
    pub at: i64,
    pub level: u32,
}

pub struct ActTime {
    pub act: u32,
    pub minutes: f64,
    pub level_in: u32,
    pub best_other: Option<(String, f64)>,
}
/// Minutes spent per act for `character` (from first entering an act to first entering the next), and your fastest
/// other character's time for the same act.
pub fn act_times(marks: &[ActMark], character: &str, now: i64) -> Vec<ActTime> {
    let per = |who: &str| -> Vec<(u32, f64, u32)> {
        let mut m: Vec<&ActMark> = marks.iter().filter(|m| m.character == who).collect();
        m.sort_by_key(|m| m.at);
        let mut firsts: Vec<&ActMark> = vec![];
        for x in m {
            if !firsts.iter().any(|f| f.act == x.act) {
                firsts.push(x);
            }
        }
        firsts.iter().enumerate().map(|(i, f)| {
            let end = firsts.get(i + 1).map(|n| n.at).unwrap_or(if who == character { now } else { f.at });
            (f.act, (end - f.at) as f64 / 60_000.0, f.level)
        }).filter(|x| x.1 > 0.0).collect()
    };
    let mine = per(character);
    let others: Vec<String> = marks.iter().map(|m| m.character.clone()).filter(|c| c != character).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    let other_times: Vec<(String, Vec<(u32, f64, u32)>)> = others.into_iter().map(|o| { let t = per(&o); (o, t) }).collect();
    mine.into_iter()
        .map(|(act, minutes, level_in)| {
            let best_other = other_times.iter().filter_map(|(o, t)| t.iter().find(|x| x.0 == act).map(|x| (o.clone(), x.1))).min_by(|x, y| x.1.partial_cmp(&y.1).unwrap());
            ActTime { act, minutes, level_in, best_other }
        })
        .collect()
}

/// XP per hour from account syncs (character experience) over the last `window_ms`, ignoring breaks.
pub fn xp_per_hour(samples: &[(i64, f64)], now: i64, window_ms: i64) -> Option<f64> {
    let s: Vec<&(i64, f64)> = samples.iter().filter(|x| now - x.0 <= window_ms).collect();
    if s.len() < 2 {
        return None;
    }
    let (mut xp, mut ms) = (0.0, 0i64);
    for w in s.windows(2) {
        let dt = w[1].0 - w[0].0;
        if dt > 25 * 60_000 || w[1].1 < w[0].1 {
            continue; // a break, or another character
        }
        xp += w[1].1 - w[0].1;
        ms += dt;
    }
    (ms > 5 * 60_000).then(|| xp / (ms as f64 / 3_600_000.0))
}

/// Your level against the area's monster level. For the campaign: in maps it's the waystone's tier that counts.
pub fn level_gap(level: f64, area_level: u32) -> Option<(String, crate::assess::Tone)> {
    let gap = area_level as f64 - level;
    if gap >= 3.0 {
        Some((format!("You're {} levels under this area. Monsters hit harder here. Level up a little before you go on.", gap.round()), crate::assess::Tone::Orange))
    } else if gap <= -(3.0 + (level / 16.0).floor()) {
        Some((format!("You're {} levels over this area, so it gives little experience. Move on to the next zone.", (-gap).round()), crate::assess::Tone::Yellow))
    } else {
        None
    }
}

// ───────── boss prep ─────────

pub struct PrepCheck {
    pub ok: bool,
    pub label: &'static str,
    pub text: String,
}
/// Before an act boss: resistances (with the act's penalty applied), your weakest damage type, flasks and the
/// stun / freeze guards, and damage. Measured on your character by PoB. `boss`: only what matters against that one (how you
/// stand against its hits is on Home).
pub fn boss_prep(a: &Analysis, util: Option<&UtilityAdvice>, boss: Option<&crate::boss::Boss>) -> Vec<PrepCheck> {
    let mut out = vec![];
    let s = &a.you().state.stats;
    let deals = |e: &str| boss.map_or(true, |b| b.damage.is_empty() || b.damage.iter().any(|d| d.0 == e && d.1 >= 0.08));
    let known = boss.map_or(false, |b| !b.damage.is_empty());
    let in_maps = boss.filter(|b| b.act >= 7);
    // (in the campaign everyone aims for 75%)
    let limit = |i: usize| if in_maps.is_some() { crate::maps::limits(s)[i] } else { 75.0 };
    let below: Vec<(usize, &str)> = ["Fire", "Cold", "Lightning"].into_iter().enumerate().filter(|(i, e)| deals(e) && s.g(&format!("{e}Resist")) < limit(*i)).collect();
    let than = if below.iter().all(|x| limit(x.0) >= 75.0) { "75%" } else { "your limit" };
    let low: Vec<String> = below.iter().map(|(_, e)| format!("{} {}%", e.to_lowercase(), s.g(&format!("{e}Resist")).round())).collect();
    let elemental = ["Fire", "Cold", "Lightning"].iter().any(|e| deals(e));
    if elemental {
        out.push(PrepCheck { ok: low.is_empty(), label: "Resistances", text: if low.is_empty() { if in_maps.is_some() { "At the limit." } else { "At the 75% limit for this act." }.into() } else if known { format!("Below {than} for what it hits with: {}.", low.join(", ")) } else { format!("Below {than}: {}. Boss hits of that kind hurt most.", low.join(", ")) } });
    }
    let hits: Vec<(&str, f64)> = [("physical", "PhysicalMaximumHitTaken"), ("fire", "FireMaximumHitTaken"), ("cold", "ColdMaximumHitTaken"), ("lightning", "LightningMaximumHitTaken"), ("chaos", "ChaosMaximumHitTaken")]
        .iter()
        .map(|(n, k)| (*n, s.g(k)))
        .filter(|x| x.1 > 0.0)
        .collect();
    if let Some(min) = hits.iter().filter(|_| !known).min_by(|x, y| x.1.partial_cmp(&y.1).unwrap()) {
        let max = hits.iter().map(|x| x.1).fold(0.0, f64::max);
        let ok = min.1 >= max * 0.6;
        out.push(PrepCheck { ok, label: "Biggest hit", text: format!("You survive a {} hit of up to {}{}.", min.0, min.1.round(), if ok { "" } else { ", your weak spot. Roll away from the big slams" }) });
    }
    let life = s.g("Life");
    if let Some(b) = in_maps {
        // life alone says little up here: some live from energy shield or from armour
        out.extend(crate::mapwords::hits_check(s, b));
    } else {
        out.push(PrepCheck { ok: life >= 8.0 * a.level() + 100.0, label: "Life", text: format!("{} life{}.", life.round(), if life < 8.0 * a.level() + 100.0 { ", low for your level. Look for life on gear and on the tree" } else { "" }) });
    }
    if let Some(u) = util {
        let has = |n: &str| u.charms.iter().any(|c| c.base == n);
        let life_flask = u.flasks.iter().any(|f| f.base.contains("Life"));
        out.push(PrepCheck { ok: life_flask, label: "Life flask", text: if life_flask { "You have one. Refill it at a checkpoint before the fight.".into() } else { "No life flask equipped.".into() } });
        // only cold freezes
        let (what, label, need) = if deals("Cold") { ("Bosses stun and freeze", "Stun and freeze", &["Stone Charm", "Thawing Charm"][..]) } else { ("Bosses stun", "Stun", &["Stone Charm"][..]) };
        let guards: Vec<&str> = need.iter().copied().filter(|n| !has(n)).collect();
        out.push(PrepCheck { ok: guards.is_empty(), label, text: if guards.is_empty() { "Protected by charms.".into() } else { format!("{what}. Worth carrying: {}.", crate::assess::list(&guards.iter().map(|g| g.to_string()).collect::<Vec<_>>())) } });
    }
    let n = |x: f64| crate::assess::fmt_num(Some(x), 0);
    let boss = a.combat.as_ref().map_or(0.0, |c| crate::combat::dps_of(&c.boss));
    match a.combat.as_ref().and_then(crate::combat::boss_drop) {
        Some((packs, boss)) => out.push(PrepCheck { ok: false, label: "Damage", text: format!("{} damage a second on a boss, against {} on packs. Expect a long fight.", n(boss), n(packs)) }),
        None if boss > 0.0 => out.push(PrepCheck { ok: true, label: "Damage", text: format!("{} damage a second on a boss.", n(boss)) }),
        None => {}
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn asking_prices() {
        assert_eq!(super::asking_price("Rarity: Rare\nGale Core\n--------\nNote: ~b/o 30 divine\n").as_deref(), Some("30 divine"));
        assert_eq!(super::asking_price("Rarity: Rare\nGale Core\nNote: for my alt"), None);
        assert_eq!(super::asking_price("Rarity: Rare\nGale Core"), None);
    }
    use super::*;
    #[test]
    fn a_lower_limit_isnt_called_75() {
        let refiner = crate::boss::all().iter().find(|b| b.area_id == "MapUniqueReactor_03").unwrap();
        let says = |x: &[(&str, f64)], boss| {
            let mut a = crate::model::Analysis { you: Some(Default::default()), ..Default::default() };
            a.you.as_mut().unwrap().state.stats = crate::model::Stats(x.iter().map(|(k, v)| (k.to_string(), *v)).collect());
            boss_prep(&a, None, boss).into_iter().find(|c| c.label == "Resistances").map(|c| c.text).unwrap()
        };
        let own = [("FireResist", 70.0), ("ColdResist", 60.0), ("LightningResist", 70.0), ("FireResistLimit", 70.0), ("ColdResistLimit", 70.0), ("LightningResistLimit", 70.0)];
        assert_eq!(says(&own, Some(refiner)), "Below your limit for what it hits with: cold 60%.");
        assert!(says(&own[..3], Some(refiner)).starts_with("Below 75% for what it hits with: "));
        // (the campaign as ever)
        assert!(says(&own, None).starts_with("Below 75%: fire 70%, cold 60%"));
    }
    #[test]
    fn act_from_area_code() {
        assert_eq!(act_of_area("G1_4"), Some(1));
        assert_eq!(act_of_area("G3_town"), Some(3));
        assert_eq!(act_of_area("C_G2_1"), Some(2));
        assert_eq!(act_of_area("MapCemetery"), None);
        assert_eq!(act_of_area("HideoutFelled"), None);
    }
    #[test]
    fn splits_pasted_items() {
        let t = "Item Class: Boots\nRarity: Rare\nStorm Track\nThreaded Shoes\n--------\nEvasion Rating: 62\n\nItem Class: Rings\nRarity: Magic\nRuby Ring of Fire\n--------\n+20% to Fire Resistance\n";
        let v = split_items(t);
        assert_eq!(v.len(), 2);
        assert!(v[1].starts_with("Item Class: Rings"));
    }
    #[test]
    fn act_times_and_xp() {
        let m = |c: &str, act, at, level| ActMark { character: c.into(), act, at, level };
        let marks = vec![m("A", 1, 0, 1), m("A", 2, 60 * 60_000, 15), m("B", 1, 0, 1), m("B", 2, 45 * 60_000, 14), m("B", 1, 50 * 60_000, 15)];
        let t = act_times(&marks, "A", 90 * 60_000);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].minutes, 60.0);
        assert_eq!(t[0].best_other.as_ref().unwrap().1, 45.0);
        assert_eq!(t[1].minutes, 30.0);
        let xp = xp_per_hour(&[(0, 1000.0), (10 * 60_000, 2000.0), (60 * 60_000, 2500.0)], 60 * 60_000, 2 * 3_600_000).unwrap();
        assert_eq!(xp.round(), 6000.0); // the 50-minute gap is a break
    }
    #[test]
    fn names_an_unreadable_item() {
        assert_eq!(item_title("Item Class: Crossbows\nRarity: Rare\nCatastrophe Thunderbringer\nBase\n--------\n"), "Catastrophe Thunderbringer");
        assert_eq!(item_title("--------"), "This item");
    }
    #[test]
    fn worn_rolls_replace_ranges() {
        let worn = vec![("explicit".to_string(), "16% increased Reload speed".to_string())];
        assert_eq!(rolled("(15-25)% increased Reload speed", &worn).as_deref(), Some("16% increased Reload speed"));
        assert_eq!(rolled("+5% to Critical Hit Chance", &worn), None);
    }
    #[test]
    fn api_item_to_text() {
        let it = serde_json::json!({"frameType": 2, "name": "Storm Track", "typeLine": "Threaded Shoes", "baseType": "Threaded Shoes", "ilvl": 30,
            "properties": [{"name": "Evasion Rating", "values": [["62", 1]]}], "requirements": [{"name": "Level", "values": [["28", 0]]}],
            "implicitMods": [], "explicitMods": ["+20% to [Fire|Fire] Resistance", "15% increased Movement Speed"]});
        let t = api_item_text(&it).unwrap();
        assert!(t.starts_with("Rarity: Rare\nStorm Track\nThreaded Shoes\n"));
        assert!(t.contains("Requires: Level 28") && t.contains("+20% to Fire Resistance\n15% increased Movement Speed"));
    }
}
