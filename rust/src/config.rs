//! config.local.json (API key, PoE account tokens) and the saved app setup in .cache — the same files the
//! original version used, so an existing setup carries over.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

use crate::paths;

pub fn read() -> Map<String, Value> {
    std::fs::read_to_string(paths::config_file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
pub fn write(c: &Map<String, Value>) {
    write_whole(&paths::config_file(), &serde_json::to_string_pretty(c).unwrap_or_default());
}
/// Never half a file, whatever happens in the middle: it's written next to the old one and then takes its place.
fn write_whole(file: &std::path::Path, text: &str) {
    let aside = file.with_extension("tmp");
    let done = std::fs::File::create(&aside).and_then(|mut f| {
        use std::io::Write;
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    if done.and_then(|_| std::fs::rename(&aside, file)).is_err() {
        let _ = std::fs::write(file, text); // (something holds the old one open)
    }
}
pub fn api_key() -> Option<String> {
    std::env::var("ANTHROPIC_API_KEY").ok().filter(|k| !k.is_empty()).or_else(|| read().get("apiKey").and_then(|v| v.as_str()).map(String::from))
}
pub fn set_api_key(k: Option<&str>) {
    let mut c = read();
    match k {
        Some(k) => c.insert("apiKey".into(), Value::String(k.into())),
        None => c.remove("apiKey"),
    };
    write(&c);
}

/// Your pathofexile.com website session (the POESESSID cookie), for whispering / travelling from the app and for the
/// trade site's logged-in limits. Kept only in config.local.json and sent only to www.pathofexile.com.
pub fn trade_session() -> Option<String> {
    read().get("poesessid").and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}
pub fn set_trade_session(v: Option<&str>) {
    let mut c = read();
    match v.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => c.insert("poesessid".into(), Value::String(v.into())),
        None => c.remove("poesessid"),
    };
    write(&c);
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct HistoryEntry {
    pub at: i64,
    pub name: String,
    pub rarity: String,
    pub slot: String,
    pub verdict: String,
    pub impact: String,
    pub raw: String,
    /// kept because it takes resistance maps ask for, not for its level (`DropVerdict::waits`)
    #[serde(default)]
    pub waits: bool,
}

/// App setup: target build, act, pasted gear, item history, fight mode. Saved in .cache/app-state.json.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppState {
    pub plan_text: String,
    pub plan_label: String,
    pub char_text: String,
    pub use_account: bool,
    pub level: f64,
    pub act: String,
    pub gear: BTreeMap<String, String>,
    pub candidate: String,
    pub watch: bool,
    pub history: Vec<HistoryEntry>,
    pub combat_mode: String,
    pub combat_overrides: BTreeMap<String, bool>,
    /// overlay (HUD) — native app only
    pub overlay: bool,
    pub hud: bool,
    pub hud_pos: Option<(f32, f32)>,
    pub verdict_pos: Option<(f32, f32)>,
    /// campaign rewards you've ticked (journey::CAMPAIGN ids)
    pub campaign_done: std::collections::BTreeSet<String>,
    pub journal: crate::journey::Journal,
    /// saved setups (build + character) you can switch between
    pub profiles: Vec<Profile>,
    pub active_profile: String,
    pub filter: FilterSettings,
    pub coach_chat: Vec<ChatLine>,
    /// closing the window keeps the app running in the tray
    pub close_to_tray: bool,
    /// show the overlay while the game runs, hide it when it closes
    pub overlay_with_game: bool,
    /// shopping list budget, Exalted Orbs
    pub shop_budget: f64,
    /// solo self-found / hardcore: None = from the league name
    pub ssf: Option<bool>,
    pub hardcore: Option<bool>,
    /// damage against staying alive: by the build you follow unless you pick
    #[serde(deserialize_with = "crate::learn::lenient")]
    pub balance: crate::combat::Balance,
    /// chime + flash on the overlay when a copied item is an upgrade
    pub upgrade_alert: bool,
    /// answer the browser extension, on this PC only
    pub trade_page: bool,
    /// advice you turned down and how earlier advice turned out, per character and build
    #[serde(deserialize_with = "crate::learn::lenient")]
    pub learn: crate::learn::Memory,
    /// how far each character is among the bosses, and which one the plan aims at, by character name ("" = pasted)
    #[serde(deserialize_with = "crate::learn::lenient")]
    pub bosses: BTreeMap<String, crate::boss::Progress>,
    /// whose `act` and `campaign_done` these are, by character name ("" = pasted). None = from before this was kept
    pub act_of: Option<String>,
    /// the same for the other characters
    pub acts: BTreeMap<String, Reached>,
}
/// How far a character is in the campaign.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Reached {
    pub act: String,
    pub campaign_done: std::collections::BTreeSet<String>,
}
/// A saved setup: which build you follow with which character.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub name: String,
    pub plan_text: String,
    pub plan_label: String,
    pub char_text: String,
    pub use_account: bool,
    pub character: Option<String>,
    pub level: f64,
    pub act: String,
    pub campaign_done: std::collections::BTreeSet<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterSettings {
    /// keep the build-aware filter file updated as you play
    pub enabled: bool,
    /// your normal filter (file name in the game's filter folder) — ours goes on top of it
    pub base: Option<String>,
    /// hide normal/magic gear of item types your build never wears (after act 1)
    pub hide_clutter: bool,
    pub last_written: Option<i64>,
}
impl Default for FilterSettings {
    fn default() -> Self {
        FilterSettings { enabled: false, base: None, hide_clutter: false, last_written: None }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ChatLine {
    pub role: String,
    pub text: String,
}
impl Default for AppState {
    fn default() -> Self {
        AppState {
            plan_text: String::new(),
            plan_label: String::new(),
            char_text: String::new(),
            use_account: false,
            level: 1.0,
            act: "1".into(),
            gear: BTreeMap::new(),
            candidate: String::new(),
            watch: true,
            history: vec![],
            combat_mode: "clear".into(),
            combat_overrides: BTreeMap::new(),
            overlay: true,
            hud: true,
            hud_pos: None,
            verdict_pos: None,
            campaign_done: Default::default(),
            journal: Default::default(),
            profiles: vec![],
            active_profile: String::new(),
            filter: FilterSettings::default(),
            coach_chat: vec![],
            close_to_tray: false,
            overlay_with_game: true,
            shop_budget: 10.0,
            ssf: None,
            hardcore: None,
            balance: Default::default(),
            upgrade_alert: true,
            trade_page: false,
            learn: Default::default(),
            bosses: BTreeMap::new(),
            act_of: None,
            acts: BTreeMap::new(),
        }
    }
}
impl AppState {
    pub fn load() -> AppState {
        AppState::load_from(&paths::state_dir())
    }
    /// A file that can't be read is kept as app-state.bad.json (the next save would be the end of it), and the copy of the start
    /// before is used.
    fn load_from(dir: &std::path::Path) -> AppState {
        let (file, last) = (dir.join("app-state.json"), dir.join("app-state.last.json"));
        let read = |f: &std::path::Path| std::fs::read_to_string(f).ok().and_then(|s| serde_json::from_str::<AppState>(&s).ok());
        if let Some(s) = read(&file) {
            let _ = std::fs::copy(&file, &last);
            return s;
        }
        if file.is_file() {
            let _ = std::fs::copy(&file, dir.join("app-state.bad.json"));
        }
        read(&last).unwrap_or_default()
    }
    pub fn save(&self) {
        // screenshots never keep the state they make up
        if cfg!(feature = "shots") && std::env::args().any(|a| a == "--shots") {
            return;
        }
        let dir = paths::state_dir();
        let _ = std::fs::create_dir_all(&dir);
        static LAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(t) = serde_json::to_string(self) {
            // (nothing new: the disk is left alone)
            if last.as_ref() != Some(&t) {
                write_whole(&dir.join("app-state.json"), &t);
                *last = Some(t);
            }
        }
    }
    /// Current setup as a profile.
    pub fn to_profile(&self, name: &str, character: Option<String>) -> Profile {
        Profile {
            name: name.into(),
            plan_text: self.plan_text.clone(),
            plan_label: self.plan_label.clone(),
            char_text: self.char_text.clone(),
            use_account: self.use_account,
            character,
            level: self.level,
            act: self.act.clone(),
            campaign_done: self.campaign_done.clone(),
        }
    }
    pub fn apply_profile(&mut self, p: &Profile) {
        self.plan_text = p.plan_text.clone();
        self.plan_label = p.plan_label.clone();
        self.char_text = p.char_text.clone();
        self.use_account = p.use_account;
        self.level = p.level;
        self.act = p.act.clone();
        self.campaign_done = p.campaign_done.clone();
        self.active_profile = p.name.clone();
        self.gear.clear();
        self.coach_chat.clear();
    }
    pub fn configured(&self) -> bool {
        !self.plan_text.trim().is_empty() || !self.char_text.trim().is_empty() || self.use_account
    }
}

/// The character last synced from the PoE account (.cache/character.json).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StoredCharacter {
    pub hash: String,
    pub at: i64,
    pub name: String,
    pub json: String,
    /// passives and levels the game's log has and the account doesn't yet
    #[serde(default, skip_serializing_if = "crate::taken::Ahead::is_empty")]
    pub ahead: crate::taken::Ahead,
}
/// The character as it is now: the account's, with what the game's log has on top.
pub fn stored_character() -> Option<StoredCharacter> {
    account_character().map(|mut c| {
        c.json = crate::taken::put_on(&c.json, &std::mem::take(&mut c.ahead));
        c
    })
}
/// The character as the account last gave it.
pub fn account_character() -> Option<StoredCharacter> {
    std::fs::read_to_string(paths::state_dir().join("character.json")).ok().and_then(|s| serde_json::from_str(&s).ok())
}
pub fn store_character(c: &StoredCharacter) {
    let dir = paths::state_dir();
    let _ = std::fs::create_dir_all(&dir);
    write_whole(&dir.join("character.json"), &serde_json::to_string(c).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_broken_state_file_loses_nothing() {
        let dir = std::env::temp_dir().join(format!("poe2-helper-state-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("app-state.json");
        assert_eq!(AppState::load_from(&dir), AppState::default());
        let st = AppState { plan_label: "Mine".into(), ..Default::default() };
        let text = serde_json::to_string(&st).unwrap();
        write_whole(&file, &text);
        assert_eq!(AppState::load_from(&dir), st);
        std::fs::write(&file, &text[..text.len() / 2]).unwrap();
        assert_eq!(AppState::load_from(&dir), st);
        assert_eq!(std::fs::read_to_string(dir.join("app-state.bad.json")).unwrap(), text[..text.len() / 2]);
        // one odd part doesn't take the rest with it
        std::fs::write(&file, r#"{"planLabel":"Mine","bosses":{"Ann":7}}"#).unwrap();
        assert_eq!(AppState::load_from(&dir), st);
        std::fs::write(&file, r#"{"planLabel":"Mine","balance":"odd"}"#).unwrap();
        assert_eq!(AppState::load_from(&dir), st);
        std::fs::write(&file, r#"{"planLabel":"Mine","balance":"safer"}"#).unwrap();
        assert_eq!(AppState::load_from(&dir), AppState { balance: crate::combat::Balance::Safer, ..st });
        assert!(!dir.join("app-state.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
