//! What to do with an item: cheap leveling crafts (currency), quality, rune sockets — or vendor/salvage it.
//! Rules of thumb only; the value of the result is always judged by PoB elsewhere.
use crate::engine::{is_armour, is_caster, GameData, Item};

/// Open prefix / suffix slots of an item (rare: 3+3, magic: 1+1).
pub fn open_affixes(gd: &GameData, item: &Item) -> (usize, usize) {
    let (mut p, mut s) = (0usize, 0usize);
    // (a stat can have two lines: where the item names its stats, count those)
    for m in item.affixes.iter().filter_map(|id| gd.mods.iter().find(|m| m.raw.id == *id)) {
        if m.raw.t == "P" { p += 1 } else { s += 1 }
    }
    for m in item.mods.iter().filter(|m| item.affixes.is_empty() && m.kind == "explicit" && !m.key.is_empty()) {
        match gd.affix_type(&m.key) {
            Some("P") => p += 1,
            Some("S") => s += 1,
            _ => {}
        }
    }
    let max: usize = match item.rarity.as_str() {
        "RARE" => 3,
        "MAGIC" => 1,
        _ => 0,
    };
    (max.saturating_sub(p), max.saturating_sub(s))
}

fn quality_currency(ty: &str) -> Option<&'static str> {
    if is_armour(ty) || ty == "Focus" || ty == "Quiver" {
        Some("Armourer's Scrap")
    } else if is_caster(ty) {
        Some("Arcanist's Etcher")
    } else if matches!(ty, "Ring" | "Amulet" | "Belt") {
        None
    } else {
        Some("Blacksmith's Whetstone")
    }
}
fn socketable(ty: &str) -> bool {
    !matches!(ty, "Ring" | "Amulet" | "Belt" | "Quiver")
}

/// Advice for an item. `best_base` = the best base for that slot at your level; `dropped` = a new drop (not worn).
pub fn advice(gd: &GameData, item: &Item, level: f64, best_base: Option<usize>, dropped: bool) -> Vec<String> {
    let mut out = vec![];
    let ty = item.ty.clone().unwrap_or_default();
    let base_lvl = item.base_data.map(|b| gd.bases[b].req.l).unwrap_or(0.0);
    let best_lvl = best_base.map(|b| gd.bases[b].req.l).unwrap_or(base_lvl);
    let good_base = item.base_data.is_some() && (Some(item.base_data.unwrap()) == best_base || base_lvl + 6.0 >= best_lvl) && base_lvl <= level;
    let (op, os) = open_affixes(gd, item);
    match item.rarity.as_str() {
        "UNIQUE" => {}
        "NORMAL" if good_base => out.push("A good base for your level. An Orb of Alchemy makes it rare in one go. Or step by step: Orb of Transmutation, Orb of Augmentation, Regal Orb.".into()),
        "MAGIC" => {
            let n = item.mods.iter().filter(|m| m.kind == "explicit").count();
            if n < 2 && good_base {
                out.push("It has one stat. An Orb of Augmentation adds a second.".to_string());
            } else if good_base {
                out.push("It has two stats. A Regal Orb makes it rare and adds a third.".into());
            }
        }
        "RARE" => {
            let open = op + os;
            if open > 0 && !dropped {
                out.push(format!("Room for {open} more stat{}. An Exalted Orb adds a random one.", if open > 1 { "s" } else { "" }));
            }
        }
        _ => {}
    }
    if !dropped && item.rarity != "UNIQUE" {
        if let Some(q) = quality_currency(&ty).filter(|_| item.quality < 20.0 && !ty.is_empty()) {
            if item.base_data.map_or(false, |b| gd.bases[b].ar.is_some() || gd.bases[b].wp.is_some()) {
                out.push(format!("Its quality is {}%. {q} raises it, up to 20%.", item.quality));
            }
        }
        if socketable(&ty) && item.sockets == 0.0 && !ty.is_empty() {
            out.push("No rune socket yet. An Artificer's Orb adds one.".into());
        }
    }
    out
}

/// One line for a drop that isn't for you.
pub fn not_for_you(item: &Item) -> String {
    if item.quality > 0.0 || item.sockets > 0.0 {
        "Salvage it for quality currency, or sell it for gold.".into()
    } else {
        "Sell it to a vendor for gold.".into()
    }
}
