//! What the browser extension (`browser-extension/`) asks: what would this listing on the trade site do for me? It listens only on this
//! PC and only once it's switched on, and it answers only our own extension: websites and other extensions are turned away.
//! The extension passes on what the site has already loaded, so nothing here talks to the trade site.
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::assess::{drop_verdict, phrases, DropVerdict, VerdictKind};
use crate::assistant::Request;
use crate::model::Analysis;
use crate::service::{Event, Services};

/// The same as in browser-extension/background.js.
const PORTS: [u16; 3] = [49187, 49188, 49189];
/// Follows from the "key" in its manifest, so it's the same in every browser.
const EXTENSION: &str = "chrome-extension://kdggkojcgmdlnpejbkgbmkmalcdnlaie";
const FILES: [(&str, &[u8]); 5] = [
    ("manifest.json", include_bytes!("../../browser-extension/manifest.json")),
    ("background.js", include_bytes!("../../browser-extension/background.js")),
    ("page.js", include_bytes!("../../browser-extension/page.js")),
    ("tap.js", include_bytes!("../../browser-extension/tap.js")),
    ("icon.png", include_bytes!("../../browser-extension/icon.png")),
];

/// The folder to load into the browser.
pub fn folder() -> std::path::PathBuf {
    crate::paths::root().join("browser-extension")
}
/// Put the extension there, or bring it up to date.
pub fn write_files() -> Result<()> {
    let dir = folder();
    std::fs::create_dir_all(&dir).with_context(|| format!("Can't create {}", dir.display()))?;
    for (name, data) in FILES {
        let f = dir.join(name);
        if std::fs::read(&f).map_or(true, |old| old != data) {
            std::fs::write(&f, data).with_context(|| format!("Can't write {}", f.display()))?;
        }
    }
    Ok(())
}
fn version() -> String {
    serde_json::from_slice::<Value>(FILES[0].1).ok().and_then(|m| m["version"].as_str().map(String::from)).unwrap_or_default()
}

/// Who the answers are for. The store knows (`Event::TradePage`).
pub enum Now {
    /// a short name for the extension, and what to tell you
    Not(&'static str, &'static str),
    Ready(Box<Ready>),
}
pub struct Ready {
    pub req: Request,
    /// "Witchhunter, level 49"
    pub who: String,
    pub misc: Option<Arc<crate::extras::Misc>>,
    pub league: String,
    pub budget: f64,
}

#[derive(Default)]
pub struct TradePage {
    server: Mutex<Option<Arc<tiny_http::Server>>>,
    /// when the extension last asked something
    seen: AtomicI64,
    /// what your own items would gain with their sockets filled, for the character `.0`
    worn: Mutex<(String, HashMap<String, f64>)>,
}
impl TradePage {
    pub fn seen(&self) -> Option<i64> {
        Some(self.seen.load(Ordering::Relaxed)).filter(|t| *t > 0)
    }
    pub fn stop(&self) {
        if let Some(s) = self.server.lock().unwrap_or_else(|e| e.into_inner()).take() {
            s.unblock();
        }
    }
    pub fn start(&self, svc: &Arc<Services>) -> Result<()> {
        let mut on = self.server.lock().unwrap_or_else(|e| e.into_inner());
        if on.is_some() {
            return Ok(());
        }
        let server = PORTS.iter().find_map(|p| tiny_http::Server::http(("127.0.0.1", *p)).ok()).context("Other programs use the connection the extension needs. Restart the PC and try again.")?;
        let server = Arc::new(server);
        *on = Some(server.clone());
        let svc = svc.clone();
        std::thread::spawn(move || {
            // (ends with `unblock`)
            for mut r in server.incoming_requests() {
                if !ours(&r) {
                    let _ = r.respond(tiny_http::Response::empty(403));
                    continue;
                }
                svc.page.seen.store(crate::account::now_ms(), Ordering::Relaxed);
                let svc = svc.clone();
                std::thread::spawn(move || {
                    let mut body = String::new();
                    let _ = r.as_reader().take(300_000).read_to_string(&mut body);
                    let answer = reply(&svc, r.url(), &serde_json::from_str(&body).unwrap_or_default());
                    let json = "Content-Type: application/json".parse::<tiny_http::Header>().unwrap();
                    let _ = r.respond(tiny_http::Response::from_string(answer.to_string()).with_header(json));
                });
            }
        });
        Ok(())
    }
}

fn ours(r: &tiny_http::Request) -> bool {
    let header = |n: &'static str| r.headers().iter().find(|h| h.field.equiv(n)).map(|h| h.value.as_str());
    *r.method() == tiny_http::Method::Post && allowed(header("Host"), header("Origin"), header("X-PoE2-Assistant"))
}
/// The browser says who is asking, and a website can't pretend: neither about itself nor about the address it asks.
fn allowed(host: Option<&str>, origin: Option<&str>, mark: Option<&str>) -> bool {
    host.and_then(|h| h.strip_prefix("127.0.0.1:")).map_or(false, |p| p.parse().map_or(false, |p| PORTS.contains(&p))) && origin == Some(EXTENSION) && mark.is_some()
}

fn reply(svc: &Arc<Services>, path: &str, body: &Value) -> Value {
    let (tx, rx) = flume::bounded(1);
    svc.emit(Event::TradePage(tx));
    let mut out = json!({ "app": crate::selfupdate::VERSION, "extension": version(), "state": "busy" });
    let now = match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Now::Ready(n)) => n,
        Ok(Now::Not(state, text)) => {
            out["state"] = json!(state);
            out["text"] = json!(text);
            return out;
        }
        Err(_) => return out,
    };
    out["made"] = json!(now.req.key());
    out["who"] = json!(now.who);
    if path == "/item" {
        // one at a time: they all need the same engine
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        match judge(svc, &now, body) {
            Ok(a) => out["answer"] = a,
            Err(e) if e.to_string() == "stale" => return out,
            Err(e) => {
                crate::logfile::log(format!("trade page: {e:#}"));
                out["answer"] = says("", "That didn't work", vec!["The app couldn't try this one on.".into()]);
            }
        }
    }
    out["state"] = json!("ready");
    out
}

fn says(tone: &str, head: &str, notes: Vec<String>) -> Value {
    json!({ "tone": tone, "head": head, "good": [], "bad": [], "notes": notes, "worth": null })
}

/// The answer to one listing. An empty `head`: nothing to say about it (currency, gems).
fn judge(svc: &Services, now: &Ready, listing: &Value) -> Result<Value> {
    let item = &listing["item"];
    let asst = &svc.assistant;
    let Some(raw) = crate::extras::api_item_text(item) else { return Ok(says("", "", vec![])) };
    let known = asst.gd.read().unwrap().as_ref().map_or(true, |gd| item["baseType"].as_str().map_or(false, |b| gd.find_base(b).is_some() || !b.is_ascii()));
    if item["identified"] == false {
        return Ok(says("", "Not identified", vec!["Nobody knows yet what's on it.".into()]));
    }
    for _ in 0..2 {
        let a = asst.analyze(&now.req)?;
        let key = a.key.clone().unwrap_or_default();
        let c = match asst.compare(&key, &raw) {
            Ok(c) => c,
            Err(e) if e.to_string() == "stale" => {
                *asst.last.lock().unwrap() = None;
                continue;
            }
            Err(e) => return Err(e),
        };
        let Some(v) = drop_verdict(&c, &a) else {
            return Ok(if known && (c.error.is_some() || !raw.is_ascii()) { says("", "Can't read this one", vec!["The app only knows items in English.".into()]) } else { says("", "", vec![]) });
        };
        if let Some(f) = crate::flask::check(&c.item, &raw, &a, now.misc.as_deref()) {
            return Ok(flask(&f, v.req_level > a.level()));
        }
        let price = crate::shop::price_ex(listing, crate::prices::known(&now.league).as_deref()).map(|p| p.0);
        // as in the app's own list of what to buy: with runes in its sockets, against yours with runes in them
        let (v, done, extra) = match crate::shop::finished(asst, &a, &c, &raw, &v, &now.league) {
            Some((v, _, extra, f)) => (v, Some(crate::assess::list(&f.with)), extra),
            None => (v, None, 0.0),
        };
        let yours = if v.kind.is_upgrade() { yours(svc, &a, &c, &v.slot) } else { 0.0 };
        let fits = asst.fits(&a, &raw, &v.slot);
        return Ok(gear(&v, done, yours, fits, price.map(|p| p + extra), now.budget));
    }
    anyhow::bail!("stale")
}

/// What you wear in that slot gains with its sockets filled.
fn yours(svc: &Services, a: &Analysis, c: &crate::model::CompareResult, slot: &str) -> f64 {
    let key = a.key.clone().unwrap_or_default();
    {
        let mut w = svc.page.worn.lock().unwrap_or_else(|e| e.into_inner());
        if w.0 != key {
            *w = (key, HashMap::new());
        } else if let Some(v) = w.1.get(slot) {
            return *v;
        }
    }
    let f = svc.assistant.finish_worn(a, slot).ok().flatten();
    let v = f.and_then(|f| crate::assess::verdict_with(c, a, slot, &f.stats)).map_or(0.0, |w| w.delta.value.max(0.0));
    svc.page.worn.lock().unwrap_or_else(|e| e.into_inner()).1.insert(slot.to_string(), v);
    v
}

fn gear(v: &DropVerdict, done: Option<String>, yours: f64, fits: Option<crate::fits::Fit>, cost: Option<f64>, budget: f64) -> Value {
    let (good, bad) = phrases(&v.delta, true);
    // (the ones about attributes are in the reasons, with who needs them)
    let bad: Vec<String> = bad.into_iter().filter(|b| b.starts_with('-')).collect();
    let level = v.reasons.iter().any(|r| r.starts_with("Needs level"));
    // one that's only better because yours has an empty socket isn't
    let runes = v.kind.is_upgrade() && yours > 0.0 && v.delta.value <= yours + 0.02;
    let (tone, head) = match v.kind {
        _ if runes => ("", "About the same"),
        VerdictKind::BigUpgrade => ("up", "Big upgrade"),
        VerdictKind::Upgrade => ("up", "Upgrade"),
        VerdictKind::Sidegrade => ("", "About the same"),
        VerdictKind::Downgrade => ("", "Worse than yours"),
        VerdictKind::KeepForLater if level => ("later", "Better, once you have the level"),
        VerdictKind::KeepForLater => ("later", "Better, but not yet"),
        VerdictKind::CantUse => ("", "Not for your character"),
    };
    let mut notes = vec![];
    if let Some(d) = done {
        notes.push(format!("Counted with {d}."));
    }
    if runes {
        notes.push("Yours gets as good with its empty sockets filled.".into());
    }
    if v.waits {
        notes.push("It takes resistance you need in maps. Make up for it in another slot first.".into());
    }
    if let Some(b) = v.blocked.filter(|_| v.reasons.is_empty()) {
        notes.push(crate::assess::cap(b) + ".");
    }
    notes.extend(v.reasons.iter().filter(|_| v.kind != VerdictKind::CantUse).cloned());
    if tone == "up" && fits == Some(crate::fits::Fit::Same) {
        notes.push("Your final build wears it too.".into());
    }
    // which of two rings it's about
    if v.slot.starts_with("Ring") || v.slot.starts_with("Weapon") {
        notes.push(format!("In your {} slot.", crate::assess::slot_name(&v.slot).to_lowercase()));
    }
    let worth = cost.filter(|_| tone == "up").map(|p| crate::shop::worth(v.delta.value, p, budget));
    json!({ "tone": tone, "head": head, "good": good, "bad": bad, "notes": notes, "worth": worth })
}

fn flask(f: &crate::flask::FlaskCheck, too_low: bool) -> Value {
    let (tone, head) = match f.kind {
        Some(k) if k.is_upgrade() && !too_low => ("up", if k == VerdictKind::BigUpgrade { "Big upgrade" } else { "Upgrade" }),
        Some(VerdictKind::KeepForLater) => ("later", "Better, once you have the level"),
        Some(VerdictKind::Downgrade) => ("", "Worse than yours"),
        Some(VerdictKind::Sidegrade) => ("", "About the same"),
        Some(VerdictKind::CantUse) => ("", "Not for your character"),
        _ => ("", "Up to you"),
    };
    let mut out = says(tone, head, Some(f.line.clone()).filter(|l| !l.is_empty()).into_iter().chain(f.notes.iter().cloned()).collect());
    let part = |p: f64, w: &str| format!("{}% {w}", crate::assess::signed(p, 0));
    if let Some((p, what)) = f.overall.filter(|o| o.0.abs() >= 1.0) {
        out[if p > 0.0 { "good" } else { "bad" }] = json!([part(p, what)]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_our_extension_gets_an_answer() {
        let (host, mark) = (Some("127.0.0.1:49187"), Some("1.0"));
        assert!(allowed(host, Some(EXTENSION), mark));
        for o in [None, Some("https://www.pathofexile.com"), Some("null"), Some("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")] {
            assert!(!allowed(host, o, mark), "{o:?}");
        }
        // a website whose name was pointed at this PC
        assert!(!allowed(Some("evil.example:49187"), Some(EXTENSION), mark));
        assert!(!allowed(host, Some(EXTENSION), None));
    }
    #[test]
    fn the_id_follows_from_the_manifest() {
        use base64::Engine;
        use sha2::Digest;
        let m: Value = serde_json::from_slice(FILES[0].1).unwrap();
        let key = base64::engine::general_purpose::STANDARD.decode(m["key"].as_str().unwrap()).unwrap();
        let id: String = hex::encode(&sha2::Sha256::digest(key)[..16]).chars().map(|c| (b'a' + c.to_digit(16).unwrap() as u8) as char).collect();
        assert_eq!(EXTENSION, format!("chrome-extension://{id}"));
        assert!(!version().is_empty());
        let js = String::from_utf8_lossy(FILES[1].1);
        assert!(PORTS.iter().all(|p| js.contains(&p.to_string())));
    }
    fn verdict(kind: VerdictKind, value: f64) -> DropVerdict {
        let delta = crate::assess::Delta { value, dps_pct: 12.0, ehp_pct: -4.0, ..crate::assess::delta(&Default::default(), &Default::default()) };
        DropVerdict { kind, slot: "Helmet".into(), delta, impact: String::new(), reasons: vec![], vs_plan: None, req_level: 1.0, alternatives: vec![], waits: false, blocked: None, once: None }
    }
    #[test]
    fn says_what_an_item_does() {
        let of = |v: &DropVerdict, yours: f64, cost: Option<f64>| gear(v, None, yours, None, cost, 10.0);
        let up = verdict(VerdictKind::BigUpgrade, 0.1);
        let a = of(&up, 0.0, Some(5.0));
        assert_eq!((a["tone"].as_str(), a["head"].as_str()), (Some("up"), Some("Big upgrade")));
        assert_eq!((&a["good"], &a["bad"]), (&json!(["+12% damage"]), &json!(["-4% tankiness"])));
        // the dearer one is worth less, and without a known price it's never called the best
        assert!(a["worth"].as_f64() > of(&up, 0.0, Some(9.0))["worth"].as_f64());
        assert!(of(&up, 0.0, None)["worth"].is_null());
        // yours is as good with a rune in it
        assert_eq!(of(&up, 0.09, Some(5.0))["head"], "About the same");
        let mut later = verdict(VerdictKind::KeepForLater, 0.1);
        later.reasons.push("Needs level 60 (you're 49).".into());
        assert_eq!(of(&later, 0.0, None)["head"], "Better, once you have the level");
        assert_eq!(of(&verdict(VerdictKind::Downgrade, -0.1), 0.0, None)["head"], "Worse than yours");
    }
}
