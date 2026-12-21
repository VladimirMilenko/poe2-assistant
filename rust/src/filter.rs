//! Build-aware loot filter: highlights the bases, item types, runes, gems and currency that matter for your build at
//! your level, layered on top of the filter you normally use (ours goes first; anything we don't match falls through
//! to yours). Rewritten when your level or build changes.
use std::path::PathBuf;

use crate::engine::GameData;
use crate::model::Analysis;

pub const FILE_NAME: &str = "PoE2 Assistant.filter";

/// Documents\My Games\Path of Exile 2 (follows a OneDrive-redirected Documents folder).
pub fn filter_dir() -> PathBuf {
    documents().join("My Games").join("Path of Exile 2")
}
#[cfg(windows)]
fn documents() -> PathBuf {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};
    unsafe {
        let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
        if SHGetKnownFolderPath(&FOLDERID_Documents, 0, std::ptr::null_mut(), &mut p) == 0 && !p.is_null() {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            CoTaskMemFree(p as _);
            return PathBuf::from(s);
        }
    }
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Documents")
}
#[cfg(not(windows))]
fn documents() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Documents")
}

/// Filters in the game's folder (not ours) — candidates for "my normal filter".
pub fn existing_filters() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(filter_dir())
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.to_lowercase().ends_with(".filter") && n != FILE_NAME).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// In-game item class for an item type.
pub fn class_of(ty: &str, sub: &str) -> Option<&'static str> {
    Some(match ty {
        "Body Armour" => "Body Armours",
        "Helmet" => "Helmets",
        "Gloves" => "Gloves",
        "Boots" => "Boots",
        "Ring" => "Rings",
        "Amulet" => "Amulets",
        "Belt" => "Belts",
        "Shield" => "Shields",
        "Focus" => "Foci",
        "Quiver" => "Quivers",
        "Wand" => "Wands",
        "Staff" if sub == "Warstaff" => "Quarterstaves",
        "Staff" => "Staves",
        "Sceptre" => "Sceptres",
        "Bow" => "Bows",
        "Crossbow" => "Crossbows",
        "Spear" => "Spears",
        "Talisman" => "Talismans",
        "Flail" => "Flails",
        "Dagger" => "Daggers",
        "Claw" => "Claws",
        "One Hand Mace" => "One Hand Maces",
        "Two Hand Mace" => "Two Hand Maces",
        "One Hand Sword" => "One Hand Swords",
        "Two Hand Sword" => "Two Hand Swords",
        "One Hand Axe" => "One Hand Axes",
        "Two Hand Axe" => "Two Hand Axes",
        _ => return None,
    })
}
const GEAR_CLASSES: [&str; 22] = [
    "Body Armours", "Helmets", "Gloves", "Boots", "Shields", "Foci", "Quivers", "Wands", "Staves", "Quarterstaves", "Sceptres", "Bows", "Crossbows", "Spears", "Talismans", "Flails",
    "Daggers", "Claws", "One Hand Maces", "Two Hand Maces", "One Hand Swords", "Two Hand Swords",
];
const CURRENCY: [&str; 12] = [
    "Orb of Transmutation", "Orb of Augmentation", "Regal Orb", "Orb of Alchemy", "Exalted Orb", "Chaos Orb", "Artificer's Orb", "Jeweller's Orb", "Divine Orb", "Vaal Orb", "Orb of Annulment",
    "Gemcutter's Prism",
];

fn q(names: &[String]) -> String {
    names.iter().map(|n| format!("\"{}\"", n.replace('"', ""))).collect::<Vec<_>>().join(" ")
}

/// The highlight blocks for this analysis. Empty when there's no item layer yet.
pub fn blocks(a: &Analysis, gd: &GameData, hide_clutter: bool) -> String {
    let Some(layer) = a.items.as_ref() else { return String::new() };
    let level = a.level();
    let mut bases: Vec<String> = vec![];
    let mut classes: Vec<&'static str> = vec![];
    let mut runes: Vec<String> = vec![];
    for e in layer.slots.values() {
        for b in e.best_base.iter().chain(e.alt_bases.iter()) {
            if !bases.contains(&b.n) {
                bases.push(b.n.clone());
            }
            if let Some(c) = class_of(&b.ty, &b.st) {
                if !classes.contains(&c) {
                    classes.push(c);
                }
            }
        }
        for r in &e.runes {
            if !runes.contains(&r.name) {
                runes.push(r.name.clone());
            }
        }
    }
    // the rune types the build's gear can use at your level (best per slot came from the item engine)
    for r in gd.runes.iter().filter(|r| r.raw.l <= level && r.raw.ty == "Rune") {
        if runes.len() >= 12 {
            break;
        }
        if r.raw.x.iter().any(|x| x.to_lowercase().contains("resistance")) && !runes.contains(&r.raw.n) {
            runes.push(r.raw.n.clone());
        }
    }
    let who = a.you.as_ref().map(|y| y.state.who().to_string()).unwrap_or_default();
    let mut f = String::new();
    f += &format!("# ── PoE2 Assistant: highlights for your {who} at level {level} ({}). Rewritten as you level. ──\n\n", chrono::Local::now().format("%Y-%m-%d %H:%M"));
    if !bases.is_empty() {
        f += &format!(
            "Show # rare items on the best bases for your build\n\tRarity Rare\n\tBaseType == {}\n\tSetFontSize 42\n\tSetTextColor 255 220 120 255\n\tSetBorderColor 255 200 80 255\n\tSetBackgroundColor 45 32 8 235\n\tPlayEffect Yellow\n\tMinimapIcon 1 Yellow Star\n\tPlayAlertSound 2 200\n\n",
            q(&bases)
        );
    }
    if !classes.is_empty() {
        f += &format!(
            "Show # any rare of an item type your build wears\n\tRarity Rare\n\tClass == {}\n\tSetFontSize 38\n\tSetTextColor 255 230 160 255\n\tSetBorderColor 200 160 80 255\n\tMinimapIcon 2 Yellow Circle\n\n",
            q(&classes.iter().map(|c| c.to_string()).collect::<Vec<_>>())
        );
    }
    if !bases.is_empty() {
        f += &format!(
            "Show # crafting bases for your build (Transmute / Augment / Regal them)\n\tRarity Normal Magic\n\tBaseType == {}\n\tSetFontSize 36\n\tSetBorderColor 90 160 255 255\n\tMinimapIcon 2 Blue Diamond\n\n",
            q(&bases)
        );
    }
    f += "Show # uncut gems: skill levels, supports and spirit\n\tBaseType \"Uncut\"\n\tSetFontSize 42\n\tSetTextColor 30 220 220 255\n\tSetBorderColor 30 220 220 255\n\tPlayEffect Cyan\n\tMinimapIcon 1 Cyan Triangle\n\tPlayAlertSound 6 200\n\n";
    if !runes.is_empty() {
        f += &format!("Show # runes for your gear's sockets\n\tBaseType == {}\n\tSetFontSize 38\n\tSetBorderColor 150 120 255 255\n\tMinimapIcon 2 Purple Hexagon\n\n", q(&runes));
    }
    f += &format!(
        "Show # crafting currency you'll use while levelling\n\tBaseType {}\n\tSetFontSize 40\n\tSetTextColor 240 200 120 255\n\tSetBorderColor 240 200 120 255\n\tMinimapIcon 1 Orange Kite\n\n",
        q(&CURRENCY.iter().map(|c| c.to_string()).collect::<Vec<_>>())
    );
    if hide_clutter {
        let hide: Vec<String> = GEAR_CLASSES.iter().filter(|c| !classes.contains(c)).map(|c| c.to_string()).collect();
        if !hide.is_empty() {
            f += &format!("Hide # normal/magic gear your build never wears (after the first areas)\n\tRarity Normal Magic\n\tClass == {}\n\tAreaLevel >= 12\n\n", q(&hide));
        }
    }
    f
}

/// Write our filter: highlight blocks, then your normal filter (or a show-everything fallback).
pub fn write(a: &Analysis, gd: &GameData, base: Option<&str>, hide_clutter: bool) -> anyhow::Result<PathBuf> {
    let ours = blocks(a, gd, hide_clutter);
    if ours.is_empty() {
        anyhow::bail!("No analysis yet.");
    }
    let dir = filter_dir();
    std::fs::create_dir_all(&dir)?;
    let tail = match base {
        Some(b) => {
            let t = std::fs::read_to_string(dir.join(b)).map_err(|e| anyhow::anyhow!("Could not read {b}: {e}"))?;
            format!("# ── below: your filter \"{b}\" ──\n\n{}", t.trim_start_matches('\u{feff}'))
        }
        None => "# ── everything else ──\nShow\n".into(),
    };
    let path = dir.join(FILE_NAME);
    std::fs::write(&path, format!("{ours}{tail}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Base, RawGameData};
    use crate::model::{BaseInfo, EngineSlot, ItemLayer, RuneOpt};
    #[test]
    fn writes_highlight_blocks() {
        let gd = GameData::new(RawGameData { bases: vec![Base { n: "Iron Cap".into(), ty: "Helmet".into(), ..Default::default() }], ..Default::default() });
        let mut a = Analysis::default();
        let mut slots = std::collections::BTreeMap::new();
        slots.insert(
            "Helmet".to_string(),
            EngineSlot {
                best_base: Some(BaseInfo { n: "Iron Cap".into(), ty: "Helmet".into(), ..Default::default() }),
                alt_bases: vec![BaseInfo { n: "Soldier Cap".into(), ty: "Helmet".into(), ..Default::default() }],
                runes: vec![RuneOpt { name: "Desert Rune".into(), text: "+10% fire res".into(), level: 5.0 }],
                ..Default::default()
            },
        );
        slots.insert("Weapon 1".to_string(), EngineSlot { best_base: Some(BaseInfo { n: "Long Bow".into(), ty: "Bow".into(), ..Default::default() }), ..Default::default() });
        a.items = Some(ItemLayer { slots, ..Default::default() });
        let f = blocks(&a, &gd, true);
        assert!(f.contains("BaseType == \"Long Bow\" \"Iron Cap\" \"Soldier Cap\"") || f.contains("BaseType == \"Iron Cap\" \"Soldier Cap\" \"Long Bow\""));
        assert!(f.contains("Class == \"Helmets\" \"Bows\""));
        assert!(f.contains("\"Desert Rune\""));
        assert!(f.contains("BaseType \"Uncut\""));
        let hide = f.lines().skip_while(|l| !l.starts_with("Hide")).find(|l| l.contains("Class ==")).unwrap();
        assert!(!hide.contains("\"Helmets\"") && !hide.contains("\"Bows\"") && hide.contains("\"Gloves\""));
        // every block is well-formed: a Show/Hide line followed by tab-indented lines
        for block in f.split("\n\n").filter(|b| !b.trim().is_empty() && !b.trim_start().starts_with('#')) {
            let mut lines = block.lines();
            assert!(lines.next().unwrap().starts_with("Show") || block.starts_with("Hide"));
            assert!(lines.all(|l| l.starts_with('\t')), "{block}");
        }
    }
}
