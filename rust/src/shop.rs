//! Shopping list: what to buy with the currency you have. For each gear slot it searches the trade site for the
//! slot's realistic rare (wearable now, priced in Exalted Orbs, at most your budget), ordered by the stat worth most to
//! you, tries the first listings on
//! your character with Path of Building, and ranks the buys by gain per Exalted Orb. A greedy pick then fills the
//! budget, one item per slot.
use anyhow::Result;
use serde_json::Value;

use crate::assess::{drop_verdict, VerdictKind};
use crate::assistant::{Assistant, Request};

/// Listings tried per slot (one fetch request returns up to 10; each is a Path of Building comparison). The search
/// ranks listings by how much their stats help you, so the first ten are the likely best.
const PER_SLOT: usize = 10;
/// Slots searched (highest build priority first); each costs two trade requests (none when cached).
const MAX_SLOTS: usize = 8;

/// What tells one listing from all the others like it, and what's still to be done to the item.
#[derive(Clone, Debug, Default)]
pub struct Exact {
    /// what it says on the item, line by line
    pub stats: Vec<String>,
    /// what it's called in the game, to search for in the seller's shop
    pub call: String,
    /// where it lies there: "in the tab "For Sale", column 5, row 4"
    pub place: Option<String>,
    /// its gain counts with `takes` in it. This says what it is without: "As it's sold: damage +10%."
    pub done: Option<String>,
    /// the runes and orbs its gain counts on, in the order to use them, with how many of each
    pub takes: Vec<(String, f64)>,
    /// said when those go in place of runes it has: "Replaces 2 × Lesser Iron Rune, already in it."
    pub replaces: Option<String>,
    /// its picture
    pub icon: Option<String>,
    /// what that costs on top, in Exalted Orbs (one each for what has no known price)
    pub extra: f64,
    /// would also be right for the finished build
    pub fits: Option<crate::fits::Fit>,
    /// it's first because of that: another one is a touch better now (`rank`)
    pub tipped: bool,
    /// looked for because the guide wears something like it (`like_guide`): how much it's like that one
    pub like: Option<String>,
}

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
    pub exact: Exact,
}
impl Buy {
    /// with what its runes cost
    pub fn total(&self) -> f64 {
        self.price + self.exact.extra
    }
    pub fn per_ex(&self) -> f64 {
        self.value / self.total().max(1.0)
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
pub fn price_ex(listing: &Value, rates: Option<&crate::prices::Prices>) -> Option<(f64, Option<(f64, String)>)> {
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
        // (this takes a minute: something else may have been calculated meanwhile)
        let key = match assistant.analyze_again(req) {
            Ok(a) => a.key.clone().unwrap_or_default(),
            Err(e) => {
                plan.stopped = Some(format!("{e:#}"));
                break;
            }
        };
        let mut worn = Default::default();
        let found = look(
            |listed| find(s, level, &ids, budget, league, PER_SLOT, listed),
            |l, url, in_person| try_listing(assistant, &key, &a, &s.slot, l, url, league, in_person, &mut worn, false),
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
struct Looked<B> {
    buys: Vec<B>,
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
fn look<B>(mut search: impl FnMut(&str) -> Result<Found>, mut try_on: impl FnMut(&Value, &str, bool) -> Option<B>, league: &str, thorough: bool) -> Result<Option<Looked<B>>> {
    let mut out = Looked { buys: vec![], url: String::new(), total: 0, read: 0, unpriced: 0 };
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

/// What's still to be done to an offer (`Assistant::finish_new`) that makes it better: the verdict then, in words, and what it costs.
pub fn finished(assistant: &Assistant, a: &crate::model::Analysis, c: &crate::model::CompareResult, raw: &str, now: &crate::assess::DropVerdict, league: &str) -> Option<(crate::assess::DropVerdict, String, f64, crate::craftplan::Finished)> {
    // (no rune makes up for this much)
    if now.delta.value < -0.4 {
        return None;
    }
    let f = assistant.finish_new(a, raw, &now.slot).ok()??;
    let v = crate::assess::verdict_with(c, a, &now.slot, &f.stats).filter(|v| v.delta.value > now.delta.value + 0.005)?;
    let rates = crate::prices::known(league);
    let price = |n: &str| rates.as_ref().and_then(|r| r.of(n));
    let cost: f64 = f.takes.iter().map(|(n, k)| price(n).unwrap_or(1.0) * k).sum();
    Some((v, format!("The gain counts with all of that done. As it's sold: {}.", now.impact), cost, f))
}

/// Where an offer lies in the seller's shop. The site counts from 0.
fn place(stash: &Value) -> Option<String> {
    let (x, y) = (stash["x"].as_u64()? + 1, stash["y"].as_u64()? + 1);
    let tab = stash["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(|n| format!("in the tab \u{201c}{n}\u{201d}, ")).unwrap_or_default();
    Some(format!("{tab}column {x}, row {y}"))
}

/// Try one trade listing on your character; an upgrade becomes a Buy. It counts with runes in its sockets, and so does what you wear:
/// `worn` keeps what that would give you, by slot. `any`: one that isn't an upgrade counts too.
fn try_listing(assistant: &Assistant, key: &str, a: &crate::model::Analysis, slot: &str, l: &Value, url: &str, league: &str, in_person: bool, worn: &mut std::collections::HashMap<String, f64>, any: bool) -> Option<Buy> {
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
    let (v, done, extra, takes, lost) = finished(assistant, a, &c, &raw, &v, league).map_or((v, None, 0.0, vec![], vec![]), |(v, t, x, f)| (v, Some(t), x, f.takes, f.lost));
    let yours = *worn.entry(v.slot.clone()).or_insert_with(|| {
        let f = assistant.finish_worn(a, &v.slot).ok().flatten();
        f.and_then(|f| crate::assess::verdict_with(&c, a, &v.slot, &f.stats)).map_or(0.0, |w| w.delta.value.max(0.0))
    });
    if dbg {
        eprintln!("[shop]   {} ex  {:?} {:.3} (yours with runes {yours:.3})  {}  {}", price, v.kind, v.delta.value, c.item.display_name(), done.as_deref().unwrap_or(""));
    }
    if dbg && l["item"]["sockets"].is_array() {
        let it = &l["item"];
        let has: Vec<&str> = it["socketedItems"].as_array().into_iter().flatten().filter_map(|x| x["baseType"].as_str()).collect();
        eprintln!("[shop]     sockets {}, in them {has:?}, takes {takes:?}, rune lines {:?}", it["sockets"].as_array().map_or(0, |x| x.len()), it["runeMods"].as_array().into_iter().flatten().filter_map(|m| m["description"].as_str().or(m.as_str())).collect::<Vec<_>>());
    }
    if any && v.kind == VerdictKind::CantUse {
        return None;
    }
    // (one that's only better because yours has an empty socket isn't)
    if !any && (!v.kind.is_upgrade() || v.delta.value <= if yours > 0.0 { yours + 0.02 } else { 0.0 }) {
        return None;
    }
    let fits = assistant.fits(a, &raw, &v.slot);
    Some(Buy {
        slot: slot.to_string(),
        name: match (c.item.display_name(), l["item"]["baseType"].as_str()) {
            (n, Some(b)) if !n.contains(b) => format!("{n}, {b}"),
            (n, _) => n,
        },
        raw,
        price,
        asked,
        value: v.delta.value,
        impact: v.impact,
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
        exact: Exact {
            fits,
            tipped: false,
            like: None,
            stats: crate::extras::api_item_stats(&l["item"]),
            call: crate::extras::api_item_name(&l["item"]),
            place: place(&l["listing"]["stash"]).filter(|_| !in_person),
            done,
            takes,
            replaces: crate::craftplan::replaces(&lost),
            icon: l["item"]["icon"].as_str().filter(|u| u.starts_with("https://web.poecdn.com/")).map(String::from),
            extra,
        },
    })
}

/// The trade site showing just this item: this seller's, of this base, with this item level and exactly these kinds of stats.
fn seller_url(search_url: &str, account: &Value, item: &Value) -> String {
    let (Some(acc), Some(base)) = (account.as_str(), item["baseType"].as_str().or(item["typeLine"].as_str())) else { return search_url.to_string() };
    let Some((site, _id)) = search_url.rsplit_once('/') else { return search_url.to_string() };
    let mut q = serde_json::json!({ "query": { "status": { "option": "any" }, "type": base, "filters": { "trade_filters": { "filters": { "account": { "input": acc } } } } }, "sort": { "price": "asc" } });
    if let Some(l) = item["ilvl"].as_u64() {
        q["query"]["filters"]["type_filters"] = serde_json::json!({ "filters": { "ilvl": { "min": l, "max": l } } });
    }
    let stats: Vec<Value> = item["extended"]["hashes"]["explicit"].as_array().into_iter().flatten().filter_map(|h| h[0].as_str()).map(|id| serde_json::json!({ "id": id })).collect();
    if !stats.is_empty() {
        q["query"]["stats"] = serde_json::json!([{ "type": "and", "filters": stats }]);
    }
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
    /// upgrades, the one to buy first (`rank`)
    pub buys: Vec<Buy>,
    /// the same search on the trade site
    pub url: String,
    /// listings left out: their price is in a currency without a known rate
    pub unpriced: usize,
    /// the character it was tried on (`Analysis::key`)
    pub key: String,
    pub at: Option<std::time::Instant>,
    /// it was a search for something like the guide's item there (`like_guide`), and not for upgrades
    pub guide: Option<GuideFind>,
}
#[derive(Clone, Debug, Default)]
pub struct GuideFind {
    /// the level the guide's own unique asks for, when that's above yours
    pub from_level: Option<f64>,
    /// "maximum life 40+": what was looked for. Empty for a unique
    pub wanted: Vec<String>,
    /// stats of the guide's item that nothing you can wear has yet
    pub later: Vec<String>,
}
/// Where the answer of `like_guide` is kept next to those of `slot_upgrades`.
pub fn guide_key(slot: &str) -> String {
    format!("guide {slot}")
}

/// Listings tried for a single slot (two fetch requests; the ranked search puts the best first).
const PER_SLOT_DEEP: usize = 20;

pub fn slot_upgrades(assistant: &Assistant, req: &Request, slot: &str, budget: f64, league: &str) -> Result<SlotFind> {
    let ids = crate::trade::stat_ids()?;
    let a = assistant.analyze(req)?;
    let level = a.level();
    let s = a.items.as_ref().and_then(|l| l.slots.get(slot).cloned()).ok_or_else(|| anyhow::anyhow!("no such slot"))?;
    let key = a.key.clone().unwrap_or_default();
    let mut worn = Default::default();
    let found = look(
        |listed| find(&s, level, &ids, budget, league, PER_SLOT_DEEP, listed),
        |l, url, in_person| try_listing(assistant, &key, &a, slot, l, url, league, in_person, &mut worn, false),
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
        guide: None,
    };
    rank(&mut out.buys, budget);
    Ok(out)
}

/// So many to choose from is enough: the search isn't made wider.
const ENOUGH: usize = 6;
/// What's for sale like the item the guide wears in `slot`: that very unique, or a rare with the same kinds of stats, as much of each
/// as you can wear. Tried on your character, better or not.
pub fn like_guide(assistant: &Assistant, req: &Request, slot: &str, budget: f64, league: &str) -> Result<SlotFind> {
    let ids = crate::trade::stat_ids()?;
    let a = assistant.analyze(req)?;
    let gd = assistant.gd.read().unwrap().clone().ok_or_else(|| anyhow::anyhow!("the game's data isn't loaded yet"))?;
    let raw = a.plan.as_ref().and_then(|p| p.details.items.get(slot)).map(|i| i.raw.clone()).ok_or_else(|| anyhow::anyhow!("the guide has no item there"))?;
    let guide = crate::engine::parse_item(&raw, &gd).ok_or_else(|| anyhow::anyhow!("the app can't read the guide's item"))?;
    let (level, unique) = (a.level(), guide.rarity == "UNIQUE");
    let w = if unique { Default::default() } else { crate::like::wanted(&guide, level, &gd) };
    let tries = crate::like::queries(&guide, &w, level, budget, &gd, &ids, crate::config::trade_session().is_some());
    if tries.is_empty() {
        anyhow::bail!("the guide doesn't say which stats this item needs, so there's nothing to search for");
    }
    let key = a.key.clone().unwrap_or_default();
    let mut worn = Default::default();
    let found = look(
        |listed| {
            let mut all: Found = None;
            for (i, q) in tries.iter().enumerate() {
                match crate::trade::search_fetch(league, &crate::trade::among(q, listed), if unique { PER_SLOT } else { PER_SLOT_DEEP }) {
                    // (the next search is wider: the few this one had are in it as well)
                    Ok((id, total, more)) => {
                        let mut got = all.take().map(|x| x.2).unwrap_or_default();
                        let new: Vec<Value> = more.into_iter().filter(|l| !got.iter().any(|g| g["id"] == l["id"])).collect();
                        got.extend(new);
                        let enough = got.len() >= ENOUGH;
                        all = Some((id, total, got));
                        if enough {
                            break;
                        }
                    }
                    // (the site turned the search down: a simpler one is next)
                    Err(e) if e.to_string().contains("400") && i + 1 < tries.len() => crate::logfile::log(format!("search like the guide's item refused, trying a simpler one: {e:#}")),
                    Err(e) => return Err(e),
                }
            }
            Ok(all)
        },
        |l, url, in_person| {
            let mut b = try_listing(assistant, &key, &a, slot, l, url, league, in_person, &mut worn, true)?;
            // (that it fits the final build goes without saying)
            b.exact.fits = None;
            let l = crate::engine::parse_item(&b.raw, &gd).filter(|_| !unique).map(|it| crate::like::like(&it, &w));
            b.exact.like = l.as_ref().map(|l| l.words());
            Some((b, l.map_or(0, |l| l.has)))
        },
        league,
        true,
    )?
    .ok_or_else(|| anyhow::anyhow!("nothing to search for in this slot"))?;
    let mut buys = found.buys;
    // what makes you stronger first; of those, the most like it
    buys.sort_by(|(x, m), (y, n)| y.kind.is_upgrade().cmp(&x.kind.is_upgrade()).then(n.cmp(m)).then(worth_buying(y, budget).total_cmp(&worth_buying(x, budget))).then(x.total().total_cmp(&y.total())));
    let need = guide.base_data.map(|b| gd.bases[b].req.l).into_iter().chain(guide.req_level).fold(0.0, f64::max);
    Ok(SlotFind {
        slot: slot.to_string(),
        budget,
        total: found.total,
        tried: found.read - found.unpriced,
        buys: buys.into_iter().map(|x| x.0).collect(),
        url: found.url,
        unpriced: found.unpriced,
        key,
        at: Some(std::time::Instant::now()),
        guide: Some(GuideFind {
            from_level: Some(need).filter(|n| unique && *n > level),
            wanted: w.aims.iter().map(|x| x.words()).collect(),
            later: w.later,
        }),
    })
}

/// What an offer is worth buying: its gain, less up to a quarter of it for a price that takes the whole budget. So the strongest one
/// wins, unless another gives nearly as much for clearly less.
fn worth_buying(b: &Buy, budget: f64) -> f64 {
    worth(b.value, b.total(), budget)
}
pub fn worth(value: f64, cost: f64, budget: f64) -> f64 {
    value * (1.0 - 0.25 * (cost / budget.max(1.0)).min(2.0))
}
/// What may be given up at most for one that also fits the finished build: less than what counts as an upgrade, and a tenth of the gain.
const CLOSE: f64 = 0.015;
fn close(best: &Buy, b: &Buy, budget: f64) -> bool {
    let room = CLOSE.min(0.1 * best.value);
    b.value >= best.value - room && worth_buying(b, budget) >= worth_buying(best, budget) - room && b.total() <= best.total() + 0.05 * budget.max(1.0)
}
/// The one to buy first, then those that have something over it, then the rest.
pub fn rank(buys: &mut [Buy], budget: f64) {
    buys.iter_mut().for_each(|b| b.exact.tipped = false);
    buys.sort_by(|x, y| worth_buying(y, budget).total_cmp(&worth_buying(x, budget)).then(x.total().total_cmp(&y.total())));
    // (once, and against the best one: many small steps never add up)
    let tip = buys.first().filter(|b| b.exact.fits.is_none()).and_then(|best| buys.iter().position(|b| b.exact.fits.is_some() && close(best, b, budget)));
    if let Some(i) = tip {
        buys[..=i].rotate_right(1);
        buys[0].exact.tipped = true;
    }
    if let [best, rest @ ..] = buys {
        rest.sort_by_key(|b| Against::of(best, b) == Against::Worse);
    }
}

/// An offer next to the one to buy.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Against {
    Stronger,
    Same,
    Cheaper,
    Damage,
    Tankiness,
    Worse,
}
impl Against {
    fn of(best: &Buy, b: &Buy) -> Against {
        // (less than half a percent is no difference; and of damage and tankiness, only what you'd notice counts)
        if b.value > best.value + 0.005 {
            Against::Stronger
        } else if b.total() < best.total() - 0.05 {
            Against::Cheaper
        } else if b.value > best.value - 0.005 {
            Against::Same
        } else if b.delta.dps_pct >= best.delta.dps_pct + 3.0 {
            Against::Damage
        } else if b.delta.ehp_pct >= best.delta.ehp_pct + 3.0 {
            Against::Tankiness
        } else {
            Against::Worse
        }
    }
}
/// "6 exalted more", "about 2 exalted less, runes included": what `x` costs next to `y`.
fn apart(x: &Buy, y: &Buy) -> String {
    let d = x.total() - y.total();
    let runes = x.exact.extra != y.exact.extra;
    let much = if x.asked.is_none() && y.asked.is_none() && !runes { crate::trade::price_words((d.abs() * 10.0).round() / 10.0, "exalted") } else { crate::prices::about(d.abs()) };
    format!("{much} {}{}", if d < 0.0 { "less" } else { "more" }, if runes { ", runes included" } else { "" })
}
/// Why the first of these (`rank`) is the one to buy. None: there's nothing to choose from.
pub fn why_best(buys: &[Buy]) -> Option<String> {
    let (best, rest) = buys.split_first().filter(|x| !x.1.is_empty())?;
    let top = rest.iter().filter(|b| Against::of(best, b) == Against::Stronger).max_by(|x, y| x.value.total_cmp(&y.value));
    if best.exact.tipped {
        return Some(match top.filter(|t| t.value > best.value + CLOSE && t.total() > best.total() + 0.05) {
            Some(t) => format!("Gives most of what the strongest one does, costs {}, and also fits your final build.", apart(best, t)),
            None => "About as good as the strongest one, and it also fits your final build.".into(),
        });
    }
    Some(match top {
        Some(t) => format!("Gives most of what the strongest one does, and costs {}.", apart(best, t)),
        None if rest.iter().all(|b| b.total() > best.total() - 0.05) => "Makes you strongest overall, and costs the least.".into(),
        None => "Makes you strongest overall. The cheaper ones give clearly less.".into(),
    })
}
/// What another offer has over the one to buy, and what it lacks.
pub fn against(best: &Buy, b: &Buy) -> String {
    let dearer = b.total() > best.total() + 0.05;
    // (the sentences below take for granted that the first one is worth the most now)
    if best.exact.tipped && b.exact.fits.is_none() && !dearer && b.value > best.value - 0.005 {
        let less = if b.total() < best.total() - 0.05 { format!(" and costs {}", apart(b, best)) } else { String::new() };
        let how = if b.value > best.value + 0.005 { "A little stronger now" } else { "Just as good now" };
        return format!("{how}{less}, but the first one also fits your final build.");
    }
    match Against::of(best, b) {
        Against::Stronger => format!("Stronger overall, but costs {}.", apart(b, best)),
        Against::Cheaper => format!("Costs {}, but gives less overall.", apart(b, best)),
        Against::Same if dearer => format!("Just as good, but costs {}.", apart(b, best)),
        Against::Same => "Just as good, for the same price.".into(),
        Against::Damage => format!("More damage, but weaker overall{}.", if dearer { " and costs more" } else { "" }),
        Against::Tankiness => format!("More tankiness, but weaker overall{}.", if dearer { " and costs more" } else { "" }),
        Against::Worse => format!("Weaker, and {}.", if dearer { "costs more" } else { "no cheaper" }),
    }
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
        let key = assistant.analyze_again(req)?.key.clone().unwrap_or_default();
        let Ok(c) = assistant.compare(&key, &u.raw) else { continue };
        if c.error.is_some() {
            continue;
        }
        let Some(v) = drop_verdict(&c, &a) else { continue };
        if !v.kind.is_upgrade() || v.delta.value <= 0.02 {
            continue;
        }
        picks.push(UniquePick { name: u.name, base: u.base, slot: v.slot.clone(), req: u.req, value: v.delta.value, impact: v.impact, kind: v.kind, price: None, listed: 0, url: None });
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
        if b.total() <= left + 1e-9 {
            left -= b.total();
            out.push(b.clone());
        }
    }
    out
}

/// An offer for tests.
#[cfg(test)]
pub(crate) fn made_up(slot: &str, price: f64, value: f64) -> Buy {
    Buy { slot: slot.into(), name: slot.into(), raw: String::new(), price, asked: None, value, delta: Default::default(), impact: String::new(), kind: VerdictKind::Upgrade, whisper: String::new(), seller: String::new(), url: String::new(), seller_url: String::new(), hideout_token: None, whisper_token: None, listing: String::new(), fee: None, in_person: false, again: false, exact: Default::default() }
}

#[cfg(test)]
mod tests {
    use super::{made_up as buy, *};
    #[test]
    fn seller_link_narrows_to_the_listing() {
        let u = seller_url("https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast/abc123", &serde_json::json!("Seller#1234"), &serde_json::json!({ "baseType": "Iron Cap", "ilvl": 23, "extended": { "hashes": { "explicit": [["explicit.stat_1", [0]], ["explicit.stat_2", [1]]] } } }));
        assert!(u.starts_with("https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast?q="));
        let q: Value = serde_json::from_str(&urlencoding::decode(u.split("?q=").nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(q["query"]["type"], "Iron Cap");
        assert_eq!(q["query"]["filters"]["trade_filters"]["filters"]["account"]["input"], "Seller#1234");
        assert_eq!(q["query"]["filters"]["type_filters"]["filters"]["ilvl"], serde_json::json!({ "min": 23, "max": 23 }));
        assert_eq!(q["query"]["stats"][0]["filters"], serde_json::json!([{ "id": "explicit.stat_1" }, { "id": "explicit.stat_2" }]));
        assert_eq!(place(&serde_json::json!({ "name": "For Sale", "x": 4, "y": 3 })).unwrap(), "in the tab \u{201c}For Sale\u{201d}, column 5, row 4");
        assert_eq!(place(&Value::Null), None);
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
    fn one_offer_is_the_one_to_buy() {
        // (price, gain, damage %, tankiness %) → their prices in order, and what is said about each
        let run = |of: &[(f64, f64, f64, f64)]| {
            let mut v: Vec<Buy> = of.iter().map(|x| Buy { delta: crate::assess::Delta { value: x.1, dps_pct: x.2, ehp_pct: x.3, ..Default::default() }, ..buy("Belt", x.0, x.1) }).collect();
            rank(&mut v, 10.0);
            let said: Vec<String> = why_best(&v).into_iter().chain(v.iter().skip(1).map(|b| against(&v[0], b))).collect();
            (v.iter().map(|b| b.price).collect::<Vec<_>>(), said)
        };
        // nearly as good for much less
        assert_eq!(run(&[(9.0, 0.50, 65.0, 0.0), (2.0, 0.47, 60.0, 0.0)]), (vec![2.0, 9.0], vec!["Gives most of what the strongest one does, and costs 7 exalted less.".into(), "Stronger overall, but costs 7 exalted more.".into()]));
        // clearly better is worth its price; one that's only worse comes last, though it gives more than the cheap one
        let (order, said) = run(&[(1.0, 0.10, 10.0, 0.0), (9.5, 0.45, 40.0, 0.0), (8.0, 0.50, 20.0, 37.0), (9.0, 0.20, 5.0, 16.0)]);
        assert_eq!(order, [8.0, 9.5, 1.0, 9.0]);
        assert_eq!(said, ["Makes you strongest overall. The cheaper ones give clearly less.", "More damage, but weaker overall and costs more.", "Costs 7 exalted less, but gives less overall.", "Weaker, and costs more."]);
        // equals: the cheaper one
        assert_eq!(run(&[(3.0, 0.2, 9.0, 0.0), (2.0, 0.2, 9.0, 0.0), (2.0, 0.2, 9.0, 0.0)]).1, ["Makes you strongest overall, and costs the least.", "Just as good, for the same price.", "Just as good, but costs 1 exalted more."]);
        // the same price, but one needs dearer runes
        let mut v = vec![Buy { exact: Exact { extra: 3.5, ..Default::default() }, ..buy("Belt", 1.0, 0.56) }, Buy { exact: Exact { extra: 1.5, ..Default::default() }, ..buy("Belt", 1.0, 0.54) }];
        rank(&mut v, 10.0);
        assert_eq!((why_best(&v).unwrap(), against(&v[0], &v[1])), ("Gives most of what the strongest one does, and costs about 2 exalted less, runes included.".into(), "Stronger overall, but costs about 2 exalted more, runes included.".into()));
        // nothing to choose from
        assert_eq!(run(&[(3.0, 0.2, 9.0, 0.0)]).1, Vec::<String>::new());
        assert_eq!(why_best(&[]), None);
    }
    #[test]
    fn the_final_build_only_decides_between_close_ones() {
        // (price, gain, fits) → order by (price, gain), was one moved up, what is said
        let run = |of: &[(f64, f64, bool)]| {
            let mut v: Vec<Buy> = of.iter().map(|x| Buy { delta: crate::assess::Delta { value: x.1, ..Default::default() }, exact: Exact { fits: x.2.then_some(crate::fits::Fit::Kind), ..Default::default() }, ..buy("Belt", x.0, x.1) }).collect();
            rank(&mut v, 10.0);
            let once: Vec<(f64, f64)> = v.iter().map(|b| (b.price, b.value)).collect();
            rank(&mut v, 10.0);
            assert_eq!(once, v.iter().map(|b| (b.price, b.value)).collect::<Vec<_>>());
            let said: Vec<String> = why_best(&v).into_iter().chain(v.iter().skip(1).map(|b| against(&v[0], b))).collect();
            (once, v[0].exact.tipped, said)
        };
        let (order, tipped, said) = run(&[(2.0, 0.2, false), (2.0, 0.19, true)]);
        assert_eq!((order[0].1, tipped), (0.19, true));
        assert_eq!(said, ["About as good as the strongest one, and it also fits your final build.", "A little stronger now, but the first one also fits your final build."]);
        // clearly worse, small gains, dearer: no
        assert_eq!(run(&[(2.0, 0.2, false), (2.0, 0.17, true)]).0[0].1, 0.2);
        assert_eq!(run(&[(2.0, 0.05, false), (2.0, 0.044, true)]).0[0].1, 0.05);
        assert_eq!(run(&[(2.0, 0.05, false), (2.0, 0.046, true)]).0[0].1, 0.046);
        assert!(!run(&[(2.0, 0.2, false), (3.0, 0.2, true)]).1);
        let (order, _, said) = run(&[(2.0, 0.2, false), (2.4, 0.2, true)]);
        assert_eq!((order[0].0, said[1].as_str()), (2.4, "Just as good now and costs 0.4 exalted less, but the first one also fits your final build."));
        // step by step never goes past the best one
        assert!(!run(&[(2.0, 0.2, false), (2.0, 0.188, false), (2.0, 0.176, true)]).1);
        let (order, _, said) = run(&[(9.0, 0.5, false), (2.0, 0.47, false), (2.0, 0.46, true)]);
        assert_eq!((order[0].1, said[0].as_str()), (0.46, "Gives most of what the strongest one does, costs 7 exalted less, and also fits your final build."));
        // the best one fits anyway: nothing is moved
        assert!(!run(&[(2.0, 0.2, true), (2.0, 0.19, true)]).1);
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
