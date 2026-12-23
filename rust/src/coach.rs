//! Tools the chat coach can call: each one runs Path of Building on your character and returns measured numbers.
use serde_json::{json, Value};
use std::sync::Arc;

use crate::assess::{delta, summary};
use crate::assistant::{group_text, Request};
use crate::model::{Analysis, CompareResult, EvalGroups, Gem, NodeImpact};
use crate::service::Services;

/// Analyse (cached) and run `f` against that character; re-analyse once if PoB had moved on to another build.
fn with_character<T>(svc: &Services, req: &Request, f: impl Fn(&Arc<Analysis>) -> anyhow::Result<T>) -> anyhow::Result<T> {
    for _ in 0..2 {
        let a = svc.assistant.analyze(req)?;
        match f(&a) {
            Err(e) if e.to_string() == "stale" => {
                *svc.assistant.last.lock().unwrap() = None;
                continue;
            }
            r => return r,
        }
    }
    anyhow::bail!("Path of Building is busy — try again.")
}

pub fn run_tool(svc: &Services, req: &Request, name: &str, input: &Value) -> String {
    let r = match name {
        "try_item" => try_item(svc, req, input["item_text"].as_str().unwrap_or("")),
        "try_supports" => try_supports(svc, req, &input["supports"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<String>>()).unwrap_or_default()),
        "try_passive" => try_passive(svc, req, input["notable"].as_str().unwrap_or("")),
        "stat_values" => stat_values(svc, req),
        "current_plan" => current_plan(svc, req),
        "what_if" => what_if(svc, req, input),
        "turn_down" => turn_down(svc, req, input["step"].as_str().unwrap_or(""), input["why"].as_str().unwrap_or("")),
        "bring_back" => bring_back(svc, req, input["what"].as_str().unwrap_or("")),
        _ => Err(anyhow::anyhow!("unknown tool")),
    };
    match r {
        Ok(t) => t,
        Err(e) => format!("Error: {e:#}"),
    }
}

fn try_item(svc: &Services, req: &Request, raw: &str) -> anyhow::Result<String> {
    if raw.trim().is_empty() {
        anyhow::bail!("empty item text");
    }
    let (c, flask): (CompareResult, _) = with_character(svc, req, |a| {
        let c: CompareResult = svc.assistant.compare(a.key.as_deref().unwrap_or(""), raw)?;
        let flask = crate::flask::check(&c.item, raw, a, svc.assistant.misc().ok().as_deref());
        Ok((c, flask))
    })?;
    if let Some(e) = c.error {
        anyhow::bail!(e);
    }
    let mut lines = vec![format!("Item: {} ({}), needs level {}", c.item.display_name(), c.item.base_name, c.item.req.level)];
    if let Some(f) = flask {
        // (damage and tankiness say nothing about these)
        lines.push(format!("{} All in all: {}. {}", f.line, f.impact(), f.notes.join(" ")));
        return Ok(lines.join("\n"));
    }
    for r in &c.results {
        lines.push(format!(
            "In {}{} replacing {}: {}",
            r.slot,
            if r.valid { "" } else { " (can't be used there)" },
            r.current.as_ref().map(|x| x.display_name()).unwrap_or_else(|| "nothing".into()),
            summary(&delta(&r.stats, &c.base))
        ));
    }
    Ok(lines.join("\n"))
}

fn try_supports(svc: &Services, req: &Request, supports: &[String]) -> anyhow::Result<String> {
    with_character(svc, req, |a| {
        let you = a.you();
        let g = you.details.groups.iter().find(|g| g.main).or(you.details.groups.first()).ok_or_else(|| anyhow::anyhow!("no main skill"))?;
        let active = g.active().ok_or_else(|| anyhow::anyhow!("no main skill"))?.clone();
        let mut new = vec![active.clone()];
        new.extend(supports.iter().map(|n| Gem { name: n.clone(), level: 1.0, support: true, enabled: true, ..Default::default() }));
        let ev: EvalGroups = serde_json::from_value(svc.assistant.call_on(a.key.as_deref().unwrap_or(""), "evalGroups", json!({ "texts": [group_text(&g.gems, None), group_text(&new, None)] }))?)?;
        match (ev.results.first(), ev.results.get(1)) {
            (Some(Some(b)), Some(Some(n))) => Ok(format!(
                "{} with {} (instead of {}): {}",
                active.name,
                supports.join(", "),
                g.gems.iter().filter(|x| x.support).map(|x| x.name.clone()).collect::<Vec<_>>().join(", "),
                summary(&delta(n, b))
            )),
            _ => anyhow::bail!("Path of Building didn't accept that support setup (check the gem names)."),
        }
    })
}

fn try_passive(svc: &Services, req: &Request, notable: &str) -> anyhow::Result<String> {
    let tree = svc.assistant.tree_layout()?;
    let want = notable.trim().to_lowercase();
    let node = tree
        .nodes
        .iter()
        .filter(|n| n.name.to_lowercase() == want)
        .min_by_key(|n| if n.t == "Notable" { 0 } else { 1 })
        .ok_or_else(|| anyhow::anyhow!("No passive called \"{notable}\"."))?
        .clone();
    with_character(svc, req, |a| {
        let ni: NodeImpact = serde_json::from_value(svc.assistant.call_on(a.key.as_deref().unwrap_or(""), "nodeImpact", json!({ "add": [node.id], "remove": [] }))?)?;
        let k = node.id.to_string();
        let st = ni.path_stats.get(&k).or(ni.add.get(&k)).ok_or_else(|| anyhow::anyhow!("Path of Building couldn't path to it"))?;
        Ok(format!(
            "{} ({}): {} point{} away; with the path: {}",
            node.name,
            node.sd.join("; "),
            ni.path.get(&k).copied().unwrap_or(1.0),
            if ni.path.get(&k).copied().unwrap_or(1.0) == 1.0 { "" } else { "s" },
            summary(&delta(st, &ni.base))
        ))
    })
}

fn stat_values(svc: &Services, req: &Request) -> anyhow::Result<String> {
    let a = svc.assistant.analyze(req)?;
    Ok(crate::assess::stat_values(&a).iter().map(|(sv, d)| format!("{} → {} (rolls on: {})", sv.roll_text, summary(d), sv.slots.join(", "))).collect::<Vec<_>>().join("\n"))
}

/// The assistant's ordered plan (the one on the Home page); worked out now if it isn't ready.
fn current_plan(svc: &Services, req: &Request) -> anyhow::Result<String> {
    with_character(svc, req, |a| {
        if let Some(p) = crate::brain::latest(a.key.as_deref()) {
            return Ok(crate::brain::plan_text(&p));
        }
        // (the app may be working on it right now: the same question then, with what was turned down)
        let ctx = crate::brain::asked(a.key.as_deref()).unwrap_or_else(|| crate::brain::Context {
            unspent: crate::journey::points_check(a, &req.act, &Default::default()).map_or(0, |p| p.unspent),
            boss: req.boss.clone(),
            gold_per_point: svc.assistant.misc().map_or(0.0, |m| m.gold_per_point(a.level())),
            ..Default::default()
        });
        Ok(crate::brain::plan_text(&crate::brain::think(svc, req, a, &ctx)?))
    })
}

fn what_if(svc: &Services, req: &Request, input: &Value) -> anyhow::Result<String> {
    let texts = |k: &str| -> Vec<String> { input[k].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect() };
    let items: Vec<(String, String)> = input["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| Some((x["slot"].as_str().unwrap_or("").to_string(), x["item_text"].as_str().or(x.as_str())?.to_string())))
        .filter(|x| !x.1.trim().is_empty())
        .collect();
    let supports = input["supports"].is_array().then(|| texts("supports")).filter(|s| !s.is_empty());
    with_character(svc, req, |a| crate::brain::what_if(svc, a, &texts("passives"), &texts("refund"), &items, supports.as_deref()))
}

/// The coach turned something down or brought it back for the player. The app keeps it and plans again.
#[derive(Clone, Debug)]
pub struct AdviceChange {
    pub owner: (String, String),
    pub down: Option<crate::brain::Declined>,
    pub back: Option<String>,
}

/// The one thing among `names` that `text` means: the same words, or else words only it has.
fn meant(text: &str, names: &[String]) -> Option<usize> {
    let t = text.trim().to_lowercase();
    if t.is_empty() {
        return None;
    }
    let low: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    low.iter().position(|n| *n == t).or_else(|| {
        let hits: Vec<usize> = (0..low.len()).filter(|i| low[*i].contains(&t) || t.contains(&low[*i])).collect();
        (hits.len() == 1).then(|| hits[0])
    })
}

fn turn_down(svc: &Services, req: &Request, step: &str, why: &str) -> anyhow::Result<String> {
    use crate::brain::{asked, latest, plan_text, think, DeclineWhy, Declined};
    use crate::decline::{joined, Part};
    let why = match why {
        "never" => DeclineWhy::Never,
        "cant_get" => DeclineWhy::CantGet,
        _ => DeclineWhy::Later,
    };
    with_character(svc, req, |a| {
        let (Some(p), Some(mut ctx)) = (latest(a.key.as_deref()), asked(a.key.as_deref())) else { anyhow::bail!("The plan isn't ready yet. Call current_plan first.") };
        // whole steps, and what several-part steps are made of
        let mut all: Vec<(Vec<Part>, String)> = p.steps.iter().map(|s| (p.about(s), s.title.clone())).collect();
        all.extend(p.steps.iter().map(|s| p.about(s)).filter(|x| x.len() > 1).flatten().map(|x| (vec![x.clone()], x.title)));
        let names: Vec<String> = all.iter().map(|x| x.1.clone()).collect();
        let i = meant(step, &names).ok_or_else(|| anyhow::anyhow!("No step or part called \"{step}\". There is: {}.", names.join("; ")))?;
        let (parts, title) = &all[i];
        let d = Declined { id: joined(parts), title: title.clone(), why, at: crate::account::now_ms(), level: a.level() };
        ctx.declined.retain(|x| x.id != d.id);
        ctx.declined.push(d.clone());
        let new = think(svc, req, a, &ctx)?;
        svc.emit(crate::service::Event::Advice(AdviceChange { owner: req.owner(), down: Some(d), back: None }));
        Ok(format!("Turned down: {title}. The plan without it:\n{}", plan_text(&new)))
    })
}

fn bring_back(svc: &Services, req: &Request, what: &str) -> anyhow::Result<String> {
    use crate::brain::{asked, plan_text, think};
    with_character(svc, req, |a| {
        let mut ctx = asked(a.key.as_deref()).ok_or_else(|| anyhow::anyhow!("The plan isn't ready yet. Call current_plan first."))?;
        if ctx.declined.is_empty() {
            anyhow::bail!("Nothing is turned down.");
        }
        let names: Vec<String> = ctx.declined.iter().map(|d| d.title.clone()).collect();
        let i = meant(what, &names).ok_or_else(|| anyhow::anyhow!("\"{what}\" isn't turned down. These are: {}.", names.join("; ")))?;
        let d = ctx.declined.remove(i);
        let new = think(svc, req, a, &ctx)?;
        svc.emit(crate::service::Event::Advice(AdviceChange { owner: req.owner(), down: None, back: Some(d.id) }));
        Ok(format!("Back in the plan: {}. The plan now:\n{}", d.title, plan_text(&new)))
    })
}

#[cfg(test)]
mod tests {
    use super::meant;
    #[test]
    fn a_name_is_only_taken_when_its_clear() {
        let n: Vec<String> = ["Find a better crossbow", "Level up 2 gems", "Level up Spark", "Find a better ring than Doom Loop", "Find a better ring than Gale Band"].iter().map(|x| x.to_string()).collect();
        assert_eq!(meant("find a better crossbow", &n), Some(0));
        assert_eq!(meant("crossbow", &n), Some(0));
        assert_eq!(meant("Spark", &n), Some(2));
        assert_eq!(meant("ring", &n), None);
        assert_eq!(meant("Gale Band", &n), Some(4));
        assert_eq!(meant("", &n), None);
    }
}
