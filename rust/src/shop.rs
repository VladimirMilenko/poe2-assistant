//! Shopping list: what to buy with the currency you have. For each gear slot it searches the trade site for the
//! slot's realistic rare (wearable now, priced in Exalted Orbs, at most your budget), ordered by the stat worth most to
//! you, tries the first listings on
//! your character with Path of Building, and ranks the buys by gain per Exalted Orb. A greedy pick then fills the
//! budget, one item per slot.
use anyhow::Result;
use serde_json::Value;

use crate::assess::{drop_verdict, impact_text, VerdictKind};
use crate::assistant::{Assistant, Request};

/// Listings tried per slot (one fetch request returns up to 10; each is a Path of Building comparison). The search
/// ranks listings by how much their stats help you, so the first ten are the likely best.
const PER_SLOT: usize = 10;
/// Slots searched (highest build priority first); each costs two trade requests (none when cached).
const MAX_SLOTS: usize = 8;

#[derive(Clone, Debug)]
pub struct Buy {
    pub slot: String,
    pub name: String,
    pub raw: String,
    /// price in Exalted Orbs
    pub price: f64,
    /// what the seller asks, when it's in another currency: (amount, currency)
    pub asked: Option<(f64, String)>,
    pub value: f64,
    /// what it changes on the character as it is
    pub delta: crate::assess::Delta,
    pub impact: String,
    pub kind: VerdictKind,
    /// in-game whisper to the seller
    pub whisper: String,
    pub seller: String,
    /// the slot's search on the trade site
    pub url: String,
    /// the trade site narrowed to this seller's item: one click to Travel to Hideout / Whisper there
    pub seller_url: String,
    /// with your website session: the site's own tokens — travel to the seller's hideout / send the whisper in game
    pub hideout_token: Option<String>,
    pub whisper_token: Option<String>,
    /// the site's id of the listing
    pub listing: String,
    /// gold it costs on top of the price: only what's sold for a fixed price, without the seller, has one
    pub fee: Option<f64>,
    /// sold in person: the seller has to answer and invite you. Otherwise it's an instant buyout.
    pub in_person: bool,
    /// the site said others want it too: the next press travels all the same
    pub again: bool,
}
impl Buy {
    pub fn per_ex(&self) -> f64 {
        self.value / self.price.max(1.0)
    }
    /// "6 exalted", "1 divine (about 300 exalted)"
    pub fn price_words(&self) -> String {
        match &self.asked {
            Some((n, c)) => format!("{} ({})", crate::trade::price_words(*n, c), crate::prices::about(self.price)),
            None => crate::trade::price_words(self.price, "exalted"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ShopPlan {
    pub budget: f64,
    /// best buy per slot that found an upgrade, best gain per Exalted Orb first
    pub best: Vec<Buy>,
    /// what to buy within the budget
    pub pick: Vec<Buy>,
    /// slots searched / with no upgrade under the budget
    pub searched: Vec<String>,
    pub nothing: Vec<String>,
    /// stopped early (rate limit / network)
    pub stopped: Option<String>,
}

/// A listing's price in Exalted Orbs, and what is asked if that's another currency. None: no price, or no rate known for it.
fn price_ex(listing: &Value, rates: Option<&crate::prices::Prices>) -> Option<(f64, Option<(f64, String)>)> {
    let p = &listing["price"];
    let (n, c) = (p["amount"].as_f64()?, p["currency"].as_str()?);
    if c == "exalted" { Some((n, None)) } else { Some((n * rates?.of(c)?, Some((n, c.to_string())))) }
}

pub fn build(assistant: &Assistant, req: &Request, budget: f64, league: &str) -> Result<ShopPlan> {
    let ids = crate::trade::stat_ids()?;
    let a = assistant.analyze(req)?;
    let level = a.level();
    let mut slots: Vec<_> = a
        .items
        .as_ref()
        .map(|l| l.slots.values().filter(|s| s.ideal.is_some() && !s.slot.starts_with("Flask") && !s.slot.starts_with("Charm") && s.slot != "Ring 2").cloned().collect())
        .unwrap_or_default();
    slots.sort_by(|x, y| y.priority.partial_cmp(&x.priority).unwrap_or(std::cmp::Ordering::Equal));
    slots.truncate(MAX_SLOTS);

    let mut plan = ShopPlan { budget, ..Default::default() };
    // (the trade module paces requests by the limits the site reports, so this never trips a lockout)
    for s in slots.iter() {
        let key = a.key.clone().unwrap_or_default();
        let found = look(
            |listed| find(s, level, &ids, budget, league, PER_SLOT, listed),
            |l, url, in_person| try_listing(assistant, &key, &a, &s.slot, l, url, league, in_person),
            league,
            false,
        );
        let found = match found {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(e) => {
                plan.stopped = Some(format!("{e:#}"));
                break;
            }
        };
        plan.searched.push(s.slot.clone());
        let best = found.buys.into_iter().reduce(|x, b| if b.per_ex() > x.per_ex() { b } else { x });
        match best {
            Some(b) => plan.best.push(b),
            None => plan.nothing.push(s.slot.clone()),
        }
    }
    plan.best.sort_by(|x, y| y.per_ex().partial_cmp(&x.per_ex()).unwrap_or(std::cmp::Ordering::Equal));
    plan.pick = pick(&plan.best, budget);
    Ok(plan)
}

/// What came of looking for one slot.
#[derive(Default)]
struct Looked {
    buys: Vec<Buy>,
    /// the search the buys are from (the first one, when there are none)
    url: String,
    /// for sale, read and left out for want of a rate: all searches together
    total: u64,
    read: usize,
    unpriced: usize,
}

type Found = Option<(String, u64, Vec<Value>)>;
/// Instant buyout first. Sellers in person are only asked for when that has nothing better: always with `thorough`, else (a list
/// of many slots, on a limited number of requests) only if all there was got tried.
fn look(mut search: impl FnMut(&str) -> Result<Found>, mut try_on: impl FnMut(&Value, &str, bool) -> Option<Buy>, league: &str, thorough: bool) -> Result<Option<Looked>> {
    let mut out = Looked::default();
    let rates = crate::prices::known(league);
    for listed in [crate::trade::INSTANT, crate::trade::IN_PERSON] {
        let Some((id, total, listings)) = search(listed)? else { return Ok(None) };
        let url = crate::trade::listing_url(league, &id);
        if std::env::var("POE2_TRADE_DEBUG").is_ok() {
            eprintln!("[shop] {listed}: {total} listed, {} fetched", listings.len());
        }
        out.buys = listings.iter().filter_map(|l| try_on(l, &url, listed == crate::trade::IN_PERSON)).collect();
        out.total += total;
        out.read += listings.len();
        out.unpriced += listings.iter().filter(|l| price_ex(&l["listing"], rates.as_deref()).is_none()).count();
        if out.url.is_empty() || !out.buys.is_empty() {
            out.url = url;
        }
        if !out.buys.is_empty() || !(thorough || total <= listings.len() as u64) {
            break;
        }
    }
    Ok(Some(out))
}

/// Listings for a slot: ranked by weighted stats (best for you first), or — if the site refuses that search — the
/// cheapest that roll at least half the slot's mods. None when there's nothing to search for.
fn find(s: &crate::model::EngineSlot, level: f64, ids: &std::collections::HashMap<String, String>, budget: f64, league: &str, n: usize, listed: &str) -> Result<Found> {
    use std::sync::atomic::{AtomicBool, Ordering};
    // the site refused a ranked search once: don't spend a search on it again this session
    static REFUSED: AtomicBool = AtomicBool::new(false);
    if let Some(q) = crate::trade::ranked_query(s, level, ids, budget).filter(|_| !REFUSED.load(Ordering::Relaxed)) {
        match crate::trade::search_fetch(league, &crate::trade::among(&q, listed), n) {
            Ok(r) => return Ok(Some(r)),
            // rate limits / network: stop; a rejected query: fall back to the plain search
            Err(e) if !e.to_string().contains("400") => return Err(e),
            Err(e) => {
                REFUSED.store(true, Ordering::Relaxed);
                crate::logfile::log(format!("ranked trade search refused, using the plain one: {e:#}"));
                if std::env::var("POE2_TRADE_DEBUG").is_ok() {
                    eprintln!("ranked trade search refused: {e:#}");
                }
            }
        }
    }
    let Some(mut q) = crate::trade::slot_query(s, level, ids) else { return Ok(None) };
    q["query"]["filters"]["trade_filters"] = serde_json::json!({ "filters": { "price": { "max": budget.max(1.0), "option": "exalted" } } });
    crate::trade::search_fetch(league, &crate::trade::among(&q, listed), n).map(Some)
}

/// Try one trade listing on your character; an upgrade becomes a Buy.
fn try_listing(assistant: &Assistant, key: &str, a: &crate::model::Analysis, slot: &str, l: &Value, url: &str, league: &str, in_person: bool) -> Option<Buy> {
    let dbg = std::env::var("POE2_TRADE_DEBUG").is_ok();
    if l["gone"] == true {
        return None; // sold since
    }
    let (Some(raw), Some((price, asked))) = (crate::extras::api_item_text(&l["item"]), price_ex(&l["listing"], crate::prices::known(league).as_deref())) else {
        if dbg {
            eprintln!("[shop]   skipped: no text or no price in exalted ({})", l["listing"]["price"]);
        }
        return None;
    };
    let c = match assistant.compare(key, &raw) {
        Ok(c) if c.error.is_none() => c,
        Ok(c) => {
            if dbg {
                eprintln!("[shop]   PoB couldn't read it: {:?}", c.error);
            }
            return None;
        }
        Err(e) => {
            if dbg {
                eprintln!("[shop]   compare failed: {e:#}");
            }
            return None;
        }
    };
    let v = drop_verdict(&c, a)?;
    if dbg {
        eprintln!("[shop]   {} ex  {:?} {:.3}  {}", price, v.kind, v.delta.value, c.item.display_name());
    }
    if !v.kind.is_upgrade() || v.delta.value <= 0.0 {
        return None;
    }
    Some(Buy {
        slot: slot.to_string(),
        name: c.item.display_name(),
        raw,
        price,
        asked,
        value: v.delta.value,
        impact: impact_text(&v.delta),
        delta: v.delta,
        kind: v.kind,
        whisper: l["listing"]["whisper"].as_str().unwrap_or("").to_string(),
        seller: l["listing"]["account"]["lastCharacterName"].as_str().or(l["listing"]["account"]["name"].as_str()).unwrap_or("").to_string(),
        url: url.to_string(),
        seller_url: seller_url(url, &l["listing"]["account"]["name"], &l["item"]),
        hideout_token: l["listing"]["hideout_token"].as_str().map(String::from),
        whisper_token: l["listing"]["whisper_token"].as_str().map(String::from),
        listing: l["id"].as_str().unwrap_or("").to_string(),
        fee: l["listing"]["fee"].as_f64(),
        in_person,
        again: false,
    })
}

/// The trade site showing just this seller's listings of this item's base (usually exactly the one).
fn seller_url(search_url: &str, account: &Value, item: &Value) -> String {
    let (Some(acc), Some(base)) = (account.as_str(), item["baseType"].as_str().or(item["typeLine"].as_str())) else { return search_url.to_string() };
    let Some((site, _id)) = search_url.rsplit_once('/') else { return search_url.to_string() };
    let q = serde_json::json!({ "query": { "status": { "option": "any" }, "type": base, "filters": { "trade_filters": { "filters": { "account": { "input": acc } } } } }, "sort": { "price": "asc" } });
    format!("{site}?q={}", urlencoding::encode(&q.to_string()))
}

/// Upgrades on trade for one slot, tried on your character.
#[derive(Clone, Debug, Default)]
pub struct SlotFind {
    pub slot: String,
    pub budget: f64,
    /// listings on the site / tried with Path of Building
    pub total: u64,
    pub tried: usize,
    /// upgrades, biggest gain first
    pub buys: Vec<Buy>,
    /// the same search on the trade site
    pub url: String,
    /// listings left out: their price is in a currency without a known rate
    pub unpriced: usize,
    /// the character it was tried on (`Analysis::key`)
    pub key: String,
    pub at: Option<std::time::Instant>,
}

/// Listings tried for a single slot (two fetch requests; the ranked search puts the best first).
const PER_SLOT_DEEP: usize = 20;

pub fn slot_upgrades(assistant: &Assistant, req: &Request, slot: &str, budget: f64, league: &str) -> Result<SlotFind> {
    let ids = crate::trade::stat_ids()?;
    let a = assistant.analyze(req)?;
    let level = a.level();
    let s = a.items.as_ref().and_then(|l| l.slots.get(slot).cloned()).ok_or_else(|| anyhow::anyhow!("no such slot"))?;
    let key = a.key.clone().unwrap_or_default();
    let found = look(
        |listed| find(&s, level, &ids, budget, league, PER_SLOT_DEEP, listed),
        |l, url, in_person| try_listing(assistant, &key, &a, slot, l, url, league, in_person),
        league,
        true,
    )?
    .ok_or_else(|| anyhow::anyhow!("nothing to search for in this slot"))?;
    let mut out = SlotFind {
        slot: slot.to_string(),
        budget,
        total: found.total,
        tried: found.read - found.unpriced,
        buys: found.buys,
        url: found.url,
        unpriced: found.unpriced,
        key,
        at: Some(std::time::Instant::now()),
    };
    out.buys.sort_by(|x, y| y.value.partial_cmp(&x.value).unwrap_or(std::cmp::Ordering::Equal));
    Ok(out)
}

/// A unique worth getting: an upgrade on your character right now, with what it sells for.
#[derive(Clone, Debug)]
pub struct UniquePick {
    pub name: String,
    pub base: String,
    pub slot: String,
    pub req: f64,
    pub value: f64,
    pub impact: String,
    pub kind: VerdictKind,
    /// cheapest listings: (amount, currency); None = not priced (solo self-found) / not listed
    pub price: Option<(f64, String)>,
    pub listed: u64,
    pub url: Option<String>,
}

/// Every unique you can wear now, tried in your gear with Path of Building; the best few are priced on trade.
pub fn uniques(assistant: &Assistant, req: &Request, league: &str, price: bool) -> Result<Vec<UniquePick>> {
    let dbg = std::env::var("POE2_TRADE_DEBUG").is_ok();
    let a = assistant.analyze(req)?;
    if dbg {
        eprintln!("[uniques] listing (level {})", a.level());
    }
    let list = assistant.uniques(a.level())?;
    if dbg {
        eprintln!("[uniques] {} wearable", list.len());
    }
    let mut picks = vec![];
    for (i, u) in list.into_iter().enumerate() {
        if dbg && i % 25 == 0 {
            eprintln!("[uniques] {i} tried");
        }
        let key = assistant.analyze(req)?.key.clone().unwrap_or_default();
        let Ok(c) = assistant.compare(&key, &u.raw) else { continue };
        if c.error.is_some() {
            continue;
        }
        let Some(v) = drop_verdict(&c, &a) else { continue };
        if !v.kind.is_upgrade() || v.delta.value <= 0.02 {
            continue;
        }
        picks.push(UniquePick { name: u.name, base: u.base, slot: v.slot.clone(), req: u.req, value: v.delta.value, impact: impact_text(&v.delta), kind: v.kind, price: None, listed: 0, url: None });
    }
    picks.sort_by(|x, y| y.value.partial_cmp(&x.value).unwrap_or(std::cmp::Ordering::Equal));
    // one name once (variants), at most 8
    let mut seen = std::collections::HashSet::new();
    picks.retain(|p| seen.insert(p.name.clone()));
    picks.truncate(8);
    if price {
        // poe.ninja first (a few requests an hour, no trade calls); the trade site only for what it doesn't price
        let ninja = crate::trade::ninja_unique_prices(league);
        for p in &mut picks {
            if let Some((ex, n)) = ninja.get(&p.name) {
                p.price = Some(((ex * 10.0).round() / 10.0, "exalted".into()));
                p.listed = *n;
                let q = serde_json::json!({ "query": { "status": { "option": crate::trade::INSTANT }, "name": p.name }, "sort": { "price": "asc" } });
                p.url = Some(format!("https://www.pathofexile.com/trade2/search/poe2/{}?q={}", urlencoding::encode(if league.is_empty() { "Standard" } else { league }), urlencoding::encode(&q.to_string())));
            }
        }
        for p in picks.iter_mut().filter(|p| p.price.is_none()) {
            // by name only: unique names are unique, and PoB's base names don't always match the trade site's
            let q = serde_json::json!({ "query": { "status": { "option": crate::trade::INSTANT }, "name": p.name }, "sort": { "price": "asc" } });
            // (sold in person only: rather that than no price)
            let found = crate::trade::search(league, &q).and_then(|r| if r.1 == 0 { crate::trade::search(league, &crate::trade::among(&q, crate::trade::IN_PERSON)) } else { Ok(r) });
            match found {
                Ok((id, total, hashes)) => {
                    p.listed = total;
                    p.url = Some(crate::trade::listing_url(league, &id));
                    if let Ok(ls) = crate::trade::fetch(&id, &hashes[..hashes.len().min(3)]) {
                        p.price = ls.iter().find_map(|l| Some((l["listing"]["price"]["amount"].as_f64()?, l["listing"]["price"]["currency"].as_str()?.to_string())));
                    }
                }
                Err(e) if e.to_string().contains("asks for a pause") => break,
                Err(_) => {}
            }
        }
    }
    Ok(picks)
}

/// Greedy fill of the budget by gain per Exalted Orb (one item per slot — `best` already is).
pub fn pick(best: &[Buy], budget: f64) -> Vec<Buy> {
    let mut left = budget;
    let mut out = vec![];
    for b in best {
        if b.price <= left + 1e-9 {
            left -= b.price;
            out.push(b.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn buy(slot: &str, price: f64, value: f64) -> Buy {
        Buy { slot: slot.into(), name: slot.into(), raw: String::new(), price, asked: None, value, delta: Default::default(), impact: String::new(), kind: VerdictKind::Upgrade, whisper: String::new(), seller: String::new(), url: String::new(), seller_url: String::new(), hideout_token: None, whisper_token: None, listing: String::new(), fee: None, in_person: false, again: false }
    }
    #[test]
    fn seller_link_narrows_to_the_listing() {
        let u = seller_url("https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast/abc123", &serde_json::json!("Seller#1234"), &serde_json::json!({ "baseType": "Iron Cap" }));
        assert!(u.starts_with("https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast?q="));
        let q: Value = serde_json::from_str(&urlencoding::decode(u.split("?q=").nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(q["query"]["type"], "Iron Cap");
        assert_eq!(q["query"]["filters"]["trade_filters"]["filters"]["account"]["input"], "Seller#1234");
    }
    #[test]
    fn prices_in_other_currencies() {
        let l = |c: &str, n: f64| serde_json::json!({ "price": { "amount": n, "currency": c } });
        let rates = crate::prices::Prices { ex: [("divine".to_string(), 300.0)].into(), ..Default::default() };
        assert_eq!(price_ex(&l("exalted", 6.0), None), Some((6.0, None)));
        assert_eq!(price_ex(&l("divine", 2.0), Some(&rates)), Some((600.0, Some((2.0, "divine".into())))));
        // no rate, no guess
        assert_eq!(price_ex(&l("divine", 2.0), None), None);
        assert_eq!(price_ex(&l("chaos", 2.0), Some(&rates)), None);
        assert_eq!(Buy { asked: Some((2.0, "divine".into())), ..buy("Belt", 600.0, 0.1) }.price_words(), "2 divine (about 600 exalted)");
        assert_eq!(buy("Belt", 6.0, 0.1).price_words(), "6 exalted");
    }
    #[test]
    fn instant_buyout_comes_first() {
        // (for sale, of those better) with instant buyout and in person → who was asked, the buys, in person?, for sale in all
        let run = |instant: (usize, usize), person: (usize, usize), thorough: bool| {
            let mut asked = vec![];
            let r = look(
                |listed| {
                    asked.push(listed.to_string());
                    let (n, good) = if listed == "securable" { instant } else { person };
                    let l = (0..n.min(10)).map(|i| serde_json::json!({ "good": i < good, "listing": { "price": { "amount": 1.0, "currency": "exalted" } } })).collect();
                    Ok(Some((format!("id-{listed}"), n as u64, l)))
                },
                |l, url, in_person| (l["good"] == true).then(|| Buy { url: url.into(), in_person, ..buy("Belt", 1.0, 0.1) }),
                "Standard",
                thorough,
            )
            .unwrap()
            .unwrap();
            assert!(r.buys.iter().all(|b| b.url == r.url && b.in_person == r.url.ends_with("id-online")));
            (asked.join(" "), r.buys.len(), r.url.ends_with("id-online"), r.total, r.read)
        };
        let s = |t: &str| t.to_string();
        // something better for instant buyout: nobody else is asked, however good theirs are
        assert_eq!(run((50, 2), (50, 9), true), (s("securable"), 2, false, 50, 10));
        // nothing better: one slot looks on, a whole list only when it has seen all there is
        assert_eq!(run((50, 0), (4, 3), true), (s("securable online"), 3, true, 54, 14));
        assert_eq!(run((50, 0), (4, 3), false), (s("securable"), 0, false, 50, 10));
        assert_eq!(run((6, 0), (4, 3), false), (s("securable online"), 3, true, 10, 10));
        assert_eq!(run((0, 0), (0, 0), true), (s("securable online"), 0, false, 0, 0));
    }
    #[test]
    fn fills_budget_by_value_per_orb() {
        let mut best = vec![buy("Boots", 10.0, 0.20), buy("Helmet", 1.0, 0.05), buy("Gloves", 4.0, 0.10)];
        best.sort_by(|x, y| y.per_ex().partial_cmp(&x.per_ex()).unwrap());
        let p = pick(&best, 6.0);
        let slots: Vec<_> = p.iter().map(|b| b.slot.as_str()).collect();
        assert_eq!(slots, ["Helmet", "Gloves"]); // boots don't fit
        assert!((p.iter().map(|b| b.price).sum::<f64>() - 5.0).abs() < 1e-9);
    }
}
