//! How to make the best of what you wear: for every item what to do to it, in order, each measured with Path of Building on top of
//! what comes before it. Sure things first (runes, quality, an essence), then what takes luck. Nothing is asked of the trade site.
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::BTreeMap;

use crate::assess::{delta, Delta};
use crate::assistant::{Assistant, Request};
use crate::brain::Way;
use crate::craftplan as cp;
use crate::model::Stats;

pub const SLOTS: [&str; 10] = ["Weapon 1", "Weapon 2", "Helmet", "Body Armour", "Gloves", "Boots", "Amulet", "Ring 1", "Ring 2", "Belt"];

/// What things cost together, in Exalted Orbs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    pub known: f64,
    /// some of it has no known price
    pub more: bool,
}
impl Cost {
    pub fn of(ways: &[Way]) -> Cost {
        ways.iter().fold(Cost::default(), |c, w| Cost { known: c.known + w.price.unwrap_or(0.0), more: c.more || w.price.is_none() })
    }
    pub fn plus(self, o: Cost) -> Cost {
        Cost { known: self.known + o.known, more: self.more || o.more }
    }
    /// "about 6 exalted", "over 6 exalted". None: no price is known.
    pub fn words(&self) -> Option<String> {
        (self.known > 0.0).then(|| if self.more { crate::prices::about(self.known).replacen("about ", "over ", 1) } else { crate::prices::about(self.known) })
    }
}
/// One item you wear, and what to do to it.
#[derive(Clone, Debug)]
pub struct Better {
    pub slot: String,
    pub name: String,
    pub plan: cp::Improved,
    /// what the sure part gives, on top of the items before it
    pub gain: Delta,
    pub cost: Cost,
}
#[derive(Clone, Debug, Default)]
pub struct Improve {
    /// the most worthwhile first
    pub items: Vec<Better>,
    /// slots with an item that nothing is worth doing to
    pub nothing: Vec<String>,
    /// slots with one that can't be changed any more (corrupted, mirrored)
    pub locked: Vec<String>,
    /// the sure part of all of them together
    pub gain: Delta,
    pub cost: Cost,
    /// the character it's about (`Analysis::key`)
    pub key: String,
    pub tried: usize,
}

pub fn all(assistant: &Assistant, req: &Request, ssf: bool, market: &cp::Market) -> Result<Improve> {
    let a = assistant.analyze_again(req)?;
    let key = a.key.clone().unwrap_or_default();
    let mut out = Improve { key: key.clone(), ..Default::default() };
    let Some(gd) = assistant.gd.read().unwrap().clone() else { return Ok(out) };
    let _boss = crate::boss::aim(req.boss.as_ref());
    let _aim = crate::maps::aim(a.maps);
    crate::maps::look(&a.you().state.stats);
    let classes: std::collections::HashSet<String> = gd.bases.iter().map(cp::essence_class).collect();
    let essences: Vec<cp::Essence> = crate::model::de_vec(assistant.call_on(&key, "essences", json!({ "classes": classes }))?["essences"].clone())?;
    let mut tried = 0;
    let mut measure = |on: &BTreeMap<String, String>, slot: &str, texts: &[String]| -> Result<Vec<Option<Stats>>> {
        if texts.is_empty() {
            return Ok(vec![]);
        }
        tried += texts.len();
        let cases: Vec<Value> = texts
            .iter()
            .map(|t| {
                let mut items = on.clone();
                items.insert(slot.to_string(), t.clone());
                json!({ "items": items })
            })
            .collect();
        let r = assistant.call_on(&key, "evalPlan", json!({ "cases": cases }))?;
        Ok(r["results"].as_array().into_iter().flatten().map(|v| serde_json::from_value(v.clone()).ok()).collect())
    };
    let worn: Vec<(&str, &crate::model::DetailItem)> = SLOTS.iter().filter_map(|s| Some((*s, a.you().details.items.get(*s)?))).collect();
    let mut one = |on: &BTreeMap<String, String>, now: &Stats, slot: &str, raw: &str| -> Result<Option<cp::Improved>> {
        let q = cp::Ask { gd: &gd, essences: &essences, worn: Some(raw), base: &gd.bases[0], level: a.level(), ssf, market, now, with_target: now, cant_buy: true };
        cp::improve(&q, &mut |t: &[String]| Ok(measure(on, slot, t)?.into_iter().map(|r| r.filter(|r| !crate::brain::breaks(r, now) && crate::boss::holds_up(r, now))).collect()))
    };
    let start = a.you().state.stats.clone();
    // each alone, to know where to begin
    let mut first = vec![];
    for (slot, it) in &worn {
        if cp::locked(&it.raw) {
            out.locked.push(slot.to_string());
            continue;
        }
        match one(&BTreeMap::new(), &start, slot, &it.raw)?.filter(|p| !p.sure.is_empty() || p.luck.is_some()) {
            Some(p) => first.push((*slot, *it, p)),
            None => out.nothing.push(slot.to_string()),
        }
    }
    let alone = |p: &cp::Improved| p.sure.iter().chain(&p.luck).map(|w| cp::score(w, market.budget)).sum::<f64>();
    first.sort_by(|x, y| (y.2.sure.is_empty().cmp(&x.2.sure.is_empty()).reverse()).then(alone(&y.2).total_cmp(&alone(&x.2))));
    // then one after the other: with fire resistance full, the next item gets another rune
    let (mut on, mut now) = (BTreeMap::new(), start.clone());
    for (i, (slot, it, p)) in first.into_iter().enumerate() {
        let p = if i == 0 { Some(p) } else { one(&on, &now, slot, &it.raw)? };
        let Some(p) = p.filter(|p| !p.sure.is_empty() || p.luck.is_some()) else {
            out.nothing.push(slot.to_string());
            continue;
        };
        let (gain, cost) = (delta(&p.stats, &now), Cost::of(&p.sure));
        if !p.sure.is_empty() {
            on.insert(slot.to_string(), p.item.clone());
            now = p.stats.clone();
        }
        out.cost = out.cost.plus(cost);
        out.items.push(Better { slot: slot.to_string(), name: it.summary.display_name(), plan: p, gain, cost });
    }
    out.gain = delta(&now, &start);
    out.tried = tried;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::Cost;
    #[test]
    fn costs_add_up() {
        let c = Cost { known: 6.0, more: false };
        assert_eq!(c.words().as_deref(), Some("about 6 exalted"));
        assert_eq!(c.plus(Cost { known: 0.0, more: true }).words().as_deref(), Some("over 6 exalted"));
        assert_eq!(Cost { known: 0.0, more: true }.words(), None);
    }
}
