//! Background services shared by the main window and the overlay: the PoB engine + assistant, PoE account sync,
//! the game log watcher and the clipboard watcher. Everything here is blocking and runs off the UI thread; the UI
//! learns about changes through `Event`s.
use anyhow::{bail, Result};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::account::{now_ms, PoeAccount};
use crate::assistant::Assistant;
use crate::clientlog::{find_client_log, ClientLogWatcher, LogEvent};
use crate::config::{self, StoredCharacter};
use crate::engine::{GameData, RawGameData};
use crate::paths;
use crate::pob::PobEngine;

#[derive(Clone, Debug)]
pub enum Event {
    /// account character synced (changed = new data)
    Character { changed: bool, level: Option<u32>, name: String },
    AccountError(String),
    /// login finished (Ok) or failed
    Login(Result<(), String>),
    Level { character: String, level: u32 },
    Area(String),
    /// a player died (name from the log) — the store checks it's you
    Death(String),
    AreaLevel(u32, String),
    LogFound(String),
    /// item-looking text copied in the game (Ctrl+C)
    Clipboard(String),
    DataReady,
    /// Path of Building is being downloaded (`update::stage`), or is here now
    Engine { ready: bool },
    /// the coach turned advice down or brought it back, because you asked it to
    Advice(crate::coach::AdviceChange),
    /// the browser extension asks about an item: who is it for?
    TradePage(flume::Sender<crate::tradepage::Now>),
}

pub struct Services {
    pub pob: Arc<PobEngine>,
    pub assistant: Arc<Assistant>,
    pub account: Arc<PoeAccount>,
    pub log: Arc<ClientLogWatcher>,
    pub page: crate::tradepage::TradePage,
    tx: flume::Sender<Event>,
    pub rx: flume::Receiver<Event>,
    syncing: Mutex<()>,
    soon_gen: AtomicU64,
    level_gen: AtomicU64,
    passive_gen: AtomicU64,
    clip_on: Arc<AtomicBool>,
}

impl Services {
    pub fn new() -> Arc<Services> {
        let pob = Arc::new(PobEngine::new());
        let assistant = Arc::new(Assistant::new(pob.clone()));
        let ua = format!("Path of Building/{}", paths::pob_version().unwrap_or_else(|| "0.0".into()));
        let (tx, rx) = flume::unbounded();
        Arc::new(Services {
            pob,
            assistant,
            account: Arc::new(PoeAccount::new(ua)),
            log: Arc::new(ClientLogWatcher::new()),
            page: Default::default(),
            tx,
            rx,
            syncing: Mutex::new(()),
            soon_gen: AtomicU64::new(0),
            level_gen: AtomicU64::new(0),
            passive_gen: AtomicU64::new(0),
            clip_on: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn emit(&self, e: Event) {
        let _ = self.tx.send(e);
    }

    /// Boot: game data, PoB engine, game log, periodic account sync. Returns immediately.
    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::spawn(move || {
            me.load_game_data(false);
            me.start_engine();
        });
        let me = self.clone();
        std::thread::spawn(move || me.client_log_loop());
        let me = self.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(60));
            let p = me.account.poe();
            if !p.auto_sync || p.character.is_none() || p.refresh_token.is_none() {
                continue;
            }
            let every = (p.interval_min.unwrap_or(10).max(5) as i64) * 60_000;
            if p.last_sync.map_or(true, |t| now_ms() - t >= every) {
                let _ = me.sync_character(false);
            }
        });
    }

    /// Start Path of Building. The first time it's downloaded; also when that failed and you try again.
    pub fn start_engine(&self) {
        // (one at a time: "Try again" can be pressed twice)
        static ONE: Mutex<()> = Mutex::new(());
        let Ok(_one) = ONE.try_lock() else { return };
        let new = !paths::pob_installed() || crate::update::unfinished();
        if new {
            match crate::update::install(&|| self.emit(Event::Engine { ready: false })) {
                Ok(()) => crate::logfile::log("Path of Building downloaded"),
                Err(e) => return crate::logfile::log(format!("Path of Building's download failed: {e:#}")),
            }
        }
        if let Err(e) = self.pob.start() {
            crate::logfile::log(format!("PoB engine failed to start: {e:#}"));
            // a file may be missing or damaged: get those again, and start once more
            if !new {
                match self.replace_engine() {
                    Ok(v) => crate::logfile::log(format!("Path of Building checked and started ({v})")),
                    Err(e) => crate::logfile::log(format!("Path of Building couldn't be repaired: {e:#}")),
                }
            }
        }
        if self.assistant.gd.read().unwrap().is_none() {
            self.load_game_data(true);
        }
        if crate::update::arrived() {
            self.emit(Event::Engine { ready: true });
        }
    }

    /// data/gamedata.json, or (missing / `rebuild`) exported from the installed PoB and saved.
    pub fn load_game_data(&self, rebuild: bool) -> bool {
        let file = paths::data_file();
        if !rebuild {
            if let Some(raw) = std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str::<RawGameData>(&s).ok()) {
                *self.assistant.gd.write().unwrap() = Some(Arc::new(GameData::new(raw)));
                self.emit(Event::DataReady);
                return true;
            }
        }
        if !paths::pob_installed() {
            return false;
        }
        match self.assistant.export_game_data() {
            Ok(mut v) => {
                v["meta"] = json!({
                    "source": format!("PathOfBuilding-PoE2@{}", paths::pob_commit().or(paths::pob_version()).unwrap_or_else(|| "local".into())),
                    "built": chrono::Utc::now().to_rfc3339(),
                });
                let _ = std::fs::create_dir_all(file.parent().unwrap());
                let _ = std::fs::write(&file, serde_json::to_string(&v).unwrap_or_default());
                if let Ok(raw) = serde_json::from_value::<RawGameData>(v) {
                    *self.assistant.gd.write().unwrap() = Some(Arc::new(GameData::new(raw)));
                    self.emit(Event::DataReady);
                    return true;
                }
                false
            }
            Err(e) => {
                crate::logfile::log(format!("Game data export failed: {e:#}"));
                false
            }
        }
    }

    // ───────── account sync ─────────

    /// Read the picked character from the account. `wait`: after an update that is already running (it may be reading the
    /// character picked before), instead of giving up.
    pub fn sync_character(&self, wait: bool) -> Result<(bool, Option<u32>, String)> {
        let _g = match self.syncing.try_lock() {
            Ok(g) => g,
            Err(_) if wait => self.syncing.lock().unwrap_or_else(|e| e.into_inner()),
            Err(_) => bail!("Already updating."),
        };
        let Some(name) = self.account.poe().character else { bail!("Pick a character first.") };
        match self.account.character(&name) {
            Ok(data) => {
                use sha1::Digest;
                let json = serde_json::to_string(&data)?;
                let hash = hex::encode(sha1::Sha1::digest(crate::extras::what_counts(&json).as_bytes()));
                let ahead = self.ahead_of(&name, &json);
                let level = ahead.level.or(data["character"]["level"].as_u64().map(|l| l as u32));
                let changed = self.keep(StoredCharacter { hash, at: now_ms(), name: name.clone(), json, ahead });
                self.account.set_poe(json!({ "lastSync": now_ms(), "lastError": null }));
                self.emit(Event::Character { changed, level, name: name.clone() });
                Ok((changed, level, name))
            }
            Err(e) => {
                self.account.set_poe(json!({ "lastError": e.to_string() }));
                self.emit(Event::AccountError(e.to_string()));
                Err(e)
            }
        }
    }

    /// What the game's log has on top of the character the account gave.
    fn ahead_of(&self, name: &str, json: &str) -> crate::taken::Ahead {
        let (log, level) = {
            let s = self.log.status.lock().unwrap();
            (s.passives.clone(), s.levels.get(name).copied())
        };
        let links = if log.is_empty() { None } else { crate::taken::Links::newest() };
        crate::taken::ahead(json, &log, level, links.as_deref())
    }
    /// Store it if anything is new. True if something numbers depend on is.
    fn keep(&self, c: StoredCharacter) -> bool {
        let before = config::account_character();
        if before.as_ref().map_or(false, |p| p.name == c.name && p.json == c.json && p.ahead == c.ahead) {
            return false;
        }
        let counts = |c: &StoredCharacter| crate::extras::what_counts(&crate::taken::put_on(&c.json, &c.ahead));
        let changed = before.map_or(true, |p| p.name != c.name || counts(&p) != counts(&c));
        config::store_character(&c);
        changed
    }
    /// Passives were taken or refunded in the game: count them now, the account may take minutes. (A moment later, because
    /// several are often taken in a row.)
    fn passives_soon(self: &Arc<Self>) {
        let gen = self.passive_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let me = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2_500));
            if me.passive_gen.load(Ordering::SeqCst) == gen {
                me.count_log();
            }
        });
    }
    pub fn count_log(&self) {
        let _g = self.syncing.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut c) = config::account_character().filter(|c| self.account.poe().character.as_deref() == Some(&c.name)) else { return };
        c.ahead = self.ahead_of(&c.name, &c.json);
        if self.keep(c.clone()) {
            let level = serde_json::from_str::<serde_json::Value>(&c.json).ok().and_then(|v| v["character"]["level"].as_u64().or(v["level"].as_u64())).map(|l| l as u32);
            self.emit(Event::Character { changed: true, level: c.ahead.level.or(level), name: c.name });
        }
    }

    /// Gear changes aren't in the log, but people swap gear around zone changes (town, hideout, next area) — so sync
    /// shortly after a zone change, and after an item check said "equip it". Never more than once a minute.
    pub fn sync_soon(self: &Arc<Self>, delay_ms: i64) -> bool {
        let p = self.account.poe();
        if !p.auto_sync || p.character.is_none() || p.refresh_token.is_none() {
            return false;
        }
        let wait = delay_ms.max(p.last_sync.unwrap_or(0) + 60_000 - now_ms());
        let gen = self.soon_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let me = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(wait.max(0) as u64));
            if me.soon_gen.load(Ordering::SeqCst) == gen {
                let _ = me.sync_character(false);
            }
        });
        true
    }

    fn on_log(self: &Arc<Self>, ev: LogEvent) {
        match ev {
            LogEvent::Level { character, level, .. } => {
                self.emit(Event::Level { character: character.clone(), level });
                let p = self.account.poe();
                if !p.auto_sync || p.character.as_deref() != Some(&character) {
                    return;
                }
                // wait a bit (people level up mid-fight), and keep at least 2 minutes between syncs
                let wait = 30_000i64.max(p.last_sync.unwrap_or(0) + 120_000 - now_ms());
                let gen = self.level_gen.fetch_add(1, Ordering::SeqCst) + 1;
                let me = self.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(wait as u64));
                    if me.level_gen.load(Ordering::SeqCst) == gen {
                        let _ = me.sync_character(false);
                    }
                });
            }
            LogEvent::Area(a) => {
                self.emit(Event::Area(a));
                self.sync_soon(5_000);
            }
            LogEvent::Passives => self.passives_soon(),
            LogEvent::Death(n) => self.emit(Event::Death(n)),
            LogEvent::AreaLevel(l, code) => self.emit(Event::AreaLevel(l, code)),
        }
    }

    /// Find the game log by itself: saved path → usual folders → registry / Steam / running game. Keep looking every 30 s.
    fn client_log_loop(self: &Arc<Self>) {
        loop {
            if !self.log.status.lock().unwrap().watching {
                let saved = self.account.poe().log_path;
                let file = saved.clone().map(std::path::PathBuf::from).filter(|p| p.is_file()).or_else(find_client_log);
                if let Some(f) = file {
                    let me = self.clone();
                    if self.log.start(&f, move |ev| me.on_log(ev)) {
                        let fs = f.to_string_lossy().to_string();
                        if saved.as_deref() != Some(fs.as_str()) {
                            self.account.set_poe(json!({ "logPath": fs }));
                        }
                        self.emit(Event::LogFound(fs));
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    }
    /// Use a log path the user typed in (only needed if it's never found).
    pub fn set_log_path(self: &Arc<Self>, path: &str) {
        self.account.set_poe(json!({ "logPath": path }));
        let me = self.clone();
        if self.log.start(std::path::Path::new(path), move |ev| me.on_log(ev)) {
            self.emit(Event::LogFound(path.to_string()));
        }
    }

    /// Update Path of Building to its latest version, restart it and rebuild item data.
    pub fn update_pob(&self) -> Result<String> {
        let v = self.replace_engine()?;
        self.load_game_data(true);
        Ok(v)
    }
    fn replace_engine(&self) -> Result<String> {
        // (checks go on while it downloads)
        let new = crate::update::fetch()?;
        // nothing may start the engine from a half-updated folder
        let (r, started) = self.assistant.alone(|| {
            self.pob.kill();
            let r = new.apply();
            self.assistant.reset();
            (r, self.pob.start())
        });
        if let Err(e) = started {
            bail!("Path of Building didn't restart after the update: {e:#}");
        }
        r
    }

    pub fn begin_login(self: &Arc<Self>) -> Result<String> {
        let me = self.clone();
        self.account.begin_login(move |r| me.emit(Event::Login(r.map_err(|e| e.to_string()))))
    }

    // ───────── clipboard: Ctrl+C on an item in the game ─────────

    /// Watches the clipboard while on; forwards text that looks like a PoE item and nothing else.
    pub fn set_clipboard_watch(self: &Arc<Self>, on: bool) {
        if self.clip_on.swap(on, Ordering::SeqCst) == on || !on {
            return;
        }
        let flag = self.clip_on.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let Ok(mut cb) = arboard::Clipboard::new() else { return };
            let mut last: Option<String> = None; // ignore what was on the clipboard before watching started
            let mut seen = None;
            while flag.load(Ordering::SeqCst) {
                // opening the clipboard gets in the way of whoever is copying: only when there's something new on it
                let now = crate::winsys::clipboard_no();
                if now.is_some() && now == seen {
                    std::thread::sleep(Duration::from_millis(150));
                    continue;
                }
                // the game holds the clipboard for a moment while copying: a failed read is not "the clipboard changed"
                // (treating it as empty made the same item look new again and re-check it, keeping the overlay card up)
                let Ok(raw) = cb.get_text() else {
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                };
                seen = now;
                let text = raw.replace('\r', "").trim().to_string();
                match &last {
                    None => last = Some(text),
                    Some(l) if *l == text => {}
                    Some(_) => {
                        last = Some(text.clone());
                        if looks_like_item(&text) {
                            let _ = tx.send(Event::Clipboard(text));
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        });
    }
}

pub fn looks_like_item(t: &str) -> bool {
    t.len() < 8000 && t.lines().any(|l| l.starts_with("Item Class:") || l.starts_with("Rarity:"))
}

