//! What currency, essences and runes cost right now, in Exalted Orbs. From poe.ninja (public, not the trade site): three
//! requests at most once an hour, kept between runs. Prices move several times over within a week, so none are built in.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Prices {
    pub at: i64,
    pub league: String,
    /// by lower-case name and by the trade site's short name ("orb of alchemy", "alch")
    pub ex: HashMap<String, f64>,
}
impl Prices {
    pub fn of(&self, name: &str) -> Option<f64> {
        let name = name.to_lowercase();
        if name == "exalted orb" || name == "exalted" { Some(1.0) } else { self.ex.get(&name).copied() }
    }
}

const HOUR: i64 = 3_600_000;
static KNOWN: Mutex<Option<Arc<Prices>>> = Mutex::new(None);

fn file() -> std::path::PathBuf {
    crate::paths::state_dir().join("prices.json")
}
/// The last prices for this league, if they are from today. Never asks the network.
pub fn known(league: &str) -> Option<Arc<Prices>> {
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if k.is_none() {
        *k = std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).map(Arc::new);
    }
    k.clone().filter(|p| p.league == league && crate::account::now_ms() - p.at < 24 * HOUR)
}
/// Look them up again if they are older than an hour. Without an answer the old ones stay.
pub fn refresh(league: &str) {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if known(league).map_or(false, |p| crate::account::now_ms() - p.at < HOUR) {
        return;
    }
    // no answer a moment ago: not again at every look at your character
    static TRIED: Mutex<Option<(String, std::time::Instant)>> = Mutex::new(None);
    let mut tried = TRIED.lock().unwrap_or_else(|e| e.into_inner());
    if tried.as_ref().map_or(false, |(l, t)| l == league && t.elapsed().as_secs() < 600) {
        return;
    }
    *tried = Some((league.to_string(), std::time::Instant::now()));
    drop(tried);
    let mut ex = HashMap::new();
    for ty in ["Currency", "Essences", "Runes"] {
        let url = format!("https://poe.ninja/poe2/api/economy/exchange/current/overview?league={}&type={ty}", urlencoding::encode(league));
        let got = ureq::get(&url).set("User-Agent", "poe2-assistant/3.0").timeout(std::time::Duration::from_secs(8)).call().map_err(|e| e.to_string());
        match got.and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string())) {
            Ok(v) => ex.extend(read(&v)),
            Err(e) => {
                crate::logfile::log(format!("prices: {e}"));
                break;
            }
        }
    }
    if ex.is_empty() {
        return;
    }
    let p = Prices { at: crate::account::now_ms(), league: league.into(), ex };
    let _ = std::fs::write(file(), serde_json::to_string(&p).unwrap_or_default());
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(p));
}
/// One poe.ninja overview. Its values are in the league's main currency; the rates turn them into Exalted Orbs.
fn read(v: &Value) -> Vec<(String, f64)> {
    let core = &v["core"];
    let rate = if core["primary"] == "exalted" { 1.0 } else { core["rates"]["exalted"].as_f64().unwrap_or(0.0) };
    let names: HashMap<&str, &str> = [&v["items"], &core["items"]].into_iter().flat_map(|x| x.as_array().into_iter().flatten()).filter_map(|i| Some((i["id"].as_str()?, i["name"].as_str()?))).collect();
    let mut out = vec![];
    for l in v["lines"].as_array().into_iter().flatten() {
        let (Some(id), Some(x)) = (l["id"].as_str(), l["primaryValue"].as_f64().map(|x| x * rate).filter(|x| *x > 0.0)) else { continue };
        out.push((id.to_string(), x));
        if let Some(n) = names.get(id) {
            out.push((n.to_lowercase(), x));
        }
    }
    out
}

/// "about 12 exalted", "less than 1 exalted"
pub fn about(ex: f64) -> String {
    if ex < 0.95 {
        "less than 1 exalted".into()
    } else if ex < 9.5 {
        format!("about {} exalted", (ex * 2.0).round() / 2.0)
    } else {
        format!("about {:.0} exalted", if ex < 100.0 { ex.round() } else { (ex / 10.0).round() * 10.0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_an_overview() {
        let v = serde_json::json!({
            "core": { "items": [{ "id": "divine", "name": "Divine Orb" }], "rates": { "exalted": 300.0, "chaos": 27.0 }, "primary": "divine" },
            "items": [{ "id": "alch", "name": "Orb of Alchemy" }],
            "lines": [{ "id": "alch", "primaryValue": 0.005 }, { "id": "divine", "primaryValue": 1.0 }, { "id": "nothing", "primaryValue": 0.0 }]
        });
        let p = Prices { ex: read(&v).into_iter().collect(), ..Default::default() };
        assert_eq!((p.of("Orb of Alchemy"), p.of("alch"), p.of("divine"), p.of("Exalted Orb")), (Some(1.5), Some(1.5), Some(300.0), Some(1.0)));
        assert_eq!((p.of("nothing"), p.of("Lesser Essence of Ice")), (None, None));
    }
    /// `cargo test live_prices -- --ignored --nocapture` with POE2_STATE_DIR set to a folder for tests.
    #[test]
    #[ignore = "asks poe.ninja"]
    fn live_prices() {
        let league = std::env::var("POE2_LEAGUE").unwrap_or_else(|_| "Standard".into());
        refresh(&league);
        let p = known(&league).expect("prices");
        println!("{} prices; {:?}", p.ex.len(), ["orb of alchemy", "divine", "lesser essence of the body", "greater storm rune"].map(|n| (n, p.of(n))));
        assert!(p.of("divine").unwrap() > 1.0);
    }
    #[test]
    fn prices_in_words() {
        assert_eq!([0.2, 1.06, 4.4, 33.2, 303.5].map(about), ["less than 1 exalted", "about 1 exalted", "about 4.5 exalted", "about 33 exalted", "about 300 exalted"]);
    }
}
