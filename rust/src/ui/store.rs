//! App state shared by the main window and the overlay, and every action the UI can take. Slow work (PoB, network)
//! runs on plain threads; results come back through `bg()` and update the store on the UI thread.
use gpui_kit::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::account::{now_ms, CharEntry};
use crate::ai::{self, Coach, ItemOpinion};
use crate::assess::{drop_verdict, DropVerdict, Tab, Tone};
use crate::assistant::{CombatReq, Request};
use crate::config::{self, AppState, HistoryEntry};
use crate::model::{Analysis, CompareResult, TreeLayout};
use crate::service::{Event, Services};

/// Run `f` on a thread; await the receiver for its result.
pub fn bg<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> flume::Receiver<T> {
    let (tx, rx) = flume::bounded(1);
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            crate::winsys::give_way();
            let _ = tx.send(f());
        })
        .expect("thread");
    rx
}

pub struct Toast {
    pub id: u64,
    pub text: String,
    pub tone: Tone,
    pub at: Instant,
    /// advice just turned down: offers to take it back
    pub undo: Option<String>,
}

/// An item that couldn't be checked: the card over the game and the page say so, by name.
pub struct Failed {
    pub name: String,
    /// "Can't read this one"
    pub head: &'static str,
    pub text: String,
    pub at: Instant,
    pub from_game: bool,
}

/// See `Assistant::finish`. Without an answer the item is judged as it is.
fn finish(svc: &Services, a: &Analysis, c: &CompareResult, raw: &str) -> Option<crate::assistant::Finish> {
    let v = drop_verdict(c, a)?;
    svc.assistant.finish(a, raw, &v.slot).unwrap_or_else(|e| {
        crate::logfile::log(format!("sockets: {e:#}"));
        None
    })
}
pub struct Check {
    pub raw: String,
    pub compare: CompareResult,
    pub verdict: Option<DropVerdict>,
    pub ai: Option<Result<ItemOpinion, String>>,
    pub ai_busy: bool,
    pub at: Instant,
    pub from_game: bool,
    /// a flask or charm: compared by a measure of its own, not by damage
    pub flask: Option<crate::flask::FlaskCheck>,
    /// craft / vendor advice for the dropped item
    pub craft: Vec<String>,
    /// trade site prices for similar items (on demand)
    pub price: Option<Result<crate::trade::PriceInfo, String>>,
    pub price_busy: bool,
    /// what could make it worth money
    pub sale: crate::sale::Sale,
    /// it and what you wear, with their sockets filled
    pub finish: Option<crate::assistant::Finish>,
    /// would also be right for the finished build
    pub fits: Option<crate::fits::Fit>,
}

/// One item of a batch check (pasted items, the backpack, or kept items re-checked after a level-up).
#[derive(Clone)]
pub struct BulkRow {
    pub raw: String,
    pub name: String,
    pub rarity: String,
    pub slot: String,
    pub kind: Option<crate::assess::VerdictKind>,
    pub value: f64,
    pub impact: String,
    pub req_level: f64,
    pub waits: bool,
    /// not for you, but others may pay for it
    pub sells: bool,
}
pub struct Bulk {
    pub source: String,
    pub rows: Vec<BulkRow>,
    pub failed: usize,
    pub at: Instant,
}

pub struct UpdateState {
    pub checking: bool,
    pub applying: bool,
    pub status: Option<Result<crate::update::Status, String>>,
}

pub struct Store {
    /// Item / gem name (lower case) → picture URL from the synced character.
    pub art_idx: Arc<std::collections::HashMap<String, String>>,
    /// Passive node id → decoded icon (tree canvas and lists).
    pub tree_art: Arc<std::collections::HashMap<i64, (std::path::PathBuf, Arc<gpui_kit::RenderImage>)>>,
    pub svc: Arc<Services>,
    pub st: AppState,
    pub analysis: Option<Arc<Analysis>>,
    /// what `analysis` was asked for
    pub(super) made_from: Option<Request>,
    pub busy: bool,
    /// the ordered plan for `analysis` (computed after it, in the background)
    pub brain: Option<Arc<crate::brain::BrainPlan>>,
    pub brain_busy: bool,
    /// counts plan runs: only the newest one may answer
    plan_no: Arc<AtomicU64>,
    /// failed runs in a row for this analysis
    /// when the plan was worked out: prices move on
    plan_at: Option<Instant>,
    plan_tries: u8,
    /// what is remembered about advice for this character and build (`st.learn`): set with the first plan
    pub track: Option<String>,
    /// something was just turned down: the plan on screen is without it, its totals aren't yet
    pub replanning: bool,
    pending: bool,
    pub error: Option<String>,
    pub check: Option<Check>,
    pub checking: bool,
    /// the running check was copied in the game (its card shows there)
    pub checking_game: bool,
    pub check_failed: Option<Failed>,
    /// counts checks: only the newest one may answer, and the paste field follows it
    pub check_no: u64,
    pub coach: Option<Result<Coach, String>>,
    pub coach_busy: bool,
    pub toasts: Vec<Toast>,
    toast_id: u64,
    pub chars: Vec<CharEntry>,
    pub chars_busy: bool,
    pub syncing: bool,
    pub tree: Option<Arc<TreeLayout>>,
    tree_loading: bool,
    pub tab: Tab,
    pub area: Option<String>,
    pub data_ready: bool,
    pub data_busy: bool,
    pub key_present: bool,
    /// pathofexile.com session saved (whisper / travel from the app)
    pub session_present: bool,
    pub plan_busy: bool,
    pub overlay_visible: bool,
    /// advice passed over in the overlay, by title (`next_advice`); the plan itself keeps it
    pub hud_skipped: std::collections::HashSet<String>,
    pub area_level: Option<u32>,
    /// the same area as the log calls it: "G1_4", "MapUberBoss_Monolith"
    pub area_code: Option<String>,
    /// latest death (for the overlay card)
    pub death: Option<(crate::journey::DeathEntry, Instant)>,
    filter_sig: Option<String>,
    pub filter_error: Option<String>,
    pub update: UpdateState,
    pub chat_busy: bool,
    pub trade_busy: Option<String>,
    pub bulk: Option<Bulk>,
    pub bulk_busy: bool,
    pub shop: Option<Result<crate::shop::ShopPlan, String>>,
    pub shop_busy: bool,
    /// the trade site is doing what a seller's button asked for
    seller_busy: bool,
    /// per-slot "Find upgrades": results by slot, and the slot being searched
    pub slot_finds: std::collections::HashMap<String, Result<crate::shop::SlotFind, String>>,
    pub slot_busy: Option<String>,
    /// when the shopping list last ran by itself (opening the Gear tab)
    pub shop_auto_at: Option<Instant>,
    /// an in-game upgrade was found: the overlay item card pulses for a moment
    pub flash_at: Option<Instant>,
    pub uniques: Option<Result<Vec<crate::shop::UniquePick>, String>>,
    pub uniques_busy: bool,
    /// what to do to the items you wear (`improve`)
    improve: Option<crate::improve::Improve>,
    pub improve_busy: bool,
    improve_no: u64,
    /// last waystone checked: (report, when, copied in game)
    pub way: Option<(crate::waystone::WayReport, Instant, bool)>,
    /// the character's league (from the last account sync), refreshed after each analysis
    pub league_name: Option<String>,
    /// respec prices and charm / flask bases from PoB
    pub misc: Option<Arc<crate::extras::Misc>>,
    misc_loading: bool,
    /// main window handle (tray: hide / show)
    pub hwnd: Option<isize>,
    pub app_update: Option<crate::selfupdate::Release>,
    pub app_update_busy: bool,
    pub game_running: bool,
    /// whose bosses these are (see ui/boss.rs)
    pub(super) boss_who: String,
    /// a character the app hasn't seen before: its act is still a guess
    act_unknown: bool,
    /// (character, experience) at the last look at the account
    xp_seen: Option<(String, f64)>,
    /// maps: the other way to plan (see ui/boss.rs)
    pub(super) ways: super::boss::Ways,
    /// what the shopping list and the uniques were tried on (`Analysis::key`)
    shop_key: String,
    uniques_key: String,
}

const READING: &str = "Your character is still being read. Try again in a few seconds.";
const UNREADABLE: &str = "Copy it again with Ctrl+C in the game, with the game in English.";

/// Screenshots (`--shots`) never touch the network or keep made-up state, whatever gets clicked.
fn offline() -> bool {
    cfg!(feature = "shots") && std::env::args().any(|a| a == "--shots")
}

impl Store {
    pub fn new(svc: Arc<Services>, cx: &mut Context<Self>) -> Self {
        let mut st = AppState::load();
        // (whoever was in a map when the app was closed)
        st.bosses.values_mut().for_each(crate::road::restart);
        svc.set_clipboard_watch(st.watch);
        let rx = svc.rx.clone();
        // service events → store
        cx.spawn(async move |this, cx| {
            while let Ok(ev) = rx.recv_async().await {
                if this.update(cx, |s, cx| s.on_event(ev, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // toast expiry
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let ok = this.update(cx, |s, cx| {
                let n = s.toasts.len();
                // longer messages and errors stay up longer
                s.toasts.retain(|t| t.at.elapsed() < Duration::from_secs(if t.tone == Tone::Red || t.undo.is_some() || t.text.len() > 90 { 10 } else { 6 }));
                if n != s.toasts.len() {
                    cx.notify();
                }
            });
            if ok.is_err() {
                break;
            }
        })
        .detach();
        let configured = st.configured();
        let overlay_visible = st.overlay;
        let mut s = Store {
            svc,
            st,
            analysis: None,
            made_from: None,
            busy: false,
            brain: None,
            brain_busy: false,
            plan_no: Default::default(),
            xp_seen: None,
            plan_at: None,
            plan_tries: 0,
            track: None,
            replanning: false,
            pending: false,
            error: None,
            check: None,
            checking: false,
            checking_game: false,
            check_failed: None,
            check_no: 0,
            coach: None,
            coach_busy: false,
            toasts: vec![],
            toast_id: 0,
            chars: vec![],
            chars_busy: false,
            syncing: false,
            tree: None,
            tree_loading: false,
            art_idx: Arc::new(crate::art::character_index()),
            tree_art: Default::default(),
            tab: match std::env::var("POE2_TAB").ok().as_deref() {
                Some("item") => Tab::Item,
                Some("combat") => Tab::Combat,
                Some("gear") => Tab::Gear,
                Some("skills") => Tab::Skills,
                Some("tree") => Tab::Passives,
                Some("stats") => Tab::Stats,
                Some("setup") => Tab::Setup,
                Some("journey") => Tab::Journey,
                Some("coach") => Tab::Coach,
                _ if configured => Tab::Home,
                _ => Tab::Setup,
            },
            area: None,
            data_ready: false,
            data_busy: false,
            key_present: config::api_key().is_some(),
            session_present: config::trade_session().is_some(),
            plan_busy: false,
            overlay_visible,
            hud_skipped: Default::default(),
            area_level: None,
            area_code: None,
            death: None,
            filter_sig: None,
            filter_error: None,
            update: UpdateState { checking: false, applying: false, status: None },
            chat_busy: false,
            trade_busy: None,
            bulk: None,
            bulk_busy: false,
            shop: None,
            shop_busy: false,
            seller_busy: false,
            slot_finds: Default::default(),
            slot_busy: None,
            shop_auto_at: None,
            flash_at: None,
            uniques: None,
            uniques_busy: false,
            improve: None,
            improve_busy: false,
            improve_no: 0,
            way: None,
            league_name: None,
            misc: None,
            misc_loading: false,
            hwnd: None,
            app_update: None,
            app_update_busy: false,
            game_running: false,
            boss_who: String::new(),
            act_unknown: false,
            ways: Default::default(),
            shop_key: String::new(),
            uniques_key: String::new(),
        };
        if s.st.trade_page && !offline() {
            // (a newer app brings a newer extension: it reloads itself when it hears so)
            if let Err(e) = crate::tradepage::write_files().and_then(|_| s.svc.page.start(&s.svc)) {
                crate::logfile::log(format!("trade page: {e:#}"));
            }
        }
        // Path of Building and app updates: at start, then every 6 hours
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(6 * 3600)).await;
            if this.update(cx, |s, cx| { s.check_update(cx); s.check_app_update(false, cx); }).is_err() {
                break;
            }
        })
        .detach();
        s.check_app_update(false, cx);
        crate::combat::set_play(s.play());
        #[cfg(debug_assertions)]
        if let Ok(t) = std::env::var("POE2_TOAST") {
            s.toast(t, Tone::Red, cx); // debug builds: preview a notification
        }
        s.check_update(cx);
        if configured {
            s.analyze(cx);
        }
        if s.tab == Tab::Passives {
            s.load_tree(cx);
        }
        if s.svc.account.connected() {
            s.load_characters(cx);
        }
        s
    }

    pub fn toast(&mut self, text: impl Into<String>, tone: Tone, cx: &mut Context<Self>) {
        self.toast_id += 1;
        self.toasts.push(Toast { id: self.toast_id, text: text.into(), tone, at: Instant::now(), undo: None });
        cx.notify();
    }
    pub fn save(&mut self, cx: &mut Context<Self>) {
        if !offline() {
            self.st.save();
        }
        cx.notify();
    }
    pub fn set_tab(&mut self, t: Tab, cx: &mut Context<Self>) {
        self.tab = t;
        if t == Tab::Passives {
            self.load_tree(cx);
        }
        // the shopping list runs by itself when you open the Gear tab (at most every 30 minutes: the trade site rations searches)
        if t == Tab::Gear && !self.ssf_mode() && self.analysis.is_some() && !self.shop_busy && self.shop_auto_at.map_or(true, |at| at.elapsed() > Duration::from_secs(30 * 60)) {
            self.shop_auto_at = Some(Instant::now());
            self.find_buys(cx);
        }
        cx.notify();
    }

    /// Search the trade site for one slot and try the listings on your character — results show in the slot.
    pub fn find_slot_upgrades(&mut self, slot: String, cx: &mut Context<Self>) {
        self.look_for(slot, false, cx);
    }
    /// Search it for something like the item the guide wears there.
    pub fn find_like_guide(&mut self, slot: String, cx: &mut Context<Self>) {
        self.look_for(slot, true, cx);
    }
    fn look_for(&mut self, slot: String, guide: bool, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        if self.slot_busy.is_some() || self.analysis.is_none() {
            return;
        }
        let at = if guide { crate::shop::guide_key(&slot) } else { slot.clone() };
        self.slot_busy = Some(at.clone());
        cx.notify();
        let svc = self.svc.clone();
        let req = self.request();
        let budget = self.st.shop_budget.max(1.0);
        let league = self.league();
        let owner = req.owner();
        let rx = bg(move || {
            let league = league.unwrap_or_else(crate::trade::current_league);
            if guide { crate::shop::like_guide(&svc.assistant, &req, &slot, budget, &league) } else { crate::shop::slot_upgrades(&svc.assistant, &req, &slot, budget, &league) }.map_err(|e| format!("{e:#}"))
        });
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await.unwrap_or_else(|_| Err("failed".into()));
            let _ = this.update(cx, |s, cx| s.got_offers(&owner, at, r, cx));
        })
        .detach();
    }
    /// The answer to `find_slot_upgrades` is in. Someone else's is of no use: another character or build was picked meanwhile.
    pub(super) fn got_offers(&mut self, owner: &(String, String), slot: String, r: Result<crate::shop::SlotFind, String>, cx: &mut Context<Self>) {
        self.slot_busy = None;
        if self.request().owner() == *owner {
            self.slot_finds.insert(slot, r);
            self.offers_into_plan();
            self.path_art(cx);
        }
        cx.notify();
    }
    /// What the trade site had for a slot, tried on the character as it is. (What was found before a change of gear or level
    /// doesn't count any more.)
    pub fn found(&self, slot: &str) -> Option<&Result<crate::shop::SlotFind, String>> {
        let key = self.analysis.as_ref().and_then(|a| a.key.as_deref()).unwrap_or_default();
        self.slot_finds.get(slot).filter(|f| f.as_ref().map_or(true, |f| f.key == key))
    }
    /// The shopping list and the uniques were tried on the character as it is.
    pub fn shop_is_current(&self) -> bool {
        self.analysis.as_ref().and_then(|a| a.key.as_deref()) == Some(self.shop_key.as_str())
    }
    pub fn uniques_are_current(&self) -> bool {
        self.analysis.as_ref().and_then(|a| a.key.as_deref()) == Some(self.uniques_key.as_str())
    }

    /// What was found for sale, for the character as it is, into the plan's ways to buy.
    pub(super) fn offers_into_plan(&mut self) {
        let (Some(key), Some(p)) = (self.analysis.as_ref().and_then(|a| a.key.clone()), self.brain.as_mut()) else { return };
        let fits: Vec<_> = self.slot_finds.values().flatten().filter(|f| f.key == key && f.guide.is_none()).collect();
        if !fits.is_empty() {
            let q = Arc::make_mut(p);
            fits.into_iter().for_each(|f| crate::craftplan::with_offer(q, f));
            crate::brain::set_latest(&key, p);
        }
    }

    pub(super) fn on_event(&mut self, ev: Event, cx: &mut Context<Self>) {
        match ev {
            Event::Character { changed, level, name } => {
                self.syncing = false;
                if let Some(xp) = crate::extras::character_json().and_then(|c| c["experience"].as_f64()) {
                    // experience since the last look: that's who is being played, whoever levelled up last
                    if self.xp_seen.replace((name.clone(), xp)).map_or(false, |x| x.0 == name && x.1 < xp) {
                        self.plays(&name);
                    }
                    self.st.journal.add_xp(now_ms(), xp);
                    self.st.save();
                }
                if changed {
                    self.toast(format!("{name} is up to date{}.", level.map(|l| format!(", level {l}")).unwrap_or_default()), Tone::Green, cx);
                    if self.st.use_account {
                        self.analyze(cx);
                    }
                } else if self.st.use_account && !self.busy && !self.brain_busy && (self.error.is_some() || self.analysis.is_none() || self.plan_at.map_or(false, |t| t.elapsed() > Duration::from_secs(3600))) {
                    self.analyze(cx); // (it didn't work before, or what things cost is old)
                }
            }
            Event::AccountError(e) => {
                self.syncing = false;
                self.toast(e, Tone::Red, cx);
            }
            Event::Login(r) => match r {
                Ok(()) => {
                    self.toast("Your account is connected.", Tone::Green, cx);
                    self.load_characters(cx);
                }
                Err(e) => self.toast(e, Tone::Red, cx),
            },
            Event::Death(name) => self.on_death(name, cx),
            Event::AreaLevel(l, code) => {
                self.area_level = Some(l);
                self.area_code = Some(code.clone());
                self.on_area_code(&code, l, cx);
                cx.notify();
            }
            Event::Level { character, level } => {
                if self.yours(&character) {
                    self.plays(&character);
                }
                self.st.journal.add_level(now_ms(), level);
                self.st.save();
                // (kept items are looked at again when the analysis has the new level: see `adopt`)
                if !self.st.use_account {
                    self.st.level = level as f64;
                    self.st.save();
                    self.toast(format!("{character} is level {level}."), Tone::Gold, cx);
                    self.analyze(cx);
                } else {
                    self.toast(format!("{character} is level {level}. Your numbers follow in a moment."), Tone::Gold, cx);
                }
            }
            Event::Area(a) => {
                self.area = Some(a);
                cx.notify();
            }
            Event::LogFound(_) => cx.notify(),
            Event::Clipboard(text) => {
                if self.st.watch {
                    self.check_item(text, true, cx);
                }
            }
            Event::Advice(c) => self.on_advice(c, cx),
            Event::TradePage(tx) => {
                let _ = tx.send(self.for_trade_page());
            }
            Event::Engine { ready } => {
                // (asked for before it was here)
                if ready {
                    if self.st.configured() {
                        self.analyze(cx);
                    }
                    if self.tab == Tab::Passives {
                        self.load_tree(cx);
                    }
                }
                cx.notify();
            }
            Event::DataReady => {
                self.data_ready = true;
                cx.notify();
            }
        }
    }

    /// The account's character as last read, if it's the one that is picked.
    fn synced(&self) -> Option<config::StoredCharacter> {
        let picked = self.svc.account.poe().character;
        config::stored_character().filter(|c| picked.map_or(true, |p| p == c.name))
    }
    /// A character is picked, but the one on file is still another. (Reads files: not for every frame.)
    fn unread(&self) -> bool {
        self.st.use_account && self.svc.account.poe().character.is_some() && self.synced().is_none()
    }
    /// There's nothing to show because the picked character is still being read.
    pub fn waiting(&self) -> bool {
        self.analysis.is_none() && self.unread()
    }
    pub fn request(&self) -> Request {
        let cj = if self.st.use_account { self.synced().map(|c| crate::extras::what_counts(&c.json)) } else { None };
        // the character's own level, not the one of its last analysis: the request must not change because it was answered
        let level = cj.as_deref().and_then(|j| serde_json::from_str::<serde_json::Value>(j).ok()).and_then(|v| v["character"]["level"].as_f64().or(v["level"].as_f64()));
        Request {
            plan: self.st.plan_text.clone(),
            character: if self.st.use_account { String::new() } else { self.st.char_text.clone() },
            character_json: cj,
            gear: self.st.gear.clone(),
            level: level.unwrap_or(self.st.level),
            act: self.st.act.clone(),
            combat: CombatReq { mode: self.st.combat_mode.clone(), overrides: self.st.combat_overrides.clone() },
            boss: self.boss_aim().map(|b| b.fight()),
            maps: self.maps_now(),
            play: self.play(),
        }
    }

    /// `req` is what the pages are about now. What was worked out for another character or build goes away at once: it never
    /// stands next to this one.
    fn make_room(&mut self, req: &Request) {
        let Some(old) = self.made_from.as_ref().map(|r| r.owner()) else { return };
        let new = req.owner();
        if old == new {
            return;
        }
        self.made_from = None;
        self.brain = None;
        self.brain_busy = false;
        (self.track, self.replanning) = (None, false);
        self.toasts.retain(|t| t.undo.is_none());
        self.plan_no.fetch_add(1, Ordering::SeqCst);
        self.ways.forget();
        (self.coach, self.shop, self.uniques) = (None, None, None);
        (self.improve, self.improve_busy) = (None, false);
        self.improve_no += 1;
        self.slot_finds.clear();
        self.shop_auto_at = None; // the list for this one hasn't run yet
        if old.0 != new.0 {
            self.analysis = None;
            (self.check, self.check_failed, self.way, self.bulk) = (None, None, None, None);
            self.checking = false;
            self.check_no += 1;
        }
    }
    /// The analysis of `req` is in.
    fn adopt(&mut self, a: Arc<Analysis>, req: Request, cx: &mut Context<Self>) {
        self.make_room(&req);
        // calculated again for the same character: the plan on screen still names its own rares
        let again = self.analysis.as_ref().map_or(false, |o| o.key == a.key && o.at != a.at);
        let a = match self.brain.as_ref().filter(|p| again && !p.rares.is_empty()) {
            Some(p) => Arc::new(crate::engine::with_rares(&a, &p.rares, self.svc.assistant.gd.read().unwrap().as_deref())),
            None => a,
        };
        let old = self.analysis.replace(a.clone()).filter(|_| self.made_from.is_some());
        self.made_from = Some(req);
        if old.as_ref().map_or(true, |o| o.key != a.key) {
            self.plan_tries = 0;
        }
        // a new level: something kept for later may fit now. Other resistances: something that waited for them may
        let asks = |a: &Analysis| a.you.as_ref().map(|y| (crate::maps::short(&y.state.stats), a.maps.map(|m| m.caps)));
        if old.as_ref().map_or(false, |o| asks(o) != asks(&a)) {
            self.recheck_waiting(cx);
        }
        if old.map_or(false, |o| a.level() > o.level()) {
            self.recheck_kept(a.level(), cx);
        }
    }

    /// The act and the campaign rewards belong to one character: when another one is picked, its own come back.
    pub(super) fn follow_act(&mut self) {
        let who = self.playing();
        self.boss_who = who.clone();
        if self.st.act_of.as_ref() == Some(&who) {
            return;
        }
        if let Some(was) = self.st.act_of.replace(who.clone()) {
            self.st.acts.insert(was, config::Reached { act: self.st.act.clone(), campaign_done: self.st.campaign_done.clone() });
            let known = self.st.acts.remove(&who);
            self.act_unknown = known.is_none();
            // (the game's log named the acts it saw this character enter)
            let logged = self.st.journal.acts.iter().filter(|m| m.character == who && !who.is_empty()).map(|m| m.act).max().unwrap_or(1);
            let new = known.unwrap_or_else(|| config::Reached { act: act_word(logged), ..Default::default() });
            (self.st.act, self.st.campaign_done) = (new.act, new.campaign_done);
        }
        self.st.save();
    }

    /// Re-run the analysis (coalesces: one at a time, the latest request wins).
    pub fn analyze(&mut self, cx: &mut Context<Self>) {
        self.follow_act();
        let req = self.request();
        self.svc.assistant.want(&req);
        self.make_room(&req);
        self.stop_waiting();
        self.ways.outdated();
        if self.unread() {
            self.analysis = None;
            if !self.syncing {
                self.sync_now(cx);
            }
            cx.notify();
            return;
        }
        if req.is_empty() {
            self.analysis = None;
            cx.notify();
            return;
        }
        if self.busy {
            self.pending = true;
            return;
        }
        // asked for again when it's here (`Event::Engine`)
        if crate::update::missing() {
            self.error = None;
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        // what crafting costs, ready when the plan is worked out after this
        if let Some(l) = self.league().filter(|l| !offline() && !self.st.ssf.unwrap_or(l.contains("SSF"))) {
            std::thread::spawn(move || crate::prices::refresh(&l));
        }
        let (svc, req2) = (self.svc.clone(), req.clone());
        let rx = bg(move || svc.assistant.analyze(&req2));
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                match r {
                    // another character or build was picked meanwhile
                    _ if s.request().owner() != req.owner() => {}
                    Ok(Ok(a)) => {
                        if let Some(you) = &a.you {
                            if you.state.level > 0.0 && s.st.use_account {
                                s.st.level = you.state.level;
                            }
                        }
                        // the game log may have missed an act the character has clearly been in: the lower resistances count from there
                        let mut proven = crate::journey::proven_act(&a);
                        if std::mem::take(&mut s.act_unknown) {
                            proven = proven.max(act_at_level(a.level()));
                        }
                        if proven > crate::journey::act_num(&s.st.act) {
                            s.st.act = act_word(proven);
                            s.save(cx);
                            s.pending = true;
                        }
                        s.adopt(a, req, cx);
                        s.pending |= s.leave_boss(cx); // its reward shows on the character
                        s.coach = None;
                        s.refresh_filter(false, cx);
                        s.refresh_art(cx);
                        s.load_misc(cx);
                        s.league_name = s.league();
                        if s.play() != crate::combat::play() {
                            // the league says hardcore (or not): re-score everything with the right tankiness weight
                            s.rescore(cx);
                        }
                        // the plan needs the league (no "buy" steps without trading); another analysis brings its own plan
                        if !s.busy && !s.pending {
                            s.think(cx);
                        }
                        #[cfg(debug_assertions)]
                        if std::env::var("POE2_GAME_CHECK").is_ok() && s.check.is_none() && !s.st.candidate.is_empty() {
                            let raw = s.st.candidate.clone();
                            s.check_item(raw, true, cx); // debug builds: preview the overlay item card
                        }
                    }
                    Ok(Err(e)) => s.error = Some(format!("{e:#}")),
                    Err(_) => s.error = Some("Something went wrong while calculating. Try again.".into()),
                }
                if std::mem::take(&mut s.pending) {
                    s.analyze(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Work out the ordered plan for the current analysis in the background. The last plan stays up until the new one is ready.
    pub fn think(&mut self, cx: &mut Context<Self>) {
        // (the plan on screen isn't the way that was just taken)
        if self.stop_waiting() {
            return self.analyze(cx);
        }
        self.ways.outdated();
        // (the run before it stops: nobody waits for it any more)
        let no = self.plan_no.fetch_add(1, Ordering::SeqCst) + 1;
        let (Some(a), Some(req)) = (self.analysis.clone().filter(|a| a.you.is_some()), self.made_from.clone()) else {
            self.brain = None;
            self.brain_busy = false;
            return;
        };
        #[cfg(feature = "shots")]
        if std::env::var_os("POE2_DEMO_PLAN").is_some() {
            self.brain = Some(Arc::new(crate::brain::demo(&a)));
            return;
        }
        let track = self.st.learn.track_for(&req, &a, now_ms());
        self.track = Some(track.clone());
        // another pasted character: what it chose in maps comes with it, and a new one is asked
        if self.boss_who.is_empty() && req.maps.is_some() {
            let (was, now) = (self.trail().choice, self.st.learn.choice_of(&track, self.trail().choice));
            if was != now {
                self.boss_progress_mut().trail.choice = now;
                self.ways.forget();
                self.save(cx);
                return self.analyze(cx);
            }
        }
        let known = self.st.learn.get(Some(&track)).cloned().unwrap_or_default();
        let mut ctx = crate::brain::Context {
            unspent: self.unspent(),
            boss: req.boss.clone(),
            owned: crate::extras::backpack_items().into_iter().chain(self.kept()).collect(),
            ssf: self.ssf_mode(),
            gold_per_point: 0.0,
            declined: known.declined.clone(),
            luck: known.luck(),
            ..Default::default()
        };
        ctx.market.budget = self.st.shop_budget.max(1.0);
        self.brain_busy = true;
        let (svc, runs) = (self.svc.clone(), self.plan_no.clone());
        let league = self.league_name.clone().filter(|_| !ctx.ssf);
        let rx = bg(move || {
            ctx.market.prices = league.and_then(|l| crate::prices::known(&l));
            // first how the last plan's steps turned out: what it says needs the character as it is loaded now
            let news = crate::learn::judge_all(&svc, &a, &known).unwrap_or_else(|e| {
                crate::logfile::log(format!("results: {e:#}"));
                vec![]
            });
            ctx.gold_per_point = svc.assistant.misc().map_or(0.0, |m| m.gold_per_point(a.level()));
            let p = crate::brain::think_until(&svc, &req, &a, &ctx, &|| runs.load(Ordering::SeqCst) != no).map_err(|e| format!("{e:#}"))?;
            Ok((crate::brain::show(&svc, &a, &p), p, news, ctx))
        });
        cx.spawn(async move |this, cx| {
            let r: Result<_, String> = rx.recv_async().await.unwrap_or_else(|_| Err("failed".into()));
            let _ = this.update(cx, |s, cx| {
                // a newer run is on its way
                if s.plan_no.load(Ordering::SeqCst) != no {
                    return;
                }
                s.brain_busy = false;
                match r {
                    Ok((a, p, news, ctx)) => {
                        s.plan_tries = 0;
                        s.plan_at = Some(Instant::now());
                        s.replanning = false;
                        if let Some(t) = s.st.learn.get_mut(Some(&track)) {
                            t.keep(&a, &p, news, now_ms());
                            s.st.save();
                        }
                        s.brain = Some(Arc::new(p));
                        // (the same one, with the rares this plan looks for)
                        if s.analysis.as_ref().map_or(false, |x| x.key == a.key && !Arc::ptr_eq(x, &a)) {
                            s.analysis = Some(a);
                            s.refresh_filter(false, cx);
                        }
                        s.offers_into_plan();
                        s.path_art(cx);
                        s.ways.asked = Some(ctx);
                        s.improve_worn(cx);
                        s.think_of_other(cx);
                    }
                    Err(e) => {
                        crate::logfile::log(format!("plan: {e}"));
                        // an analysis that is running brings its own plan. Otherwise the engine stopped, or something else was
                        // calculated in between: load the character again
                        if !s.busy && s.plan_tries < 2 {
                            s.plan_tries += 1;
                            s.analyze(cx);
                        } else if !s.busy && e == "stale" && s.plan_tries < 5 {
                            // something else keeps loading its own character: let it finish, and keep what's on the page
                            s.plan_tries += 1;
                            s.brain_busy = true;
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(Duration::from_secs(5)).await;
                                let _ = this.update(cx, |s, cx| {
                                    if s.plan_no.load(Ordering::SeqCst) == no {
                                        s.brain_busy = false;
                                        s.analyze(cx);
                                    }
                                });
                            })
                            .detach();
                        } else if !s.busy {
                            s.brain = None; // of an earlier state of the character
                            s.replanning = false;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Item check: compare against the current character (re-analyzing first if PoB holds another build).
    pub fn check_item(&mut self, raw: String, from_game: bool, cx: &mut Context<Self>) {
        let raw = raw.replace('\r', "").trim().to_string();
        if raw.is_empty() {
            return;
        }
        self.check_no += 1;
        let no = self.check_no;
        self.st.candidate = raw.clone();
        if !from_game {
            self.tab = Tab::Item;
        }
        if !self.st.configured() {
            self.fail_check(&raw, "No character yet", "Open the assistant and connect your character first.", from_game, cx);
            return;
        }
        if self.waiting() {
            self.fail_check(&raw, "Not ready yet", READING, from_game, cx);
            return;
        }
        if crate::waystone::is_waystone(&raw) {
            let Some(a) = self.analysis.clone().filter(|a| a.you.is_some()) else {
                self.fail_check(&raw, "Not ready yet", "Your character is still being worked out. Try again in a few seconds.", from_game, cx);
                return;
            };
            let charms: Vec<String> = self.misc.as_ref().and_then(|m| crate::extras::utility_advice(&a, m, (self.st.campaign_done.contains("a2-relics") || crate::journey::inferred(&a).iter().any(|r| r.0 == "a2-relics")) as usize)).map(|u| u.charms.iter().map(|c| c.base.clone()).collect()).unwrap_or_default();
            let r = crate::waystone::assess(crate::waystone::parse(&raw), &a.you().state.stats, a.level(), &charms, self.trail().through, self.brain.as_ref().map_or(false, |p| crate::maps::closes(p)));
            self.way = Some((r, Instant::now(), from_game));
            self.check = None;
            self.check_failed = None;
            self.checking = false;
            cx.notify();
            return;
        }
        self.way = None;
        self.checking = true;
        self.checking_game = from_game;
        self.check_failed = None;
        cx.notify();
        let svc = self.svc.clone();
        let req = self.request();
        let (raw2, req2) = (raw.clone(), req.clone());
        let rx = bg(move || -> anyhow::Result<(Arc<Analysis>, CompareResult, Option<crate::assistant::Finish>)> {
            for _ in 0..2 {
                let a = svc.assistant.analyze(&req2)?;
                match svc.assistant.compare(a.key.as_deref().unwrap_or(""), &raw2) {
                    Ok(c) => {
                        let f = finish(&svc, &a, &c, &raw2);
                        return Ok((a, c, f));
                    }
                    Err(e) if e.to_string() == "stale" => {
                        // the cached analysis no longer matches what PoB holds: force a fresh run
                        *svc.assistant.last.lock().unwrap() = None;
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
            anyhow::bail!("The app was busy with something else. Try again.")
        });
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                // another item was copied meanwhile: its answer is on the way, this one would only confuse
                if s.check_no != no {
                    return;
                }
                s.checking = false;
                if s.request().owner() != req.owner() {
                    s.fail_check(&raw, "Check it again", "Your character or your build changed in the meantime.", from_game, cx);
                    return;
                }
                match r {
                    Ok(Ok((a, c, finish))) => {
                        if let Some(e) = &c.error {
                            crate::logfile::log(format!("item check: {e}"));
                            s.fail_check(&raw, "Can't read this one", UNREADABLE, from_game, cx);
                            return;
                        }
                        let (mut v, flask) = s.judge(&c, &raw, &a);
                        if let (Some(v), Some(f)) = (v.as_mut(), &finish) {
                            crate::assess::finished(v, f, &c, &a);
                        }
                        if let Some(v) = &v {
                            s.st.history.retain(|h| h.raw != raw); // the same item again moves to the top
                            s.st.history.insert(
                                0,
                                HistoryEntry {
                                    at: now_ms(),
                                    name: c.item.display_name(),
                                    rarity: c.item.rarity.clone(),
                                    slot: v.slot.clone(),
                                    verdict: if flask.as_ref().map_or(false, |f| f.kind.is_none()) { String::new() } else { v.kind.code().into() },
                                    impact: flask.as_ref().map(|f| f.impact()).unwrap_or_else(|| v.impact.clone()),
                                    raw: raw.clone(),
                                    waits: v.waits && flask.is_none(),
                                },
                            );
                            s.st.history.truncate(30);
                            if v.kind.is_upgrade() {
                                // you'll probably equip it: pick up the new gear from the account soon
                                s.svc.sync_soon(45_000);
                            }
                        }
                        let craft = v.as_ref().map(|v| s.svc.assistant.drop_craft(&raw, a.level(), &v.slot, v.kind.is_upgrade() || v.kind == crate::assess::VerdictKind::KeepForLater)).unwrap_or_default();
                        let fits = v.as_ref().filter(|_| flask.is_none()).and_then(|v| s.svc.assistant.fits(&a, &raw, &v.slot));
                        let new = s.analysis.as_ref().map_or(true, |x| x.key != a.key);
                        // (the other way was taken meanwhile: what's on screen is the newer one)
                        if req.maps == s.maps_now() && req.play == s.play() {
                            s.adopt(a, req, cx);
                            if new && !s.busy {
                                s.think(cx); // the running plan, if any, was for the analysis before
                            }
                        }
                        let upgrade = v.as_ref().map_or(false, |v| v.kind.is_upgrade());
                        if from_game && upgrade && s.st.upgrade_alert {
                            crate::winsys::chime();
                            s.flash_at = Some(Instant::now());
                        }
                        let sale = s.sale_of(&raw);
                        s.check = Some(Check { fits, sale, finish, raw, compare: c, verdict: v, ai: None, ai_busy: false, at: Instant::now(), from_game, flask, craft, price: None, price_busy: false });
                        s.path_art(cx);
                        s.st.save();
                    }
                    Ok(Err(e)) => {
                        let t = format!("{e:#}");
                        s.fail_check(&raw, "That didn't work", t, from_game, cx)
                    }
                    Err(_) => s.fail_check(&raw, "That didn't work", "Something went wrong while trying it on. Try again.", from_game, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The check gave no answer. Whatever was checked before goes away: it must never pass for this item's answer.
    fn fail_check(&mut self, raw: &str, head: &'static str, text: impl Into<String>, from_game: bool, cx: &mut Context<Self>) {
        self.checking = false;
        self.check = None;
        self.way = None;
        self.check_failed = Some(Failed { name: crate::extras::item_title(raw), head, text: text.into(), at: Instant::now(), from_game });
        cx.notify();
    }
    /// The answer to a compared item. Flasks and charms are judged by what they do, not by damage.
    fn judge(&self, c: &CompareResult, raw: &str, a: &Analysis) -> (Option<DropVerdict>, Option<crate::flask::FlaskCheck>) {
        let mut v = drop_verdict(c, a);
        let flask = crate::flask::check(&c.item, raw, a, self.misc.as_deref());
        if let Some((v, k)) = v.as_mut().zip(flask.as_ref().and_then(|f| f.kind)) {
            v.kind = k;
        }
        (v, flask)
    }

    pub fn ask_item_ai(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        let (Some(key), Some(a), Some(c)) = (config::api_key(), self.analysis.clone(), self.check.as_mut()) else {
            self.toast("The coach needs a key first. Setup, The coach.", Tone::Orange, cx);
            return;
        };
        let slot = c.verdict.as_ref().map(|v| v.slot.clone()).unwrap_or_default();
        let ctx = ai::drop_context(&a, &c.compare, &slot);
        c.ai_busy = true;
        let no = self.check_no;
        cx.notify();
        let rx = bg(move || ai::item(&key, &ctx).map_err(|e| e.to_string()));
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await.unwrap_or_else(|_| Err("failed".into()));
            let _ = this.update(cx, |s, cx| {
                // (about the item it was asked for, not the one copied since)
                if let Some(c) = s.check.as_mut().filter(|_| s.check_no == no) {
                    c.ai_busy = false;
                    c.ai = Some(r);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn ask_coach(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        let (Some(key), Some(a)) = (config::api_key(), self.analysis.clone()) else {
            self.toast("The coach needs a key first. Setup, The coach.", Tone::Orange, cx);
            return;
        };
        if a.you.is_none() {
            return;
        }
        self.coach_busy = true;
        cx.notify();
        let known = self.known_advice() + &self.maps_for_coach(&a);
        let about = |s: &Store| (s.request().owner(), s.maps_now().map(crate::maps::Maps::choice));
        let asked = about(self);
        let rx = bg(move || ai::coach(&key, &(ai::analysis_context(&a) + &known)).map_err(|e| e.to_string()));
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await.unwrap_or_else(|_| Err("failed".into()));
            let _ = this.update(cx, |s, cx| {
                s.coach_busy = false;
                // (another character or build, or the other way to plan in maps: it would be about something else)
                if about(s) == asked {
                    s.coach = Some(r);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Re-read the character's picture links and download missing pictures in the background.
    pub fn refresh_art(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        let idx = crate::art::character_index();
        let urls: Vec<String> = idx.values().filter(|u| crate::art::cached(u).is_none()).cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        self.art_idx = Arc::new(idx);
        self.fetch_art(urls, cx);
    }
    fn fetch_art(&self, urls: Vec<String>, cx: &mut Context<Self>) {
        if urls.is_empty() {
            return;
        }
        let rx = bg(move || crate::art::prefetch(urls));
        cx.spawn(async move |this, cx| {
            if let Ok(n) = rx.recv_async().await {
                if n > 0 {
                    let _ = this.update(cx, |_, cx| cx.notify());
                }
            }
        })
        .detach();
    }

    /// Cached picture for an item or gem, by any of its names.
    pub fn art_for(&self, names: &[&str]) -> Option<std::path::PathBuf> {
        names.iter().filter(|n| !n.is_empty()).find_map(|n| self.art_idx.get(&n.to_lowercase())).and_then(|u| crate::art::cached(u)).or_else(|| {
            let p = self.prices()?;
            names.iter().find_map(|n| p.art.get(&n.to_lowercase())).and_then(|u| crate::art::cached(u))
        })
    }
    /// What orbs, runes and essences cost in your league, when that's known.
    pub fn prices(&self) -> Option<Arc<crate::prices::Prices>> {
        self.league_name.as_deref().and_then(crate::prices::known)
    }
    /// Get the pictures of what the plan, the offers and the checked item take (path.rs).
    fn path_art(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        let offers: Vec<&crate::shop::Buy> = self.slot_finds.values().flatten().flat_map(|f| f.buys.iter().take(6)).chain(self.shop.iter().flatten().flat_map(|p| &p.best)).collect();
        let mut names: Vec<&String> = self.brain.iter().flat_map(|p| &p.steps).flat_map(|x| &x.ways).flat_map(|w| &w.takes).map(|t| &t.0).collect();
        names.extend(self.improve.iter().flat_map(|i| &i.items).flat_map(|b| b.plan.sure.iter().chain(&b.plan.luck)).flat_map(|w| &w.takes).map(|t| &t.0));
        names.extend(offers.iter().flat_map(|b| &b.exact.takes).map(|t| &t.0));
        names.extend(self.check.iter().filter_map(|x| x.finish.as_ref()?.item.as_ref()).flat_map(|f| &f.takes).map(|t| &t.0));
        let prices = self.prices();
        let mut urls: Vec<String> = names.into_iter().filter_map(|n| prices.as_ref()?.art.get(&n.to_lowercase()).cloned()).chain(offers.iter().filter_map(|b| b.exact.icon.clone())).filter(|u| crate::art::cached(u).is_none()).collect();
        urls.sort_unstable();
        urls.dedup();
        self.fetch_art(urls, cx);
    }

    /// Decode passive icons for notables, keystones and jewel sockets (first time: a second or two, then cached PNGs).
    fn load_tree_art(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone() else { return };
        let rx = bg(move || {
            let mut m = std::collections::HashMap::new();
            let mut by_icon: std::collections::HashMap<String, Option<(std::path::PathBuf, Arc<gpui_kit::RenderImage>)>> = Default::default();
            for n in tree.nodes.iter().filter(|n| !n.ic.is_empty() && !matches!(n.t.as_str(), "mastery" | "classstart" | "ascendstart")) {
                let e = by_icon.entry(n.ic.clone()).or_insert_with(|| {
                    let p = crate::art::passive_icon(&n.ic)?;
                    let ri = crate::art::render_image(&p)?;
                    Some((p, ri))
                });
                if let Some(v) = e {
                    m.insert(n.id, v.clone());
                }
            }
            m
        });
        cx.spawn(async move |this, cx| {
            if let Ok(m) = rx.recv_async().await {
                let _ = this.update(cx, |s, cx| {
                    s.tree_art = Arc::new(m);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn load_tree(&mut self, cx: &mut Context<Self>) {
        if self.tree.is_some() || self.tree_loading || crate::update::missing() {
            return;
        }
        self.tree_loading = true;
        let svc = self.svc.clone();
        let rx = bg(move || svc.assistant.tree_layout());
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.tree_loading = false;
                match r {
                    Ok(Ok(t)) => {
                        s.tree = Some(t);
                        s.load_tree_art(cx);
                    }
                    Ok(Err(e)) => s.toast(format!("The passive tree couldn't be drawn. {e:#}"), Tone::Red, cx),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ───────── setup ─────────

    /// Target build from pasted text: PoB code or XML, a link (build sites, guide pages, .build files — see
    /// buildsites.rs), or .build file contents.
    pub fn set_plan_text(&mut self, text: String, label: String, cx: &mut Context<Self>) {
        let text = text.trim().to_string();
        if crate::buildsites::is_link(&text) {
            self.plan_busy = true;
            cx.notify();
            let rx = bg(move || crate::buildsites::fetch(&text).map(|f| (f.text, f.label)));
            cx.spawn(async move |this, cx| {
                let r = rx.recv_async().await;
                let _ = this.update(cx, |s, cx| {
                    s.plan_busy = false;
                    match r {
                        Ok(Ok((code, label))) => s.set_plan_text(code, label, cx),
                        Ok(Err(e)) => s.toast(e.to_string(), Tone::Red, cx),
                        Err(_) => {}
                    }
                });
            })
            .detach();
            return;
        }
        self.st.plan_text = text;
        self.st.plan_label = label;
        self.save(cx);
        self.analyze(cx);
    }
    pub fn load_build_file(&mut self, cx: &mut Context<Self>) {
        let rx = bg(|| rfd::FileDialog::new().add_filter("PoE2 build planner", &["build", "txt", "xml"]).pick_file());
        cx.spawn(async move |this, cx| {
            if let Ok(Some(path)) = rx.recv_async().await {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let _ = this.update(cx, |s, cx| s.set_plan_text(text, name, cx));
            }
        })
        .detach();
    }

    pub fn load_characters(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        if self.chars_busy {
            return;
        }
        self.chars_busy = true;
        cx.notify();
        let svc = self.svc.clone();
        let rx = bg(move || svc.account.characters());
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.chars_busy = false;
                match r {
                    Ok(Ok(mut c)) => {
                        c.sort_by(|a, b| b.level.cmp(&a.level));
                        s.chars = c;
                    }
                    Ok(Err(e)) => s.toast(e.to_string(), Tone::Red, cx),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn pick_character(&mut self, name: String, cx: &mut Context<Self>) {
        self.svc.account.set_poe(serde_json::json!({ "character": name, "autoSync": true }));
        self.st.use_account = true;
        self.st.save();
        self.sync_now(cx);
        self.analyze(cx);
    }
    pub fn sync_now(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        if self.syncing {
            return;
        }
        self.syncing = true;
        cx.notify();
        let svc = self.svc.clone();
        let rx = bg(move || svc.sync_character(true));
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.syncing = false;
                if let Ok(Ok((changed, _, _))) = r {
                    if !changed {
                        // (another character may have been picked while this one was read)
                        if !s.unread() {
                            s.toast("Nothing new yet. The game's servers are often behind: new gear and gems can take ten minutes to show up.", Tone::Gray, cx);
                        }
                        if s.analysis.is_none() {
                            s.analyze(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn login(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        match self.svc.begin_login() {
            Ok(url) => {
                cx.open_url(&url);
                self.toast("Log in in your browser, then come back here.", Tone::Blue, cx);
            }
            Err(e) => self.toast(e.to_string(), Tone::Red, cx),
        }
    }
    pub fn logout(&mut self, cx: &mut Context<Self>) {
        self.svc.account.logout();
        self.chars.clear();
        self.st.use_account = false;
        self.save(cx);
        self.analyze(cx);
    }
    pub fn set_trade_session(&mut self, v: String, cx: &mut Context<Self>) {
        let v = v.trim().trim_start_matches("POESESSID=").trim().to_string();
        config::set_trade_session(Some(&v).filter(|v| !v.is_empty()).map(|v| v.as_str()));
        self.session_present = !v.is_empty();
        // listings fetched without the session have no tokens: search again next time
        self.slot_finds.clear();
        self.toast(if v.is_empty() { "Trade site sign-in removed." } else { "Trade site sign-in saved. Search again, and one click reaches the seller." }, Tone::Green, cx);
        cx.notify();
    }
    fn for_trade_page(&self) -> crate::tradepage::Now {
        use crate::tradepage::{Now, Ready};
        if !self.st.configured() {
            return Now::Not("nobody", "Connect your character in PoE2 Assistant first.");
        }
        let Some(a) = self.analysis.as_ref().filter(|a| a.you.is_some() && !self.waiting()) else {
            return if self.error.is_some() { Now::Not("nobody", "PoE2 Assistant couldn't read your character. Open the app to see why.") } else { Now::Not("reading", "PoE2 Assistant is still reading your character…") };
        };
        Now::Ready(Box::new(Ready { req: self.request(), who: format!("{}, level {}", a.you().state.who(), a.you().state.level), misc: self.misc.clone(), league: self.league().unwrap_or_default(), budget: self.st.shop_budget }))
    }
    /// The browser extension: put its files where the browser can load them, and answer it from now on.
    pub fn use_trade_page(&mut self, on: bool, cx: &mut Context<Self>) {
        let done = if on { crate::tradepage::write_files().and_then(|_| self.svc.page.start(&self.svc)) } else { Ok(self.svc.page.stop()) };
        match done {
            Ok(()) => {
                self.st.trade_page = on;
                self.save(cx);
                if on {
                    cx.write_to_clipboard(ClipboardItem::new_string(crate::tradepage::folder().display().to_string()));
                }
                self.toast(if on { "Ready, and the folder's path is copied. Now load it in your browser." } else { "The app no longer answers the browser extension." }, Tone::Green, cx);
            }
            Err(e) => self.toast(format!("{e:#}"), Tone::Red, cx),
        }
        cx.notify();
    }
    /// Whisper the seller (the game sends it) or travel to their hideout, through the trade site.
    pub fn press_seller(&mut self, press: crate::travel::Press, cx: &mut Context<Self>) {
        use crate::travel::Said;
        if offline() {
            return;
        }
        // one at a time: a second click while the site thinks would be a second request
        if std::mem::replace(&mut self.seller_busy, true) {
            return;
        }
        let rx = bg(move || (crate::travel::press(&press), press));
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.seller_busy = false;
                let Ok((r, press)) = r else { return };
                let demand = r == Ok(Said::InDemand);
                let finds = s.slot_finds.values_mut().flatten().flat_map(|f| &mut f.buys);
                let plan = s.shop.iter_mut().flatten().flat_map(|p| p.best.iter_mut().chain(&mut p.pick));
                finds.chain(plan).filter(|b| b.listing == press.listing).for_each(|b| b.again = demand);
                if r == Ok(Said::Done) && press.act == crate::travel::Act::Travel && !press.call.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(format!("\"{}\"", press.call)));
                }
                match r {
                    Ok(said) => s.toast(crate::travel::words(&press, &said), if said == Said::Done { Tone::Green } else if demand { Tone::Orange } else { Tone::Red }, cx),
                    Err(why) => s.toast(why, Tone::Red, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn set_api_key(&mut self, key: String, cx: &mut Context<Self>) {
        let key = key.trim().to_string();
        if key.is_empty() {
            config::set_api_key(None);
            self.key_present = false;
            self.toast("Key removed. The coach is off.", Tone::Gray, cx);
            return;
        }
        let rx = bg(move || ai::verify_key(&key).map(|_| key));
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| match r {
                Ok(Ok(k)) => {
                    config::set_api_key(Some(&k));
                    s.key_present = true;
                    s.toast("Key saved. The coach is ready.", Tone::Green, cx);
                }
                Ok(Err(e)) => s.toast(e.to_string(), Tone::Red, cx),
                Err(_) => {}
            });
        })
        .detach();
    }
    pub fn rebuild_data(&mut self, cx: &mut Context<Self>) {
        if self.data_busy {
            return;
        }
        self.data_busy = true;
        cx.notify();
        let svc = self.svc.clone();
        let rx = bg(move || svc.load_game_data(true));
        cx.spawn(async move |this, cx| {
            let ok = rx.recv_async().await.unwrap_or(false);
            let _ = this.update(cx, |s, cx| {
                s.data_busy = false;
                if ok {
                    s.toast("Item data is ready.", Tone::Green, cx);
                    s.analyze(cx);
                } else {
                    s.toast("Item data couldn't be built. Restart the app to install Path of Building again.", Tone::Red, cx);
                }
            });
        })
        .detach();
    }
    pub fn set_watch(&mut self, on: bool, cx: &mut Context<Self>) {
        self.st.watch = on;
        self.svc.set_clipboard_watch(on);
        self.save(cx);
    }
    pub fn set_combat_mode(&mut self, mode: &str, cx: &mut Context<Self>) {
        self.st.combat_mode = mode.into();
        if mode != "boss" {
            self.boss_progress_mut().aim = None;
        }
        self.save(cx);
        self.analyze(cx);
    }
    pub fn toggle_situation(&mut self, var: &str, on: bool, auto: bool, cx: &mut Context<Self>) {
        if on == auto {
            self.st.combat_overrides.remove(var);
        } else {
            self.st.combat_overrides.insert(var.into(), on);
        }
        self.save(cx);
        self.analyze(cx);
    }
    /// The numbers card is on screen. The ✕ on it hides only that card, so the switch reads "off" and one click brings it back;
    /// answers to copied items still show.
    pub fn overlay_on(&self) -> bool {
        self.overlay_visible && self.st.hud
    }
    pub fn toggle_overlay(&mut self, cx: &mut Context<Self>) {
        let on = !self.overlay_on();
        self.overlay_visible = on;
        self.st.overlay = on;
        if on {
            self.st.hud = true;
        }
        self.save(cx);
    }

    // ───────── Windows: tray, game, app updates ─────────

    /// (close to tray?, main window handle)
    pub fn close_target(&self) -> (bool, Option<isize>) {
        (self.st.close_to_tray, self.hwnd)
    }
    pub fn set_game_running(&mut self, running: bool, cx: &mut Context<Self>) {
        self.game_running = running;
        if self.st.overlay_with_game && self.st.overlay {
            self.overlay_visible = running;
        }
        cx.notify();
    }
    pub fn check_app_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        if self.app_update_busy || crate::selfupdate::source().is_none() {
            if manual {
                self.toast("Say first where updates come from. Setup, Updates.", Tone::Gray, cx);
            }
            return;
        }
        self.app_update_busy = true;
        cx.notify();
        let rx = bg(crate::selfupdate::check);
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.app_update_busy = false;
                match r {
                    Ok(Ok(Some(rel))) => {
                        s.toast(format!("PoE2 Assistant {} is available. Setup, Updates.", rel.version), Tone::Blue, cx);
                        s.app_update = Some(rel);
                    }
                    Ok(Ok(None)) if manual => s.toast(format!("You have the newest version, {}.", crate::selfupdate::VERSION), Tone::Green, cx),
                    Ok(Err(e)) => {
                        crate::logfile::log(format!("app update check: {e:#}"));
                        if manual {
                            s.toast(format!("{e:#}"), Tone::Red, cx);
                        }
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn apply_app_update(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        let Some(rel) = self.app_update.clone() else { return };
        self.app_update_busy = true;
        cx.notify();
        let rx = bg(move || crate::selfupdate::apply(&rel));
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.app_update_busy = false;
                match r {
                    Ok(Ok(())) => {
                        s.st.save();
                        cx.quit(); // the update helper copies the new files and starts the app again
                    }
                    Ok(Err(e)) => s.toast(format!("The update didn't work. {e:#}"), Tone::Red, cx),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// Log tail + versions + status, for a bug report.
    pub fn copy_diagnostics(&mut self, cx: &mut Context<Self>) {
        let log = std::fs::read_to_string(crate::paths::state_dir().join("poe2-helper.log")).unwrap_or_default();
        let tail: Vec<&str> = log.lines().rev().take(150).collect::<Vec<_>>().into_iter().rev().collect();
        let st = self.svc.log.status.lock().unwrap().clone();
        let text = format!(
            "PoE2 Assistant {}\nPath of Building: {} (installed: {})\nGame data ready: {}\nAnalysis: {}\nGame log: {} (watching: {})\nAccount connected: {}\nAI key: {}\n\n--- log (last {} lines) ---\n{}",
            crate::selfupdate::VERSION,
            crate::paths::pob_version().unwrap_or_else(|| "?".into()),
            crate::paths::pob_installed(),
            self.data_ready,
            match (&self.analysis, &self.error) {
                (_, Some(e)) => format!("error: {e}"),
                (Some(a), _) => format!("ok (level {})", a.level()),
                _ => "none".into(),
            },
            st.file.as_ref().map(|f| f.display().to_string()).unwrap_or_else(|| "not found".into()),
            st.watching,
            self.svc.account.connected(),
            if self.key_present { "set" } else { "not set" },
            tail.len(),
            tail.join("\n")
        );
        // never put secrets in a bug report
        let text = regex::Regex::new(r"(sk-ant-[A-Za-z0-9_-]{6})[A-Za-z0-9_-]+").unwrap().replace_all(&text, "$1…").to_string();
        match arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
            Ok(()) => self.toast("Report copied. Paste it where you ask for help.", Tone::Green, cx),
            Err(e) => self.toast(format!("Couldn't copy: {e}"), Tone::Red, cx),
        }
    }

    // ───────── acts (from the game log) ─────────

    fn on_area_code(&mut self, code: &str, area_level: u32, cx: &mut Context<Self>) {
        let act = crate::road::act_of(code, area_level);
        // you play another character than the one shown here: it's that one that got on
        if let Some(who) = self.someone_else() {
            let new = self.st.acts.get(&who).map_or(false, |r| r.act == "6");
            let p = self.st.bosses.entry(who.clone()).or_default();
            // (it levelled up last, but whether it's still the one you play isn't certain)
            crate::road::step(p, code, area_level, now_ms(), new, false);
            p.enter(code, area_level);
            if let Some(act) = act {
                if let Some(r) = self.st.acts.get_mut(&who).filter(|r| act > crate::journey::act_num(&r.act)) {
                    r.act = act_word(act);
                }
                let level = self.svc.log.status.lock().unwrap().level.unwrap_or(0);
                self.st.journal.add_act(&who, act, now_ms(), level);
            }
            self.st.save();
            return;
        }
        self.boss_area(code, area_level, cx);
        let Some(act) = act else { return };
        let who = self.svc.log.status.lock().unwrap().character.clone().or_else(|| self.svc.account.poe().character).unwrap_or_default();
        let level = self.analysis.as_ref().map(|a| a.level()).unwrap_or(self.st.level) as u32;
        if self.st.journal.add_act(&who, act, now_ms(), level) {
            self.st.save();
        }
        // resistance penalties come with act progress: follow it forward (never back when you revisit a town)
        let cur = crate::journey::act_num(&self.st.act);
        if act > cur {
            self.st.act = act_word(act);
            self.save(cx);
            self.toast(act_note(act), Tone::Blue, cx);
            self.analyze(cx);
        }
    }

    // ───────── batch checks ─────────

    /// Check several items at once (pasted, the backpack, kept items) and rank them.
    pub fn check_many(&mut self, raws: Vec<String>, source: String, cx: &mut Context<Self>) {
        if raws.is_empty() {
            self.toast(if source == "backpack" { "The app sees nothing in your backpack. The game's website doesn't always share it." } else { "There's no item in that text. Copy one in the game with Ctrl+C and paste it." }, Tone::Gray, cx);
            return;
        }
        if self.bulk_busy {
            return;
        }
        if !self.st.configured() {
            self.fail_check(&raws[0], "No character yet", "Open Setup and connect your character first.", false, cx);
            return;
        }
        if self.waiting() {
            self.fail_check(&raws[0], "Not ready yet", READING, false, cx);
            return;
        }
        self.bulk_busy = true;
        self.check_failed = None;
        cx.notify();
        let svc = self.svc.clone();
        let req = self.request();
        let misc = self.misc.clone();
        let gd = self.svc.assistant.gd.read().unwrap().clone().filter(|_| !self.ssf_mode());
        let owner = req.owner();
        let rx = bg(move || -> anyhow::Result<(Vec<BulkRow>, usize)> {
            let mut rows = vec![];
            let mut failed = 0;
            for raw in raws {
                let mut done = false;
                for _ in 0..2 {
                    let a = svc.assistant.analyze(&req)?;
                    match svc.assistant.compare(a.key.as_deref().unwrap_or(""), &raw) {
                        Ok(c) if c.error.is_none() => {
                            let mut v = drop_verdict(&c, &a);
                            if let (Some(v), Some(f)) = (v.as_mut(), finish(&svc, &a, &c, &raw)) {
                                crate::assess::finished(v, &f, &c, &a);
                            }
                            let flask = crate::flask::check(&c.item, &raw, &a, misc.as_deref());
                            let flask_impact = flask.as_ref().map(|f| f.impact());
                            rows.push(BulkRow {
                                name: c.item.display_name(),
                                rarity: c.item.rarity.clone(),
                                slot: v.as_ref().map(|v| v.slot.clone()).unwrap_or_default(),
                                kind: if let Some(f) = flask { f.kind } else { v.as_ref().map(|v| v.kind) },
                                value: v.as_ref().map(|v| v.delta.value).unwrap_or(-1.0),
                                impact: flask_impact.or_else(|| v.as_ref().map(|v| v.impact.clone())).unwrap_or_default(),
                                req_level: c.item.req.level,
                                waits: v.as_ref().map_or(false, |v| v.waits),
                                sells: gd.as_ref().and_then(|gd| Some(crate::sale::read(&crate::engine::parse_item(&raw, gd)?, &raw, gd))).map_or(false, |s| s.could_sell()),
                                raw: raw.clone(),
                            });
                            done = true;
                            break;
                        }
                        Err(e) if e.to_string() == "stale" => {
                            *svc.assistant.last.lock().unwrap() = None;
                        }
                        _ => break,
                    }
                }
                if !done {
                    failed += 1;
                }
            }
            let rank = |k: Option<crate::assess::VerdictKind>| match k {
                Some(crate::assess::VerdictKind::BigUpgrade) => 0,
                Some(crate::assess::VerdictKind::Upgrade) => 1,
                Some(crate::assess::VerdictKind::KeepForLater) => 2,
                Some(crate::assess::VerdictKind::Sidegrade) => 3,
                Some(crate::assess::VerdictKind::Downgrade) => 4,
                _ => 5,
            };
            rows.sort_by(|x, y| rank(x.kind).cmp(&rank(y.kind)).then(y.value.partial_cmp(&x.value).unwrap_or(std::cmp::Ordering::Equal)));
            Ok((rows, failed))
        });
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.bulk_busy = false;
                match r {
                    // tried on a character or build that isn't the current one any more
                    _ if s.request().owner() != owner => {}
                    Ok(Ok((rows, failed))) => {
                        if source == "kept" {
                            let ups: Vec<&BulkRow> = rows.iter().filter(|r| r.kind.map_or(false, |k| k.is_upgrade())).collect();
                            if let Some(best) = ups.first() {
                                s.toast(format!("You can wear {} now: {}.", best.name, super::change_parts(&best.impact).join(", ")), Tone::Teal, cx);
                            }
                            // they're no longer "for later"
                            for r in &rows {
                                if let Some(h) = s.st.history.iter_mut().find(|h| h.raw == r.raw) {
                                    if let Some(k) = r.kind {
                                        h.verdict = k.code().into();
                                        h.impact = r.impact.clone();
                                        h.waits = r.waits;
                                    }
                                }
                            }
                            s.st.save();
                        }
                        s.bulk = Some(Bulk { source, rows, failed, at: Instant::now() });
                    }
                    Ok(Err(e)) => s.toast(format!("{e:#}"), Tone::Red, cx),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn check_pasted(&mut self, text: String, cx: &mut Context<Self>) {
        let items = crate::extras::split_items(&text);
        if items.len() == 1 {
            self.check_item(items[0].clone(), false, cx);
        } else {
            self.check_many(items, "pasted".into(), cx);
        }
    }
    pub fn scan_backpack(&mut self, cx: &mut Context<Self>) {
        let items = crate::extras::backpack_items();
        self.check_many(items, "backpack".into(), cx);
    }
    /// Items you own that were better than what you wore, but needed a higher level, or took resistance you needed. (Listings copied from
    /// the trade site aren't yours.)
    pub fn kept(&self) -> Vec<String> {
        self.st.history.iter().filter(|h| h.verdict == "KEEP FOR LATER" && crate::extras::asking_price(&h.raw).is_none()).map(|h| h.raw.clone()).collect()
    }
    /// After a level-up: items you kept "for later" that you can now wear.
    fn recheck_kept(&mut self, level: f64, cx: &mut Context<Self>) {
        let waits: Vec<String> = self.st.history.iter().filter(|h| h.waits).map(|h| h.raw.clone()).collect();
        let raws: Vec<String> = self.kept().into_iter().filter(|raw| !waits.contains(raw)).filter(|raw| {
            self.svc.assistant.gd.read().unwrap().as_ref().and_then(|gd| crate::engine::parse_item(raw, gd)).and_then(|i| i.req_level).map_or(false, |r| r <= level)
        }).collect();
        if !raws.is_empty() {
            self.check_many(raws, "kept".into(), cx);
        }
    }
    /// Your resistances changed: items that waited for them, looked at quietly. Only what you can wear now is shown.
    pub(super) fn recheck_waiting(&mut self, cx: &mut Context<Self>) {
        let raws: Vec<String> = self.kept().into_iter().filter(|raw| self.st.history.iter().any(|h| h.waits && h.raw == *raw)).collect();
        if raws.is_empty() {
            return;
        }
        let (svc, req) = (self.svc.clone(), self.request());
        let owner = req.owner();
        let rx = bg(move || {
            let look = |raw: String| {
                let a = svc.assistant.analyze_again(&req).ok()?;
                let c = svc.assistant.compare(a.key.as_deref().unwrap_or(""), &raw).ok().filter(|c| c.error.is_none())?;
                Some((raw, drop_verdict(&c, &a)?))
            };
            raws.into_iter().filter_map(look).filter(|x| !x.1.waits).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let Ok(new) = rx.recv_async().await else { return };
            let _ = this.update(cx, |s, cx| {
                if s.request().owner() != owner {
                    return;
                }
                let (fits, rest): (Vec<_>, Vec<_>) = new.into_iter().partition(|x| x.1.kind.is_upgrade());
                for (raw, v) in rest {
                    if let Some(h) = s.st.history.iter_mut().find(|h| h.raw == raw) {
                        (h.verdict, h.impact, h.waits) = (v.kind.code().into(), v.impact, false);
                    }
                }
                s.st.save();
                if !fits.is_empty() {
                    s.check_many(fits.into_iter().map(|x| x.0).collect(), "kept".into(), cx);
                }
            });
        })
        .detach();
    }
    /// All items you kept for later, re-checked now.
    pub fn recheck_all_kept(&mut self, cx: &mut Context<Self>) {
        let raws = self.kept();
        self.check_many(raws, "kept".into(), cx);
    }

    // ───────── price check ─────────
    pub fn sale_of(&self, raw: &str) -> crate::sale::Sale {
        self.svc.assistant.gd.read().unwrap().as_ref().and_then(|gd| Some(crate::sale::read(&crate::engine::parse_item(raw, gd)?, raw, gd))).unwrap_or_default()
    }

    pub fn price_check(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        let (Some(c), Some(gd)) = (self.check.as_mut(), self.svc.assistant.gd.read().unwrap().clone()) else { return };
        if c.price_busy {
            return;
        }
        c.price_busy = true;
        let raw = c.raw.clone();
        let league = self.league();
        let no = self.check_no;
        cx.notify();
        let rx = bg(move || {
            let league = league.unwrap_or_else(crate::trade::current_league);
            crate::trade::price_check(&raw, &gd, &league).map_err(|e| format!("{e:#}"))
        });
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await.unwrap_or_else(|_| Err("failed".into()));
            let _ = this.update(cx, |s, cx| {
                if let Some(c) = s.check.as_mut().filter(|_| s.check_no == no) {
                    c.price_busy = false;
                    c.price = Some(r);
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ───────── PoB game data extras ─────────

    pub fn load_misc(&mut self, cx: &mut Context<Self>) {
        if self.misc.is_some() || self.misc_loading {
            return;
        }
        self.misc_loading = true;
        let svc = self.svc.clone();
        let rx = bg(move || svc.assistant.misc());
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.misc_loading = false;
                match r {
                    Ok(Ok(m)) => s.misc = Some(m),
                    Ok(Err(e)) => crate::logfile::log(format!("misc data: {e:#}")),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ───────── deaths ─────────

    fn on_death(&mut self, name: String, cx: &mut Context<Self>) {
        let mine = self.svc.account.poe().character.as_deref() == Some(name.as_str())
            || self.svc.log.status.lock().unwrap().character.as_deref() == Some(name.as_str())
            || self.yours(&name)
            || self.analysis.is_none();
        if !mine {
            return;
        }
        // in maps only for a character that is yours for certain: a friend who levels up near you is named by the log, too. (A pasted one
        // has no name to tell)
        let log = self.svc.log.status.lock().unwrap().clone();
        if self.yours(&name) || (self.boss_who.is_empty() && log.character.as_ref() == Some(&name)) {
            self.plays(&name);
            let who = self.someone_else().unwrap_or_else(|| self.boss_who.clone());
            let p = self.st.bosses.entry(who).or_default();
            if let Some((code, level)) = log.area_code.zip(log.area_level) {
                crate::road::here(p, &code, level, now_ms());
            }
            crate::road::died(p, now_ms());
        }
        // your level only says something in the campaign
        let level = self.area_level.filter(|l| self.area_code.as_deref().map_or(false, |c| crate::road::in_campaign(c, *l)));
        let cause = self.analysis.as_ref().map(|a| crate::journey::post_mortem(a, level)).unwrap_or_default();
        let d = crate::journey::DeathEntry {
            at: now_ms(),
            area: self.area.clone().unwrap_or_default(),
            area_level: self.area_level,
            level: self.analysis.as_ref().map(|a| a.level()).unwrap_or(self.st.level),
            cause,
        };
        self.st.journal.add_death(d.clone());
        self.st.save();
        self.death = Some((d, Instant::now()));
        cx.notify();
    }

    // ───────── loot filter ─────────

    /// Rewrite the build-aware filter if it's on and the highlights changed (`force` = always).
    pub fn refresh_filter(&mut self, force: bool, cx: &mut Context<Self>) {
        if !self.st.filter.enabled {
            return;
        }
        let (Some(a), Some(gd)) = (self.analysis.clone(), self.svc.assistant.gd.read().unwrap().clone()) else { return };
        let sig: String = crate::filter::blocks(&a, &gd, self.st.filter.hide_clutter).lines().skip(1).collect::<Vec<_>>().join("\n") + &format!("{:?}", self.st.filter.base);
        if !force && self.filter_sig.as_deref() == Some(sig.as_str()) {
            return;
        }
        match crate::filter::write(&a, &gd, self.st.filter.base.as_deref(), self.st.filter.hide_clutter) {
            Ok(_) => {
                self.filter_sig = Some(sig);
                self.filter_error = None;
                self.st.filter.last_written = Some(now_ms());
                self.st.save();
                if force {
                    self.toast("Loot filter updated. In the game, pick \"PoE2 Assistant\" under Options, Game, Item Filter.", Tone::Green, cx);
                }
            }
            Err(e) => {
                crate::logfile::log(format!("filter: {e:#}"));
                self.filter_error = Some(format!("{e:#}"));
            }
        }
        cx.notify();
    }
    pub fn set_filter(&mut self, f: impl FnOnce(&mut crate::config::FilterSettings), cx: &mut Context<Self>) {
        f(&mut self.st.filter);
        self.st.save();
        self.refresh_filter(true, cx);
        cx.notify();
    }

    // ───────── trade ─────────

    /// League of the synced character; None = look up the current league.
    /// Shopping list: search the trade site slot by slot and rank buys by gain per Exalted Orb (about a minute).
    pub fn find_buys(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        if self.shop_busy || self.analysis.is_none() {
            return;
        }
        self.shop_busy = true;
        cx.notify();
        let svc = self.svc.clone();
        let req = self.request();
        let budget = self.st.shop_budget.max(1.0);
        let league = self.league();
        let (owner, on_key) = (req.owner(), self.analysis.as_ref().and_then(|a| a.key.clone()).unwrap_or_default());
        let rx = bg(move || {
            let league = league.unwrap_or_else(crate::trade::current_league);
            crate::shop::build(&svc.assistant, &req, budget, &league).map_err(|e| format!("{e:#}"))
        });
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await.unwrap_or_else(|_| Err("failed".into()));
            let _ = this.update(cx, |s, cx| s.got_shop(&owner, on_key, r, cx));
        })
        .detach();
    }
    /// The answer to `find_buys` is in (see `got_offers`).
    pub(super) fn got_shop(&mut self, owner: &(String, String), key: String, r: Result<crate::shop::ShopPlan, String>, cx: &mut Context<Self>) {
        self.shop_busy = false;
        if self.request().owner() == *owner {
            if let Some(e) = r.as_ref().ok().and_then(|p| p.stopped.as_ref()) {
                self.toast(format!("The search stopped early. {e}"), Tone::Orange, cx);
            }
            (self.shop, self.shop_key) = (Some(r), key);
            self.path_art(cx);
        }
        cx.notify();
    }
    /// Re-run the analysis from scratch (play mode changed: values are scored differently).
    pub fn rescore(&mut self, cx: &mut Context<Self>) {
        crate::combat::set_play(self.play());
        *self.svc.assistant.last.lock().unwrap() = None;
        self.shop = None;
        self.slot_finds.clear();
        self.uniques = None;
        self.improve = None;
        self.analyze(cx);
    }
    pub fn set_play_mode(&mut self, ssf: Option<bool>, hardcore: Option<bool>, cx: &mut Context<Self>) {
        let (hc_before, ssf_before) = (self.hc_mode(), self.ssf_mode());
        self.st.ssf = ssf;
        self.st.hardcore = hardcore;
        self.save(cx);
        if self.hc_mode() != hc_before {
            self.rescore(cx);
        } else if self.ssf_mode() != ssf_before {
            self.think(cx); // with or without "buy" steps
        }
        cx.notify();
    }
    /// What to do to the items you wear, for the character as it is (about a second; nothing is asked of any website).
    pub fn improve_worn(&mut self, cx: &mut Context<Self>) {
        let (Some(a), Some(req)) = (self.analysis.clone().filter(|a| a.you.is_some()), self.made_from.clone()) else { return };
        self.improve_no += 1;
        self.improve_busy = true;
        cx.notify();
        let (no, svc, ssf) = (self.improve_no, self.svc.clone(), self.ssf_mode());
        let mut market = crate::craftplan::Market { budget: self.st.shop_budget.max(1.0), prices: None };
        let league = self.league_name.clone().filter(|_| !ssf);
        let rx = bg(move || {
            market.prices = league.and_then(|l| crate::prices::known(&l));
            // (something else may be calculated in between: then once more)
            let mut tries = 0;
            loop {
                match crate::improve::all(&svc.assistant, &req, ssf, &market) {
                    Err(e) if tries < 3 && e.to_string() == "stale" => {
                        tries += 1;
                        std::thread::sleep(std::time::Duration::from_millis(700));
                    }
                    r => return r.map_err(|e| format!("{e:#}")),
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await.unwrap_or_else(|_| Err("failed".into()));
            let _ = this.update(cx, |s, cx| {
                if s.improve_no != no {
                    return; // a newer one is on its way
                }
                s.improve_busy = false;
                match r {
                    Ok(i) => {
                        s.improve = Some(i).filter(|i| Some(i.key.as_str()) == a.key.as_deref());
                        s.path_art(cx);
                    }
                    Err(e) if e == crate::assistant::CHANGED => {} // (the new one's plan brings its own)
                    Err(e) => crate::logfile::log(format!("making gear better: {e}")),
                }
                s.think_of_other(cx);
                cx.notify();
            });
        })
        .detach();
    }
    #[cfg(feature = "shots")]
    pub fn tried_again(&self) -> u8 {
        self.plan_tries
    }
    /// The answer to that, if it's about the character as it is.
    pub fn improved(&self) -> Option<&crate::improve::Improve> {
        let key = self.analysis.as_ref().and_then(|a| a.key.as_deref())?;
        self.improve.as_ref().filter(|i| i.key == key)
    }
    /// Uniques you can wear now that are upgrades, priced on trade (unless solo self-found).
    pub fn find_uniques(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        if self.uniques_busy || self.analysis.is_none() {
            return;
        }
        self.uniques_busy = true;
        cx.notify();
        let svc = self.svc.clone();
        let req = self.request();
        let league = self.league();
        let price = !self.ssf_mode();
        let (owner, on_key) = (req.owner(), self.analysis.as_ref().and_then(|a| a.key.clone()).unwrap_or_default());
        let rx = bg(move || {
            let league = league.unwrap_or_else(crate::trade::current_league);
            crate::shop::uniques(&svc.assistant, &req, &league, price).map_err(|e| format!("{e:#}"))
        });
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await.unwrap_or_else(|_| Err("failed".into()));
            let _ = this.update(cx, |s, cx| s.got_uniques(&owner, on_key, r, cx));
        })
        .detach();
    }
    /// The answer to `find_uniques` is in (see `got_offers`).
    pub(super) fn got_uniques(&mut self, owner: &(String, String), key: String, r: Result<Vec<crate::shop::UniquePick>, String>, cx: &mut Context<Self>) {
        self.uniques_busy = false;
        if self.request().owner() == *owner {
            (self.uniques, self.uniques_key) = (Some(r), key);
        }
        cx.notify();
    }
    /// Solo self-found: no trading — trade features hide, crafting advice leads. From the league name unless set.
    pub fn ssf_mode(&self) -> bool {
        self.st.ssf.unwrap_or_else(|| self.league_name.as_deref().map_or(false, |l| l.contains("SSF")))
    }
    /// Hardcore: one death ends the character — tankiness counts for more everywhere.
    pub fn hc_mode(&self) -> bool {
        self.st.hardcore.unwrap_or_else(|| self.league_name.as_deref().map_or(false, |l| l.contains("Hardcore") || l.starts_with("HC")))
    }
    /// What decides how much staying alive counts.
    pub fn play(&self) -> crate::combat::Play {
        crate::combat::Play { hardcore: self.hc_mode(), balance: self.st.balance }
    }
    pub fn set_balance(&mut self, b: crate::combat::Balance, cx: &mut Context<Self>) {
        if self.st.balance != b {
            self.st.balance = b;
            self.save(cx);
            self.rescore(cx);
        }
    }
    pub fn league(&self) -> Option<String> {
        if self.st.use_account { self.synced() } else { config::stored_character() }
            .and_then(|c| serde_json::from_str::<serde_json::Value>(&c.json).ok())
            .and_then(|v| v["character"]["league"].as_str().or(v["league"].as_str()).map(String::from))
    }
    pub fn open_trade(&mut self, slot: String, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        let Some(e) = self.analysis.as_ref().and_then(|a| a.items.as_ref()?.slots.get(&slot).cloned()) else { return };
        let level = self.analysis.as_ref().map(|a| a.level()).unwrap_or(1.0);
        let league = self.league();
        let budget = (!self.ssf_mode()).then_some(self.st.shop_budget);
        self.trade_busy = Some(slot);
        cx.notify();
        let rx = bg(move || {
            let league = league.unwrap_or_else(crate::trade::current_league);
            crate::trade::stat_ids().map(|ids| crate::trade::search_url(&e, level, &league, &ids, budget))
        });
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.trade_busy = None;
                match r {
                    Ok(Ok(Some(url))) => cx.open_url(&url),
                    Ok(Ok(None)) => s.toast("Nothing to search for in this slot yet.", Tone::Gray, cx),
                    Ok(Err(e)) => s.toast(format!("{e:#}"), Tone::Red, cx),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ───────── Path of Building updates ─────────

    pub fn check_update(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        if self.update.checking || !crate::paths::pob_installed() {
            return;
        }
        self.update.checking = true;
        let rx = bg(crate::update::check);
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.update.checking = false;
                if let Ok(r) = r {
                    if let Err(e) = &r {
                        crate::logfile::log(format!("update check: {e:#}"));
                    }
                    if matches!(&r, Ok(st) if st.available) {
                        s.toast("New game data is available. Setup, Updates.", Tone::Blue, cx);
                    }
                    s.update.status = Some(r.map_err(|e| format!("{e:#}")));
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn apply_update(&mut self, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        if self.update.applying {
            return;
        }
        self.update.applying = true;
        cx.notify();
        let svc = self.svc.clone();
        let rx = bg(move || svc.update_pob());
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.update.applying = false;
                match r {
                    Ok(Ok(v)) => {
                        s.update.status = Some(Ok(crate::update::Status { current: v.clone(), latest: v, available: false }));
                        s.tree = None;
                        s.toast("Game data is up to date.", Tone::Green, cx);
                        s.analyze(cx);
                    }
                    Ok(Err(e)) => s.toast(format!("{e:#}"), Tone::Red, cx),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ───────── chat coach ─────────

    pub fn chat_send(&mut self, question: String, cx: &mut Context<Self>) {
        if offline() {
            return;
        }
        let question = question.trim().to_string();
        if question.is_empty() || self.chat_busy {
            return;
        }
        let (Some(key), Some(a)) = (config::api_key(), self.analysis.clone()) else {
            self.toast("The coach needs a key and a character first. Both are in Setup.", Tone::Orange, cx);
            return;
        };
        if a.you.is_none() {
            return;
        }
        let history: Vec<(String, String)> = self.st.coach_chat.iter().rev().take(12).rev().map(|l| (l.role.clone(), l.text.clone())).collect();
        self.st.coach_chat.push(crate::config::ChatLine { role: "user".into(), text: question.clone() });
        self.chat_busy = true;
        self.save(cx);
        let svc = self.svc.clone();
        let req = self.request();
        let ctx = ai::analysis_context(&a) + &self.known_advice() + &self.maps_for_coach(&a);
        let rx = bg(move || ai::chat(&key, &ctx, &history, &question, &|name, input| crate::coach::run_tool(&svc, &req, name, input)).map_err(|e| e.to_string()));
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await.unwrap_or_else(|_| Err("failed".into()));
            let _ = this.update(cx, |s, cx| {
                s.chat_busy = false;
                match r {
                    Ok(t) => s.st.coach_chat.push(crate::config::ChatLine { role: "assistant".into(), text: t }),
                    Err(e) => s.toast(e, Tone::Red, cx),
                }
                s.save(cx);
            });
        })
        .detach();
    }
    pub fn chat_clear(&mut self, cx: &mut Context<Self>) {
        self.st.coach_chat.clear();
        self.save(cx);
    }

    // ───────── campaign checklist ─────────

    /// Rewards ticked by hand plus the ones your character shows it has.
    pub fn rewards_done(&self) -> std::collections::BTreeSet<String> {
        let mut d = self.st.campaign_done.clone();
        if let Some(a) = &self.analysis {
            d.extend(crate::journey::inferred(a).into_iter().map(|r| r.0.to_string()));
        }
        d
    }

    /// Passive points that should still be there to spend.
    fn unspent(&self) -> i64 {
        self.analysis.as_ref().filter(|a| a.you.is_some()).and_then(|a| crate::journey::points_check(a, &self.st.act, &self.rewards_done())).map_or(0, |p| p.unspent)
    }
    pub fn toggle_reward(&mut self, id: &str, cx: &mut Context<Self>) {
        let before = self.unspent();
        if !self.st.campaign_done.remove(id) {
            self.st.campaign_done.insert(id.to_string());
        }
        self.save(cx);
        if self.leave_boss(cx) {
            self.analyze(cx);
        } else if self.unspent() != before {
            self.think(cx); // more or fewer points to plan with
        }
    }

    // ───────── profiles ─────────

    pub fn save_profile(&mut self, name: String, cx: &mut Context<Self>) {
        let name = name.trim().to_string();
        let name = if name.is_empty() {
            self.analysis.as_ref().and_then(|a| a.plan.as_ref().map(|p| p.name.clone())).unwrap_or_else(|| format!("Setup {}", self.st.profiles.len() + 1))
        } else {
            name
        };
        let p = self.st.to_profile(&name, self.svc.account.poe().character);
        match self.st.profiles.iter_mut().find(|x| x.name == name) {
            Some(x) => *x = p,
            None => self.st.profiles.push(p),
        }
        self.st.active_profile = name.clone();
        self.save(cx);
        self.toast(format!("Saved as \"{name}\"."), Tone::Green, cx);
    }
    pub fn switch_profile(&mut self, name: &str, cx: &mut Context<Self>) {
        // keep the current setup's latest state under its name first
        if !self.st.active_profile.is_empty() {
            let cur = self.st.active_profile.clone();
            let p = self.st.to_profile(&cur, self.svc.account.poe().character);
            if let Some(x) = self.st.profiles.iter_mut().find(|x| x.name == cur) {
                *x = p;
            }
        }
        let Some(p) = self.st.profiles.iter().find(|x| x.name == name).cloned() else { return };
        let (was, now) = (self.st.act_of.clone(), config::Reached { act: self.st.act.clone(), campaign_done: self.st.campaign_done.clone() });
        self.st.apply_profile(&p);
        if p.use_account {
            if let Some(c) = &p.character {
                self.svc.account.set_poe(serde_json::json!({ "character": c }));
            }
        }
        // the setup has the act it was saved with. An account's character may have come further since, with another setup
        if let Some(w) = was {
            self.st.acts.insert(w, now);
        }
        let who = self.playing();
        if let Some(r) = self.st.acts.remove(&who).filter(|_| !who.is_empty()) {
            (self.st.act, self.st.campaign_done) = (r.act, r.campaign_done);
        }
        self.st.act_of = Some(who);
        self.check = None;
        self.check_failed = None;
        self.save(cx);
        if p.use_account {
            self.sync_now(cx);
        }
        self.analyze(cx);
    }
    pub fn delete_profile(&mut self, name: &str, cx: &mut Context<Self>) {
        self.st.profiles.retain(|x| x.name != name);
        if self.st.active_profile == name {
            self.st.active_profile.clear();
        }
        self.save(cx);
    }
}

fn act_word(act: u32) -> String {
    if act >= 7 { "endgame".into() } else { act.max(1).to_string() }
}
/// The act a character of this level is most likely in: past every act whose last boss is clearly below it.
fn act_at_level(level: f64) -> u32 {
    1 + crate::boss::all().iter().filter(|b| b.last && b.level as f64 + 3.0 < level).count() as u32
}
#[cfg(test)]
mod tests {
    use super::{act_at_level, act_word};
    #[test]
    fn a_new_character_starts_in_an_act_that_fits_its_level() {
        assert_eq!([1.0, 5.0, 18.0, 25.0, 37.0, 50.0, 64.0, 67.0, 90.0].map(act_at_level), [1, 1, 1, 2, 3, 4, 6, 6, 7]);
        assert_eq!([0, 1, 6, 7].map(act_word), ["1", "1", "6", "endgame"]);
    }
}

/// What a new act changes for you.
fn act_note(act: u32) -> String {
    if act >= 7 { "The campaign is done. Fire, cold and lightning resistance are at their lowest from here on. The plan now gets you ready for maps.".into() } else { format!("Act {act}. Your resistances are lower from here on.") }
}
