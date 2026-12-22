//! What the app remembers about its own advice, per character and target build: what you turned down, what the last plan
//! promised, and how the steps you did turned out.
//!
//! A step's promise and its result are never two different days compared: levels, other items and passives change too. Once a
//! step is done, the character as it is now is measured against itself with that one thing undone (the old item, without
//! those passives, the old gem levels), and for a rare also with the one the plan looked for.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

use crate::assess::{delta, list, Delta};
use crate::assistant::{group_text, Request};
use crate::brain::{main_group, worth, BrainPlan, DeclineWhy, Declined};
use crate::decline::Part;
use crate::model::{Analysis, Details, Gem, Stats};

// ───────── what is kept ─────────

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Memory {
    pub tracks: Vec<Track>,
}
/// A part of the state file that can't be read is empty, it doesn't take the rest of the file with it.
pub fn lenient<'de, D: serde::Deserializer<'de>, T: Default + serde::de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

/// One character with one target build.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Track {
    pub id: String,
    who: String,
    build: String,
    class: String,
    /// pasted, not from the account: its name isn't known, only what it looks like
    pasted: bool,
    /// last used
    at: i64,
    pub declined: Vec<Declined>,
    last: Option<Last>,
    /// in maps: the plan for the other way (`maps::Choice`), if it was on screen for this same character, too
    #[serde(skip_serializing_if = "Option::is_none")]
    other: Option<Last>,
    /// a pasted character has no name to keep its choice in maps under (`road::Trail::choice`)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choice: Option<crate::maps::Choice>,
    /// newest first
    pub results: Vec<Outcome>,
}
/// The last plan, and the character it was made for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Last {
    level: f64,
    nodes: Vec<i64>,
    /// slot → item text
    worn: BTreeMap<String, String>,
    asks: Vec<Ask>,
    /// what it was made for, in maps
    #[serde(skip_serializing_if = "Option::is_none")]
    maps: Option<crate::maps::Maps>,
}

/// One step of a plan: what it changes, from what, and what it promised.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ask {
    /// the step's id
    pub id: String,
    pub title: String,
    pub about: Vec<Part>,
    pub gain: Gain,
    /// passives to take and to refund, and the attribute of the attribute passives among them
    pub add: Vec<i64>,
    pub remove: Vec<i64>,
    pub attr: BTreeMap<i64, String>,
    /// slot → item to put there ("" = take it off), and what was there
    pub items: BTreeMap<String, String>,
    pub was: BTreeMap<String, String>,
    /// the step is about this item and no other
    pub name: Option<String>,
    pub gems: Vec<GemAsk>,
    /// supports to put on `skill`, and the ones that go for them
    pub skill: String,
    pub supports: Vec<String>,
    /// (name, level, quality)
    pub dropped: Vec<(String, f64, f64)>,
    /// when it was first planned; with `id` this names the promise
    pub since: i64,
    /// how much of it was done when it was last reported
    pub told: usize,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GemAsk {
    pub skill: String,
    pub gem: String,
    pub from: f64,
    pub to: f64,
}
/// The parts of a `Delta` that are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gain {
    pub dps: f64,
    pub ehp: f64,
    pub ms: f64,
    pub value: f64,
}
impl From<&Delta> for Gain {
    fn from(d: &Delta) -> Gain {
        Gain { dps: d.dps_pct, ehp: d.ehp_pct, ms: d.ms_pct, value: d.value }
    }
}

/// How a step turned out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Outcome {
    /// which promise: a later look at the same one takes this one's place
    pub key: String,
    pub at: i64,
    pub level: f64,
    /// "Better crossbow"
    pub title: String,
    /// "Promised +96% damage, you got +71%. A weaker roll than the plan looked for."
    pub text: String,
    /// for a rare you found: how much of what the plan looked for it gives, both measured on the same character
    pub fit: Option<f64>,
    /// you've read it
    pub seen: bool,
}

const TRACKS: usize = 12;
const RESULTS: usize = 30;

fn hash(t: &str) -> String {
    use sha1::Digest;
    hex::encode(&sha1::Sha1::digest(t.as_bytes())[..8])
}

impl Memory {
    /// The track `a` belongs to, made if it's a new one. Returns its id. A pasted character has no name: a new paste goes on
    /// with an old one only if it can be the same character a little later.
    pub fn track_for(&mut self, req: &Request, a: &Analysis, now: i64) -> String {
        let (who, build) = req.owner();
        let pasted = req.character_json.is_none();
        let (who, build) = (if pasted { hash(&who) } else { who }, hash(&build));
        let you = a.you();
        let class = you.state.class_name.clone();
        let same = self.tracks.iter().position(|t| t.who == who && t.build == build && t.pasted == pasted);
        let grown = || self.tracks.iter().position(|t| pasted && t.pasted && t.build == build && t.class == class && t.last.as_ref().map_or(false, |l| l.grew_into(&you.details)));
        let i = same.or_else(grown).unwrap_or_else(|| {
            // (the same one with another target build chose already)
            let choice = self.tracks.iter().find(|t| pasted && t.pasted_like(&who, &class, &you.details)).and_then(|t| t.choice);
            self.tracks.push(Track { id: hash(&format!("{who}\n{build}\n{now}")), build, class, pasted, choice, ..Default::default() });
            self.tracks.len() - 1
        });
        let t = &mut self.tracks[i];
        (t.who, t.at) = (who, now);
        t.declined.retain(|d| d.counts(you.details.level.max(you.state.level)));
        let id = t.id.clone();
        self.tracks.sort_by_key(|t| std::cmp::Reverse(t.at));
        self.tracks.truncate(TRACKS);
        id
    }
    /// What a pasted character chose in maps. `now`: what is chosen at the moment, which is its own if no other one was pasted yet.
    pub fn choice_of(&mut self, id: &str, now: Option<crate::maps::Choice>) -> Option<crate::maps::Choice> {
        let first = self.tracks.iter().filter(|t| t.pasted).count() == 1;
        let Some(t) = self.tracks.iter_mut().find(|t| t.id == id) else { return now };
        if first && t.choice.is_none() {
            t.choice = now;
        }
        t.choice
    }
    /// A pasted character chose, whatever target build it has at the moment.
    pub fn choose(&mut self, id: &str, c: crate::maps::Choice, you: &Details) {
        let Some((who, class)) = self.get(Some(id)).map(|t| (t.who.clone(), t.class.clone())) else { return };
        self.tracks.iter_mut().filter(|t| t.id == id || t.pasted_like(&who, &class, you)).for_each(|t| t.choice = Some(c));
    }
    pub fn get(&self, id: Option<&str>) -> Option<&Track> {
        self.tracks.iter().find(|t| Some(t.id.as_str()) == id)
    }
    pub fn get_mut(&mut self, id: Option<&str>) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| Some(t.id.as_str()) == id)
    }
}
impl Last {
    /// Could this be the same character later on? Never lower in level, and most of the tree is still there.
    fn grew_into(&self, d: &Details) -> bool {
        let kept = self.nodes.iter().filter(|n| d.node_ids.contains(n)).count();
        d.level >= self.level && !self.nodes.is_empty() && kept * 5 >= self.nodes.len() * 4
    }
    /// Nothing changed on the character that a step could be about.
    fn still(&self, d: &Details) -> bool {
        self.nodes == d.node_ids && self.worn == worn(d)
    }
}
impl Track {
    /// Pasted, and the same character: the same code, or it can be this one a little earlier.
    fn pasted_like(&self, who: &str, class: &str, d: &Details) -> bool {
        self.pasted && (self.who == who || self.class == class && self.last.as_ref().map_or(false, |l| l.grew_into(d)))
    }
    pub fn turn_down(&mut self, d: Declined) {
        self.declined.retain(|x| x.id != d.id);
        self.declined.insert(0, d);
    }
    pub fn bring_back(&mut self, id: &str) {
        self.declined.retain(|x| x.id != id);
    }
    /// A plan is ready for `a`: what it promises, and how the last one's steps turned out.
    pub fn keep(&mut self, a: &Analysis, p: &BrainPlan, news: Vec<News>, now: i64) {
        let you = &a.you().details;
        let mut asks: Vec<Ask> = p.asks.iter().cloned().map(|x| Ask { since: now, ..x }).collect();
        for old in self.last.take().map(|l| l.asks).unwrap_or_default() {
            let mut old = old;
            if let Some(n) = news.iter().find(|n| n.key == old.key()) {
                old.told = n.done;
            }
            // half done, and still planned: it's one promise until it's finished
            let Some(new) = asks.iter_mut().find(|n| n.id == old.id) else { continue };
            if new.add == old.add && new.items == old.items && new.gems == old.gems && new.supports == old.supports && old.progress(you, &BTreeMap::new()).is_none() {
                new.since = old.since; // nothing happened
            } else if old.goes_on_in(new, you) {
                *new = old;
            }
        }
        for n in news {
            if let Some(o) = n.outcome {
                self.results.retain(|r| r.key != o.key);
                self.results.insert(0, Outcome { at: now, level: a.level(), ..o });
            }
        }
        self.results.truncate(RESULTS);
        self.other = self.other.take().filter(|l| l.still(you));
        self.last = Some(Last { level: a.level(), nodes: you.node_ids.clone(), worn: worn(you), asks, maps: p.maps });
    }
    /// The plan for the other way is on screen now. What was done just before counts for the one that was: both are kept until the
    /// character changes.
    pub fn switch(&mut self, a: &Analysis, p: &BrainPlan, now: i64) {
        let was = self.last.take();
        self.last = self.other.take();
        self.keep(a, p, vec![], now);
        self.other = was;
    }
    #[cfg(test)]
    pub fn last(&self) -> Option<Last> {
        self.last.clone()
    }
    /// The one to show on Home: the newest, for a day, until you've read it.
    pub fn news(&self, now: i64) -> Option<&Outcome> {
        self.results.first().filter(|o| !o.seen && now - o.at < 24 * 3_600_000)
    }
    pub fn luck(&self) -> Option<f64> {
        luck(&self.results.iter().filter_map(|o| o.fit).take(10).collect::<Vec<_>>())
    }
}
fn worn(d: &Details) -> BTreeMap<String, String> {
    d.items.iter().map(|(s, i)| (s.clone(), i.raw.clone())).collect()
}

/// How much of what the plan looks for your finds give, if they're clearly behind: the middle one of at least five, and never
/// less than half, because a few bad finds shouldn't push gear out of the plan.
pub fn luck(fits: &[f64]) -> Option<f64> {
    if fits.len() < 5 {
        return None;
    }
    let mut f = fits.to_vec();
    f.sort_by(|a, b| a.total_cmp(b));
    let mid = f[f.len() / 2];
    (mid < 0.75).then(|| mid.max(0.5))
}
pub fn luck_words(l: f64) -> String {
    format!("The rares you put on so far gave {} what the plan looked for, so gear comes a little later in the order.", if l <= 0.55 { "about half of".to_string() } else { format!("about {:.0}% of", (l * 10.0).round() * 10.0) })
}

// ───────── which steps were done ─────────

struct Progress {
    done: usize,
    of: usize,
    /// `evalPlan` case that undoes it on the character as it is
    back: Value,
    /// the same character with what the plan looked for in place of what it got
    ideal: Option<Value>,
    /// the same item, worked on
    same_item: bool,
}
/// A stat without its numbers: a higher tier of it is still the same stat.
fn stat_kind(l: &str) -> Option<String> {
    static NUMBER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\(?\d[\d.\-–]*\)?").unwrap());
    let text = l.rsplit('}').next().unwrap_or(l).trim();
    (!text.is_empty()).then(|| NUMBER.replace_all(text, "#").into_owned())
}
/// The stats of an item text, after its header and implicits.
fn stats_of(raw: &str) -> Vec<String> {
    let mut l = raw.lines().skip_while(|l| !l.trim().starts_with("Implicits:"));
    let n: usize = l.next().and_then(|x| x.trim().strip_prefix("Implicits:")?.trim().parse().ok()).unwrap_or(0);
    l.skip(n).filter_map(stat_kind).collect()
}
/// Is it the item that was there before, with something done to it? An essence or a Regal Orb gives it another name; its base and the
/// stats it had stay.
fn worked_on(on: &crate::model::DetailItem, was: &str) -> bool {
    let head = |raw: &str| raw.lines().skip(1).take(2).map(String::from).collect::<Vec<_>>();
    let (old, new) = (stats_of(was), stats_of(&on.raw));
    let base = &on.summary.base_name;
    head(&on.raw) == head(was) || (!base.is_empty() && head(was).iter().any(|l| l.contains(base.as_str())) && !old.is_empty() && old.iter().all(|s| new.contains(s)))
}
impl Ask {
    fn key(&self) -> String {
        format!("{}@{}", self.id, self.since)
    }
    /// It asks for a rare: the item measured is a wish.
    pub fn rare(&self) -> bool {
        self.about.iter().any(|p| p.id.starts_with("gear-"))
    }
    /// Currency on the item you wear.
    fn craft(&self) -> bool {
        self.id.starts_with("craft-")
    }
    /// Flasks, charms and jewels aren't among the character's items here, so a step about those alone can't be recognised.
    pub fn can_be_judged(&self) -> bool {
        !(self.gems.is_empty() && self.supports.is_empty() && self.add.is_empty() && self.remove.is_empty()) || self.items.keys().any(|s| !s.starts_with("Jewel "))
    }
    /// How far this step is done on `now`. `before` = what the character wore when it was planned. None = not at all, or
    /// something else happened in its place.
    fn progress(&self, now: &Details, before: &BTreeMap<String, String>) -> Option<Progress> {
        let part = |done: usize, of: usize, back: Value| (done > 0).then_some(Progress { done, of, back, ideal: None, same_item: false });
        if !self.gems.is_empty() {
            let mut groups: BTreeMap<String, Vec<Gem>> = BTreeMap::new();
            let mut done = 0;
            for g in &self.gems {
                let Some(at) = now.groups.iter().find(|x| x.active().map_or(false, |k| k.name == g.skill) && x.gems.iter().any(|y| y.name == g.gem)) else { continue };
                let level = at.gems.iter().find(|y| y.name == g.gem).map_or(0.0, |y| y.level);
                if level <= g.from {
                    continue;
                }
                done += usize::from(level >= g.to);
                let e = groups.entry((at.index as i64).to_string()).or_insert_with(|| at.gems.clone());
                e.iter_mut().filter(|y| y.name == g.gem).for_each(|y| y.level = g.from);
            }
            let texts: BTreeMap<String, String> = groups.into_iter().map(|(k, v)| (k, group_text(&v, None))).collect();
            return part(done, self.gems.len(), json!({ "groups": texts }));
        }
        if !self.supports.is_empty() {
            // (undoing it on another skill would say nothing)
            let g = &now.groups[main_group(now)?];
            g.active().filter(|x| x.name == self.skill)?;
            let new = |x: &&Gem| self.supports.contains(&x.name);
            let done = g.gems.iter().filter(new).count();
            let gone = self.dropped.iter().filter(|d| !g.gems.iter().any(|x| x.name == d.0));
            // the supports that came go, and as many of the old ones come back as fit in
            let mut gems: Vec<Gem> = g.gems.iter().filter(|x| !new(x)).cloned().collect();
            gems.extend(gone.map(|d| Gem { name: d.0.clone(), level: d.1, quality: Some(d.2), support: true, enabled: true, ..Default::default() }));
            return part(done, self.supports.len(), json!({ "groups": { (g.index as i64).to_string(): group_text(&gems, None) } }));
        }
        if !self.add.is_empty() || !self.remove.is_empty() {
            let came: Vec<i64> = self.add.iter().copied().filter(|n| now.node_ids.contains(n)).collect();
            let went: Vec<i64> = self.remove.iter().copied().filter(|n| !now.node_ids.contains(n)).collect();
            let attr: BTreeMap<String, &String> = self.attr.iter().map(|(k, v)| (k.to_string(), v)).collect();
            return part(came.len() + went.len(), self.add.len() + self.remove.len(), json!({ "add": went, "remove": came, "attr": attr }));
        }
        let (slot, want) = self.items.iter().find(|x| !x.1.is_empty())?;
        let on = now.items.get(slot)?;
        let was = self.was.get(slot).cloned().unwrap_or_default();
        // moved over from the other hand
        if on.raw == was || before.values().any(|x| *x == on.raw) || self.name.as_ref().map_or(false, |n| *n != on.summary.display_name()) {
            return None;
        }
        let same_item = worked_on(on, &was);
        if self.craft() && !same_item {
            return None;
        }
        let mut back: BTreeMap<&str, &str> = [(slot.as_str(), was.as_str())].into();
        let mut ideal: BTreeMap<&str, &str> = [(slot.as_str(), want.as_str())].into();
        for (s, raw) in self.items.iter().filter(|x| x.0 != slot) {
            // what had to come off for it goes back on
            if raw.is_empty() && !now.items.contains_key(s) {
                back.insert(s, self.was.get(s).map_or("", |x| x));
            }
            ideal.insert(s, raw);
        }
        // the ring it replaced went to the other hand: both hands as they were
        for other in ["Ring 1", "Ring 2"].iter().filter(|o| slot.starts_with("Ring ") && *o != slot) {
            if !was.is_empty() && now.items.get(*other).map_or(false, |i| i.raw == was) {
                back.insert(other, before.get(*other).map_or("", |x| x));
            }
        }
        // (working on the old one says nothing about how good your finds are)
        Some(Progress { done: 1, of: 1, back: json!({ "items": back, "on": true }), ideal: (self.rare() && !same_item).then(|| json!({ "items": ideal })), same_item })
    }
    /// Started, not finished, and what's left of it is still in the new plan's step.
    fn goes_on_in(&self, new: &Ask, now: &Details) -> bool {
        if !self.items.is_empty() || self.progress(now, &BTreeMap::new()).map_or(true, |p| p.done >= p.of) {
            return false;
        }
        let left: Vec<&i64> = self.add.iter().filter(|n| !now.node_ids.contains(n)).collect();
        let has = |g: &GemAsk| now.groups.iter().flat_map(|x| &x.gems).any(|x| x.name == g.gem && x.level >= g.to);
        let sup = |n: &String| now.groups.iter().flat_map(|x| &x.gems).any(|x| x.name == *n);
        (left.iter().all(|n| new.add.contains(n)) || (!self.add.is_empty() && self.about == new.about))
            && self.remove.iter().filter(|n| now.node_ids.contains(n)).all(|n| new.remove.contains(n))
            && self.gems.iter().filter(|g| !has(g)).all(|g| new.gems.iter().any(|x| x.gem == g.gem))
            && self.supports.iter().filter(|n| !sup(n)).all(|n| new.supports.contains(n))
    }
}

impl Last {
    /// The steps that were done on `now`, at least in part.
    fn done(&self, now: &Details) -> Vec<(usize, &Ask, Progress)> {
        // an item the plan had a step for by name isn't also the find it hoped for in that slot
        let named = |x: &Ask| self.asks.iter().filter_map(|y| y.name.as_ref()).any(|n| x.name.is_none() && x.items.keys().any(|s| now.items.get(s).map_or(false, |i| i.summary.display_name() == *n)));
        // what was done to the item you wear isn't a find for its slot as well
        let crafted = |x: &Ask| !x.craft() && self.asks.iter().any(|y| y.craft() && y.items.keys().any(|s| x.items.contains_key(s)) && y.progress(now, &self.worn).is_some());
        self.asks.iter().enumerate().filter(|(_, x)| !named(x) && !crafted(x)).filter_map(|(i, x)| Some((i, x, x.progress(now, &self.worn)?))).collect()
    }
}

/// What came of looking at one promise again.
pub struct News {
    key: String,
    /// what it's about: the slot, or else the step
    of: String,
    done: usize,
    /// of all of it
    share: f64,
    outcome: Option<Outcome>,
}
/// How the steps done on `a` turned out. In maps you may have followed the plan for either way before the app saw it: a step counts
/// for the promise it fits best.
pub fn judge_all(svc: &crate::service::Services, a: &Analysis, t: &Track) -> anyhow::Result<Vec<News>> {
    let of = |l: &Option<Last>| l.as_ref().map_or(Ok(vec![]), |l| judge(svc, a, l));
    Ok(fitting(of(&t.last)?, of(&t.other)?))
}
fn fitting(mut news: Vec<News>, others: Vec<News>) -> Vec<News> {
    let fit = |n: &News| n.outcome.as_ref().map_or(-1.0, |o| o.fit.unwrap_or(n.share).min(1.0));
    for o in others {
        match news.iter_mut().find(|n| n.of == o.of) {
            // (the promise of the plan on screen is told as well, so it isn't looked at again)
            Some(n) if fit(&o) > fit(n) => n.outcome = o.outcome,
            Some(_) => {}
            None => news.push(o),
        }
    }
    news
}

/// Which steps of the last plan were done on `a`, and what they gave. Needs the engine only when something was.
pub fn judge(svc: &crate::service::Services, a: &Analysis, last: &Last) -> anyhow::Result<Vec<News>> {
    let you = &a.you().details;
    // (in maps a step may have been for a resistance)
    let _maps = crate::maps::aim(last.maps.or(a.maps));
    crate::maps::look(&a.you().state.stats);
    let found = last.done(you);
    // half of it is worth a word; a refund without the new points isn't finished, only worse
    let due: Vec<&(usize, &Ask, Progress)> = found.iter().filter(|(_, x, p)| p.done > x.told && (p.done >= p.of || (x.remove.is_empty() && p.done * 2 >= p.of))).collect();
    if due.is_empty() {
        return Ok(vec![]);
    }
    let cases: Vec<&Value> = due.iter().flat_map(|d| std::iter::once(&d.2.back).chain(&d.2.ideal)).collect();
    let r = svc.assistant.call_on(a.key.as_deref().unwrap_or(""), "evalPlan", json!({ "cases": cases }))?;
    let idle = main_group(you).is_none();
    let read = |v: &Value| v.is_object().then(|| serde_json::from_value::<Stats>(v.clone()).ok()).flatten().map(|s| if idle { crate::brain::without_damage(s) } else { s });
    let now = read(&r["base"]).ok_or_else(|| anyhow::anyhow!("no numbers"))?;
    let mut res = r["results"].as_array().into_iter().flatten().map(read);
    let mut out = vec![];
    for (i, x, p) in due {
        let back = res.next().flatten();
        let ideal = p.ideal.as_ref().and_then(|_| res.next().flatten());
        let outcome = back.and_then(|b| {
            let got = worth(&now, &b);
            // another item that isn't better, or a rune in the old one, isn't what the step was about
            if !x.items.is_empty() && got <= if p.same_item { 0.25 * x.gain.value } else { 0.01 } {
                return None;
            }
            let fit = ideal.map(|i| worth(&i, &b)).filter(|v| *v > 0.01).map(|v| got / v);
            let look = Look {
                got: (&delta(&now, &b)).into(),
                fit,
                done: (p.done, p.of),
                waits: last.asks[..*i].iter().any(|e| !found.iter().any(|f| f.1.id == e.id && f.2.done >= f.2.of)),
                more: last.level != a.level() || found.len() > 1,
            };
            let text = tell(x, &look)?;
            Some(Outcome { key: x.key(), title: short(&x.title), text, fit: fit.map(|f| f.min(1.5)), ..Default::default() })
        });
        let of = x.items.iter().find(|i| !i.1.is_empty()).map_or(&x.id, |i| i.0).clone();
        out.push(News { key: x.key(), of, done: p.done, share: p.done as f64 / p.of.max(1) as f64, outcome });
    }
    Ok(out)
}

// ───────── in words ─────────

struct Look {
    got: Gain,
    fit: Option<f64>,
    done: (usize, usize),
    /// steps before it in the plan aren't done: the promise counted on them
    waits: bool,
    /// other things changed too
    more: bool,
}
/// "Find a better crossbow" → "Better crossbow"
fn short(t: &str) -> String {
    let t = &t.replacen("Find or craft ", "Find ", 1).replacen("Craft ", "Find ", 1);
    if t == "Find a second ring" {
        return "Ring".into(); // it may be the first one you found
    }
    let t = t.strip_prefix("Find a ").or(t.strip_prefix("Find an ")).or(t.strip_prefix("Find ")).or(t.strip_prefix("Get ")).unwrap_or(t);
    crate::assess::cap(t)
}
fn pct(x: f64) -> String {
    format!("{}{:.0}%", if x < -0.5 { "−" } else { "+" }, x.abs())
}
/// The result in one or two sentences. None = the promise wasn't about anything that can be counted.
fn tell(x: &Ask, l: &Look) -> Option<String> {
    let parts = |g: &Gain| [(g.dps, "damage"), (g.ehp, "tankiness"), (g.ms, "movement speed")];
    let p = &x.gain;
    let k = if p.dps >= 1.0 && p.dps >= p.ehp { 0 } else if p.ehp >= 1.0 { 1 } else if p.ms >= 1.0 { 2 } else { return None };
    let ((promised, what), all) = (parts(p)[k], parts(&l.got));
    let got = all[k].0;
    let (done, of) = l.done;
    if done < of {
        let things = if !x.gems.is_empty() { "gems are up" } else if !x.supports.is_empty() { "supports are in" } else { "points are in" };
        return Some(format!("{done} of {of} {things}: {} {what} so far. All of it promised {}.", pct(got), pct(promised)));
    }
    let mut t = format!("Promised {} {what}, ", pct(promised));
    let best = all.iter().enumerate().filter(|(i, v)| *i != k && v.0 >= 1.0).max_by(|a, b| a.1 .0.total_cmp(&b.1 .0)).map(|x| x.1);
    t += &match best.filter(|_| got < 1.0) {
        Some((v, w)) => format!("you got {} {w}", pct(*v)),
        None if got.abs() < 0.5 => format!("you got no more {what}"),
        None => format!("you got {}", pct(got)),
    };
    let lost: Vec<String> = all.iter().enumerate().filter(|(i, v)| (*i != k || (best.is_some() && got < 1.0)) && v.0 <= -5.0).map(|(_, v)| format!("{} {}", pct(v.0), v.1)).collect();
    if !lost.is_empty() {
        t += &format!(" and {}", list(&lost));
    }
    let r = got / promised;
    let near = (got - promised).abs() < 2.0 || (0.85..=1.15).contains(&r);
    let why = match l.fit {
        _ if near => "",
        Some(f) if r < 1.0 && f < 0.85 => "A weaker roll than the plan looked for.",
        Some(_) if r < 1.0 => "On your character as it is now, the one the plan looked for wouldn't give much more.",
        Some(f) if f > 1.15 => "A better roll than the plan looked for.",
        // the plan measures each step on top of the ones before it, this is the step alone
        _ if l.waits => "The promise counted on the steps before it, and not all of them are done.",
        _ if l.more => "Other things about your character changed too, and this is what it gives now.",
        _ => "",
    };
    Some(if why.is_empty() { t + "." } else { format!("{t}. {why}") })
}

/// For the coach: what was turned down, and how earlier advice turned out.
pub fn for_coach(t: &Track) -> String {
    let mut l = vec![];
    if !t.declined.is_empty() {
        l.push("\n# Advice the player turned down (the plan leaves it out; don't suggest it again unless they ask)".to_string());
        l.extend(t.declined.iter().map(declined_line));
    }
    if !t.results.is_empty() {
        l.push("\n# How earlier steps turned out (measured on the character afterwards, each alone)".into());
        l.extend(t.results.iter().take(8).map(|o| format!("- {} (at level {}): {}", o.title, o.level, o.text)));
    }
    if let Some(f) = t.luck() {
        l.push(luck_words(f));
    }
    l.join("\n")
}
pub fn declined_line(d: &Declined) -> String {
    let why = match d.why {
        DeclineWhy::Never => "never, until they bring it back".to_string(),
        DeclineWhy::Later => format!("not now, comes back at level {}", d.level + crate::decline::BACK_AFTER),
        DeclineWhy::CantGet => format!("they can't get it, comes back at level {}", d.level + crate::decline::BACK_AFTER),
    };
    format!("- {} ({why})", d.title)
}

// ───────── self-test (`--selftest --learn`) ─────────

/// Turns every step down in turn, and does every step for real and has it judged, on the character `p` was made for.
pub fn selftest(svc: &crate::service::Services, req: &Request, a: &Analysis, ctx: &crate::brain::Context, p: &BrainPlan) -> usize {
    let mut fails = 0;
    let mut check = |ok: bool, what: String| {
        if !ok {
            println!("FAIL learn: {what}");
            fails += 1;
        }
    };
    for s in &p.steps {
        let whys: &[DeclineWhy] = if s.kind == crate::brain::StepKind::Gear { &[DeclineWhy::Never, DeclineWhy::CantGet] } else { &[DeclineWhy::Never] };
        for why in whys {
            let d = Declined { id: crate::decline::joined(&p.about(s)), title: s.title.clone(), why: *why, at: 0, level: a.level() };
            let no = crate::decline::No::new(std::slice::from_ref(&d));
            let t = std::time::Instant::now();
            match crate::brain::think(svc, req, a, &crate::brain::Context { declined: vec![d.clone()], ..ctx.clone() }) {
                Ok(n) => {
                    println!("without {} ({why:?}, {} ms): {}", d.id, t.elapsed().as_millis(), n.steps.iter().map(|x| format!("{} ({:+.3})", x.title, x.gain.value)).collect::<Vec<_>>().join(" | "));
                    check(n.steps.iter().all(|x| n.about(x).iter().all(|q| !no.has(&q.id))), format!("{} is still planned", d.id));
                    // not to be had isn't not wanted: a sure craft on what you wear stays
                    let sure = s.slot.as_ref().map(|k| format!("craft-{k}")).filter(|c| *why == DeclineWhy::CantGet && s.id != *c && p.steps.iter().any(|x| x.id == *c));
                    check(sure.map_or(true, |c| n.steps.iter().any(|x| x.id == c)), format!("without {} the craft for that slot is gone too", d.id));
                    let mut before = &n.now;
                    for x in &n.steps {
                        check((delta(&x.after, before).value - x.gain.value).abs() < 1e-9, format!("gain of {} without {}", x.id, d.id));
                        before = &x.after;
                    }
                }
                Err(e) => check(false, format!("no plan without {}: {e:#}", d.id)),
            }
        }
    }
    match crate::brain::think(svc, req, a, &crate::brain::Context { luck: Some(0.5), ..ctx.clone() }) {
        Ok(n) => {
            println!("with finds half as good: {}", n.steps.iter().map(|x| format!("{} ({:+.3})", x.title, x.gain.value)).collect::<Vec<_>>().join(" | "));
            let told = n.steps.iter().filter(|x| x.note.as_deref().map_or(false, |t| t.contains(&luck_words(0.5)))).count();
            check(told == usize::from(n.asks.iter().any(|x| x.rare())), format!("the correction is explained {told} times"));
        }
        Err(e) => check(false, format!("no plan with a correction: {e:#}")),
    }
    let you = &a.you().details;
    let last = Last { level: a.level(), nodes: you.node_ids.clone(), worn: worn(you), asks: p.asks.clone(), maps: p.maps };
    let key = a.key.as_deref().unwrap_or("");
    for x in p.asks.iter().filter(|x| x.can_be_judged()) {
        let mut groups: BTreeMap<String, Vec<Gem>> = BTreeMap::new();
        for g in &x.gems {
            for at in you.groups.iter().filter(|k| k.active().map_or(false, |y| y.name == g.skill)) {
                let e = groups.entry((at.index as i64).to_string()).or_insert_with(|| at.gems.clone());
                e.iter_mut().filter(|y| y.name == g.gem).for_each(|y| y.level = g.to);
            }
        }
        if let Some(g) = main_group(you).filter(|_| !x.supports.is_empty()).map(|g| &you.groups[g]) {
            let mut v: Vec<Gem> = g.gems.iter().filter(|y| !x.dropped.iter().any(|d| d.0 == y.name)).cloned().collect();
            v.extend(x.supports.iter().map(|n| Gem { name: n.clone(), level: 1.0, support: true, enabled: true, ..Default::default() }));
            groups.insert((g.index as i64).to_string(), v);
        }
        let texts: BTreeMap<String, String> = groups.iter().map(|(k, v)| (k.clone(), group_text(v, None))).collect();
        let attr: BTreeMap<String, &String> = x.attr.iter().map(|(k, v)| (k.to_string(), v)).collect();
        let case = json!({ "add": x.add, "remove": x.remove, "attr": attr, "items": x.items, "groups": texts });
        // the next points may hang on the ones the respec moved: then both are done
        let first = p.asks.iter().take_while(|y| y.id != x.id).find(|y| !y.remove.is_empty() && !x.add.is_empty());
        let before = first.map_or(json!({}), |y| json!({ "add": y.add, "remove": y.remove, "attr": y.attr }));
        let case = first.map_or(case.clone(), |y| {
            let (add, attr) = ([y.add.clone(), x.add.clone()].concat(), y.attr.iter().chain(&x.attr).collect::<BTreeMap<_, _>>());
            json!({ "add": add, "remove": y.remove, "attr": attr })
        });
        let r = (|| -> anyhow::Result<()> {
            let e = svc.assistant.call_on(key, "evalPlan", json!({ "cases": [before, case] }))?;
            let want = delta(&serde_json::from_value(e["results"][1].clone())?, &serde_json::from_value(e["results"][0].clone())?);
            let st: crate::model::PobState = svc.assistant.pob.call("applyPlan", case.clone())?;
            let details: Details = svc.assistant.pob.call("details", json!({}))?;
            let done = Analysis { you: Some(crate::model::You { state: st, details }), ..a.clone() };
            check(last.done(&done.you().details).len() == 1 + first.iter().count(), format!("{}: exactly this step is recognised", x.id));
            let news = judge(svc, &done, &last)?;
            check(news.len() == 1 + first.iter().count() && news.iter().any(|n| n.key == x.key()), format!("{}: judged", x.id));
            let q = x.progress(&done.you().details, &last.worn).ok_or_else(|| anyhow::anyhow!("not recognised"))?;
            let e = svc.assistant.call_on(key, "evalPlan", json!({ "cases": [q.back] }))?;
            let got = delta(&serde_json::from_value(e["base"].clone())?, &serde_json::from_value(e["results"][0].clone())?);
            // measured from the other side, it's the same difference
            check((got.dps_pct - want.dps_pct).abs() < 0.1 && (got.ehp_pct - want.ehp_pct).abs() < 0.1, format!("{}: {:+.2}% / {:+.2}% forwards, {:+.2}% / {:+.2}% backwards", x.id, want.dps_pct, want.ehp_pct, got.dps_pct, got.ehp_pct));
            match news.iter().find(|n| n.key == x.key()).and_then(|n| n.outcome.as_ref()) {
                Some(o) => println!("done: {}. {} (fit {:?})", o.title, o.text, o.fit),
                None => println!("done: {} (nothing to say)", x.title),
            }
            Ok(())
        })();
        if let Err(e) = r {
            check(false, format!("{}: {e:#}", x.id));
        }
        svc.assistant.reset();
        let _ = svc.assistant.analyze(req);
    }
    // the same character again: nothing was done
    check(judge(svc, a, &last).map_or(false, |n| n.is_empty()), "nothing changed, but something was judged".into());
    println!("learn checks: {}", if fails == 0 { "ok" } else { "FAILED" });
    fails
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DetailItem, Group, ItemSummary, PobState, You};

    fn item(raw: &str) -> DetailItem {
        DetailItem { raw: raw.into(), summary: ItemSummary { name: raw.lines().nth(1).unwrap_or(raw).into(), ..Default::default() } }
    }
    fn gem(name: &str, level: f64, support: bool) -> Gem {
        Gem { name: name.into(), level, support, enabled: true, ..Default::default() }
    }
    fn who() -> Details {
        Details {
            level: 30.0,
            groups: vec![Group { index: 1.0, main: true, enabled: true, gems: vec![gem("Spark", 7.0, false), gem("Fork", 1.0, true)], ..Default::default() }, Group { index: 2.0, enabled: true, gems: vec![gem("Frost Bomb", 5.0, false)], ..Default::default() }],
            node_ids: (1..=10).collect(),
            items: [("Weapon 1", "Rarity: RARE\nOld Wand\nWand"), ("Ring 1", "Rarity: RARE\nLeft\nRing"), ("Ring 2", "Rarity: RARE\nRight\nRing")].iter().map(|(s, r)| (s.to_string(), item(r))).collect(),
            ..Default::default()
        }
    }
    fn analysis(d: Details) -> Analysis {
        Analysis { you: Some(You { state: PobState { level: d.level, class_name: "Witch".into(), ..Default::default() }, details: d }), ..Default::default() }
    }
    fn account(name: &str, plan: &str) -> Request {
        Request { plan: plan.into(), character_json: Some(json!({ "name": name, "class": "Witch1" }).to_string()), ..Default::default() }
    }
    fn gear(slot: &str, was: &str, part: &str) -> Ask {
        Ask {
            id: format!("gear-{slot}"),
            title: "Find a better wand".into(),
            about: vec![Part::new(part, "")],
            gain: Gain { dps: 96.0, value: 0.67, ..Default::default() },
            items: [(slot.to_string(), "wish".to_string())].into(),
            was: [(slot.to_string(), was.to_string())].into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_what_was_asked_for_counts() {
        let (old, mut d) = (who(), who());
        let before = worn(&old);
        let wand = gear("Weapon 1", &before["Weapon 1"], "gear-Weapon 1");
        assert!(wand.progress(&d, &before).is_none());
        d.items.insert("Weapon 1".into(), item("Rarity: RARE\nNew Wand\nWand"));
        let p = wand.progress(&d, &before).unwrap();
        assert_eq!(p.back, json!({ "items": { "Weapon 1": before["Weapon 1"] }, "on": true }));
        assert_eq!(p.ideal, Some(json!({ "items": { "Weapon 1": "wish" } })));
        assert!(!p.same_item);
        // the same wand with a rune in it
        d.items.insert("Weapon 1".into(), item("Rarity: RARE\nOld Wand\nWand\nrune"));
        let p = wand.progress(&d, &before).unwrap();
        assert!(p.same_item && p.ideal.is_none());
        // the plan wanted one certain unique
        let mut unique = gear("Weapon 1", &before["Weapon 1"], "unique-Lifesprig");
        unique.name = Some("Lifesprig".into());
        assert!(unique.progress(&d, &before).is_none());
        d.items.insert("Weapon 1".into(), item("Rarity: UNIQUE\nLifesprig\nWand"));
        assert!(unique.progress(&d, &before).unwrap().ideal.is_none());
        // it was planned by name: it isn't the rare that was to come after it
        let last = Last { worn: before.clone(), asks: vec![unique, wand.clone()], ..Default::default() };
        assert_eq!(last.done(&d).iter().map(|f| f.0).collect::<Vec<_>>(), vec![0]);
    }
    #[test]
    fn a_craft_and_a_find_are_not_the_same() {
        let (old, mut d) = (who(), who());
        let raw = |rarity: &str, name: &str, stats: &str| format!("Rarity: {rarity}\n{name}\nItem Level: 30\nImplicits: 1\n10% increased Fire Damage\n{stats}");
        let was = raw("MAGIC", "Hot Bone Wand of Skill", "{range:0.5}(20-30)% increased Spell Damage");
        let mut last = Last { worn: worn(&old), asks: vec![Ask { id: "craft-Weapon 1".into(), ..gear("Weapon 1", &was, "craft-Weapon 1") }, gear("Weapon 1", &was, "gear-Weapon 1")], ..Default::default() };
        last.worn.insert("Weapon 1".into(), was.clone());
        let mut put = |text: String, base: &str| {
            let mut i = item(&text);
            i.summary.base_name = base.into();
            d.items.insert("Weapon 1".into(), i);
            last.done(&d).iter().map(|f| (f.1.id.clone(), f.2.same_item)).collect::<Vec<_>>()
        };
        // a rune in it, or an essence that made it rare under another name: the craft
        assert_eq!(put(was.clone() + "\nAdds 1 to 9 Fire Damage", "Bone Wand"), [("craft-Weapon 1".to_string(), true)]);
        assert_eq!(put(raw("RARE", "Doom Song\nBone Wand", "35% increased Spell Damage\n+40 to maximum Life"), "Bone Wand"), [("craft-Weapon 1".to_string(), true)]);
        // another wand: the find
        assert_eq!(put(raw("RARE", "Doom Song\nBone Wand", "+40 to maximum Life"), "Bone Wand"), [("gear-Weapon 1".to_string(), false)]);
        assert_eq!(put(raw("RARE", "Doom Song\nAcrid Wand", "35% increased Spell Damage"), "Acrid Wand"), [("gear-Weapon 1".to_string(), false)]);
    }
    #[test]
    fn rings_changing_hands_are_no_find() {
        let (old, mut d) = (who(), who());
        let before = worn(&old);
        let ask = gear("Ring 1", &before["Ring 1"], "gear-Ring 1");
        d.items.insert("Ring 1".into(), item(&before["Ring 2"]));
        d.items.insert("Ring 2".into(), item(&before["Ring 1"]));
        assert!(ask.progress(&d, &before).is_none());
        // a new one on the left, the old left one on the right: undone, both hands are as they were
        d.items.insert("Ring 1".into(), item("Rarity: RARE\nNew\nRing"));
        assert_eq!(ask.progress(&d, &before).unwrap().back, json!({ "items": { "Ring 1": before["Ring 1"], "Ring 2": before["Ring 2"] }, "on": true }));
    }
    #[test]
    fn a_shield_that_came_off_goes_back_on() {
        let (mut old, mut d) = (who(), who());
        old.items.insert("Weapon 2".into(), item("Rarity: RARE\nWall\nShield"));
        let before = worn(&old);
        let mut ask = gear("Weapon 1", &before["Weapon 1"], "gear-Weapon 1");
        ask.items.insert("Weapon 2".into(), String::new());
        ask.was.insert("Weapon 2".into(), before["Weapon 2"].clone());
        d.items.insert("Weapon 1".into(), item("Rarity: RARE\nTall\nStaff"));
        let p = ask.progress(&d, &before).unwrap();
        assert_eq!(p.back, json!({ "items": { "Weapon 1": before["Weapon 1"], "Weapon 2": before["Weapon 2"] }, "on": true }));
        assert_eq!(p.ideal, Some(json!({ "items": { "Weapon 1": "wish", "Weapon 2": "" } })));
    }
    #[test]
    fn gems_passives_and_supports_can_be_half_done() {
        let none = BTreeMap::new();
        let mut d = who();
        let g = |skill: &str, from: f64, to: f64| GemAsk { skill: skill.into(), gem: skill.into(), from, to };
        let gems = Ask { id: "gems".into(), gems: vec![g("Spark", 7.0, 9.0), g("Frost Bomb", 5.0, 8.0)], ..Default::default() };
        assert!(gems.progress(&d, &none).is_none());
        d.groups[0].gems[0].level = 10.0;
        let p = gems.progress(&d, &none).unwrap();
        assert_eq!((p.done, p.of), (1, 2));
        assert_eq!(p.back, json!({ "groups": { "1": "Spark 7/0  1\nFork 1/0  1" } }));

        let points = Ask { id: "points".into(), add: vec![11, 12], ..Default::default() };
        d.node_ids.push(11);
        let p = points.progress(&d, &none).unwrap();
        assert_eq!((p.done, p.of, &p.back["remove"], &p.back["add"]), (1, 2, &json!([11]), &json!([])));
        let respec = Ask { id: "respec".into(), add: vec![11], remove: vec![3], attr: [(3, "Strength".to_string())].into(), ..Default::default() };
        d.node_ids.retain(|n| *n != 3);
        let p = respec.progress(&d, &none).unwrap();
        assert_eq!((p.done, p.of, &p.back["remove"], &p.back["add"], &p.back["attr"]), (2, 2, &json!([11]), &json!([3]), &json!({ "3": "Strength" })));

        let sup = Ask { id: "supports".into(), skill: "Spark".into(), supports: vec!["Pierce".into()], dropped: vec![("Fork".into(), 1.0, 0.0)], ..Default::default() };
        assert!(sup.progress(&d, &none).is_none());
        d.groups[0].gems = vec![gem("Spark", 10.0, false), gem("Pierce", 1.0, true)];
        assert_eq!(sup.progress(&d, &none).unwrap().back, json!({ "groups": { "1": "Spark 10/0  1\nFork 1/0  1" } }));
        // on another main skill it says nothing
        d.groups[0].gems[0].name = "Fireball".into();
        assert!(sup.progress(&d, &none).is_none());
    }
    #[test]
    fn a_promise_stays_one_until_its_kept() {
        let mut t = Track::default();
        let ask = |add: &[i64]| Ask { id: "points".into(), about: vec![Part::new("node-14", "")], add: add.to_vec(), ..Default::default() };
        let plan = |a: Ask| BrainPlan { asks: vec![a], ..Default::default() };
        t.keep(&analysis(who()), &plan(ask(&[11, 12, 13, 14])), vec![], 1);
        // one of the four taken: the new plan asks for the other three
        let mut d = who();
        d.node_ids.push(11);
        t.keep(&analysis(d.clone()), &plan(ask(&[12, 13, 14])), vec![], 2);
        let a = &t.last().unwrap().asks[0];
        assert_eq!((a.since, a.add.len()), (1, 4));
        // two more, reported, then the last one
        d.node_ids.extend([12, 13]);
        let key = a.key();
        let told = News { key: key.clone(), of: String::new(), done: 3, share: 0.75, outcome: Some(Outcome { key: key.clone(), text: "3 of 4".into(), ..Default::default() }) };
        t.keep(&analysis(d.clone()), &plan(ask(&[14])), vec![told], 3);
        assert_eq!((t.last().unwrap().asks[0].told, t.results.len()), (3, 1));
        d.node_ids.push(14);
        let all = News { key: key.clone(), of: String::new(), done: 4, share: 1.0, outcome: Some(Outcome { key, text: "all".into(), ..Default::default() }) };
        t.keep(&analysis(d), &plan(ask(&[20])), vec![all], 4);
        assert_eq!((t.last().unwrap().asks[0].since, t.results.len(), t.results[0].text.as_str()), (4, 1, "all"));
    }
    #[test]
    fn switching_ways_keeps_what_both_promised() {
        let mut t = Track::default();
        let plan = |id: &str| BrainPlan { asks: vec![gear("Ring 1", "Rarity: RARE\nLeft\nRing", id)], ..Default::default() };
        let ids = |t: &Track| [&t.last, &t.other].map(|l| l.as_ref().map(|l| l.asks[0].about[0].id.clone()).unwrap_or_default());
        t.keep(&analysis(who()), &plan("gear-res"), vec![], 1);
        t.switch(&analysis(who()), &plan("gear-dmg"), 2);
        assert_eq!(ids(&t), ["gear-dmg", "gear-res"]);
        // back again: the first promise is still the first
        t.switch(&analysis(who()), &plan("gear-res"), 3);
        assert_eq!((ids(&t), t.last().unwrap().asks[0].since), (["gear-res".to_string(), "gear-dmg".to_string()], 1));
        // planned again for the same character, then for one that wears something new
        t.keep(&analysis(who()), &plan("gear-res"), vec![], 4);
        assert_eq!(ids(&t)[1], "gear-dmg");
        let mut d = who();
        d.items.insert("Ring 1".into(), item("Rarity: RARE\nNew\nRing"));
        t.keep(&analysis(d), &plan("gear-res"), vec![], 5);
        assert_eq!(ids(&t)[1], "");
    }
    #[test]
    fn a_find_counts_for_the_promise_it_fits() {
        let news = |key: &str, of: &str, fit: Option<Option<f64>>| News { key: key.into(), of: of.into(), done: 1, share: 1.0, outcome: fit.map(|fit| Outcome { key: key.into(), fit, ..Default::default() }) };
        let told = |a: Vec<News>, b: Vec<News>| fitting(a, b).into_iter().map(|n| (n.key, n.outcome.map(|o| o.key).unwrap_or_default())).collect::<Vec<_>>();
        let is = |v: &[(&str, &str)]| v.iter().map(|x| (x.0.to_string(), x.1.to_string())).collect::<Vec<_>>();
        // the ring is exactly what the other plan asked for
        assert_eq!(told(vec![news("a", "Ring 1", Some(Some(0.46)))], vec![news("b", "Ring 1", Some(Some(1.0)))]), is(&[("a", "b")]));
        assert_eq!(told(vec![news("a", "Ring 1", Some(Some(1.2)))], vec![news("b", "Ring 1", Some(Some(1.0)))]), is(&[("a", "a")]));
        // only one of them had anything to say, or anything about it
        assert_eq!(told(vec![news("a", "Boots", None)], vec![news("b", "Boots", Some(Some(0.3))), news("c", "Belt", Some(None))]), is(&[("a", "b"), ("c", "c")]));
    }
    #[test]
    fn a_pasted_character_keeps_its_own_choice() {
        use crate::maps::Choice::*;
        let mut m = Memory::default();
        let paste = |t: &str, plan: &str| Request { plan: plan.into(), character: t.into(), ..Default::default() };
        let one = m.track_for(&paste("code 1", "build"), &analysis(who()), 1);
        assert_eq!(m.choice_of(&one, Some(Damage)), Some(Damage));
        m.get_mut(Some(&one)).unwrap().keep(&analysis(who()), &BrainPlan::default(), vec![], 1);
        // someone else is asked, and the first one isn't again, with another build either
        let other = Details { level: 40.0, node_ids: (50..=80).collect(), ..who() };
        let two = m.track_for(&paste("code 2", "build"), &analysis(other), 2);
        assert_eq!(m.choice_of(&two, Some(Damage)), None);
        m.get_mut(Some(&two)).unwrap().choice = Some(Resistances);
        assert_eq!((m.choice_of(&one, Some(Resistances)), m.choice_of(&two, None)), (Some(Damage), Some(Resistances)));
        let later = m.track_for(&paste("code 1", "build 2"), &analysis(who()), 3);
        assert_eq!(m.choice_of(&later, None), Some(Damage));
        // it changes its mind there: back to the first build that counts, too, and the other one keeps its own
        m.choose(&later, Resistances, &who());
        assert_eq!([&later, &one].map(|t| m.choice_of(t, None)), [Some(Resistances); 2]);
        m.choose(&one, Damage, &who());
        assert_eq!([&later, &one, &two].map(|t| m.choice_of(t, None)), [Some(Damage), Some(Damage), Some(Resistances)]);
    }
    #[test]
    fn what_a_result_says() {
        let x = gear("Weapon 1", "", "gear-Weapon 1");
        let look = |dps: f64, ehp: f64, fit: Option<f64>, waits: bool| Look { got: Gain { dps, ehp, ..Default::default() }, fit, done: (1, 1), waits, more: false };
        let say = |l: Look| tell(&x, &l).unwrap();
        assert_eq!(short("Find a better crossbow"), "Better crossbow");
        assert_eq!(["Find or craft a better ring than Golem Grasp", "Find or craft boots", "Find or craft a second ring", "Craft a better belt", "Craft a second ring"].map(short), ["Better ring than Golem Grasp", "Boots", "Ring", "Better belt", "Ring"]);
        assert_eq!(say(look(71.0, 0.0, Some(0.8), false)), "Promised +96% damage, you got +71%. A weaker roll than the plan looked for.");
        assert_eq!(say(look(94.0, -12.0, Some(0.8), false)), "Promised +96% damage, you got +94% and −12% tankiness.");
        // the item is as good as the wish: the character is what differs
        assert!(say(look(60.0, 0.0, Some(1.0), true)).ends_with("wouldn't give much more."));
        assert!(say(look(150.0, 0.0, Some(1.0), true)).ends_with("not all of them are done."));
        assert_eq!(say(look(0.0, 30.0, Some(0.4), false)), "Promised +96% damage, you got +30% tankiness. A weaker roll than the plan looked for.");
        let half = Ask { gems: vec![Default::default(); 6], ..x.clone() };
        assert_eq!(tell(&half, &Look { done: (3, 6), ..look(40.0, 0.0, None, false) }).unwrap(), "3 of 6 gems are up: +40% damage so far. All of it promised +96%.");
        // nothing that can be counted
        assert!(tell(&Ask::default(), &look(5.0, 0.0, None, false)).is_none());
    }
    #[test]
    fn bad_luck_needs_a_few_finds_and_has_a_floor() {
        assert_eq!(luck(&[0.1; 4]), None);
        assert_eq!(luck(&[0.1; 5]), Some(0.5));
        assert_eq!(luck(&[0.6, 0.6, 0.7, 0.2, 1.4]), Some(0.6));
        assert_eq!(luck(&[0.8, 0.9, 0.3, 0.8, 0.7]), None);
        assert!(luck_words(0.6).contains("about 60% of what"));
    }
    #[test]
    fn everyone_has_their_own() {
        let mut m = Memory::default();
        let a = analysis(who());
        let ann = m.track_for(&account("Ann", "build"), &a, 1);
        assert_eq!(m.track_for(&account("Ann", "build"), &a, 2), ann);
        assert_ne!(m.track_for(&account("Bob", "build"), &a, 3), ann);
        assert_ne!(m.track_for(&account("Ann", "other"), &a, 4), ann);
        let d = |why, level| Declined { id: "gems".into(), title: String::new(), why, at: 0, level };
        m.get_mut(Some(&ann)).unwrap().turn_down(d(DeclineWhy::Later, 28.0));
        assert_eq!(m.track_for(&account("Ann", "build"), &a, 5), ann);
        assert_eq!(m.get(Some(&ann)).unwrap().declined.len(), 1);
        let up = analysis(Details { level: 31.0, ..who() });
        m.track_for(&account("Ann", "build"), &up, 6);
        assert!(m.get(Some(&ann)).unwrap().declined.is_empty()); // three levels later
        assert!(m.get(None).is_none());
    }
    #[test]
    fn a_pasted_character_is_known_by_its_looks() {
        let mut m = Memory::default();
        let paste = |t: &str| Request { plan: "build".into(), character: t.into(), ..Default::default() };
        let one = m.track_for(&paste("code 1"), &analysis(who()), 1);
        m.get_mut(Some(&one)).unwrap().keep(&analysis(who()), &BrainPlan::default(), vec![], 1);
        let later = Details { level: 33.0, node_ids: (1..=14).collect(), ..who() };
        assert_eq!(m.track_for(&paste("code 2"), &analysis(later), 2), one);
        // lower in level, or another tree: someone else
        assert_ne!(m.track_for(&paste("code 3"), &analysis(Details { level: 12.0, ..who() }), 3), one);
        assert_ne!(m.track_for(&paste("code 4"), &analysis(Details { level: 40.0, node_ids: (50..=80).collect(), ..who() }), 4), one);
    }
    #[test]
    fn old_and_odd_state_files_load() {
        let st: crate::config::AppState = serde_json::from_str(r#"{"act":"3","planLabel":"x"}"#).unwrap();
        assert!(st.learn.tracks.is_empty());
        let st: crate::config::AppState = serde_json::from_str(r#"{"act":"3","learn":{"tracks":[{"declined":[{"why":"someday"}]}]}}"#).unwrap();
        assert_eq!((st.act.as_str(), st.learn.tracks.len()), ("3", 0));
        let mut m = Memory::default();
        let id = m.track_for(&account("Ann", ""), &analysis(who()), 1);
        let asks = vec![Ask { attr: [(3, "Strength".to_string())].into(), ..gear("Weapon 1", "x", "gear-Weapon 1") }];
        m.get_mut(Some(&id)).unwrap().keep(&analysis(who()), &BrainPlan { asks, ..Default::default() }, vec![], 9);
        let st = crate::config::AppState { learn: m.clone(), ..Default::default() };
        let back: crate::config::AppState = serde_json::from_str(&serde_json::to_string(&st).unwrap()).unwrap();
        assert_eq!(back.learn, m);
    }
}
