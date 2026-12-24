//! PoE2 in-game build planner files (.build JSON): convert items to PoB item text and keep the guide's notes.
//! Tree + skills are imported by PoB itself (Modules/BuildExportPoE2.lua) via Bridge.importBuildFile.
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::model::ExtraItem;

pub(crate) fn slot_map(id: &str) -> Option<&'static str> {
    Some(match id {
        "Weapon1" => "Weapon 1",
        "Offhand1" => "Weapon 2",
        "Helm1" => "Helmet",
        "BodyArmour1" => "Body Armour",
        "Gloves1" => "Gloves",
        "Boots1" => "Boots",
        "Amulet1" => "Amulet",
        "Ring1" => "Ring 1",
        "Ring2" => "Ring 2",
        "Belt1" => "Belt",
        _ => return None,
    })
}
fn rarity_by_colour(c: &str) -> &'static str {
    match c {
        "255, 255, 119" => "RARE",
        "175, 96, 37" => "UNIQUE",
        "136, 136, 255" => "MAGIC",
        "200, 200, 200" => "NORMAL",
        _ => "RARE",
    }
}
const IMPLICIT_COLOUR: &str = "184, 218, 241";

pub fn is_build_file(text: &str) -> bool {
    let t = text.trim();
    if !t.starts_with('{') {
        return false;
    }
    match serde_json::from_str::<Value>(t) {
        Ok(j) => j["passives"].is_array() || j["skills"].is_array() || j["inventory_slots"].is_array(),
        Err(_) => false,
    }
}

pub struct Converted {
    pub raw: String,
    pub rarity: String,
    pub name: String,
    pub base: String,
    pub note: Option<String>,
}

/// Parse one in-game markup item: header (rarity colour, name/note + base), implicit and explicit lines.
pub fn convert_markup_item(markup: &str) -> Option<Converted> {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^<rgb\(([\d, ]+)\)>\{<b>\{([\s\S]*?)\}\}").unwrap());
    static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<rgb\(([\d, ]+)\)>\{([^{}]*)\}").unwrap());
    let text = markup.replace('\r', "");
    let head = HEAD.captures(&text)?;
    let rarity = rarity_by_colour(&head[1]).to_string();
    let head_lines: Vec<String> = head[2].split('\n').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let body = &text[head.get(0).unwrap().end()..];
    let (mut implicits, mut explicits) = (vec![], vec![]);
    for m in LINE.captures_iter(body) {
        let line = m[2].trim().to_string();
        if line.is_empty() {
            continue;
        }
        if &m[1] == IMPLICIT_COLOUR {
            implicits.push(line)
        } else {
            explicits.push(line)
        }
    }
    let (name, base, note);
    if head_lines.len() >= 2 {
        base = head_lines[head_lines.len() - 1].clone();
        if rarity == "UNIQUE" {
            name = head_lines[0].clone();
            note = None;
        } else {
            note = Some(head_lines[..head_lines.len() - 1].join(" "));
            name = format!("Plan {base}");
        }
    } else {
        name = head_lines.first().cloned().unwrap_or_else(|| "Item".into());
        base = head_lines.first().cloned().unwrap_or_default();
        note = None;
    }
    let mut lines = vec![format!("Rarity: {rarity}"), name.clone()];
    if rarity == "RARE" || rarity == "UNIQUE" {
        lines.push(base.clone());
    }
    if !implicits.is_empty() {
        lines.push(format!("Implicits: {}", implicits.len()));
        lines.extend(implicits);
    }
    lines.extend(explicits);
    Some(Converted { raw: lines.join("\n"), rarity, name, base, note })
}

pub struct BuildFile {
    pub name: String,
    pub items: BTreeMap<String, String>,
    pub notes: BTreeMap<String, String>,
    pub extra: Vec<ExtraItem>,
    pub json: String,
}

pub fn parse_build_file(text: &str) -> anyhow::Result<BuildFile> {
    let json: Value = serde_json::from_str(text)?;
    let mut items = BTreeMap::new();
    let mut notes = BTreeMap::new();
    let mut extra = vec![];
    for slot in json["inventory_slots"].as_array().into_iter().flatten() {
        let Some(conv) = slot["additional_text"].as_str().and_then(convert_markup_item) else { continue };
        let id = slot["inventory_id"].as_str().unwrap_or("");
        match slot_map(id) {
            Some(ps) if !items.contains_key(ps) => {
                items.insert(ps.to_string(), conv.raw);
                if let Some(n) = conv.note {
                    notes.insert(ps.to_string(), n);
                }
            }
            _ => extra.push(ExtraItem {
                id: id.to_string(),
                name: if conv.rarity == "UNIQUE" || conv.base.is_empty() { conv.name } else { conv.base },
                rarity: conv.rarity,
                note: conv.note,
            }),
        }
    }
    Ok(BuildFile { name: json["name"].as_str().unwrap_or("Imported build").to_string(), items, notes, extra, json: text.to_string() })
}
