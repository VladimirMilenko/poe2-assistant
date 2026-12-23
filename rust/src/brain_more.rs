//! What the plan covers besides gems, gear and ordinary passives: ascendancy points, jewels, passives that count for one
//! weapon set only, charms and flasks. Same rules as brain.rs: everything is measured on top of what's settled so far, and
//! what Path of Building can't measure says so instead of claiming nothing.
use super::*;
use crate::model::ItemSummary;

// ───────── what the bridge tells (`coverInfo`) ─────────

#[derive(Clone, Debug, Default, Deserialize)]
pub(super) struct Cover {
    /// the character's ascendancy; without one, all of its class
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    ascendancies: Vec<Ascendancy>,
    /// passives taken in weapon set 1 and in weapon set 2
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    sets: Vec<f64>,
    /// the weapon set the main skill uses
    #[serde(default, deserialize_with = "crate::model::de_num")]
    set: f64,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    sockets: Vec<Socket>,
}
#[derive(Clone, Debug, Default, Deserialize)]
struct Ascendancy {
    #[serde(default, deserialize_with = "crate::model::de_str")]
    name: String,
    #[serde(default)]
    own: bool,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    nodes: Vec<ANode>,
}
#[derive(Clone, Debug, Default, Deserialize)]
struct ANode {
    #[serde(deserialize_with = "crate::model::de_id")]
    id: i64,
    #[serde(default, deserialize_with = "crate::model::de_str")]
    name: String,
    #[serde(default, rename = "type", deserialize_with = "crate::model::de_str")]
    ty: String,
    #[serde(default, deserialize_with = "crate::model::de_ids")]
    links: Vec<i64>,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    sd: Vec<String>,
    #[serde(default)]
    alloc: bool,
    #[serde(default, deserialize_with = "crate::model::de_num")]
    cost: f64,
    #[serde(default)]
    partial: bool,
    /// what you can choose on it
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    choices: Vec<Choice>,
    /// one of several that come with the passive before it: only one can be taken
    #[serde(default)]
    pick: bool,
    /// passives that have to be there first
    #[serde(default, deserialize_with = "crate::model::de_ids")]
    needs: Vec<i64>,
}
#[derive(Clone, Debug, Default, Deserialize)]
struct Choice {
    #[serde(default, deserialize_with = "crate::model::de_str")]
    name: String,
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    sd: Vec<String>,
    #[serde(default)]
    partial: bool,
}
#[derive(Clone, Debug, Default, Deserialize)]
struct Socket {
    #[serde(deserialize_with = "crate::model::de_id")]
    id: i64,
    #[serde(default)]
    item: Option<ItemSummary>,
    /// takes only some jewels
    #[serde(default)]
    special: bool,
}

pub(super) fn load(lab: &Lab) -> anyhow::Result<Cover> {
    Ok(serde_json::from_value(lab.ask("coverInfo", json!({}))?)?)
}

// ───────── ascendancy ─────────

/// Points a full ascendancy has, and how many each trial step gives.
const ASC_MAX: usize = 8;
const ASC_STEP: usize = 2;

/// A way to spend ascendancy points, in the order to take them.
#[derive(Clone, Debug, Default, PartialEq)]
struct Path {
    add: Vec<i64>,
    choice: BTreeMap<i64, String>,
}
impl Path {
    fn change(&self) -> Change {
        Change { add: self.add.clone(), choice: self.choice.clone(), ..Default::default() }
    }
}
impl Ascendancy {
    fn get(&self, id: i64) -> Option<&ANode> {
        self.nodes.iter().find(|n| n.id == id)
    }
    fn spent(&self) -> usize {
        self.nodes.iter().filter(|n| n.alloc && n.cost > 0.0 && n.ty != "AscendClassStart").count()
    }
    fn linked(&self, n: &ANode, o: &ANode) -> bool {
        n.links.contains(&o.id) || o.links.contains(&n.id)
    }
    /// Every way to spend exactly `points`, each set of passives once per choice made on it. An ascendancy is small enough to
    /// look at all of them.
    fn paths(&self, points: usize) -> Vec<Path> {
        let have: HashSet<i64> = self.nodes.iter().filter(|n| n.alloc || n.ty == "AscendClassStart").map(|n| n.id).collect();
        let mut layer = vec![Path::default()];
        for _ in 0..points {
            let mut next: Vec<Path> = vec![];
            let mut seen: HashSet<(Vec<i64>, Vec<String>)> = HashSet::new();
            for p in &layer {
                let has = |i: &i64| have.contains(i) || p.add.contains(i);
                for n in self.nodes.iter().filter(|n| n.cost > 0.0 && !n.pick && !has(&n.id) && n.needs.iter().all(has)) {
                    if !self.nodes.iter().any(|o| has(&o.id) && self.linked(n, o)) {
                        continue;
                    }
                    for q in self.take(p, n) {
                        let mut key = q.add.clone();
                        key.sort_unstable();
                        if seen.insert((key, q.choice.values().cloned().collect())) {
                            next.push(q);
                        }
                    }
                }
            }
            layer = next;
        }
        layer
    }
    /// `p` and then `n`, once for every choice it offers.
    fn take(&self, p: &Path, n: &ANode) -> Vec<Path> {
        let mut with = p.clone();
        with.add.push(n.id);
        let mut out: Vec<Path> = vec![];
        for c in &n.choices {
            let mut q = with.clone();
            q.choice.insert(n.id, c.name.clone());
            out.push(q);
        }
        for o in self.nodes.iter().filter(|o| o.pick && self.linked(n, o)) {
            let mut q = with.clone();
            q.add.push(o.id);
            out.push(q);
        }
        if out.is_empty() { vec![with] } else { out }
    }
    /// What a passive says once the choice is made, and whether Path of Building misses some of it.
    fn says(&self, id: i64, choice: Option<&String>) -> (Vec<String>, bool) {
        let Some(n) = self.get(id) else { return (vec![], false) };
        let c = choice.and_then(|c| n.choices.iter().find(|x| x.name == *c));
        let sd = c.map_or_else(|| n.sd.clone(), |c| c.sd.clone());
        let hidden = c.map_or(n.partial, |c| c.partial);
        (sd, hidden)
    }
    fn big(&self, id: i64) -> bool {
        self.get(id).map_or(false, |n| n.ty != "Normal" || n.pick)
    }
    /// The name to call a passive by: the choice, where there is one.
    fn call(&self, p: &Path, id: i64) -> String {
        p.choice.get(&id).cloned().or_else(|| self.get(id).map(|n| n.name.clone())).unwrap_or_default()
    }
    /// The passive a path is about: its last big one.
    fn goal(&self, p: &Path) -> Option<i64> {
        p.add.iter().rev().copied().find(|i| self.big(*i)).or(p.add.last().copied())
    }
    /// The small passives of a path.
    fn on_the_way(&self, p: &Path) -> Vec<i64> {
        p.add.iter().copied().filter(|i| !self.big(*i)).collect()
    }
    fn has_big(&self, p: &Path) -> bool {
        p.add.iter().any(|i| self.big(*i))
    }
    /// "Take Pitiless Killer (Culling Strike)"
    fn take_lines(&self, p: &Path) -> Vec<String> {
        let line = |i: &i64| {
            let name = self.get(*i).map(|n| n.name.clone()).unwrap_or_default();
            let (sd, _) = self.says(*i, p.choice.get(i));
            match p.choice.get(i) {
                Some(c) => format!("Take {name} and choose {c} ({})", stats_text(&sd)),
                None if self.big(*i) && !sd.is_empty() => format!("Take {name} ({})", stats_text(&sd)),
                None => format!("Take {name}"),
            }
        };
        p.add.iter().map(line).collect()
    }
}
fn gives_skill(sd: &[String]) -> bool {
    sd.iter().any(|l| l.starts_with("Grants Skill"))
}

/// Ascendancy points the character has for sure and hasn't spent. The game doesn't tell; but they come in pairs, the first
/// with the ascendancy itself.
fn asc_unspent(spent: usize) -> usize {
    match spent {
        0 => ASC_STEP,
        n if n < ASC_MAX => n % ASC_STEP,
        _ => 0,
    }
}
/// The level of the trial that usually gives the points after `spent`.
fn trial_level(spent: usize) -> f64 {
    match spent {
        0 | 1 => 22.0,
        2 | 3 => 36.0,
        4 | 5 => 60.0,
        _ => 75.0,
    }
}
/// "take the Trial of Chaos, in act 3"
fn trial_words(spent: usize) -> String {
    match spent {
        0 | 1 => "take the Trial of the Sekhemas, in act 2".into(),
        2 | 3 => "take the Trial of Chaos, in act 3".into(),
        n => format!("take a trial of level {:.0} or higher", trial_level(n)),
    }
}
fn asc_points(n: usize) -> String {
    format!("{n} ascendancy point{}", if n == 1 { "" } else { "s" })
}

struct Tried {
    path: Path,
    after: Stats,
    value: f64,
    /// how much of that comes from the passive it's about, not from the small ones on the way
    own: f64,
    /// part of what it does isn't in the number
    hidden: bool,
}
/// Less than this from an ascendancy's big passive isn't what the points are for: it says little next to the ones without a number.
const ASC_CLEAR: f64 = 0.05;
fn try_paths(lab: &mut Lab, on: &Change, now: &Stats, asc: &Ascendancy, paths: Vec<Path>) -> anyhow::Result<Vec<Tried>> {
    let mut ways: Vec<Vec<i64>> = paths.iter().map(|p| asc.on_the_way(p)).collect();
    ways.sort_unstable();
    ways.dedup();
    let cases: Vec<Change> = paths.iter().map(|p| p.change()).chain(ways.iter().map(|w| Change { add: w.clone(), ..Default::default() })).collect();
    let mut res = lab.measure(on, &cases)?;
    let small: HashMap<Vec<i64>, f64> = ways.into_iter().zip(res.split_off(paths.len())).map(|(w, r)| (w, r.map_or(0.0, |r| worth(&r, now)))).collect();
    let mut out = vec![];
    for (path, r) in paths.into_iter().zip(res) {
        if let Some(after) = r.filter(|r| !breaks(r, now)) {
            let hidden = path.add.iter().any(|i| asc.says(*i, path.choice.get(i)).1);
            let value = worth(&after, now);
            out.push(Tried { value, own: value - small.get(&asc.on_the_way(&path)).copied().unwrap_or(0.0), after, hidden, path });
        }
    }
    Ok(out)
}
/// The best of them. `sure`: leave out what has a drawback together with something Path of Building doesn't count.
fn best_path<'a>(asc: &Ascendancy, tried: &'a [Tried], sure: bool) -> Option<&'a Tried> {
    let risky = |t: &Tried| {
        t.path.add.iter().any(|i| {
            let (sd, hidden) = asc.says(*i, t.path.choice.get(i));
            hidden && sd.iter().any(|l| drawback(l))
        })
    };
    let ok = || tried.iter().filter(|t| !sure || !risky(t));
    let top = ok().map(|t| t.value).fold(f64::MIN, f64::max);
    // as good as the same: the one with more big passives
    let bigs = |t: &Tried| t.path.add.iter().filter(|i| asc.big(**i)).count();
    ok().filter(|t| t.value > top - 0.002).max_by(|x, y| bigs(x).cmp(&bigs(y)).then(x.value.total_cmp(&y.value)).then(y.path.add.cmp(&x.path.add)))
}
/// Big passives with (almost) no number, because Path of Building doesn't count what they do: (name, what it says first).
fn not_counted(asc: &Ascendancy, tried: &[Tried], but: Option<&Path>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for t in tried.iter().filter(|t| t.own.abs() < 0.02) {
        let Some(g) = asc.goal(&t.path).filter(|g| asc.big(*g) && !but.map_or(false, |p| p.add.contains(g))) else { continue };
        let (sd, hidden) = asc.says(g, t.path.choice.get(&g));
        let name = asc.call(&t.path, g);
        // (one that changes nothing at all isn't useless: there's just no number for it)
        if (hidden || t.own.abs() < 0.001) && !out.iter().any(|o| o.0 == name) {
            let all = stats_text(&sd);
            let first = all.split("; ").next().unwrap_or_default().to_string();
            out.push((name, if first.len() < all.len() { format!("{first}, and more") } else { first }));
        }
    }
    out
}

/// What to say about the ascendancy step once it's known what it gives, on top of everything that comes before it.
pub(super) struct AscWords {
    name: String,
    in_build: bool,
    /// Path of Building knows all it does
    counted: bool,
    /// what the number does and doesn't count
    about: &'static str,
}
pub(super) fn say_ascend(you: &Details, w: Option<AscWords>, p: &mut BrainPlan) {
    let Some(w) = w else { return };
    let at = p.steps.iter().position(|s| s.kind == StepKind::Ascend);
    let before = at.map(|i| if i > 0 { p.steps[i - 1].after.clone() } else { p.now.clone() }).unwrap_or_default();
    match at.map(|i| &mut p.steps[i]) {
        Some(s) if fixes(&s.after, &before) => {
            // worth more than its numbers: something works that didn't
            let (was, is) = (short_of(&before), short_of(&s.after));
            s.why += &match (0..3).find(|i| was[*i] > 0.0 && is[*i] <= 0.0) {
                Some(i) => format!(" {} {:.0} {} and you have {:.0}. With this it's enough.", needs(you, i).0, before.g(ATTRS[i].1), ATTRS[i].2, before.g(ATTRS[i].0)),
                None => " It also gives you the spirit for the buff that's off.".into(),
            };
        }
        Some(s) if s.gain.value.abs() < 0.01 && w.counted => s.why += " With what you wear now it hardly changes your numbers.",
        Some(s) if s.measured() => s.why += w.about,
        Some(s) => s.why += " Path of Building can't put a number on it.",
        None if w.in_build => p.insights.push(Insight { title: format!("{} is next in your ascendancy", w.name), text: "Your build takes it, but with what you wear now it measures worse than not having it. Look at it again when your gear is better.".into() }),
        None => {}
    }
}

/// Ascendancy points: the ones lying around for free, or else what the next trial brings.
pub(super) fn plan_ascend(lab: &mut Lab, a: &Analysis, fight: Option<&BossFight>, cover: &Cover, tree: &Tree, st: &mut State, out: &mut Drafts, skill: &str, says: &mut Vec<Insight>) -> anyhow::Result<Option<AscWords>> {
    if lab.no.has("ascend") {
        return Ok(None);
    }
    let _lasting = crate::boss::aim(None); // (see plan_points)
    let Some(asc) = cover.ascendancies.iter().find(|x| x.own) else { return first_ascendancy(lab, a, cover, st, skill, says).map(|_| None) };
    let spent = asc.spent();
    let free = asc_unspent(spent);
    let n = if free > 0 { free } else { ASC_STEP.min(ASC_MAX.saturating_sub(spent)) };
    // points of a trial you can't do before the fight are no help in it
    let lv = trial_level(spent);
    if n == 0 || free == 0 && fight.map_or(false, |f| lv > a.level() || lv > f.area_level) {
        return Ok(None);
    }
    let build = a.divergence.as_ref().map_or(false, |d| d.ascendancy_match && d.class_match);
    let planned = |p: &Path| p.add.iter().filter(|i| asc.get(**i).map_or(false, |n| n.cost > 0.0)).all(|i| tree.plan.contains(i));
    // a small passive on its own is only the way to something: look at what it leads to
    let mut paths = asc.paths(n);
    let ahead = !paths.iter().any(|p| asc.has_big(p));
    if ahead {
        paths = asc.paths(n + 1);
    }
    if paths.iter().any(|p| asc.has_big(p)) {
        paths.retain(|p| asc.has_big(p));
    }
    let in_build = build && paths.iter().any(|p| planned(p));
    if in_build {
        paths.retain(|p| planned(p));
        // the choice the build made, when it's known
        let chose: BTreeMap<i64, &str> = a.plan.iter().flat_map(|p| &p.details.nodes).map(|n| (n.id, n.name.as_str())).collect();
        let same = |p: &Path| p.choice.iter().all(|(i, c)| chose.get(i).map_or(true, |x| x == c));
        if paths.iter().any(|p| same(p)) {
            paths.retain(|p| same(p));
        }
    }
    let tried = try_paths(lab, &st.on, &st.now, asc, paths)?;
    if std::env::var_os("POE2_TRACE").is_some() {
        for t in &tried {
            eprintln!("[brain] ascendancy {}: {:.3}{}", list(&t.path.add.iter().map(|i| asc.call(&t.path, *i)).collect::<Vec<_>>()), t.value, if t.hidden { " (not all of it counted)" } else { "" });
        }
    }
    let best = best_path(asc, &tried, !in_build);
    let Some(t) = best.filter(|t| in_build || t.own >= ASC_CLEAR) else {
        let u = not_counted(asc, &tried, None);
        let some = best.filter(|t| t.own >= 0.01).and_then(|t| Some(format!(" Of the ones with a number, {} gives most: {}.", asc.call(&t.path, asc.goal(&t.path)?), gain_words(&crate::assess::delta(&t.after, &st.now))))).unwrap_or_default();
        if !u.is_empty() {
            let title = if free > 0 { format!("You have {} to spend", asc_points(free)) } else { format!("Your next {} are up to you", asc_points(n)) };
            says.push(Insight { title, text: format!("Most of what you can take now doesn't show in the numbers. Pick what fits how you play: {}.{some}", list(&u.iter().take(4).map(|(n, s)| if s.is_empty() { n.clone() } else { format!("{n} ({s})") }).collect::<Vec<_>>())) });
        }
        return Ok(None);
    };
    let Some(g) = asc.goal(&t.path) else { return Ok(None) };
    let name = asc.call(&t.path, g);
    let mut path = t.path.clone();
    let mut now = t.after.clone();
    if ahead {
        path.add.truncate(n);
        path.choice.retain(|i, _| path.add.contains(i));
        now = lab.one(&st.on, &path.change())?.unwrap_or(now);
    }
    let why = if in_build {
        format!("{name} is next in your build.")
    } else {
        let d = crate::assess::delta(&t.after, &st.now);
        format!("Of what can be measured in your ascendancy, {name} helps {} most.", if d.dps_pct > 0.5 { skill } else if d.ehp_pct > 0.5 { "you stay alive" } else { "you" })
    };
    let about = match (gives_skill(&asc.says(g, t.path.choice.get(&g)).0), t.hidden) {
        (true, true) => " The skill it gives comes on top of the number.",
        (true, false) => " The number counts the skill it gives as switched on.",
        (false, true) => " Part of what these do isn't in the number.",
        _ => "",
    };
    let title = match (free > 0, ahead) {
        (true, true) => format!("Spend {} toward {name}", asc_points(n)),
        (true, false) => format!("Spend {} on {name}", asc_points(n)),
        (false, true) => format!("Put your next {} toward {name}", asc_points(n)),
        (false, false) => format!("Put your next {} into {name}", asc_points(n)),
    };
    let mut d = draft("ascend", StepKind::Ascend, if free > 0 { Cost::Free } else { Cost::Later }, Tab::Passives, title, why, asc.take_lines(&path), path.change());
    let dear = "Taking one back costs five times as much gold as another passive.";
    if free == 0 {
        // far away: good to know, but not what to do next
        d.weight = if a.level() + 8.0 >= lv { 1.0 } else { 0.25 };
        // on the character as it is, without what's planned before it
        let none = Change::default();
        let alone = lab.measure(&none, &[none.clone(), path.change()])?;
        let good_now = matches!(&alone[..], [Some(b), Some(x)] if worth(x, b) >= 0.0);
        let have = if good_now { "If you have them already, do this now." } else { "If you have them already, do the steps before this one first: with what you wear now it would make you weaker." };
        d.step.add_note(Some(format!("A trial gives you {ASC_STEP} ascendancy points at a time, {ASC_MAX} in all. The next ones usually {}. The app can't see points you haven't spent. {have} {dear}", trial_words(spent))));
    } else if spent == 0 {
        d.step.add_note(Some(format!("You get two with your ascendancy, and none are spent yet. {dear}")));
    } else {
        d.step.add_note(Some(format!("They come in pairs and you've spent {spent}, so one is left. {dear}")));
    }
    let other = not_counted(asc, &tried, Some(&t.path));
    if !in_build && !other.is_empty() {
        d.step.add_note(Some(format!("Path of Building has no number for {}. Read {} on the tree before you choose.", list(&other.iter().take(4).map(|o| o.0.clone()).collect::<Vec<_>>()), if other.len() == 1 { "it" } else { "them" })));
    }
    d.always = in_build || free > 0;
    if worth(&now, &st.now) > -0.005 {
        st.on = st.on.and(&d.change);
        st.now = now;
    }
    if free > 0 { out.free.push(d) } else { out.later.push(d) }
    Ok(Some(AscWords { name, in_build, counted: !t.hidden && t.own.abs() >= 0.001, about }))
}
/// The shortest way to an ascendancy passive (or one of its choices) by name, for "what if I took X".
pub(super) fn asc_what_if(lab: &Lab, name: &str) -> anyhow::Result<Option<(String, Change)>> {
    let cover = load(lab)?;
    let Some(asc) = cover.ascendancies.iter().find(|x| x.own) else { return Ok(None) };
    let is = |s: &str| s.eq_ignore_ascii_case(name.trim());
    for k in 1..=ASC_MAX.saturating_sub(asc.spent()).min(6) {
        let hit = asc.paths(k).into_iter().find(|p| p.choice.values().any(|c| is(c)) || p.add.iter().any(|i| asc.get(*i).map_or(false, |n| is(&n.name))));
        if let Some(p) = hit {
            return Ok(Some((format!("take {} ({})", list(&p.add.iter().map(|i| asc.call(&p, *i)).collect::<Vec<_>>()), asc_points(k)), p.change())));
        }
    }
    Ok(None)
}

/// No ascendancy yet. Which one is a choice for the whole character: the build's, or yours, with what the first points measure.
fn first_ascendancy(lab: &mut Lab, a: &Analysis, cover: &Cover, st: &State, skill: &str, says: &mut Vec<Insight>) -> anyhow::Result<()> {
    if cover.ascendancies.is_empty() || a.level() < 18.0 {
        return Ok(());
    }
    let names: Vec<String> = cover.ascendancies.iter().map(|x| x.name.clone()).collect();
    let build = a.plan.as_ref().filter(|_| a.divergence.as_ref().map_or(false, |d| d.class_match)).map(|p| p.state.ascendancy.clone()).filter(|n| names.contains(n));
    let first = "The Trial of the Sekhemas in Act 2 gives you an ascendancy and 2 points for it.";
    if let Some(n) = build {
        says.push(Insight { title: format!("Become {}", article(&n)), text: format!("Your build is one. {first}") });
        return Ok(());
    }
    let mut best: Option<(f64, String, String, Delta)> = None;
    for asc in &cover.ascendancies {
        let mut paths = asc.paths(ASC_STEP);
        paths.retain(|p| asc.has_big(p));
        let tried = try_paths(lab, &st.on, &st.now, asc, paths)?;
        if let Some(t) = best_path(asc, &tried, true).filter(|t| t.own >= ASC_CLEAR && best.as_ref().map_or(true, |b| t.value > b.0)) {
            let g = asc.goal(&t.path).map(|g| asc.call(&t.path, g)).unwrap_or_default();
            best = Some((t.value, asc.name.clone(), g, crate::assess::delta(&t.after, &st.now)));
        }
    }
    let all: Vec<String> = names.iter().map(|n| article(n)).collect();
    let all = match all.split_last() {
        Some((l, r)) if !r.is_empty() => format!("{} or {l}", r.join(", ")),
        _ => all.join(""),
    };
    let more = best.map(|b| format!(" For {skill}, the first 2 points measure best on {} as {} ({}). What comes later counts for more, so read them all.", b.2, article(&b.1), gain_words(&b.3))).unwrap_or_default();
    says.push(Insight { title: "You can pick an ascendancy".into(), text: format!("{first} You can become {all}.{more}") });
    Ok(())
}

// ───────── weapon sets ─────────

/// Points of one weapon set that are left: a weapon set point is spent once in each set, so the set with fewer passives
/// still has the difference. (left for the main skill's set, left for the other)
fn set_points_left(sets: &[f64], main: f64) -> (usize, usize) {
    let of = |s: usize| sets.get(s).copied().unwrap_or(0.0);
    let (own, other) = if main == 2.0 { (of(1), of(0)) } else { (of(0), of(1)) };
    ((other - own).max(0.0) as usize, (own - other).max(0.0) as usize)
}
/// The tree as points of weapon set `set` see it: they go on from ordinary passives and from the set's own, never through
/// keystones or jewel sockets (those always count for both).
fn set_tree(t: &Tree, set: f64) -> Tree {
    let mut nodes: Vec<GNode> = t.g.nodes.iter().filter(|n| n.alloc || (n.ty != "Keystone" && n.ty != "Socket")).cloned().collect();
    nodes.iter_mut().filter(|n| n.set == set).for_each(|n| n.set = 0.0);
    Tree { g: Graph::new(nodes), alloc: t.alloc.clone(), plan: t.plan.clone(), soft: t.soft.clone() }
}
/// Free: points left for the weapon set the main skill uses. They come before ordinary points, which can't go on from them.
pub(super) fn plan_set_points(lab: &mut Lab, cover: &Cover, tree: &mut Tree, st: &mut State, out: &mut Drafts, has_plan: bool, skill: &str, asides: &mut Vec<Insight>) -> anyhow::Result<()> {
    let (left, other) = set_points_left(&cover.sets, cover.set);
    if other > 0 {
        let set = if cover.set == 2.0 { 1 } else { 2 };
        asides.push(Insight {
            title: format!("{} left for weapon set {set}", points(other)),
            text: format!("Points you spend in one weapon set count again in the other. {skill} uses weapon set {:.0}, so they only matter if you also use a skill with set {set}.", cover.set),
        });
    }
    let n = left.min(AT_ONCE);
    if n == 0 || lab.no.has("set-points") {
        return Ok(());
    }
    let _lasting = crate::boss::aim(None); // (see plan_points)
    let t = set_tree(tree, cover.set);
    let start = st.now.clone();
    let from: HashSet<i64> = t.alloc.iter().chain(&st.on.add).copied().collect();
    let s = score_passives(lab, &st.on, &start, &t, &near(&t, &from, n.min(FAR)))?;
    let mut note = None;
    let Some(sp) = best_points(lab, &st.on, &start, &t, &s, has_plan, n, &mut note)? else { return Ok(()) };
    let change = Change { set: sp.order.iter().map(|i| (*i, cover.set as i64)).collect(), ..sp.change.clone() };
    for i in &sp.order {
        if let Some(k) = tree.g.at.get(i).copied() {
            tree.g.nodes[k].set = cover.set;
        }
    }
    let title = format!("Spend {} of weapon set {:.0} on {}", points(sp.order.len()), cover.set, names(&goals(&t, &sp.order, &s), 2));
    let mut d = points_draft(&t, &sp.order, &s, &change, &title, Cost::Free);
    d.step.id = "set-points".into();
    d.about = vec![Part::new("set-points", &title)];
    d.step.why = format!("Points you spend in one weapon set count again in the other. {skill} uses set {:.0}, and that one still has {} left.", cover.set, points(left));
    d.step.add_note(Some(format!("Choose weapon set {:.0} on the passive tree before you take them.", cover.set)));
    d.step.add_note(note);
    d.keep = true;
    st.settle(lab, &change)?;
    out.free.push(d);
    Ok(())
}

// ───────── jewels ─────────

#[derive(Clone, Debug, Default, Deserialize)]
struct JewelMod {
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    lines: Vec<String>,
    #[serde(default)]
    prefix: bool,
    #[serde(default, deserialize_with = "crate::model::de_str")]
    group: String,
    /// "Ruby", "Emerald", "Sapphire"
    #[serde(default, deserialize_with = "crate::model::de_vec")]
    on: Vec<String>,
}
/// A jewel worth looking for.
struct Wish {
    base: String,
    raw: String,
    /// most useful first
    want: Vec<String>,
    /// the next best
    also: Vec<String>,
}
/// A jewel has up to four stats, rolled from a long list: count on two that help.
const JEWEL_STATS: usize = 2;
/// About what a good jewel is worth: with less than this in sight, looking for one isn't worth the time.
const GOOD_JEWEL: f64 = 0.12;

fn socket_slot(id: i64) -> String {
    format!("Jewel {id}")
}
fn jewel_text(base: &str, mods: &[&JewelMod]) -> String {
    let mut l = vec!["Rarity: RARE".to_string(), "Realistic Jewel".into(), base.to_string()];
    l.extend(mods.iter().flat_map(|m| &m.lines).map(|t| format!("{{range:0.7}}{t}")));
    l.join("\n")
}
/// Jewels that change how passives connect or what they are: that takes a rebuilt tree, not a quick what-if.
fn reshapes_tree(raw: &str) -> bool {
    let l = raw.to_lowercase();
    ["conquered", "without being connected", "historic", "timeless"].iter().any(|w| l.contains(w))
}
/// Which stats to look for, by what each is worth on its own: the base whose best few add up to most, and what's next best.
fn choose_jewel(mods: &[JewelMod], worth: &[f64]) -> Option<(String, Vec<usize>, Vec<usize>)> {
    let mut best: Option<(f64, String, Vec<usize>, Vec<usize>)> = None;
    for base in ["Ruby", "Emerald", "Sapphire"] {
        let mut by: Vec<usize> = (0..mods.len()).filter(|i| worth[*i] >= 0.004 && mods[*i].on.iter().any(|b| b == base)).collect();
        by.sort_by(|a, b| worth[*b].total_cmp(&worth[*a]).then(a.cmp(b)));
        let mut keep: Vec<usize> = vec![];
        for i in by {
            let kind = keep.iter().filter(|k| mods[**k].prefix == mods[i].prefix).count();
            if kind < 2 && !keep.iter().any(|k| mods[*k].group == mods[i].group) {
                keep.push(i);
            }
        }
        let also = keep.split_off(keep.len().min(JEWEL_STATS));
        let sum: f64 = keep.iter().map(|i| worth[*i]).sum();
        if !keep.is_empty() && best.as_ref().map_or(true, |b| sum > b.0 + 1e-6) {
            best = Some((sum, base.to_string(), keep, also));
        }
    }
    best.map(|b| (b.1, b.2, b.3))
}
/// The jewel to look for, for a socket that's allocated in `on`.
fn wish(lab: &mut Lab, on: &Change, socket: i64) -> anyhow::Result<Option<Wish>> {
    let mods: Vec<JewelMod> = crate::model::de_vec(lab.ask("jewelPool", json!({}))?["mods"].take())?;
    let slot = socket_slot(socket);
    let bare = on.and(&Change::item(&slot, ""));
    let Some(now) = lab.one(&bare, &Change::default())? else { return Ok(None) };
    let mut value = |sets: &[Vec<&JewelMod>]| -> anyhow::Result<Vec<f64>> {
        let cases: Vec<Change> = sets.iter().map(|x| Change::item(&slot, &jewel_text(&x[0].on[0], x))).collect();
        Ok(lab.measure(&bare, &cases)?.into_iter().map(|r| r.map_or(0.0, |r| worth(&r, &now))).collect())
    };
    // most of the list does nothing for this character: several at once, and only a closer look where something moves
    const AT_A_TIME: usize = 6;
    let some: Vec<bool> = value(&mods.chunks(AT_A_TIME).map(|c| c.iter().collect()).collect::<Vec<_>>())?.into_iter().map(|v| v.abs() >= 0.003).collect();
    let look: Vec<usize> = (0..mods.len()).filter(|i| some[i / AT_A_TIME]).collect();
    let mut w = vec![0.0; mods.len()];
    for (i, v) in look.iter().zip(value(&look.iter().map(|i| vec![&mods[*i]]).collect::<Vec<_>>())?) {
        w[*i] = v;
    }
    let words = |i: &usize| tidy(&mods[*i].lines.join(" and ")).replace('\n', " ");
    let Some((base, want, also)) = choose_jewel(&mods, &w) else { return Ok(None) };
    let raw = jewel_text(&base, &want.iter().map(|i| &mods[*i]).collect::<Vec<_>>());
    Ok(Some(Wish { raw, want: want.iter().map(words).collect(), also: also.iter().map(words).collect(), base }))
}
impl Wish {
    fn how(&self) -> Vec<String> {
        let mut how = vec![format!("Look for {} with {}:", article(&self.base), if self.want.len() == 1 { "this" } else { "these, most useful first" })];
        how.extend(self.want.iter().cloned());
        if !self.also.is_empty() {
            how.push(format!("Also good: {}", list(&self.also)));
        }
        how
    }
}

/// What's in a socket once everything settled so far is done.
fn in_socket(cover: &Cover, st: &State, id: i64) -> Option<String> {
    st.wears.get(&socket_slot(id)).cloned().or_else(|| cover.sockets.iter().find(|s| s.id == id)?.item.as_ref().map(|i| i.display_name()))
}
/// Sockets the character has, or takes with the points planned so far.
fn sockets(cover: &Cover, tree: &Tree, st: &State) -> Vec<i64> {
    let mut v: Vec<i64> = cover.sockets.iter().map(|s| s.id).filter(|i| !st.on.remove.contains(i)).collect();
    v.extend(st.on.add.iter().copied().filter(|i| tree.g.get(*i).map_or(false, |n| n.ty == "Socket")));
    v
}
/// The step that has to come first when a jewel goes in one of these sockets: the points that take it.
fn taken_by(st: &State, ids: &[i64]) -> Option<&'static str> {
    ids.iter().any(|i| st.on.add.contains(i)).then_some("points")
}
/// Items you own that aren't gear: jewels, flasks and charms, as Path of Building reads them.
pub(super) fn odd_items(lab: &mut Lab, texts: &[String]) -> Vec<(String, ItemSummary)> {
    static ODD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\b(Ruby|Emerald|Sapphire|Diamond|Jewel|Flask|Charm)\b").unwrap());
    let mut out: Vec<(String, ItemSummary)> = vec![];
    for raw in texts.iter().take(60).filter(|t| t.lines().take(5).any(|l| ODD.is_match(l))) {
        let raw = raw.replace('\r', "");
        let item: Option<ItemSummary> = lab.ask("parseItem", json!({ "raw": raw })).ok().and_then(|v| serde_json::from_value(v).ok());
        if let Some(i) = item.filter(|i| ["Jewel", "Flask", "Charm"].contains(&i.ty.as_str()) && !out.iter().any(|o| o.0 == raw)) {
            out.push((raw, i));
        }
    }
    out
}

/// Free: jewels you own, in sockets you have. Returns the ones left over.
pub(super) fn plan_own_jewels(lab: &mut Lab, cover: &Cover, tree: &Tree, st: &mut State, out: &mut Drafts, own: &[(String, ItemSummary)], level: f64) -> anyhow::Result<Vec<(String, ItemSummary)>> {
    let mut left: Vec<&(String, ItemSummary)> = own.iter().filter(|o| o.1.ty == "Jewel" && o.1.req.level <= level && !reshapes_tree(&o.0) && !lab.no.has(&format!("wear-{}", o.1.display_name()))).collect();
    let mut open = sockets(cover, tree, st);
    while !left.is_empty() && !open.is_empty() {
        let tries: Vec<(usize, i64)> = (0..left.len()).flat_map(|i| open.iter().map(move |s| (i, *s))).collect();
        let res = lab.measure(&st.on, &tries.iter().map(|(i, s)| Change::item(&socket_slot(*s), &left[*i].0)).collect::<Vec<_>>())?;
        let top = tries.into_iter().zip(res).filter_map(|(t, r)| r.filter(|r| !breaks(r, &st.now)).map(|r| (worth(&r, &st.now), t))).max_by(|x, y| x.0.total_cmp(&y.0).then(y.1.cmp(&x.1)));
        let Some((_, (i, s))) = top.filter(|t| t.0 >= 0.01) else { break };
        let (raw, item) = left.remove(i);
        open.retain(|o| *o != s);
        let n = item.display_name();
        let (title, how) = match in_socket(cover, st, s) {
            Some(x) => (format!("Swap in {n}, a jewel you already have"), format!("Put {n} ({}) in the socket that holds {x}", item.base_name)),
            None => (format!("Socket {n}, a jewel you already have"), format!("Put {n} ({}) in your empty jewel socket on the passive tree", item.base_name)),
        };
        let mut d = draft(format!("jewel-{s}"), StepKind::Jewel, Cost::Free, Tab::Passives, title, "You have it already, and it helps right away.".into(), vec![how], Change::item(&socket_slot(s), raw));
        d.about = vec![Part::new(format!("wear-{n}"), &d.step.title)];
        d.step.nodes = vec![s];
        d.after = taken_by(st, &[s]);
        st.wears.insert(socket_slot(s), n);
        st.settle(lab, &d.change)?;
        out.free.push(d);
    }
    Ok(left.into_iter().cloned().collect())
}

/// To find: a jewel for the empty sockets, or a better one than you wear. Then a socket close by, if it's worth its points.
pub(super) fn plan_jewels(lab: &mut Lab, cover: &Cover, tree: &Tree, st: &mut State, out: &mut Drafts, spare: &[(String, ItemSummary)]) -> anyhow::Result<()> {
    let special = |i: &i64| cover.sockets.iter().any(|s| s.id == *i && s.special);
    let have: Vec<i64> = sockets(cover, tree, st).into_iter().filter(|i| !special(i)).collect();
    let empty: Vec<i64> = have.iter().copied().filter(|i| in_socket(cover, st, *i).is_none()).collect();
    let mut want: Option<Wish> = None;
    if let Some(first) = empty.first().or(have.first()).filter(|_| !lab.no.has("jewel-find")) {
        want = wish(lab, &st.on, *first)?;
        if let Some(w) = &want {
            let fill = |ids: &[i64]| ids.iter().fold(Change::default(), |c, i| c.and(&Change::item(&socket_slot(*i), &w.raw)));
            // all empty sockets, or else the worn jewel that is furthest behind
            let mut sets: Vec<Vec<i64>> = if empty.is_empty() { have.iter().map(|i| vec![*i]).collect() } else { vec![empty.clone()] };
            let res = lab.measure(&st.on, &sets.iter().map(|c| fill(c)).collect::<Vec<_>>())?;
            let top = res.into_iter().enumerate().filter_map(|(i, r)| r.filter(|r| !breaks(r, &st.now)).map(|r| (worth(&r, &st.now), i))).max_by(|x, y| x.0.total_cmp(&y.0));
            if let Some((_, i)) = top.filter(|t| t.0 >= if empty.is_empty() { 0.04 } else { 0.015 }) {
                let ids = sets.swap_remove(i);
                let after = taken_by(st, &ids);
                let (title, why) = match (in_socket(cover, st, ids[0]), ids.len()) {
                    (None, 1) if after.is_some() => ("Find a jewel for the socket your points take".into(), "The socket does nothing while it's empty.".into()),
                    (Some(x), _) => (format!("Find a better jewel than {x}"), "Two stats that fit you do more than the jewel you have.".to_string()),
                    (_, 1) => ("Find a jewel for your empty socket".into(), "You have the socket already, and it does nothing while it's empty.".into()),
                    (_, n) => (format!("Find jewels for your {n} empty sockets"), "You have the sockets already, and they do nothing while they're empty.".into()),
                };
                let mut d = draft("jewel-find", StepKind::Jewel, Cost::Find, Tab::Passives, title, why, w.how(), fill(&ids));
                d.after = after;
                if !empty.is_empty() {
                    d.weight = 1.5; // two fitting stats are found sooner than a good rare
                }
                for i in &ids {
                    st.wears.insert(socket_slot(*i), "the jewel you find".into());
                }
                d.step.nodes = ids;
                st.settle(lab, &d.change)?;
                out.find.push(d);
            }
        }
    }
    plan_socket(lab, tree, st, out, want, spare)
}
/// The nearest jewel socket you don't have, when with a jewel its points give more than the ones planned already.
fn plan_socket(lab: &mut Lab, tree: &Tree, st: &mut State, out: &mut Drafts, mut want: Option<Wish>, spare: &[(String, ItemSummary)]) -> anyhow::Result<()> {
    const REACH: usize = 5;
    if lab.no.has("jewel-socket") {
        return Ok(());
    }
    let _lasting = crate::boss::aim(None); // (see plan_points)
    let gone = |i: &i64| st.on.remove.contains(i);
    let from: HashSet<i64> = tree.alloc.iter().chain(&st.on.add).filter(|i| !gone(i)).copied().collect();
    let ways = tree.g.nodes.iter().filter(|n| n.ty == "Socket" && !from.contains(&n.id)).filter_map(|n| tree.g.path_to(&from, n.id));
    let Some(path) = ways.filter(|p| !p.is_empty() && p.len() <= REACH && !p.iter().any(gone)).min_by_key(|p| (p.len(), p.last().copied())) else { return Ok(()) };
    let (socket, k) = (*path.last().unwrap(), path.len());
    let Some(planned) = out.later.iter().chain(&out.free).find(|d| d.step.id == "points").map(|d| d.change.add.clone()) else { return Ok(()) };
    let mut less = st.on.clone();
    less.add.retain(|i| !planned.contains(i));
    let Some(before) = lab.one(&less, &Change::default())? else { return Ok(()) };
    let rate = worth(&st.now, &before) / planned.len().max(1) as f64;
    let s = Scores { attr: path.iter().map(|i| (*i, least_spare(&st.now))).collect(), ..Default::default() };
    let way = Change::nodes(&path, &[], &tree.g, &s.attr);
    if want.is_none() {
        let Some(r) = lab.one(&st.on, &way)? else { return Ok(()) };
        if (worth(&r, &st.now) + GOOD_JEWEL) / k as f64 <= rate {
            return Ok(());
        }
        want = wish(lab, &st.on.and(&way), socket)?;
    }
    // a jewel you own already, unless what you could find is much better
    let with = |raw: &str| way.and(&Change::item(&socket_slot(socket), raw));
    let cases: Vec<Change> = want.iter().map(|w| with(&w.raw)).chain(spare.iter().map(|s| with(&s.0))).collect();
    let res = lab.measure(&st.on, &cases)?;
    let v: Vec<f64> = res.iter().map(|r| r.as_ref().filter(|r| !breaks(r, &st.now)).map_or(f64::MIN, |r| worth(r, &st.now))).collect();
    let first = want.is_some() as usize;
    let yours = (first..v.len()).max_by(|a, b| v[*a].total_cmp(&v[*b])).filter(|i| first == 0 || v[*i] >= 0.6 * v[0]);
    let Some(i) = yours.or((first == 1).then_some(0)) else { return Ok(()) };
    let (v, change) = (v[i], cases[i].clone());
    if std::env::var_os("POE2_TRACE").is_some() {
        eprintln!("[brain] socket {socket}: {k} points, {:.4} a point with a jewel, {rate:.4} elsewhere", v / k as f64);
    }
    if v < 0.03 || v / (k as f64) < rate {
        return Ok(());
    }
    // (the socket does nothing while it's empty: what goes in comes first)
    let mut how: Vec<String> = if yours.is_none() { want.iter().flat_map(|w| w.how()).collect() } else { vec![] };
    how.extend(take_lines(tree, &path[..k - 1], &s));
    how.push(match yours {
        Some(i) => format!("Take the jewel socket and put {} in it, which you already have", spare[i - first].1.display_name()),
        None => "When you have it, take the jewel socket and put it in".into(),
    });
    let mut d = draft("jewel-socket", StepKind::Jewel, Cost::Later, Tab::Passives, format!("Go for the jewel socket {} away", points(k)), format!("With this jewel in it, {} more than anything else close by.", if k == 1 { "that point gives" } else { "these points give" }), how, change);
    d.step.nodes = path.clone();
    // the way may go on from points that come first
    if tree.g.path_to(&tree.alloc, socket).map_or(true, |p| p.len() > k) {
        d.after = Some("points");
    }
    st.settle(lab, &d.change)?;
    out.later.push(d);
    Ok(())
}
/// The attribute there is least of to spare.
fn least_spare(s: &Stats) -> &'static str {
    ATTRS.iter().min_by(|x, y| (s.g(x.0) - s.g(x.1)).total_cmp(&(s.g(y.0) - s.g(y.1)))).map_or("Strength", |x| x.2)
}

// ───────── charms and flasks ─────────

const NO_NUMBER: &str = "Flasks and charms aren't in the numbers, so no gain is shown.";

/// Charms and flasks. They have a measure of their own (`crate::flask`), so only clear cases: an empty slot, or a flask that's behind.
pub(super) fn plan_utility(lab: &mut Lab, a: &Analysis, out: &mut Drafts, own: &[(String, ItemSummary)]) -> anyhow::Result<()> {
    let misc = lab.svc.assistant.misc()?;
    let relics = crate::journey::inferred(a).iter().any(|r| r.0 == "a2-relics") as usize;
    let Some(u) = crate::extras::utility_advice(a, &misc, relics) else { return Ok(()) };
    let level = a.level();
    let mut add = |cost: Cost, id: &str, title: String, why: String, how: String| {
        let mut d = draft(format!("utility-{id}"), StepKind::Utility, cost.clone(), Tab::Gear, title, format!("{why} {NO_NUMBER}"), vec![how], Change::default());
        d.always = true;
        if cost == Cost::Free { out.free.push(d) } else { out.find.push(d) }
    };
    // an empty charm slot: a charm you own that fits, or the one to look for
    if u.charm_slots.map_or(false, |n| n > u.charms.len()) {
        let yours = u.suggest.iter().find(|s| own.iter().any(|o| o.1.base_name == s.0 && o.1.req.level <= level));
        if let Some((name, does, why)) = yours.or(u.suggest.first()) {
            let why = format!("{}.", crate::assess::cap(why));
            match yours {
                Some(_) => add(Cost::Free, "charm", format!("Wear the {name} you already have"), why, format!("Put it in your empty charm slot. It works by itself: {does}")),
                None => add(Cost::Find, "charm", format!("Find {} for your empty charm slot", article(name)), why, format!("It works by itself: {does}")),
            }
        }
    }
    // flasks: the best one you own, or a base that's much better than yours
    let mut done: Vec<&str> = vec![];
    let mut better: Vec<_> = own
        .iter()
        .filter(|o| ["Flask", "Charm"].contains(&o.1.ty.as_str()) && o.1.req.level <= level)
        .filter_map(|o| Some((&o.1, crate::flask::Flask::read(&o.0, &misc)?.kind.word(), crate::flask::check(&o.1, &o.0, a, Some(&misc))?)))
        .filter(|x| x.2.kind == Some(crate::assess::VerdictKind::Upgrade))
        .collect();
    better.sort_by(|x, y| y.2.overall.map_or(0.0, |o| o.0).total_cmp(&x.2.overall.map_or(0.0, |o| o.0)));
    for (i, kind, c) in better {
        if !done.contains(&kind) {
            let (id, whose) = if kind == "charm" { ("own-charm", "the one of that kind you wear".to_string()) } else { (kind, format!("your {kind} flask")) };
            add(Cost::Free, id, format!("Use the {} you already have", i.display_name()), [vec![c.line], c.notes].concat().join(" "), format!("Put it in place of {whose}"));
            done.push(kind);
        }
    }
    for b in u.flask_upgrades.iter().filter(|b| b.times >= 1.3) {
        let kind = b.kind.word();
        if !done.contains(&kind) {
            add(Cost::Find, kind, format!("Get a better {kind} flask"), format!("At your level you can use {}, which {}.", article(&b.better), b.why), format!("Look for {}, in drops or at a vendor. {}", article(&b.better), crate::flask::good_on(b.kind).trim_end_matches('.')));
            done.push(kind);
        }
    }
    Ok(())
}

// ───────── self-test ─────────

/// Is what `evalPlan` says about ascendancies, jewels and weapon set points what Path of Building says once they're really
/// taken? Every big passive of every ascendancy, on a bare character. Returns the number of failures.
pub fn check_engine(svc: &crate::service::Services) -> anyhow::Result<usize> {
    let call = |f: &str, a: Value| svc.assistant.pob.call_value(f, a);
    let stats = |v: &Value| -> Stats { serde_json::from_value(v.clone()).unwrap_or_default() };
    let off = |x: &Stats, y: &Stats| -> Vec<String> { x.0.keys().chain(y.0.keys()).filter(|k| (x.g(k) - y.g(k)).abs() > 1e-6 * y.g(k).abs().max(1.0)).map(|k| format!("{k} {:.1} / {:.1}", x.g(k), y.g(k))).collect() };
    let skill = |class: &str| match class {
        "Mercenary" => "Permafrost Bolts 9/0  1",
        "Ranger" | "Huntress" => "Lightning Arrow 9/0  1",
        "Warrior" | "Duelist" => "Earthquake 9/0  1",
        "Witch" => "Unearth 9/0  1",
        _ => "Spark 9/0  1",
    };
    let mut fails = 0;
    // (what's tried, the character it's tried on, the case)
    let mut check = |what: &str, fresh: &Value, cases: Vec<(String, Value)>| -> anyhow::Result<()> {
        call("newBuild", fresh.clone())?;
        let guess = call("evalPlan", json!({ "cases": cases.iter().map(|c| c.1.clone()).chain([json!({})]).collect::<Vec<_>>() }))?;
        if !off(&stats(&guess["results"][cases.len()]), &stats(&guess["base"])).is_empty() {
            println!("FAIL {what}: the character changed");
            fails += 1;
        }
        for (i, (name, case)) in cases.iter().enumerate() {
            call("newBuild", fresh.clone())?;
            let real = call("applyPlan", case.clone())?;
            let d = off(&stats(&guess["results"][i]), &stats(&real["stats"]));
            if !guess["results"][i].is_object() || !d.is_empty() {
                println!("FAIL {what}, {name} (tried / really taken): {} {}", d.join(", "), guess["errors"]);
                fails += 1;
            }
        }
        Ok(())
    };
    let classes = call("classes", json!({}))?;
    let mut n = 0;
    for c in classes.as_array().into_iter().flatten() {
        let class = c["name"].as_str().unwrap_or_default();
        for asc in c["ascendancies"].as_array().into_iter().flatten() {
            let fresh = json!({ "className": class, "ascendancy": asc, "skills": [skill(class)], "level": 60 });
            call("newBuild", fresh.clone())?;
            let cover: Cover = serde_json::from_value(call("coverInfo", json!({}))?)?;
            let Some(a) = cover.ascendancies.iter().find(|x| x.own) else {
                println!("FAIL {asc}: no passives");
                n += 1;
                continue;
            };
            // the shortest way to each big passive, and each of its choices
            let mut seen: HashSet<String> = HashSet::new();
            let paths: Vec<Path> = (1..=4).flat_map(|k| a.paths(k)).filter(|p| a.goal(p).map_or(false, |g| a.big(g) && seen.insert(a.call(p, g)))).collect();
            n += paths.len();
            check(&a.name, &fresh, paths.iter().map(|p| (a.call(p, a.goal(p).unwrap_or(0)), p.change().json(&Details::default(), None))).collect())?;
        }
    }
    println!("ascendancies: {n} passives tried");
    // a jewel in a socket that's taken with it, one that changes the passives around it, and points of one weapon set
    let fresh = json!({ "className": "Mercenary", "skills": [skill("Mercenary")], "level": 60 });
    call("newBuild", fresh.clone())?;
    let nodes: Vec<GNode> = crate::model::de_vec(call("treeReach", json!({ "maxDist": 16 }))?["nodes"].take())?;
    let g = Graph::new(nodes);
    let from = g.allocated();
    let way = g.nodes.iter().filter(|n| n.ty == "Socket").filter_map(|n| g.path_to(&from, n.id)).min_by_key(|p| p.len()).ok_or_else(|| anyhow::anyhow!("no jewel socket close by"))?;
    let slot = socket_slot(way[way.len() - 1]);
    let attr: HashMap<i64, &'static str> = way.iter().map(|i| (*i, "Dexterity")).collect();
    let base = Change::nodes(&way, &[], &g, &attr);
    let raw = |base: &str, l: &str| format!("Rarity: RARE\nTest Jewel\n{base}\n{l}");
    let near: Vec<i64> = g.path_to(&from, way[2.min(way.len() - 1)]).unwrap_or_default();
    let set = |s: i64| Change { set: near.iter().map(|i| (*i, s)).collect(), ..Change::nodes(&near, &[], &g, &attr) };
    let you = Details::default();
    let cases = [
        ("a jewel", base.and(&Change::item(&slot, &raw("Emerald", "+40 to maximum Life\n12% increased Projectile Damage")))),
        ("a jewel with a radius", base.and(&Change::item(&slot, &raw("Time-Lost Emerald", "Radius: Medium\nSmall Passive Skills in Radius also grant 3% increased maximum Life\nNotable Passive Skills in Radius also grant 5% increased Attack Speed")))),
        ("points of weapon set 1", set(1)),
        ("points of weapon set 2", set(2)),
    ];
    check("jewels and weapon sets", &fresh, cases.iter().map(|(n, c)| (n.to_string(), c.json(&you, None))).collect())?;
    svc.assistant.reset();
    Ok(fails)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: i64, ty: &str, links: &[i64]) -> ANode {
        ANode { id, name: format!("n{id}"), ty: ty.into(), links: links.to_vec(), cost: 1.0, ..Default::default() }
    }
    /// 1 start – 2 – 3(notable) – 4 – 5(notable); 1 – 6 – 7(notable with a choice) – 12, which also needs 3;
    /// 1 – 8 – 9(notable that comes with 10 or 11)
    fn asc(alloc: &[i64]) -> Ascendancy {
        let c = |x: &str, partial| Choice { name: x.into(), sd: vec![format!("does {x}")], partial };
        let mut v = vec![n(1, "AscendClassStart", &[2, 6, 8]), n(2, "Normal", &[3]), n(3, "Notable", &[4]), n(4, "Normal", &[5]), n(5, "Notable", &[]), n(6, "Normal", &[7]), n(7, "Notable", &[12]), n(8, "Normal", &[9]), n(9, "Notable", &[10, 11]), n(10, "Normal", &[]), n(11, "Normal", &[]), n(12, "Notable", &[])];
        v[6].choices = vec![c("Hot", false), c("Cold", true)];
        for i in [9, 10] {
            (v[i].pick, v[i].cost) = (true, 0.0);
        }
        v[11].needs = vec![3, 7];
        v[0].alloc = true;
        v.iter_mut().filter(|x| alloc.contains(&x.id)).for_each(|x| x.alloc = true);
        Ascendancy { name: "Test".into(), own: true, nodes: v }
    }
    #[test]
    fn every_way_to_spend_two_points() {
        let a = asc(&[]);
        let p = a.paths(2);
        // 2+3, 6+7 with either choice, 8+9 with either pick, and the three pairs of small ones
        assert_eq!(p.len(), 8);
        assert!(p.iter().any(|p| p.add == vec![8, 9, 11]) && !p.iter().any(|p| p.add.contains(&10) && p.add.contains(&11)));
        assert_eq!(p.iter().filter(|p| p.add == vec![6, 7]).map(|p| p.choice[&7].clone()).collect::<Vec<_>>(), vec!["Hot", "Cold"]);
        assert!(p.iter().all(|p| p.add.iter().filter(|i| a.get(**i).unwrap().cost > 0.0).count() == 2));
        // further in
        let deep = asc(&[2, 3]).paths(2);
        assert!(deep.iter().any(|p| p.add == vec![4, 5]) && deep.iter().all(|p| !p.add.contains(&12)));
        assert!(asc(&[2, 3, 6, 7]).paths(1).iter().any(|p| p.add == vec![12]));
    }
    #[test]
    fn a_choice_says_what_it_does() {
        let a = asc(&[]);
        assert_eq!(a.says(7, Some(&"Cold".to_string())), (vec!["does Cold".to_string()], true));
        assert!(!a.says(7, Some(&"Hot".to_string())).1);
        let p = Path { add: vec![6, 7], choice: [(7, "Hot".to_string())].into() };
        assert_eq!(a.goal(&p).map(|g| a.call(&p, g)).as_deref(), Some("Hot"));
        assert_eq!(a.take_lines(&p), vec!["Take n6", "Take n7 and choose Hot (does Hot)"]);
        // the pick, not the passive it comes with
        assert_eq!(a.goal(&Path { add: vec![8, 9, 11], ..Default::default() }), Some(11));
    }
    #[test]
    fn unspent_ascendancy_points_only_when_sure() {
        assert_eq!([0, 1, 2, 3, 4, 5, 6, 7, 8].map(asc_unspent), [2, 1, 0, 1, 0, 1, 0, 1, 0]);
        assert_eq!(asc(&[8, 9, 10]).spent(), 2); // the pick came for nothing
        assert_eq!([1, 3, 5].map(|n| trial_words(n)).join("; "), "take the Trial of the Sekhemas, in act 2; take the Trial of Chaos, in act 3; take a trial of level 60 or higher");
    }
    #[test]
    fn a_hidden_drawback_is_never_the_best() {
        let mut a = asc(&[]);
        a.nodes[2].partial = true;
        a.nodes[2].sd = vec!["50% less Armour".into()];
        let t = |add: &[i64], value| Tried { path: Path { add: add.to_vec(), ..Default::default() }, after: Stats::default(), value, own: value, hidden: false };
        let tried = vec![t(&[2, 3], 0.5), t(&[8, 9, 10], 0.1), t(&[2, 6], 0.1005)];
        assert_eq!(best_path(&a, &tried, true).unwrap().path.add, vec![8, 9, 10]); // (as good as two small ones, and bigger)
        assert_eq!(best_path(&a, &tried, false).unwrap().path.add, vec![2, 3]);
        assert!(best_path(&a, &[], true).is_none());
    }
    #[test]
    fn weapon_set_points_are_spent_twice() {
        assert_eq!(set_points_left(&[6.0, 2.0], 1.0), (0, 4));
        assert_eq!(set_points_left(&[6.0, 2.0], 2.0), (4, 0));
        assert_eq!(set_points_left(&[], 1.0), (0, 0));
    }
    #[test]
    fn a_weapon_set_goes_on_from_its_own_passives() {
        let g = |id: i64, ty: &str, links: &[i64], set: f64, alloc| GNode { id, name: format!("n{id}"), ty: ty.into(), links: links.to_vec(), set, alloc, ..Default::default() };
        // 1 start – 2(set 1) – 3; 1 – 4(set 2) – 5 – 6(socket) – 7
        let nodes = vec![g(1, "ClassStart", &[2, 4], 0.0, true), g(2, "Normal", &[3], 1.0, true), g(3, "Normal", &[], 0.0, false), g(4, "Normal", &[5], 2.0, true), g(5, "Normal", &[6], 0.0, false), g(6, "Socket", &[7], 0.0, false), g(7, "Normal", &[], 0.0, false)];
        let t = Tree { g: Graph::new(nodes), alloc: HashSet::from([1, 2, 4]), plan: HashSet::new(), soft: HashSet::new() };
        assert_eq!(near(&t, &t.alloc, 9), HashSet::new()); // ordinary points can't go on from either
        let (one, two) = (set_tree(&t, 1.0), set_tree(&t, 2.0));
        assert_eq!(near(&one, &one.alloc, 9), HashSet::from([3]));
        assert_eq!(near(&two, &two.alloc, 9), HashSet::from([5]));
    }
    #[test]
    fn a_jewel_has_stats_of_one_base() {
        let m = |x: &str, prefix, on: &[&str]| JewelMod { lines: vec![x.into()], prefix, group: x.into(), on: on.iter().map(|b| b.to_string()).collect() };
        let mods = vec![m("a", true, &["Ruby"]), m("b", true, &["Ruby", "Emerald"]), m("c", true, &["Ruby"]), m("d", false, &["Emerald"]), m("e", false, &["Sapphire"])];
        let (base, want, also) = choose_jewel(&mods, &[0.05, 0.04, 0.03, 0.055, 0.0]).unwrap();
        assert_eq!((base.as_str(), want, also), ("Emerald", vec![3, 1], vec![]));
        // at most two prefixes, and nothing that does nothing
        let (base, want, also) = choose_jewel(&mods, &[0.05, 0.04, 0.03, 0.001, 0.0]).unwrap();
        assert_eq!((base.as_str(), want, also), ("Ruby", vec![0, 1], vec![]));
        assert!(choose_jewel(&mods, &[0.0; 5]).is_none());
    }
    #[test]
    fn some_jewels_are_left_to_you() {
        assert!(reshapes_tree("Passives in radius are Conquered by the Kalguur"));
        assert!(!reshapes_tree("Notable Passive Skills in Radius also grant 5% increased Damage"));
    }
}
