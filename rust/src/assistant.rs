//! Orchestrates Path of Building (PoE2) calls: plan vs. your character, slot values, divergence, "what if" impacts and
//! new-drop comparisons. All game math comes from PoB; this file only sequences calls.
use anyhow::{anyhow, bail, Result};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::sync::{Arc, Mutex, RwLock};

use crate::buildfile::{is_build_file, parse_build_file};
use crate::combat::{preset_for, probe_lines, probe_weights, value_of};
use crate::engine::{self, GameData};
use crate::model::*;
use crate::pob::PobEngine;

/// Support tiers: "Ice Bite I" and "Ice Bite II" are the same support at different tiers.
fn family(name: &str) -> &str {
    for t in [" V", " IV", " III", " II", " I"] {
        if let Some(s) = name.strip_suffix(t) {
            return s.trim_end();
        }
    }
    name
}
fn tier_of(name: &str) -> usize {
    for (i, t) in [" I", " II", " III", " IV", " V"].iter().enumerate().rev() {
        if name.ends_with(t) {
            return i + 1;
        }
    }
    0
}

/// Support sockets per skill gem from the account character JSON (each skill gem lists its sockets).
pub fn sockets_from_account(json: Option<&str>) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    let Some(Ok(c)) = json.map(serde_json::from_str::<Value>) else { return out };
    let ch = if c["character"].is_object() { &c["character"] } else { &c };
    for g in ch["skills"].as_array().into_iter().flatten() {
        if g["support"].as_bool() != Some(true) {
            if let Some(t) = g["typeLine"].as_str() {
                out.insert(t.to_string(), g["sockets"].as_array().map_or(0, |s| s.len()));
            }
        }
    }
    out
}

/// What PoB says, or what you told the app when it doesn't know.
fn level_of(st: &PobState, p: &Request) -> f64 {
    if st.level > 0.0 { st.level } else { p.level.max(1.0) }
}
pub fn act_penalty(act: &str) -> f64 {
    match act {
        "2" => -10.0,
        "3" => -20.0,
        "4" => -30.0,
        "5" => -40.0,
        "6" => -50.0,
        "endgame" => -60.0,
        _ => 0.0,
    }
}

pub fn decode_pob(input: &str) -> Result<String> {
    let t = input.trim();
    if t.starts_with('<') {
        return Ok(t.to_string());
    }
    let b64: String = t.chars().filter(|c| !c.is_whitespace()).map(|c| match c {
        '-' => '+',
        '_' => '/',
        c => c,
    }).collect();
    let b64 = b64.trim_end_matches('=').to_string();
    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(b64.as_bytes())
        .map_err(|_| anyhow!("This isn't a complete Path of Building code. Copy it again and paste it in Setup."))?;
    let mut out = String::new();
    flate2::read::ZlibDecoder::new(&bytes[..]).read_to_string(&mut out).map_err(|_| anyhow!("This isn't a complete Path of Building code. Copy it again and paste it in Setup."))?;
    Ok(out)
}

#[derive(Clone, Debug)]
pub enum Source {
    Build(String),
    Pob(String),
    Account(String),
    New { class_name: String, ascendancy: String, skills: Vec<String> },
}
pub fn detect_source(text: &str) -> Option<Source> {
    if text.trim().is_empty() {
        return None;
    }
    Some(if is_build_file(text) { Source::Build(text.to_string()) } else { Source::Pob(text.trim().to_string()) })
}

struct Loaded {
    st: PobState,
    notes: BTreeMap<String, String>,
    extra: Vec<ExtraItem>,
    name: Option<String>,
}
fn load_source(pob: &PobEngine, src: &Source, level: f64) -> Result<Loaded> {
    Ok(match src {
        Source::Build(text) => {
            let plan = parse_build_file(text)?;
            let st = pob.call("importBuildFile", json!({ "json": plan.json, "items": plan.items }))?;
            Loaded { st, notes: plan.notes, extra: plan.extra, name: Some(plan.name) }
        }
        Source::New { class_name, ascendancy, skills } => Loaded {
            st: pob.call("newBuild", json!({ "className": class_name, "ascendancy": ascendancy, "skills": skills, "level": level }))?,
            notes: BTreeMap::new(),
            extra: vec![],
            name: Some("New character".into()),
        },
        Source::Account(j) => Loaded { st: pob.call("loadCharacter", json!({ "json": j }))?, notes: BTreeMap::new(), extra: vec![], name: None },
        Source::Pob(code) => Loaded { st: pob.call("load", json!({ "xml": decode_pob(code)? }))?, notes: BTreeMap::new(), extra: vec![], name: None },
    })
}

fn pick_stage(list: &[IdTitle], level: f64, fallback: Option<f64>) -> Option<i64> {
    let re_l = regex::Regex::new(r"(?i)(?:lv?l|level)\s*\.?\s*(\d+)").unwrap();
    let re_a = regex::Regex::new(r"(?i)act\s*(\d)").unwrap();
    let re_n = regex::Regex::new(r"\b(\d{1,2})\b").unwrap();
    let acts = [0.0, 8.0, 20.0, 33.0, 45.0, 55.0, 62.0];
    let scored: Vec<(i64, f64)> = list
        .iter()
        .filter_map(|s| {
            let t = &s.title;
            let lv = if let Some(c) = re_l.captures(t) {
                c[1].parse().ok()
            } else if let Some(c) = re_a.captures(t) {
                c[1].parse::<usize>().ok().and_then(|i| acts.get(i).copied()).filter(|v| *v > 0.0)
            } else {
                re_n.captures(t).and_then(|c| c[1].parse().ok())
            };
            lv.map(|lv| (s.id, lv))
        })
        .collect();
    if scored.is_empty() || level <= 0.0 {
        return fallback.map(|f| f as i64);
    }
    let mut ok: Vec<&(i64, f64)> = scored.iter().filter(|x| x.1 <= level + 5.0).collect();
    ok.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    if let Some(x) = ok.first() {
        return Some(x.0);
    }
    let mut all = scored.clone();
    all.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    Some(all[0].0)
}

/// Each PoB-probed stat, scaled to a good roll (80% of the best tier) at your level, with the slots it rolls on.
fn stat_values(gd: &GameData, lines: &[String], level: f64, layer: Option<&ItemLayer>) -> Vec<StatValue> {
    let num = regex::Regex::new(r"\d+(?:\.\d+)?").unwrap();
    let lvl = level.max(1.0);
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let t = engine::templ(l);
            let probe = if t.value != 0.0 { t.value } else { 1.0 };
            let whole = !l.contains('.');
            let roll = gd.max_at(&t.key, None, lvl).map(|b| (b * 0.8).max(1.0)).map(|r| if r >= 3.0 || whole { r.round().max(1.0) } else { (r * 10.0).round() / 10.0 }).unwrap_or(probe);
            let scale = roll / probe;
            let roll_text = num
                .replace_all(l, |c: &regex::Captures| {
                    let v: f64 = c[0].parse().unwrap_or(0.0) * scale;
                    if v >= 3.0 || v == v.round() { format!("{}", v.round()) } else { format!("{v:.1}") }
                })
                .into_owned();
            let slots = layer
                .map(|ly| {
                    ly.slots
                        .iter()
                        .filter(|(_, e)| e.best_base.as_ref().and_then(|b| gd.find_base(&b.n)).map_or(false, |bi| gd.max_at(&t.key, Some(&gd.bases[bi].tag_set), lvl).is_some()))
                        .map(|(s, _)| s.clone())
                        .collect()
                })
                .unwrap_or_default();
            StatValue { probe: i, line: l.clone(), key: t.key, roll, roll_text, scale, slots }
        })
        .collect()
}

pub fn group_text(gems: &[Gem], level_cap: Option<f64>) -> String {
    gems.iter()
        .map(|g| {
            let lvl = if g.support { g.level.max(1.0) } else { g.level.min(level_cap.unwrap_or(g.level)).max(1.0) };
            format!("{} {}/{}  1", g.name, lvl as i64, g.quality.unwrap_or(0.0) as i64)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct CombatReq {
    pub mode: String,
    pub overrides: BTreeMap<String, bool>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct UniqueInfo {
    pub name: String,
    #[serde(default)]
    pub base: String,
    #[serde(rename = "type", default)]
    pub ty: String,
    #[serde(default)]
    pub req: f64,
    pub raw: String,
}

/// What to analyze. `character_json` = synced account character (PoE API JSON).
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Request {
    pub plan: String,
    pub character: String,
    pub character_json: Option<String>,
    pub gear: BTreeMap<String, String>,
    pub level: f64,
    pub act: String,
    pub combat: CombatReq,
    /// get ready for this fight: everything is measured against a boss, and the rares to look for are the ones for it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boss: Option<crate::brain::BossFight>,
    /// in maps: what to be ready for, and whether resistances come first
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "crate::maps::in_request")]
    pub maps: Option<crate::maps::Maps>,
    /// scored for this way to play: an answer for another one is of no use
    #[serde(skip_serializing_if = "crate::combat::Play::is_default")]
    pub play: crate::combat::Play,
}
impl Request {
    pub fn key(&self) -> String {
        use sha1::Digest;
        let mut h = sha1::Sha1::new();
        h.update(serde_json::to_string(self).unwrap_or_default());
        hex::encode(&h.finalize()[..8])
    }
    /// The key of what PoB has to load for it: what maps ask for and what counts for you change the advice, not the character.
    fn loads(&self) -> String {
        Request { maps: None, play: Default::default(), ..self.clone() }.key()
    }
    pub fn is_empty(&self) -> bool {
        self.plan.trim().is_empty() && self.character.trim().is_empty() && self.character_json.is_none()
    }
    /// Which character with which target build: a plan, a check or a price is only good for the same two. Levels, gear and
    /// passives may differ.
    pub fn owner(&self) -> (String, String) {
        let who = match self.character_json.as_deref().and_then(|j| serde_json::from_str::<Value>(j).ok()) {
            Some(c) => {
                let ch = if c["character"].is_object() { &c["character"] } else { &c };
                format!("{}|{}", ch["name"].as_str().unwrap_or(""), ch["class"].as_str().unwrap_or("").trim_end_matches(|c: char| c.is_ascii_digit()))
            }
            None => self.character.trim().to_string(),
        };
        (who, self.plan.trim().to_string())
    }
}

/// The target build as Path of Building calculated it. It only changes with the plan, the kind of fight, PoB itself or this
/// app, so it is kept (also on disk) and an analysis doesn't import the plan again.
#[derive(Clone, Serialize, Deserialize)]
struct PlanEntry {
    key: String,
    /// character level this is for, when the plan has stages picked by level
    level: Option<f64>,
    spec: Option<i64>,
    set: Option<i64>,
    plan: Plan,
}
const PLAN_ENTRIES: usize = 8;
fn plan_cache_file() -> std::path::PathBuf {
    crate::paths::state_dir().join("plan-cache.json")
}
/// Everything that decides the numbers besides the request: PoB's version, our bridge, this app's rules.
fn engine_id() -> String {
    use sha1::Digest;
    let mut h = sha1::Sha1::new();
    h.update(crate::pob::BOOT_LUA);
    h.update(crate::pob::BRIDGE_LUA);
    h.update(crate::pob::ARMY_LUA);
    format!("{}|{}|{}|{}", crate::paths::pob_version().unwrap_or_default(), crate::paths::pob_commit().unwrap_or_default(), hex::encode(&h.finalize()[..8]), env!("CARGO_PKG_VERSION"))
}

pub const CHANGED: &str = "Your character changed meanwhile.";

/// The character PoB holds.
struct Held {
    /// `Request::loads`
    who: String,
    /// the analyses made of it: with another way to plan in maps (`Request::maps`) it's still the same character
    made: Vec<Arc<Analysis>>,
    /// the run of the engine it was loaded into (`PobEngine::run_id`)
    run: u64,
}

/// See `Assistant::finish`.
#[derive(Clone, Debug)]
pub struct Finish {
    pub item: Option<crate::craftplan::Finished>,
    pub worn: Option<crate::craftplan::Finished>,
}

pub struct Assistant {
    pub pob: Arc<PobEngine>,
    pub gd: RwLock<Option<Arc<GameData>>>,
    /// PoB holds ONE build at a time; an analysis loads the plan, then your character, then reads it. The app and the
    /// overlay can ask at once, so whole analyses / item checks run one after another.
    lock: Mutex<()>,
    held: Mutex<Option<Held>>,
    /// what plans measured, by `Request::loads`, the latest first: also for a character that is loaded once more
    measured: Mutex<Vec<(String, Arc<Mutex<crate::brain::Measured>>)>>,
    pub last: Mutex<Option<Arc<Analysis>>>,
    /// `Request::loads` of what the pages are about now. None: nobody said (command line)
    wanted: Mutex<Option<String>>,
    tree: Mutex<Option<Arc<TreeLayout>>>,
    misc: Mutex<Option<Arc<crate::extras::Misc>>>,
    /// calculated target builds, oldest first; None = not read from disk yet
    plans: Mutex<Option<Vec<PlanEntry>>>,
}

impl Assistant {
    pub fn new(pob: Arc<PobEngine>) -> Self {
        Assistant { pob, gd: RwLock::new(None), lock: Mutex::new(()), held: Mutex::new(None), measured: Mutex::new(vec![]), last: Mutex::new(None), wanted: Mutex::new(None), tree: Mutex::new(None), misc: Mutex::new(None), plans: Mutex::new(None) }
    }

    /// Forget everything PoB-derived (after a PoB update/restart).
    pub fn reset(&self) {
        *self.last.lock().unwrap() = None;
        *self.held.lock().unwrap() = None;
        self.measured.lock().unwrap().clear();
        *self.tree.lock().unwrap() = None;
        *self.misc.lock().unwrap() = None;
        *self.plans.lock().unwrap() = None; // entries of another PoB version no longer match their key
    }

    /// Does PoB still hold the character analysed under `key`? Not after another analysis, and not after the engine stopped:
    /// the next call starts a new one, and that one knows nobody.
    fn holds(&self, key: &str) -> bool {
        self.held.lock().unwrap().as_ref().map_or(false, |h| h.made.iter().any(|a| a.key.as_deref() == Some(key)) && self.pob.run_id() == Some(h.run))
    }
    /// Does PoB hold the character `p` is about, whatever it's planned for?
    fn holds_who(&self, p: &Request) -> bool {
        self.held.lock().unwrap().as_ref().map_or(false, |h| h.who == p.loads() && self.pob.run_id() == Some(h.run))
    }
    /// What plans measured of the character analysed under `key`. None: PoB holds another one by now.
    pub fn measured(&self, key: &str) -> Option<Arc<Mutex<crate::brain::Measured>>> {
        let who = self.holds(key).then(|| self.held.lock().unwrap().as_ref().map(|h| h.who.clone())).flatten()?;
        let mut all = self.measured.lock().unwrap();
        let i = all.iter().position(|m| m.0 == who);
        let mine = i.map_or_else(|| (who, Default::default()), |i| all.remove(i));
        all.insert(0, mine);
        all.truncate(2); // (with a boss to get ready for, and without)
        Some(all[0].1.clone())
    }
    /// Run `f` while no analysis or item check runs, and none can start (Path of Building is being replaced).
    pub fn alone<T>(&self, f: impl FnOnce() -> T) -> T {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        f()
    }

    /// Respec gold prices and charm / flask bases from PoB's game data (read once).
    pub fn misc(&self) -> Result<Arc<crate::extras::Misc>> {
        if let Some(m) = self.misc.lock().unwrap().clone() {
            return Ok(m);
        }
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let m: Arc<crate::extras::Misc> = Arc::new(self.pob.call("misc", json!({}))?);
        *self.misc.lock().unwrap() = Some(m.clone());
        Ok(m)
    }

    /// The pages are about this one from now on.
    pub fn want(&self, p: &Request) {
        *self.wanted.lock().unwrap() = Some(p.loads());
    }
    /// `analyze`, for work that takes a while and asks again: a character that has been replaced meanwhile isn't loaded once more.
    /// (It would push out the new one, whose plan then loads that again, and so on.)
    pub fn analyze_again(&self, p: &Request) -> Result<Arc<Analysis>> {
        if !self.holds_who(p) && self.wanted.lock().unwrap().as_ref().map_or(false, |w| *w != p.loads()) {
            bail!(CHANGED);
        }
        self.analyze(p)
    }

    /// Same request as the analysis PoB currently holds → reuse it.
    pub fn analyze(&self, p: &Request) -> Result<Arc<Analysis>> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let last = self.last.lock().unwrap().clone().filter(|_| self.holds_who(p));
        if let Some(last) = last {
            let key = Some(p.key());
            if last.key == key {
                return Ok(last);
            }
            let known = self.held.lock().unwrap().as_ref().and_then(|h| h.made.iter().find(|a| a.key == key).cloned());
            let a = match known {
                Some(a) => a,
                None => Arc::new(self.for_other_maps(&last, p, &|slots| self.pob.call("evaluateSlots", slots))?),
            };
            self.remember(&a);
            *self.last.lock().unwrap() = Some(a.clone());
            return Ok(a);
        }
        self.run_analysis(p)
    }

    /// The analysis of the character of `shown` for another `Request::maps`, while the last one stays the last one (which may be for
    /// another way than `shown`: item checks that were asked before a switch). Nothing is loaded: PoB answers for both from then on.
    /// An item check never waits for more than one slot. None: PoB holds something else by now.
    pub fn analyze_aside(&self, shown: &Analysis, p: &Request) -> Result<Option<Arc<Analysis>>> {
        let key = shown.key.clone().unwrap_or_default();
        if !self.holds(&key) || !self.holds_who(p) {
            return Ok(None);
        }
        let one_by_one = |args: Value| -> Result<SlotEvals> {
            let mut out = SlotEvals::default();
            for (slot, what) in args["slots"].as_object().into_iter().flatten() {
                let r: SlotEvals = serde_json::from_value(self.call_on(&key, "evaluateSlots", json!({ "slots": { slot: what } }))?)?;
                (out.base, _) = (r.base, out.slots.extend(r.slots));
                std::thread::sleep(std::time::Duration::from_millis(1)); // let a waiting item check in
            }
            Ok(out)
        };
        let a = match self.for_other_maps(shown, p, &one_by_one) {
            Err(e) if e.to_string() == "stale" => return Ok(None),
            a => Arc::new(a?),
        };
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.holds(&key) {
            return Ok(None);
        }
        self.remember(&a);
        Ok(Some(a))
    }
    /// `a`, made with `analyze_aside`, is the one everybody asks about from now on.
    pub fn take_over(&self, p: &Request, a: &Arc<Analysis>) -> Result<()> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.holds_who(p) {
            self.remember(a);
            *self.last.lock().unwrap() = Some(a.clone());
        } else {
            self.run_analysis(p)?;
        }
        Ok(())
    }
    /// PoB holds the character of this analysis, too. It takes the place of an earlier one for the same request.
    fn remember(&self, a: &Arc<Analysis>) {
        if let Some(h) = self.held.lock().unwrap().as_mut() {
            h.made.retain(|x| x.key != a.key);
            h.made.push(a.clone());
        }
    }
    /// `a` as a plan for it wants it shown (`brain::shown_with`): whoever asks for this character again gets it like that.
    pub fn show(&self, a: &Arc<Analysis>) {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.holds(a.key.as_deref().unwrap_or_default()) {
            self.remember(a);
            self.last.lock().unwrap().iter_mut().filter(|l| l.key == a.key).for_each(|l| *l = a.clone());
        }
    }
    /// `a` with the rares to look for chosen again for `p`. Everything else about a character is the same whatever maps ask for.
    fn for_other_maps(&self, a: &Analysis, p: &Request, measure: &dyn Fn(Value) -> Result<SlotEvals>) -> Result<Analysis> {
        let mut out = Analysis { maps: p.maps, key: Some(p.key()), ..a.clone() };
        if let (Some(you), Some(c)) = (&a.you, &a.combat) {
            let _aim = crate::boss::aim(p.boss.as_ref());
            let _maps = crate::maps::aim(p.maps);
            crate::maps::look(&you.state.stats);
            let (lines, stats): (Vec<String>, Vec<Stats>) = c.probes.iter().map(|x| (x.line.clone(), x.stats.clone())).unzip();
            self.find_rares(&mut out, you, level_of(&you.state, p), act_penalty(&p.act), &lines, &Probes { base: c.probe_base.clone(), lines: stats }, measure)?;
        }
        Ok(out)
    }
    /// Per-slot values: current vs empty vs realistic rare (rare built from real mod tiers, valued by PoB).
    fn find_rares(&self, out: &mut Analysis, you: &You, level: f64, penalty: f64, lines: &[String], pr: &Probes, measure: &dyn Fn(Value) -> Result<SlotEvals>) -> Result<()> {
        let gd = self.gd.read().unwrap().clone();
        let weights = probe_weights(lines, pr, gd.as_deref(), level);
        out.items = self.item_layer(&you.details, &you.state.stats, out.plan.as_ref().map(|p| &p.details), level, penalty, &weights);
        out.slots = Some(engine::choose_rares(measure, gd.as_deref(), out.items.as_mut(), level, &you.details)?);
        if let Some(gd) = &gd {
            out.stat_values = stat_values(gd, lines, level, out.items.as_ref());
        }
        Ok(())
    }

    /// Compare a dropped item against the character currently loaded by analyze(). Err "stale" if PoB holds another build.
    pub fn compare(&self, key: &str, raw: &str) -> Result<CompareResult> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.holds(key) {
            bail!("stale");
        }
        // Path of Building's own pick for any flask is the life flask's slot
        let mana = raw.lines().take(4).any(|l| l.starts_with("Item Class: Mana Flask") || l.contains("Mana Flask"));
        self.pob.call("compare", if mana { json!({ "raw": raw, "slot": "Flask 2" }) } else { json!({ "raw": raw }) })
    }

    /// Uniques wearable at `level` (PoB's unique database).
    pub fn uniques(&self, level: f64) -> Result<Vec<UniqueInfo>> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.pob.call("uniques", json!({ "level": level }))
    }

    /// Passive tree layout (from PoB's tree data), cached.
    pub fn tree_layout(&self) -> Result<Arc<TreeLayout>> {
        if let Some(t) = self.tree.lock().unwrap().clone() {
            return Ok(t);
        }
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut raw: TreeLayout = self.pob.call("treeLayout", json!({}))?;
        // the bridge sends one-letter kinds to keep the payload small
        for n in &mut raw.nodes {
            n.t = match n.t.as_str() {
                "N" => "notable",
                "K" => "keystone",
                "M" => "mastery",
                "C" => "classstart",
                "A" => "ascendstart",
                "S" => "jewel",
                other => if other.is_empty() || other == "n" { "normal" } else { continue },
            }
            .to_string();
        }
        let t: Arc<TreeLayout> = Arc::new(raw);
        *self.tree.lock().unwrap() = Some(t.clone());
        Ok(t)
    }

    /// See `fits` (text only: nothing is asked of Path of Building).
    pub fn fits(&self, a: &Analysis, raw: &str, slot: &str) -> Option<crate::fits::Fit> {
        let gd = self.gd.read().unwrap().clone()?;
        crate::fits::of(a, raw, slot, &gd)
    }
    /// Craft / vendor advice for a dropped item (needs game data).
    pub fn drop_craft(&self, raw: &str, level: f64, slot: &str, worth_it: bool) -> Vec<String> {
        let Some(gd) = self.gd.read().unwrap().clone() else { return vec![] };
        let Some(item) = engine::parse_item(raw, &gd) else { return vec![] };
        let best = self.last.lock().unwrap().as_ref().and_then(|a| a.items.as_ref()?.slots.get(slot)?.best_base.as_ref().map(|b| b.n.clone())).and_then(|n| gd.find_base(&n));
        let mut v = crate::craft::advice(&gd, &item, level, best, true);
        if !worth_it && v.is_empty() {
            v.push(crate::craft::not_for_you(&item));
        }
        v
    }

    /// A new item with runes in its sockets and what else is sure and cheap, and the same for what you wear in its slot: only then
    /// are they compared fairly. None: neither has anything to gain, or it isn't that kind of item.
    pub fn finish(&self, a: &Analysis, raw: &str, slot: &str) -> Result<Option<Finish>> {
        let (item, worn) = (self.finish_new(a, raw, slot)?, self.finish_worn(a, slot)?);
        Ok((item.is_some() || worn.is_some()).then_some(Finish { item, worn }))
    }
    /// Only the new item's half of `finish`.
    pub fn finish_new(&self, a: &Analysis, raw: &str, slot: &str) -> Result<Option<crate::craftplan::Finished>> {
        let own = self.call_on(a.key.as_deref().unwrap_or_default(), "itemText", json!({ "raw": raw }))?;
        let Some(text) = own["raw"].as_str() else { return Ok(None) };
        // Path of Building leaves out a rune's stat when it can't tell which rune it is: then nobody knows what would be replaced
        if !self.keeps_runes(raw, text) {
            return Ok(None);
        }
        self.finish_text(a, text, slot)
    }
    /// Is every stat from a rune in `raw` in `text` too?
    fn keeps_runes(&self, raw: &str, text: &str) -> bool {
        let Some(gd) = self.gd.read().unwrap().clone() else { return true };
        let mods = |t: &str| engine::parse_item(t, &gd).map(|i| i.mods).unwrap_or_default();
        // (Path of Building calls them enchantments as well)
        let after = mods(text);
        mods(raw).iter().filter(|m| m.kind == "rune" && !m.text.starts_with("Bonded")).all(|m| after.iter().any(|x| x.key == m.key))
    }
    /// Only what you wear.
    pub fn finish_worn(&self, a: &Analysis, slot: &str) -> Result<Option<crate::craftplan::Finished>> {
        a.you().details.items.get(slot).map_or(Ok(None), |i| self.finish_text(a, &i.raw, slot))
    }
    fn finish_text(&self, a: &Analysis, text: &str, slot: &str) -> Result<Option<crate::craftplan::Finished>> {
        let Some(gd) = self.gd.read().unwrap().clone() else { return Ok(None) };
        let key = a.key.clone().unwrap_or_default();
        let now = &a.you().state.stats;
        let market = crate::craftplan::Market::default();
        let _aim = crate::maps::aim(a.maps);
        crate::maps::look(now);
        let q = crate::craftplan::Ask { gd: &gd, essences: &[], worn: Some(text), base: &gd.bases[0], level: a.level(), ssf: true, market: &market, now, with_target: now, cant_buy: true };
        crate::craftplan::finish(&q, &mut |t: &[String]| {
            let cases: Vec<Value> = t.iter().map(|t| json!({ "items": { slot: t } })).collect();
            let r = self.call_on(&key, "evalPlan", json!({ "cases": cases }))?;
            Ok(r["results"].as_array().into_iter().flatten().map(|v| serde_json::from_value(v.clone()).ok()).collect())
        })
    }

    /// Run a PoB bridge call on the character analysed under `key` (Err "stale" if PoB holds something else).
    pub fn call_on(&self, key: &str, f: &str, args: Value) -> Result<Value> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.holds(key) {
            bail!("stale");
        }
        self.pob.call_value(f, args)
    }

    pub fn classes(&self) -> Result<Vec<ClassInfo>> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.pob.call("classes", json!({}))
    }

    /// Item data exported from the installed PoB (used when data/gamedata.json is missing or being rebuilt).
    pub fn export_game_data(&self) -> Result<Value> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.pob.call_value("gameData", json!({}))
    }

    fn item_layer(&self, you: &Details, stats: &Stats, plan: Option<&Details>, level: f64, penalty: f64, weights: &HashMap<String, f64>) -> Option<ItemLayer> {
        let gd = self.gd.read().unwrap().clone()?;
        let parse = |items: &BTreeMap<String, DetailItem>| -> BTreeMap<String, engine::Item> {
            items.iter().filter_map(|(s, it)| engine::parse_item(&it.raw, &gd).map(|x| (s.clone(), x))).collect()
        };
        let gear = parse(&you.items);
        let targets = plan.map(|p| parse(&p.items)).unwrap_or_default();
        let main = you.groups.iter().find(|g| g.main).or(you.groups.first());
        let gem_names: Vec<String> = you.groups.iter().flat_map(|g| g.gems.iter().filter(|x| !x.support).map(|x| x.name.clone())).collect();
        Some(engine::analyze(
            &gd,
            &gear,
            &targets,
            &engine::Options {
                level,
                res_penalty: -penalty,
                main_skill: main.and_then(|m| m.active()).map(|g| g.name.clone()).unwrap_or_default(),
                gem_names,
                ai_weights: Some(weights),
                attributes: [stats.g("Str"), stats.g("Dex"), stats.g("Int")],
            },
        ))
    }

    /// The target build in the same kind of fight as the character, from the cache or imported into PoB.
    fn target_plan(&self, src: &Source, p: &Request, mode: &str) -> Result<PlanEntry> {
        let key = {
            use sha1::Digest;
            let mut h = sha1::Sha1::new();
            h.update(p.plan.trim());
            format!("{}|{}|{mode}", hex::encode(h.finalize()), engine_id())
        };
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        let plans = plans.get_or_insert_with(|| std::fs::read(plan_cache_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
        if let Some(i) = plans.iter().position(|e| e.key == key && e.level.map_or(true, |l| l == p.level)) {
            return Ok(plans[i].clone());
        }
        let pob = &*self.pob;
        let l = load_source(pob, src, p.level)?;
        let spec = pick_stage(&l.st.specs, p.level, l.st.active_spec);
        let set = pick_stage(&l.st.item_sets, p.level, l.st.active_item_set);
        let lvl = if matches!(src, Source::Build(_)) { 90.0 } else if l.st.level > 0.0 { l.st.level } else { 90.0 };
        let st: PobState = pob.call("configure", json!({ "spec": spec, "itemSet": set, "level": lvl }))?;
        // the plan in the same kind of fight as you (its own skills decide what it applies), endgame resistance penalty
        let cp: CombatProfile = pob.call("combat", json!({}))?;
        let mut values = preset_for(&cp, mode, &BTreeMap::new()).values;
        values.insert("resistancePenalty".into(), json!(-60));
        let state: PobState = pob.call("setConfig", json!({ "values": values }))?;
        let details: Details = pob.call("details", json!({}))?;
        let staged = l.st.specs.len() > 1 || l.st.item_sets.len() > 1;
        let entry = PlanEntry {
            key,
            level: staged.then_some(p.level),
            spec,
            set,
            plan: Plan { name: l.name.unwrap_or_else(|| format!("{} plan", st.who())), state, details, notes: l.notes, extra: l.extra },
        };
        plans.push(entry.clone());
        if plans.len() > PLAN_ENTRIES {
            plans.remove(0);
        }
        // write aside, then swap in: a half-written file must never be read
        let (file, tmp) = (plan_cache_file(), plan_cache_file().with_extension("tmp"));
        let _ = std::fs::create_dir_all(crate::paths::state_dir());
        if let Ok(b) = serde_json::to_vec(&*plans) {
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(&tmp, &file);
            }
        }
        Ok(entry)
    }

    fn run_analysis(&self, p: &Request) -> Result<Arc<Analysis>> {
        let pob = &*self.pob;
        // from here on PoB holds something else, also when this fails halfway
        *self.held.lock().unwrap() = None;
        let scored = crate::combat::play_no();
        pob.start()?;
        let run = pob.run_id();
        let plan_src = detect_source(&p.plan);
        let char_src = p.character_json.clone().map(Source::Account).or_else(|| detect_source(&p.character));
        let penalty = act_penalty(&p.act);
        let _aim = crate::boss::aim(p.boss.as_ref());
        let _maps = crate::maps::aim(p.maps);
        let mode = if p.boss.is_some() { "boss".to_string() } else if p.combat.mode.is_empty() { "clear".to_string() } else { p.combat.mode.clone() };
        let overrides = &p.combat.overrides;
        let mut out = Analysis { maps: p.maps, ..Default::default() };

        // ── plan (target build) ──
        let mut plan_details: Option<Details> = None;
        let mut plan_stage = (None, None);
        if let Some(ps) = &plan_src {
            let e = self.target_plan(ps, p, &mode)?;
            plan_stage = (e.spec, e.set);
            plan_details = Some(e.plan.details.clone());
            out.plan = Some(e.plan);
        }

        // ── you ──
        let mut you_st: PobState;
        if let Some(cs) = &char_src {
            you_st = load_source(pob, cs, p.level)?.st;
            if !p.gear.is_empty() {
                you_st = pob.call("equip", json!({ "items": p.gear }))?;
            }
            out.mode = "character".into();
        } else if let Some(ps) = &plan_src {
            // No character: assume you follow the plan's skills/tree stage, with your pasted gear.
            load_source(pob, ps, p.level)?;
            pob.call_value("configure", json!({ "spec": plan_stage.0, "itemSet": plan_stage.1, "level": p.level.max(1.0) }))?;
            you_st = pob.call("equip", json!({ "items": p.gear, "clear": true }))?;
            out.mode = "plan+gear".into();
        } else {
            out.mode = "none".into();
            return Ok(Arc::new(out));
        }

        // ── combat: what your build does to enemies → realistic fight conditions for every calculation ──
        // (nothing has been scored yet. Without a build, or with one for another class, both count as usual)
        crate::combat::follow(crate::lean::of_plan(out.plan.as_ref(), &you_st.class_name));
        let c0: CombatProfile = pob.call("combat", json!({}))?;
        let preset = preset_for(&c0, &mode, overrides);
        let mut values = preset.values.clone();
        values.insert("resistancePenalty".into(), json!(penalty));
        you_st = pob.call("setConfig", json!({ "values": values }))?;
        crate::maps::look(&you_st.stats);
        let c1: CombatProfile = pob.call("combat", json!({}))?;
        let mut sets = vec![
            json!({ "name": "__clear", "values": preset_for(&c0, "clear", overrides).values }),
            json!({ "name": "__boss", "values": preset_for(&c0, "boss", overrides).values }),
        ];
        for s in &preset.situations {
            sets.push(json!({ "name": s.var, "values": { s.var.clone(): !s.on } }));
        }
        let sc: Scenarios = pob.call("scenarios", json!({ "sets": sets }))?;
        let lines = probe_lines(&c1, &you_st.stats);
        let pr: Probes = pob.call("probeStats", json!({ "lines": lines }))?;
        let level = level_of(&you_st, p);
        let mut situations = preset.situations.clone();
        for s in situations.iter_mut() {
            s.flipped = sc.sets.iter().find(|x| x.name == s.var).map(|x| x.stats.clone());
        }
        out.combat = Some(Combat {
            mode: mode.clone(),
            capabilities: preset.capabilities.clone(),
            base: sc.base.clone(),
            clear: sc.sets.first().map(|x| x.stats.clone()).unwrap_or_default(),
            boss: sc.sets.get(1).map(|x| x.stats.clone()).unwrap_or_default(),
            situations,
            probes: lines.iter().zip(pr.lines.iter()).map(|(l, s)| Probe { line: l.clone(), stats: s.clone() }).collect(),
            probe_base: pr.base.clone(),
            profile: c1,
        });
        let you_details: Details = pob.call("details", json!({}))?;
        // best notables within reach (only without a target build — with one, suggestions come from the build's notables)
        out.nearby = if plan_details.is_none() { Some(pob.call("nearbyNotables", json!({ "maxDist": 7, "limit": 45 }))?) } else { None };

        let you = You { state: you_st, details: you_details };
        self.find_rares(&mut out, &you, level, penalty, &lines, &pr, &|slots| pob.call("evaluateSlots", slots))?;
        // what each unique mod you wear is worth (shown as "you'd lose" when replacing it); optional
        out.unique_mods = pob.call("uniqueMods", json!({})).ok();

        // ── gem levels: what leveling gems would give ──
        if let Some(main) = you.details.groups.iter().find(|g| g.main).or(you.details.groups.first()) {
            if main.gems.iter().any(|g| g.can_level()) {
                let cap = main.gems.iter().filter(|g| !g.support).map(|g| g.max_level.unwrap_or(g.level)).fold(1.0, f64::max);
                let leveled: Vec<Gem> = main.gems.iter().map(|g| Gem { level: if g.support { g.level } else { g.max_level.unwrap_or(g.level) }, ..g.clone() }).collect();
                // both in place of the group you have, so its reservations count once
                let r: Option<EvalGroups> = pob.call("evalGroups", json!({ "texts": [group_text(&main.gems, None), group_text(&leveled, Some(cap))] })).ok();
                if let Some([Some(before), Some(after)]) = r.as_ref().map(|r| r.results.as_slice()) {
                    out.gem_level_impact = Some(BeforeAfter { before: before.clone(), after: after.clone(), error: None });
                }
            }
        }

        // ── divergence from plan ──
        if let Some(pd) = &plan_details {
            out.divergence = Some(self.divergence(p, pd, &you.details, &you.state, out.plan.as_ref().unwrap())?);
        }
        out.you = Some(you);
        // (some calls above may fail without harm; one that took the engine down leaves the rest measured on nobody)
        let run = run.filter(|r| pob.run_id() == Some(*r)).ok_or_else(|| anyhow!("Path of Building stopped while calculating. Try again."))?;
        let key = p.key();
        out.key = Some(key);
        out.at = chrono::Utc::now().timestamp_millis();
        let out = Arc::new(out);
        *self.held.lock().unwrap() = Some(Held { who: p.loads(), made: vec![out.clone()], run });
        // (what counts was changed on the way: one half is scored like this, the other like that, so nobody gets it again)
        *self.last.lock().unwrap() = Some(out.clone()).filter(|_| crate::combat::play_no() == scored);
        Ok(out)
    }

    fn divergence(&self, p: &Request, plan: &Details, you: &Details, you_st: &PobState, plan_out: &Plan) -> Result<Divergence> {
        let pob = &*self.pob;
        let plan_ids: HashSet<i64> = plan.node_ids.iter().copied().collect();
        let you_ids: HashSet<i64> = you.node_ids.iter().copied().collect();
        let missing: Vec<&PassiveNode> = plan.nodes.iter().filter(|n| !you_ids.contains(&n.id)).collect();
        let off_plan: Vec<&PassiveNode> = you.nodes.iter().filter(|n| !plan_ids.contains(&n.id)).collect();
        let impact: NodeImpact = pob.call("nodeImpact", json!({ "add": missing.iter().map(|n| n.id).collect::<Vec<_>>(), "remove": off_plan.iter().map(|n| n.id).collect::<Vec<_>>() }))?;
        let off_plan_small = you.node_ids.iter().filter(|id| !plan_ids.contains(id)).count().saturating_sub(off_plan.len());
        // every off-build passive: refundable branch (with measured loss) or connector to build passives
        let refunds: Option<Refunds> = pob.call("refundCandidates", json!({ "planIds": plan.node_ids })).ok();

        // skills: match groups by active gem; item-granted skills and empty groups are not gem choices
        let actives = |d: &Details| -> Vec<(Group, Gem)> { d.groups.iter().filter(|g| !g.from_item).filter_map(|g| g.active().map(|a| (g.clone(), a.clone()))).collect() };
        let yours = actives(you);
        let plans = actives(plan);
        // Support sockets per skill: from your account data; otherwise what you use now (min. 2).
        let sockets = sockets_from_account(p.character_json.as_deref());
        let lvl_now = if you_st.level > 0.0 { you_st.level } else { 1.0 };
        let slots_for = |name: &str, used: usize| sockets.get(name).copied().unwrap_or(used.max(2));
        let supports = |g: &Group| -> Vec<Gem> { g.gems.iter().filter(|x| x.support && !x.name.is_empty()).cloned().collect() };

        let skill_diff: Vec<SkillDiff> = plans
            .iter()
            .map(|(g, active)| {
                let mine = yours.iter().find(|(_, a)| a.name == active.name);
                let plan_sup = supports(g);
                let usable: Vec<String> = plan_sup.iter().filter(|x| x.req_level.unwrap_or(0.0) <= lvl_now).map(|x| x.name.clone()).collect();
                let later: Vec<LaterSupport> = plan_sup.iter().filter(|x| x.req_level.unwrap_or(0.0) > lvl_now).map(|x| LaterSupport { name: x.name.clone(), level: x.req_level.unwrap_or(0.0) }).collect();
                let my_sup: Vec<String> = mine.map(|(mg, _)| supports(mg).into_iter().map(|x| x.name).collect()).unwrap_or_default();
                let (mut tier_ups, mut miss) = (vec![], vec![]);
                for s in &usable {
                    if my_sup.contains(s) {
                        continue;
                    }
                    match my_sup.iter().find(|m| family(m) == family(s)) {
                        Some(have) if tier_of(have) < tier_of(s) => tier_ups.push(TierUp { from: have.clone(), to: s.clone() }),
                        Some(_) => {}
                        None => miss.push(s.clone()),
                    }
                }
                let extra: Vec<String> = my_sup.iter().filter(|m| !plan_sup.iter().any(|s| &s.name == *m || family(&s.name) == family(m))).cloned().collect();
                SkillDiff {
                    skill: active.name.clone(),
                    in_plan_main: g.main,
                    have: mine.is_some(),
                    your_main: mine.map_or(false, |(mg, _)| mg.main),
                    missing_supports: miss,
                    tier_upgrades: tier_ups,
                    extra_supports: extra,
                    later_supports: later,
                    slots: mine.map(|_| slots_for(&active.name, my_sup.len())),
                    used: my_sup.len(),
                    plan_support_count: plan_sup.len(),
                    sockets_known: sockets.contains_key(&active.name),
                    your_level: mine.map(|(_, a)| a.level),
                    max_level: mine.and_then(|(_, a)| a.max_level),
                    plan_level: active.level,
                }
            })
            .collect();
        let off_plan_skills: Vec<String> = yours.iter().filter(|(_, a)| !plans.iter().any(|(_, pa)| pa.name == a.name)).map(|(_, a)| a.name.clone()).collect();

        // Main skill: the best supports that fit YOUR sockets, from what you have + the build's supports usable at your
        // level. PoB measures each candidate against your current setup; the top ones (as many as you have sockets) win.
        let mut support_plan = None;
        let plan_main = plans.iter().find(|(g, _)| g.main).or(plans.first());
        if let Some((pg, pa)) = plan_main {
            if let Some((mg, ma)) = yours.iter().find(|(_, a)| a.name == pa.name) {
                let d = skill_diff.iter().find(|x| x.skill == pa.name).unwrap();
                let current = supports(mg);
                let usable_plan: Vec<Gem> = supports(pg).into_iter().filter(|x| x.req_level.unwrap_or(0.0) <= lvl_now).collect();
                let mut by_family: Vec<(String, Gem)> = vec![];
                for x in current.iter().chain(usable_plan.iter()) {
                    let f = family(&x.name).to_string();
                    match by_family.iter_mut().find(|(k, _)| *k == f) {
                        Some(cur) => {
                            if tier_of(&x.name) > tier_of(&cur.1.name) {
                                cur.1 = x.clone()
                            }
                        }
                        None => by_family.push((f, x.clone())),
                    }
                }
                let candidates: Vec<Gem> = by_family.into_iter().map(|x| x.1).collect();
                let txt = |sups: &[Gem]| {
                    let mut v = vec![ma.clone()];
                    v.extend(sups.iter().cloned());
                    group_text(&v, None)
                };
                let mut texts = vec![txt(&current)];
                for c in &candidates {
                    if current.iter().any(|x| x.name == c.name) {
                        texts.push(txt(&current.iter().filter(|x| x.name != c.name).cloned().collect::<Vec<_>>()));
                    } else {
                        let mut v: Vec<Gem> = current.iter().filter(|x| family(&x.name) != family(&c.name)).cloned().collect();
                        v.push(c.clone());
                        texts.push(txt(&v));
                    }
                }
                let ev: EvalGroups = pob.call("evalGroups", json!({ "texts": texts }))?;
                if let Some(Some(base)) = ev.results.first() {
                    let mut marg: Vec<(Gem, f64)> = candidates
                        .iter()
                        .enumerate()
                        .map(|(i, c)| {
                            let in_cur = current.iter().any(|x| x.name == c.name);
                            let v = match ev.results.get(i + 1) {
                                Some(Some(r)) => {
                                    if in_cur {
                                        value_of(base, r)
                                    } else {
                                        value_of(r, base)
                                    }
                                }
                                _ => 0.0,
                            };
                            (c.clone(), v)
                        })
                        .collect();
                    marg.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
                    let slots = d.slots.unwrap_or(2);
                    let mut chosen: Vec<Gem> = marg.iter().filter(|m| m.1 > 0.001).take(slots).map(|m| m.0.clone()).collect();
                    let after = if chosen.is_empty() {
                        base.clone()
                    } else {
                        let r: EvalGroups = pob.call("evalGroups", json!({ "texts": [txt(&chosen)] }))?;
                        r.results.into_iter().next().flatten().unwrap_or_else(|| base.clone())
                    };
                    let mut fin = after.clone();
                    if chosen.is_empty() || value_of(&after, base) <= 0.002 {
                        chosen = current.clone(); // keep what you have if it's as good
                        fin = base.clone();
                    }
                    let names = |xs: &[Gem]| xs.iter().map(|x| x.name.clone()).collect::<Vec<_>>();
                    support_plan = Some(SupportPlan {
                        skill: pa.name.clone(),
                        slots,
                        sockets_known: d.sockets_known,
                        used: current.len(),
                        current: names(&current),
                        recommended: names(&chosen),
                        add: chosen.iter().filter(|x| !current.iter().any(|y| y.name == x.name)).map(|x| x.name.clone()).collect(),
                        remove: current.iter().filter(|x| !chosen.iter().any(|y| y.name == x.name)).map(|x| x.name.clone()).collect(),
                        values: marg.iter().map(|m| (m.0.name.clone(), m.1)).collect(),
                        later: d.later_supports.clone(),
                        plan_support_count: d.plan_support_count,
                        before: base.clone(),
                        after: fin,
                    });
                }
            }
        }

        // plan items on you
        let mut plan_items = BTreeMap::new();
        for (slot, it) in &plan.items {
            let c: CompareResult = match pob.call("compare", json!({ "raw": it.raw, "slot": slot })) {
                Ok(c) => c,
                Err(_) => continue,
            };
            if let Some(r) = c.results.first() {
                plan_items.insert(slot.clone(), PlanItem { item: c.item.clone(), base: c.base.clone(), stats: r.stats.clone() });
            }
        }
        let key = |id: i64| id.to_string();
        Ok(Divergence {
            missing_nodes: missing
                .iter()
                .map(|n| MissingNode {
                    node: (*n).clone(),
                    stats1: impact.add.get(&key(n.id)).cloned(),
                    path_len: impact.path.get(&key(n.id)).copied(),
                    path_stats: impact.path_stats.get(&key(n.id)).cloned(),
                    path_ids: impact.path_ids.get(&key(n.id)).map(|v| v.as_array().map(|a| a.iter().filter_map(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64))).collect()).unwrap_or_default()),
                })
                .collect(),
            off_plan_nodes: off_plan.iter().map(|n| OffPlanNode { node: (*n).clone(), without: impact.remove.get(&key(n.id)).cloned() }).collect(),
            off_plan_small,
            base: impact.base,
            shared_nodes: you.node_ids.iter().filter(|id| plan_ids.contains(id)).count(),
            skills: skill_diff,
            off_plan_skills,
            support_plan,
            plan_items,
            refunds,
            ascendancy_match: plan_out.state.ascendancy == you_st.ascendancy,
            class_match: plan_out.state.class_name == you_st.class_name,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_plan_belongs_to_one_character_and_build() {
        let req = |name: &str, class: &str, level: i64, plan: &str| Request {
            plan: plan.into(),
            character_json: Some(json!({ "character": { "name": name, "class": class, "level": level } }).to_string()),
            level: level as f64,
            ..Default::default()
        };
        let me = req("Ann", "Mercenary", 36, "build");
        // a level-up or an ascendancy: still the same character
        assert_eq!(me.owner(), req("Ann", "Mercenary2", 37, "build").owner());
        assert_ne!(me.owner().0, req("Bob", "Mercenary", 36, "build").owner().0);
        assert_eq!(me.owner().0, req("Ann", "Mercenary", 36, "other").owner().0);
        assert_ne!(me.owner(), req("Ann", "Mercenary", 36, "other").owner());
        assert_ne!(me.owner(), Request { plan: "build".into(), ..Default::default() }.owner());
        // another way to play is another answer, for the same character
        use crate::combat::{Balance, Play};
        let safer = Request { play: Play { balance: Balance::Safer, ..Default::default() }, ..me.clone() };
        let hard = Request { play: Play { hardcore: true, ..Default::default() }, ..me.clone() };
        assert!(safer.key() != me.key() && hard.key() != me.key() && safer.key() != hard.key() && safer.owner() == me.owner() && safer.loads() == me.loads());
        assert!(!serde_json::to_string(&me).unwrap().contains("\"play\""));
    }
}
