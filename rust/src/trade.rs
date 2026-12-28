//! Trade search links: one click opens the official PoE2 trade site with a search for the slot's realistic rare —
//! its item category, at most your level, and the mods worth having (at least half of them, at decent rolls).
//! Stat ids come from the trade site's public stat list (fetched once, cached in .cache).
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::engine::templ;
use crate::model::EngineSlot;
use crate::paths;

/// Which listings a search asks for. "Instant Buyout": Travel to Hideout, buy it, done; the seller needn't be there. Always asked
/// for first.
pub const INSTANT: &str = "securable";
/// "In Person (Online)": write to the seller and wait for an invite. Only when instant buyout has nothing.
pub const IN_PERSON: &str = "online";
/// Both of them.
const EITHER: &str = "available";

/// The same search among other listings.
pub fn among(q: &Value, listed: &str) -> Value {
    let mut q = q.clone();
    q["query"]["status"] = json!({ "option": listed });
    q
}

const STATS_URL: &str = "https://www.pathofexile.com/api/trade2/data/stats";

fn cache_file() -> std::path::PathBuf {
    paths::state_dir().join("trade-stats.json")
}

/// mod template (lowercase, '#') → trade stat id, explicit mods only.
pub fn stat_ids() -> Result<HashMap<String, String>> {
    let fresh = std::fs::metadata(cache_file()).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).map_or(false, |e| e.as_secs() < 7 * 86400);
    let text = match std::fs::read_to_string(cache_file()) {
        Ok(t) if fresh => t,
        cached => match ureq::get(STATS_URL).set("User-Agent", "poe2-assistant/3.0").timeout(std::time::Duration::from_secs(20)).call() {
            Ok(r) => {
                let t = r.into_string()?;
                let _ = std::fs::create_dir_all(paths::state_dir());
                let _ = std::fs::write(cache_file(), &t);
                t
            }
            Err(e) => cached.map_err(|_| anyhow::anyhow!("Could not load the trade site's stat list: {e}"))?,
        },
    };
    Ok(parse_stats(&serde_json::from_str(&text)?))
}
pub fn parse_stats(v: &Value) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for group in v["result"].as_array().into_iter().flatten() {
        for e in group["entries"].as_array().into_iter().flatten() {
            let (Some(id), Some(text)) = (e["id"].as_str(), e["text"].as_str()) else { continue };
            if !id.starts_with("explicit.") {
                continue;
            }
            m.entry(norm(&templ(text).key)).or_insert_with(|| id.to_string());
        }
    }
    m
}

/// The trade site writes "# to maximum Life" where items say "+# to maximum Life".
fn norm(key: &str) -> String {
    key.trim_start_matches('+').to_string()
}
/// Life and single resistances: the trade site's totals (explicit + implicit + runes) are what you actually want.
fn pseudo(key: &str) -> Option<String> {
    if key == "+# to maximum life" {
        return Some("pseudo.pseudo_total_life".into());
    }
    let e = key.strip_prefix("+#% to ")?.strip_suffix(" resistance")?;
    matches!(e, "fire" | "cold" | "lightning" | "chaos").then(|| format!("pseudo.pseudo_total_{e}_resistance"))
}

/// The trade site's id of a stat (`ItemMod::key`) on an item of type `ty`.
pub fn stat_id(key: &str, ty: &str, ids: &HashMap<String, String>) -> Option<String> {
    pseudo(key).or_else(|| explicit_id(key, ty, ids))
}
/// The site keeps a few stats twice: "(Local)" is the item's own evasion or attack speed, the other one is the character's. An item only
/// has the one that goes with its type.
fn explicit_id(key: &str, ty: &str, ids: &HashMap<String, String>) -> Option<String> {
    let key = norm(key);
    let own = if crate::engine::is_armour(ty) || ty == "Focus" { ["armour", "evasion rating", "energy shield", "block chance"].iter().any(|d| key.contains(d)) } else { category(ty, "").map_or(false, |c| c.starts_with("weapon.")) };
    own.then(|| ids.get(&format!("{key} (local)"))).flatten().or_else(|| ids.get(&key)).cloned()
}

pub fn category(ty: &str, sub: &str) -> Option<&'static str> {
    Some(match ty {
        "Body Armour" => "armour.chest",
        "Helmet" => "armour.helmet",
        "Gloves" => "armour.gloves",
        "Boots" => "armour.boots",
        "Shield" => "armour.shield",
        "Focus" => "armour.focus",
        "Quiver" => "armour.quiver",
        "Ring" => "accessory.ring",
        "Amulet" => "accessory.amulet",
        "Belt" => "accessory.belt",
        "Bow" => "weapon.bow",
        "Crossbow" => "weapon.crossbow",
        "Wand" => "weapon.wand",
        "Staff" if sub == "Warstaff" => "weapon.warstaff",
        "Staff" => "weapon.staff",
        "Sceptre" => "weapon.sceptre",
        "Spear" => "weapon.spear",
        "One Hand Mace" => "weapon.onemace",
        "Two Hand Mace" => "weapon.twomace",
        "Dagger" => "weapon.dagger",
        "Claw" => "weapon.claw",
        "Flail" => "weapon.flail",
        "One Hand Sword" => "weapon.onesword",
        "Two Hand Sword" => "weapon.twosword",
        "One Hand Axe" => "weapon.oneaxe",
        "Two Hand Axe" => "weapon.twoaxe",
        _ => return None,
    })
}

/// Trade search for the slot's realistic rare, to open in the browser. It's a weighted search — every stat weighted by
/// what one point is worth to this character, best first — which the site allows in a logged-in browser (not to this
/// app). `budget`: price cap in Exalted Orbs. Falls back to the plain search when the slot has no weights.
pub fn search_url(slot: &EngineSlot, level: f64, league: &str, ids: &HashMap<String, String>, budget: Option<f64>) -> Option<String> {
    let mut query = weighted_query(slot, level, ids).or_else(|| slot_query(slot, level, ids))?;
    if let Some(b) = budget {
        query["query"]["filters"]["trade_filters"] = json!({ "filters": { "price": { "max": b.max(1.0), "option": "exalted" } } });
    }
    Some(format!(
        "https://www.pathofexile.com/trade2/search/poe2/{}?q={}",
        urlencoding::encode(if league.is_empty() { "Standard" } else { league }),
        urlencoding::encode(&query.to_string())
    ))
}

/// The trade query for a slot's realistic rare: its category, wearable at `level`, at least half its mods at decent rolls.
pub fn slot_query(slot: &EngineSlot, level: f64, ids: &HashMap<String, String>) -> Option<Value> {
    let ideal = slot.ideal.as_ref()?;
    let mut filters = vec![];
    for a in &ideal.affixes {
        for line in a.text.split(" / ") {
            let t = templ(line);
            if let Some(id) = stat_id(&t.key, &ideal.base.ty, ids) {
                if !filters.iter().any(|f: &Value| f["id"] == *id) {
                    let min = if t.lo > 0.0 { (t.lo * 0.75).floor() } else { t.lo };
                    filters.push(json!({ "id": id, "value": { "min": min } }));
                }
            }
        }
    }
    let mut type_filters = json!({ "rarity": { "option": "nonunique" } });
    if let Some(c) = category(&ideal.base.ty, &ideal.base.st) {
        type_filters["category"] = json!({ "option": c });
    }
    let need = if filters.is_empty() { 0 } else { (filters.len() / 2).max(1) };
    let mut query = json!({
        "query": {
            "status": { "option": INSTANT },
            "filters": {
                "type_filters": { "filters": type_filters },
                "req_filters": { "filters": { "lvl": { "max": level.max(1.0) as i64 } } },
            },
            "stats": [ { "type": "count", "value": { "min": need }, "filters": filters } ],
        },
        "sort": { "price": "asc" },
    });
    if need == 0 {
        query["query"]["stats"] = json!([{ "type": "and", "filters": [] }]);
    }
    Some(query)
}

/// The slot's search ordered by what helps you most: the usual "rolls at least half of the slot's mods" search, sorted
/// by the stat worth the most to this character (weights from the engine) instead of by price, within `budget`
/// Exalted Orbs. (Weighted sums would rank better, but the site only allows them to logged-in website sessions.)
pub fn ranked_query(slot: &EngineSlot, level: f64, ids: &HashMap<String, String>, budget: f64) -> Option<Value> {
    // logged in: the real weighted search
    if crate::config::trade_session().is_some() {
        if let Some(mut q) = weighted_query(slot, level, ids) {
            q["query"]["filters"]["trade_filters"] = json!({ "filters": { "price": { "max": budget.max(1.0), "option": "exalted" } } });
            return Some(q);
        }
    }
    let ideal = slot.ideal.as_ref()?;
    let mut best: Option<(f64, String)> = None;
    for a in &ideal.affixes {
        for (i, line) in a.text.split(" / ").enumerate() {
            let w = a.weights.get(i).copied().unwrap_or(0.0);
            let t = templ(line);
            // a real (explicit) stat: pseudo totals aren't sortable everywhere
            let Some(id) = explicit_id(&t.key, &ideal.base.ty, ids) else { continue };
            // weight per point × a typical roll = what the line is worth
            let worth = w * t.hi.abs().max(t.lo.abs()).max(t.value.abs()).max(1.0);
            if worth > 0.0 && best.as_ref().map_or(true, |b| worth > b.0) {
                best = Some((worth, id));
            }
        }
    }
    let (_, top) = best?;
    let mut q = slot_query(slot, level, ids)?;
    q["query"]["filters"]["trade_filters"] = json!({ "filters": { "price": { "max": budget.max(1.0), "option": "exalted" } } });
    q["sort"] = json!({ format!("stat.{top}"): "desc" });
    Some(q)
}

/// Every stat of the slot's realistic rare, weighted by the value of one point to this character; sorted by the sum.
pub fn weighted_query(slot: &EngineSlot, level: f64, ids: &HashMap<String, String>) -> Option<Value> {
    let ideal = slot.ideal.as_ref()?;
    let mut filters: Vec<Value> = vec![];
    for a in &ideal.affixes {
        for (i, line) in a.text.split(" / ").enumerate() {
            let w = a.weights.get(i).copied().unwrap_or(0.0);
            if w <= 0.0 {
                continue;
            }
            let t = templ(line);
            let Some(id) = stat_id(&t.key, &ideal.base.ty, ids) else { continue };
            // weights in "per point × 100", rounded: readable on the site
            let w = ((w * 100.0 * 100.0).round() / 100.0).max(0.01);
            match filters.iter_mut().find(|f| f["id"] == *id) {
                Some(f) => f["value"]["weight"] = json!(f["value"]["weight"].as_f64().unwrap_or(0.0).max(w)),
                None => filters.push(json!({ "id": id, "value": { "weight": w } })),
            }
        }
    }
    if filters.is_empty() {
        return None;
    }
    let mut q = slot_query(slot, level, ids)?;
    q["query"]["stats"] = json!([{ "type": "weight", "value": { "min": 0.01 }, "filters": filters }]);
    q["sort"] = json!({ "statgroup.0": "desc" });
    Some(q)
}

/// Search + fetch the first `n` listings, remembered for 15 minutes per query: asking again (another tab, another
/// click, a re-check after you change gear) costs no trade requests. Listings are re-tried on your character each time.
pub fn search_fetch(league: &str, q: &Value, n: usize) -> Result<(String, u64, Vec<Value>)> {
    use std::sync::{Mutex, OnceLock};
    type Entry = (Instant, String, u64, Vec<Value>);
    static CACHE: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    // logged-in listings carry tokens: keep them apart from anonymous ones
    let key = format!("{}|{league}|{n}|{q}", crate::config::trade_session().is_some());
    if let Some((at, id, total, ls)) = cache.lock().unwrap().get(&key) {
        if at.elapsed() < Duration::from_secs(15 * 60) {
            return Ok((id.clone(), *total, ls.clone()));
        }
    }
    let (id, total, hashes) = search(league, q)?;
    let mut listings = vec![];
    for chunk in hashes[..hashes.len().min(n)].chunks(10) {
        listings.extend(fetch(&id, chunk)?);
    }
    let mut c = cache.lock().unwrap();
    c.retain(|_, e| e.0.elapsed() < Duration::from_secs(15 * 60));
    c.insert(key, (Instant::now(), id.clone(), total, listings.clone()));
    Ok((id, total, listings))
}

/// Unique prices from poe.ninja (one request per category, kept for an hour): name → (Exalted Orbs, listings).
/// The most-listed uncorrupted line per name. Empty when poe.ninja doesn't have the league.
pub fn ninja_unique_prices(league: &str) -> HashMap<String, (f64, u64)> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, HashMap<String, (f64, u64)>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, m)) = cache.lock().unwrap().get(league) {
        if at.elapsed() < Duration::from_secs(3600) {
            return m.clone();
        }
    }
    let mut out: HashMap<String, (f64, u64)> = HashMap::new();
    let mut any = false;
    for ty in ["UniqueWeapons", "UniqueArmours", "UniqueAccessories", "UniqueFlasks", "UniqueCharms", "UniqueJewels"] {
        let url = format!("https://poe.ninja/poe2/api/economy/stash/current/item/overview?league={}&type={ty}", urlencoding::encode(league));
        let Ok(r) = ureq::get(&url).set("User-Agent", "poe2-assistant/3.0").timeout(Duration::from_secs(15)).call() else { continue };
        let Ok(v) = r.into_json::<Value>() else { continue };
        any = true;
        // prices are in the primary currency (Divine Orbs); rates convert
        let rate = v["core"]["rates"]["exalted"].as_f64().unwrap_or(0.0);
        if rate <= 0.0 {
            continue;
        }
        for l in v["lines"].as_array().into_iter().flatten() {
            if l["corrupted"].as_bool() == Some(true) {
                continue;
            }
            let (Some(name), Some(val)) = (l["name"].as_str(), l["primaryValue"].as_f64()) else { continue };
            let n = l["listingCount"].as_u64().unwrap_or(0);
            let e = out.entry(name.to_string()).or_insert((val * rate, n));
            if n > e.1 {
                *e = (val * rate, n);
            }
        }
    }
    if any {
        cache.lock().unwrap().insert(league.to_string(), (Instant::now(), out.clone()));
    }
    out
}

/// POST a search; returns (query id, total, result hashes). Rate limits and errors come back as readable messages.
pub fn search(league: &str, q: &Value) -> Result<(String, u64, Vec<String>)> {
    let lg = urlencoding::encode(if league.is_empty() { "Standard" } else { league }).to_string();
    let url = format!("https://www.pathofexile.com/api/trade2/search/poe2/{lg}");
    let body = q.to_string();
    let r: Value = paced("search", || trade_call(ureq::post(&url)).set("Content-Type", "application/json").send_string(&body))?.into_json()?;
    let hashes = r["result"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
    Ok((r["id"].as_str().unwrap_or("").to_string(), r["total"].as_u64().unwrap_or(0), hashes))
}
/// Fetch listings (at most 10 hashes per call): the raw `result` entries (item + listing).
pub fn fetch(id: &str, hashes: &[String]) -> Result<Vec<Value>> {
    if hashes.is_empty() {
        return Ok(vec![]);
    }
    let url = format!("https://www.pathofexile.com/api/trade2/fetch/{}?query={id}&realm=poe2", hashes.iter().take(10).cloned().collect::<Vec<_>>().join(","));
    let f: Value = paced("fetch", || trade_call(ureq::get(&url)).call())?.into_json()?;
    Ok(f["result"].as_array().cloned().unwrap_or_default().into_iter().filter(|v| !v.is_null()).collect())
}
pub fn listing_url(league: &str, id: &str) -> String {
    format!("https://www.pathofexile.com/trade2/search/poe2/{}/{id}", urlencoding::encode(if league.is_empty() { "Standard" } else { league }))
}

/// What similar items are listed for on the trade site right now.
#[derive(Clone, Debug, Default)]
pub struct PriceInfo {
    /// listings matching the search
    pub total: u64,
    /// cheapest listings: (amount, currency)
    pub prices: Vec<(f64, String)>,
    /// the same search on the trade site
    pub url: String,
    /// what they were looked for by: "with maximum life and fire resistance like yours"
    pub basis: String,
    /// what the usual ones of them cost, in Exalted Orbs
    pub range: Option<(f64, f64)>,
    /// what most of them are sold for, and what one of it costs
    pub unit: (String, f64),
}
impl PriceInfo {
    /// "8 to 15 exalted"
    pub fn about(&self) -> Option<String> {
        self.range.map(|(l, h)| crate::prices::between(l, h, (&self.unit.0, self.unit.1)))
    }
}

/// What the usual ones cost, of the cheapest listings in Exalted Orbs. The very cheapest is often a mistake or gone.
fn usual(mut ex: Vec<f64>) -> Option<(f64, f64)> {
    ex.sort_by(f64::total_cmp);
    let last = ex.len().checked_sub(1)?;
    Some(if last < 3 { (ex[0], ex[last]) } else { (ex[1], ex[last.min(5)]) })
}

/// Items of the same kind that are at least this good in what makes the price (`sale::search_by`). None: nothing to look for.
fn like_query(item: &crate::engine::Item, by: &[crate::sale::By], corrupted: bool, gd: &crate::engine::GameData, ids: &HashMap<String, String>) -> Option<Value> {
    use crate::sale::By;
    let unique = item.rarity == "UNIQUE" && !item.name.is_empty();
    let mut q = json!({ "query": { "status": { "option": INSTANT }, "filters": {} }, "sort": { "price": "asc" } });
    if unique {
        q["query"]["name"] = json!(item.name);
        q["query"]["type"] = json!(item.base);
    } else {
        let b = &gd.bases[item.base_data?];
        q["query"]["filters"]["type_filters"] = json!({ "filters": { "rarity": { "option": "nonunique" }, "category": { "option": category(&b.ty, &b.st)? } } });
    }
    // (nothing can be changed about a corrupted one, and it costs less)
    if !corrupted {
        q["query"]["filters"]["misc_filters"] = json!({ "filters": { "corrupted": { "option": "false" } } });
    }
    let ty = item.base_data.map_or("", |b| gd.bases[b].ty.as_str());
    let (mut stats, mut n) = (vec![], 0);
    for x in by {
        match x {
            By::Stat(key, least) => {
                // (the total also counts what the item has from elsewhere, for the others as well)
                let Some(id) = pseudo(key).filter(|_| !unique).or_else(|| explicit_id(key, ty, ids)) else { continue };
                stats.push(json!({ "id": id, "value": { "min": least } }));
            }
            By::Total(what, least) => q["query"]["filters"]["equipment_filters"]["filters"][*what] = json!({ "min": least }),
        }
        n += 1;
    }
    if !stats.is_empty() {
        q["query"]["stats"] = json!([{ "type": "and", "filters": stats }]);
    }
    (n > 0 || unique).then_some(q)
}

/// Trade query for items like this one by most of its explicit mods at 85% of its rolls: when nothing about it stands out.
pub fn similar_query(item: &crate::engine::Item, gd: &crate::engine::GameData, ids: &HashMap<String, String>) -> (Value, String) {
    let status = json!({ "option": INSTANT });
    let mut filters: Vec<Value> = vec![];
    let ty = item.base_data.map_or("", |b| gd.bases[b].ty.as_str());
    for m in item.mods.iter().filter(|m| m.kind == "explicit" && !m.key.is_empty()) {
        let Some(id) = stat_id(&m.key, ty, ids) else { continue };
        if filters.iter().any(|f| f["id"] == *id) {
            continue;
        }
        let v = m.value;
        let f = if v > 0.0 { json!({ "id": id, "value": { "min": (v * 0.85).floor() } }) } else { json!({ "id": id }) };
        filters.push(f);
    }
    let n = filters.len();
    let need = if n <= 2 { n } else { n - 1 };
    let mut type_filters = json!({ "rarity": { "option": "nonunique" } });
    let b = item.base_data.map(|b| &gd.bases[b]);
    match b.and_then(|b| category(&b.ty, &b.st)) {
        Some(c) => type_filters["category"] = json!({ "option": c }),
        None => {}
    }
    let mut q = json!({
        "query": { "status": status, "filters": { "type_filters": { "filters": type_filters } },
                   "stats": [ { "type": "count", "value": { "min": need }, "filters": filters } ] },
        "sort": { "price": "asc" },
    });
    if b.and_then(|b| category(&b.ty, &b.st)).is_none() && !item.base.is_empty() {
        q["query"]["type"] = json!(item.base);
    }
    (q, format!("with {need} of its {n} stats"))
}

pub(crate) fn trade_call(req: ureq::Request) -> ureq::Request {
    let req = req.set("User-Agent", "poe2-assistant/3.0").timeout(std::time::Duration::from_secs(20));
    // logged in: listings carry whisper / travel tokens, and the site allows more (weighted searches, higher limits)
    match crate::config::trade_session() {
        Some(s) => req.set("Cookie", &format!("POESESSID={s}")),
        None => req,
    }
}

/// Pacing for the trade API. Each response says its limits ("X-Rate-Limit-Ip: 5:10:60,15:60:300" = 5 per 10 s,
/// 15 per 60 s) and how much of them is used, counting the browser too ("X-Rate-Limit-Ip-State: 3:10:0,..").
/// Before a request we wait until every window has room, so long jobs (shopping list) never hit a lockout.
pub(crate) mod pace {
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Lane {
        rules: Vec<(usize, u64)>,
        sent: VecDeque<Instant>,
        /// the server's own count at the last response, per window
        state: Vec<(usize, u64, Instant)>,
        locked_until: Option<Instant>,
    }
    static LANES: Mutex<Option<HashMap<&'static str, Lane>>> = Mutex::new(None);

    // Saved between runs (.cache/trade-pace.json): the site counts requests per IP, so a restart mustn't forget
    // what was just sent or a lockout that's still running.
    fn file() -> std::path::PathBuf {
        crate::paths::state_dir().join("trade-pace.json")
    }
    fn unix_ms() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
    }
    fn to_ms(t: Instant) -> i64 {
        unix_ms() - Instant::now().saturating_duration_since(t).as_millis() as i64 + t.saturating_duration_since(Instant::now()).as_millis() as i64
    }
    fn from_ms(ms: i64) -> Option<Instant> {
        let d = unix_ms() - ms;
        if d >= 0 { Instant::now().checked_sub(Duration::from_millis(d as u64)) } else { Some(Instant::now() + Duration::from_millis((-d) as u64)) }
    }
    fn load() -> HashMap<&'static str, Lane> {
        let mut out = HashMap::new();
        let Ok(v) = std::fs::read_to_string(file()).map(|t| serde_json::from_str::<serde_json::Value>(&t).unwrap_or_default()) else { return out };
        for lane in ["search", "fetch", "whisper"] {
            let j = &v[lane];
            let mut l = Lane::default();
            l.rules = j["rules"].as_array().into_iter().flatten().filter_map(|r| Some((r[0].as_u64()? as usize, r[1].as_u64()?))).collect();
            l.sent = j["sent"].as_array().into_iter().flatten().filter_map(|t| from_ms(t.as_i64()?)).collect();
            l.locked_until = j["locked_until"].as_i64().and_then(from_ms).filter(|u| *u > Instant::now());
            out.insert(lane, l);
        }
        out
    }
    fn save(lanes: &HashMap<&'static str, Lane>) {
        let mut v = serde_json::json!({});
        for (k, l) in lanes {
            v[*k] = serde_json::json!({
                "rules": l.rules.iter().map(|r| [r.0 as u64, r.1]).collect::<Vec<_>>(),
                "sent": l.sent.iter().map(|t| to_ms(*t)).collect::<Vec<_>>(),
                "locked_until": l.locked_until.map(to_ms),
            });
        }
        let _ = std::fs::write(file(), v.to_string());
    }

    fn parse(h: &str) -> Vec<(usize, u64, u64)> {
        h.split(',').filter_map(|r| {
            let mut p = r.trim().split(':').map(|x| x.parse::<u64>().ok());
            Some((p.next()?? as usize, p.next()??, p.next().flatten().unwrap_or(0)))
        }).collect()
    }

    /// Block until a request on `lane` ("search" / "fetch") fits all known windows.
    pub fn wait(lane: &'static str) {
        loop {
            let delay = {
                let mut g = LANES.lock().unwrap();
                let lanes = g.get_or_insert_with(load);
                let l = lanes.entry(lane).or_default();
                let now = Instant::now();
                let mut d = Duration::ZERO;
                if let Some(u) = l.locked_until.filter(|u| *u > now) {
                    d = u - now;
                }
                let rules = if l.rules.is_empty() { vec![(4, 10)] } else { l.rules.clone() };
                for (max, period) in rules {
                    let win = Duration::from_secs(period);
                    // our own requests in the window; leave one spare for the user's browser
                    let mine: Vec<&Instant> = l.sent.iter().filter(|t| now.duration_since(**t) < win).collect();
                    if mine.len() + 1 >= max.max(2) {
                        d = d.max(win.saturating_sub(now.duration_since(*mine[0])) + Duration::from_millis(300));
                    }
                    // the server's count (includes requests we didn't make)
                    if let Some((used, _, at)) = l.state.iter().find(|s| s.1 == period) {
                        if used + 1 >= max && now.duration_since(*at) < win {
                            d = d.max(win.saturating_sub(now.duration_since(*at)) + Duration::from_millis(300));
                        }
                    }
                }
                if d.is_zero() {
                    l.sent.push_back(now);
                    while l.sent.len() > 64 {
                        l.sent.pop_front();
                    }
                    save(lanes);
                }
                d
            };
            if delay.is_zero() {
                return;
            }
            std::thread::sleep(delay.min(Duration::from_secs(90)));
        }
    }

    /// How long a lockout from the site still runs.
    pub fn locked_for(lane: &'static str) -> Duration {
        let mut g = LANES.lock().unwrap();
        let lanes = g.get_or_insert_with(load);
        lanes.get(lane).and_then(|l| l.locked_until).map_or(Duration::ZERO, |u| u.saturating_duration_since(Instant::now()))
    }

    /// Learn the limits from a response (success or 429).
    pub fn learn(lane: &'static str, rules: Option<&str>, state: Option<&str>, retry_after: Option<&str>) {
        let mut g = LANES.lock().unwrap();
        let lanes = g.get_or_insert_with(load);
        let l = lanes.entry(lane).or_default();
        let now = Instant::now();
        if let Some(r) = rules {
            let p = parse(r);
            if !p.is_empty() {
                l.rules = p.iter().map(|x| (x.0, x.1)).collect();
            }
        }
        if let Some(s) = state {
            l.state = parse(s).into_iter().map(|(used, period, _)| (used, period, now)).collect();
        }
        if let Some(secs) = retry_after.and_then(|r| r.trim().parse::<u64>().ok()) {
            l.locked_until = Some(now + Duration::from_secs(secs));
        }
        save(lanes);
    }

    #[cfg(test)]
    #[test]
    fn parses_limits() {
        assert_eq!(parse("5:10:60,15:60:300"), vec![(5, 10, 60), (15, 60, 300)]);
    }
}

/// Send a trade API request with pacing; 429s say how long to wait.
fn paced(lane: &'static str, send: impl FnOnce() -> Result<ureq::Response, ureq::Error>) -> Result<ureq::Response> {
    let locked = pace::locked_for(lane).as_secs();
    if locked > 60 {
        anyhow::bail!("The trade site asks for a pause. Try again in {} minutes.", (locked + 59) / 60);
    }
    pace::wait(lane);
    let learn = |r: &ureq::Response| {
        if std::env::var("POE2_TRADE_DEBUG").is_ok() {
            eprintln!("[trade {lane}] {} policy={:?} rules={:?} state={:?} retry={:?}", r.status(), r.header("x-rate-limit-policy"), r.header("x-rate-limit-ip"), r.header("x-rate-limit-ip-state"), r.header("retry-after"));
        }
        pace::learn(lane, r.header("x-rate-limit-ip"), r.header("x-rate-limit-ip-state"), r.header("retry-after"))
    };
    match send() {
        Ok(r) => {
            learn(&r);
            Ok(r)
        }
        Err(ureq::Error::Status(429, r)) => {
            learn(&r);
            let secs = r.header("retry-after").and_then(|x| x.parse::<u64>().ok()).unwrap_or(60);
            anyhow::bail!("The trade site asks for a pause. Try again in {}.", if secs >= 90 { format!("{} minutes", (secs + 59) / 60) } else { format!("{secs} seconds") })
        }
        Err(ureq::Error::Status(c, r)) => {
            learn(&r);
            anyhow::bail!("Trade site said {c}: {}", r.into_string().unwrap_or_default().chars().take(200).collect::<String>())
        }
        Err(e) => anyhow::bail!("Couldn't reach the trade site: {e}"),
    }
}

/// Fewer instant buyouts than this don't make a price: sellers in person count too then.
const FEW: u64 = 3;

/// Search the trade site for items like `raw` and read the cheapest listings: 2 requests, up to 4 when hardly anyone sells one like it.
pub fn price_check(raw: &str, gd: &crate::engine::GameData, league: &str) -> Result<PriceInfo> {
    let item = crate::engine::parse_item(raw, gd).ok_or_else(|| anyhow::anyhow!("Couldn't read that item."))?;
    let ids = stat_ids()?;
    let sale = crate::sale::read(&item, raw, gd);
    let mut by = crate::sale::search_by(&item, raw, &sale, gd);
    let corrupted = raw.lines().any(|l| l.trim() == "Corrupted");
    let ask = |by: &[(crate::sale::By, String)]| {
        let q = like_query(&item, &by.iter().map(|b| b.0.clone()).collect::<Vec<_>>(), corrupted, gd, &ids);
        let names: Vec<String> = by.iter().map(|b| b.1.clone()).collect();
        let basis = if names.is_empty() { "of any roll".to_string() } else { format!("with {} like yours", crate::assess::list(&names)) };
        q.map(|q| (q, basis)).unwrap_or_else(|| similar_query(&item, gd, &ids))
    };
    let (mut q, mut basis) = ask(&by);
    let mut found = search(league, &q)?;
    if found.1 < FEW {
        found = search(league, &among(&q, EITHER))?;
    }
    // nobody sells one like it: by what matters most alone
    if found.1 < FEW && (by.len() > 1 || item.rarity == "UNIQUE" && !by.is_empty()) {
        by.truncate(if item.rarity == "UNIQUE" { 0 } else { by.len() - 1 });
        (q, basis) = ask(&by);
        let more = search(league, &among(&q, EITHER))?;
        found = more;
    }
    let (id, total, hashes) = found;
    let mut prices = vec![];
    for l in fetch(&id, &hashes[..hashes.len().min(10)])? {
        let p = &l["listing"]["price"];
        if let (Some(a), Some(c)) = (p["amount"].as_f64(), p["currency"].as_str()) {
            prices.push((a, c.to_string()));
        }
    }
    let lg = urlencoding::encode(if league.is_empty() { "Standard" } else { league }).to_string();
    crate::prices::refresh(league);
    let rates = crate::prices::known(league);
    let ex = prices.iter().filter_map(|(n, c)| if c == "exalted" { Some(*n) } else { Some(n * rates.as_ref()?.of(c)?) }).collect();
    // (small change is said in Exalted Orbs)
    let unit = ["exalted", "chaos", "divine"].into_iter().max_by_key(|u| (prices.iter().filter(|p| p.1 == *u).count(), *u == "exalted")).unwrap_or("exalted");
    let unit = (unit.to_string(), rates.as_ref().and_then(|r| r.of(unit)).unwrap_or(1.0));
    Ok(PriceInfo { total, prices, range: usual(ex), unit, url: format!("https://www.pathofexile.com/trade2/search/poe2/{lg}/{id}"), basis })
}

/// Currency name for display ("exalted" → "Exalted Orb").
pub fn currency_name(c: &str) -> String {
    match c {
        "exalted" => "Exalted Orb".into(),
        "greater-exalted-orb" => "Greater Exalted Orb".into(),
        "perfect-exalted-orb" => "Perfect Exalted Orb".into(),
        "greater-chaos-orb" => "Greater Chaos Orb".into(),
        "perfect-chaos-orb" => "Perfect Chaos Orb".into(),
        "greater-regal-orb" => "Greater Regal Orb".into(),
        "divine" => "Divine Orb".into(),
        "chaos" => "Chaos Orb".into(),
        "regal" => "Regal Orb".into(),
        "alch" => "Orb of Alchemy".into(),
        "aug" => "Orb of Augmentation".into(),
        "transmute" => "Orb of Transmutation".into(),
        "vaal" => "Vaal Orb".into(),
        "annul" => "Orb of Annulment".into(),
        "gcp" => "Gemcutter's Prism".into(),
        "mirror" => "Mirror of Kalandra".into(),
        other => other.to_string(),
    }
}
/// A price in plain words: "6 exalted", "1 divine", "3 Orbs of Alchemy".
pub fn price_words(amount: f64, c: &str) -> String {
    let n = if amount.fract() == 0.0 { format!("{amount:.0}") } else { format!("{amount:.1}") };
    match c {
        "exalted" | "divine" | "chaos" | "regal" | "vaal" => format!("{n} {c}"),
        _ => {
            let name = currency_name(c);
            let many = amount != 1.0;
            match name.strip_prefix("Orb of ").filter(|_| many) {
                Some(rest) => format!("{n} Orbs of {rest}"),
                None => format!("{n} {name}{}", if many && name.ends_with("Orb") { "s" } else { "" }),
            }
        }
    }
}
/// Is a listing price worth the trouble of trading (vs. vendoring)? An Exalted Orb or more, or any of the rarer orbs.
pub fn worth_trading(amount: f64, c: &str) -> bool {
    match c {
        "exalted" | "chaos" | "annul" | "vaal" | "gcp" => amount >= 1.0,
        c if c.starts_with("greater-") || c.starts_with("perfect-") => true,
        "divine" | "mirror" => true,
        "regal" | "alch" => amount >= 5.0,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Affix, BaseInfo, IdealItem};
    #[test]
    fn the_usual_price() {
        assert_eq!((usual(vec![]), usual(vec![5.0]), usual(vec![9.0, 2.0, 5.0])), (None, Some((5.0, 5.0)), Some((2.0, 9.0))));
        // the very cheapest is left out, and so are the dear ones
        assert_eq!(usual(vec![8.0, 1.0, 9.0, 10.0, 90.0, 11.0, 12.0, 13.0]), Some((8.0, 12.0)));
    }
    #[test]
    fn looks_for_what_makes_the_price() {
        use crate::sale::By;
        let gd: crate::engine::GameData = crate::engine::GameData::new(serde_json::from_value(json!({ "meta": {}, "mods": [], "runes": [], "bases": [{ "n": "Silk Shoes", "ty": "Boots", "tags": ["boots"] }] })).unwrap());
        let ids: HashMap<String, String> = [("#% increased movement speed", "explicit.stat_ms"), ("# to all attributes", "explicit.stat_all")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        let item = crate::engine::parse_item("Rarity: Rare\nHate Pace\nSilk Shoes\n--------\n+110 to maximum Life\n30% increased Movement Speed", &gd).unwrap();
        let q = like_query(&item, &[By::Stat("#% increased movement speed".into(), 27.0), By::Stat("+# to maximum life".into(), 101.0), By::Total("es", 138.0)], false, &gd, &ids).unwrap();
        assert_eq!(q["query"]["stats"], json!([{ "type": "and", "filters": [{ "id": "explicit.stat_ms", "value": { "min": 27.0 } }, { "id": "pseudo.pseudo_total_life", "value": { "min": 101.0 } }] }]));
        assert_eq!(q["query"]["filters"]["equipment_filters"]["filters"]["es"]["min"], 138.0);
        assert_eq!((&q["query"]["filters"]["type_filters"]["filters"]["category"]["option"], &q["query"]["filters"]["misc_filters"]["filters"]["corrupted"]["option"]), (&json!("armour.boots"), &json!("false")));
        assert!(like_query(&item, &[], false, &gd, &ids).is_none());
        // a unique by its name, and by its roll when there are enough of them
        let item = crate::engine::parse_item("Rarity: Unique\nAstramentis\nStellar Amulet\n--------\n+55 to all Attributes", &gd).unwrap();
        let q = like_query(&item, &[By::Stat("+# to all attributes".into(), 50.0)], true, &gd, &ids).unwrap();
        assert_eq!((&q["query"]["name"], &q["query"]["stats"][0]["filters"][0]["id"], q["query"]["filters"].get("misc_filters")), (&json!("Astramentis"), &json!("explicit.stat_all"), None));
        assert!(like_query(&item, &[], true, &gd, &ids).is_some());
    }
    #[test]
    fn the_items_own_stat_or_the_characters() {
        let e = |id: &str, text: &str| json!({ "id": id, "text": text, "type": "explicit" });
        let ids = parse_stats(&json!({ "result": [{ "entries": [e("explicit.own", "#% increased Evasion Rating (Local)"), e("explicit.char", "#% increased Evasion Rating"), e("explicit.fast", "#% increased Attack Speed (Local)"), e("explicit.faster", "#% increased Attack Speed")] }] }));
        let id = |key: &str, ty: &str| stat_id(key, ty, &ids).unwrap();
        let (ev, fast) = ("#% increased evasion rating", "#% increased attack speed");
        assert_eq!((id(ev, "Boots"), id(ev, "Amulet"), id(fast, "Bow"), id(fast, "Gloves")), ("explicit.own".into(), "explicit.char".into(), "explicit.fast".into(), "explicit.faster".into()));
    }
    #[test]
    fn builds_a_search() {
        let ids = parse_stats(&json!({ "result": [ { "label": "Explicit", "entries": [
            { "id": "explicit.stat_life", "text": "# to maximum Life", "type": "explicit" },
            { "id": "explicit.stat_ms", "text": "#% increased Movement Speed", "type": "explicit" },
            { "id": "explicit.stat_fire", "text": "+#% to Fire Resistance", "type": "explicit" },
            { "id": "implicit.stat_x", "text": "+# to Strength", "type": "implicit" } ] } ] }));
        assert_eq!(ids.get("# to maximum life").map(|s| s.as_str()), Some("explicit.stat_life"));
        assert!(!ids.contains_key("# to strength"));
        let slot = EngineSlot {
            slot: "Helmet".into(),
            ideal: Some(IdealItem {
                base: BaseInfo { n: "Iron Cap".into(), ty: "Helmet".into(), ..Default::default() },
                affixes: vec![
                    Affix { ty: "Prefix".into(), affix: "P".into(), tier_level: 20.0, text: "+(40-59) to maximum Life".into(), weights: vec![0.05] },
                    Affix { ty: "Suffix".into(), affix: "S".into(), tier_level: 20.0, text: "+(21-25)% to Fire Resistance".into(), weights: vec![0.3] },
                    Affix { ty: "Suffix".into(), affix: "S".into(), tier_level: 20.0, text: "(10-15)% increased Movement Speed".into(), weights: vec![0.2] },
                ],
            }),
            ..Default::default()
        };
        let url = search_url(&slot, 32.0, "Dawn of the Hunt", &ids, Some(5.0)).unwrap();
        let w: Value = serde_json::from_str(&urlencoding::decode(url.split("?q=").nth(1).unwrap()).unwrap()).unwrap();
        assert!(url.contains("/poe2/Dawn%20of%20the%20Hunt?"));
        // the browser link: weighted sum of every stat, best first, under the budget
        assert_eq!(w["query"]["stats"][0]["type"], "weight");
        assert_eq!(w["query"]["stats"][0]["filters"][1]["value"]["weight"], 30.0);
        assert_eq!(w["sort"]["statgroup.0"], "desc");
        assert_eq!(w["query"]["filters"]["trade_filters"]["filters"]["price"]["max"], 5.0);
        let q = slot_query(&slot, 32.0, &ids).unwrap();
        // instant buyout first, on the site as in the app; in person is the same search otherwise
        assert_eq!((&w["query"]["status"]["option"], &q["query"]["status"]["option"]), (&json!("securable"), &json!("securable")));
        let p = among(&q, IN_PERSON);
        assert_eq!(p["query"]["status"]["option"], "online");
        assert_eq!(among(&p, INSTANT), q);
        assert_eq!(q["query"]["filters"]["type_filters"]["filters"]["category"]["option"], "armour.helmet");
        assert_eq!(q["query"]["filters"]["req_filters"]["filters"]["lvl"]["max"], 32);
        let f = q["query"]["stats"][0]["filters"].as_array().unwrap();
        assert_eq!(f.len(), 3);
        assert_eq!(f[0]["id"], "pseudo.pseudo_total_life");
        assert_eq!(f[1]["id"], "pseudo.pseudo_total_fire_resistance");
        assert_eq!(f[2]["id"], "explicit.stat_ms");
        assert_eq!(q["query"]["stats"][0]["value"]["min"], 1);
        // ranked: same filters, sorted by the explicit stat worth most (fire res 0.3×25 = 7.5 > life 0.05×59 ≈ 3)
        let r = ranked_query(&slot, 32.0, &ids, 7.0).unwrap();
        assert_eq!(r["sort"]["stat.explicit.stat_fire"], "desc");
        assert_eq!(r["query"]["filters"]["trade_filters"]["filters"]["price"]["max"], 7.0);
        assert_eq!(r["query"]["stats"][0]["filters"].as_array().unwrap().len(), 3);
    }
}

/// The current softcore challenge league (first trade league that isn't Standard/Hardcore/HC), else "Standard".
pub fn current_league() -> String {
    ureq::get("https://www.pathofexile.com/api/trade2/data/leagues")
        .set("User-Agent", "poe2-assistant/3.0")
        .timeout(std::time::Duration::from_secs(10))
        .call()
        .ok()
        .and_then(|r| r.into_json::<Value>().ok())
        .and_then(|v| {
            v["result"].as_array()?.iter().filter_map(|l| l["id"].as_str()).find(|id| !matches!(*id, "Standard" | "Hardcore") && !id.starts_with("HC ") && !id.contains("SSF")).map(String::from)
        })
        // the trade site refuses while rate-limited: poe.ninja lists the current league first
        .or_else(|| {
            let v: Value = ureq::get("https://poe.ninja/poe2/api/economy/leagues").set("User-Agent", "poe2-assistant/3.0").timeout(std::time::Duration::from_secs(10)).call().ok()?.into_json().ok()?;
            v.as_array()?.iter().filter_map(|l| l["id"].as_str()).find(|id| !matches!(*id, "Standard" | "Hardcore") && !id.starts_with("HC ") && !id.contains("SSF")).map(String::from)
        })
        .unwrap_or_else(|| "Standard".into())
}
