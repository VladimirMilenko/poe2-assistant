//! Trade search links: one click opens the official PoE2 trade site with a search for the slot's realistic rare —
//! its item category, at most your level, and the mods worth having (at least half of them, at decent rolls).
//! Stat ids come from the trade site's public stat list (fetched once, cached in .cache).
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::engine::templ;
use crate::model::EngineSlot;
use crate::paths;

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

/// Trade search for the slot's realistic rare. Returns the URL (open it in the browser).
pub fn search_url(slot: &EngineSlot, level: f64, league: &str, ids: &HashMap<String, String>) -> Option<String> {
    let ideal = slot.ideal.as_ref()?;
    let mut filters = vec![];
    for a in &ideal.affixes {
        for line in a.text.split(" / ") {
            let t = templ(line);
            if let Some(id) = pseudo(&t.key).or_else(|| ids.get(&norm(&t.key)).cloned()) {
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
            "status": { "option": "online" },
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
    Some(format!(
        "https://www.pathofexile.com/trade2/search/poe2/{}?q={}",
        urlencoding::encode(if league.is_empty() { "Standard" } else { league }),
        urlencoding::encode(&query.to_string())
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Affix, BaseInfo, IdealItem};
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
                    Affix { ty: "Prefix".into(), affix: "P".into(), tier_level: 20.0, text: "+(40-59) to maximum Life".into() },
                    Affix { ty: "Suffix".into(), affix: "S".into(), tier_level: 20.0, text: "+(21-25)% to Fire Resistance".into() },
                    Affix { ty: "Suffix".into(), affix: "S".into(), tier_level: 20.0, text: "(10-15)% increased Movement Speed".into() },
                ],
            }),
            ..Default::default()
        };
        let url = search_url(&slot, 32.0, "Dawn of the Hunt", &ids).unwrap();
        let q: Value = serde_json::from_str(&urlencoding::decode(url.split("?q=").nth(1).unwrap()).unwrap()).unwrap();
        assert!(url.contains("/poe2/Dawn%20of%20the%20Hunt?"));
        assert_eq!(q["query"]["filters"]["type_filters"]["filters"]["category"]["option"], "armour.helmet");
        assert_eq!(q["query"]["filters"]["req_filters"]["filters"]["lvl"]["max"], 32);
        let f = q["query"]["stats"][0]["filters"].as_array().unwrap();
        assert_eq!(f.len(), 3);
        assert_eq!(f[0]["id"], "pseudo.pseudo_total_life");
        assert_eq!(f[1]["id"], "pseudo.pseudo_total_fire_resistance");
        assert_eq!(f[2]["id"], "explicit.stat_ms");
        assert_eq!(q["query"]["stats"][0]["value"]["min"], 1);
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
        .unwrap_or_else(|| "Standard".into())
}
