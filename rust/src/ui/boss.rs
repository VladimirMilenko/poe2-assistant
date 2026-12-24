//! The next boss on Home, and what the store keeps about it (boss.rs has the rules).
use gpui_kit::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use super::store::{bg, Store};
use super::tabs::{on, switch_row};
use super::view::MainView;
use super::*;
use crate::account::now_ms;
use crate::assess::Tab;
use crate::assistant::Request;
use crate::boss::{Boss, Progress};
use crate::brain::{BossFight, BrainPlan, Context as Asked, Cost, Worked};
use crate::journey::act_num;
use crate::maps::{Choice, Maps, Outcome, Outcomes};
use crate::model::Analysis;
use crate::road::{self, Goal, Trail};

/// Resistances first or more damage, as Home shows it.
pub struct MapChoice {
    /// none = not chosen yet: the rows are open, and the plan on screen is resistances first
    pub chosen: Option<Choice>,
    /// the two rows; false = one quiet line with "Change"
    pub open: bool,
    /// where each way leads. None = the other one isn't worked out (yet). Never None before the first choice
    pub both: Option<Outcomes>,
    /// where the plan on screen leads, for as long as `both` isn't there
    pub shown: Option<Outcome>,
    /// the other one couldn't be worked out
    pub failed: bool,
}
impl MapChoice {
    /// The line under a way.
    pub fn line(&self, c: Choice) -> String {
        match (&self.both, &self.shown) {
            (Some(b), _) => crate::mapwords::choice_line(b.get(c)),
            (_, Some(o)) if c == self.used() => crate::mapwords::choice_line(o),
            _ if self.failed => "This couldn't be worked out right now.".into(),
            _ => "Being worked out.".into(),
        }
    }
    /// The one the plan on screen follows.
    pub fn used(&self) -> Choice {
        self.chosen.unwrap_or(Choice::Resistances)
    }
}

/// The other way to plan in maps, for the character on screen. The one in use is the store's `analysis` and `brain`, as always.
#[derive(Default)]
pub(super) struct Ways {
    /// what the plan on screen was asked for
    pub(super) asked: Option<Asked>,
    /// the other way, ready to switch to
    other: Option<Worked>,
    /// where both lead, and if that's something to decide. The last answer stays until the next one is in, like the plan does
    both: Option<(Outcomes, bool)>,
    /// "Change" was pressed
    open: bool,
    /// counts runs: only the newest may answer, the others stop
    run: Arc<AtomicU64>,
    going: bool,
    /// runs for this plan that came to nothing
    tries: u8,
    /// the player took the way that is still being worked out
    waiting: bool,
    /// `brain::take_over` runs
    taking: bool,
}
impl Ways {
    fn stop(&mut self) {
        self.run.fetch_add(1, Ordering::SeqCst);
        self.going = false;
    }
    /// The plan is made anew: what was worked out next to the last one is out of date.
    pub(super) fn outdated(&mut self) {
        self.stop();
        (self.other, self.tries) = (None, 0);
    }
    /// Another character or build.
    pub(super) fn forget(&mut self) {
        self.stop();
        *self = Ways { run: self.run.clone(), taking: self.taking, ..Default::default() };
    }
}

/// The other way is given up after this many runs more than one that came to nothing.
const TRIES: u8 = 1;
/// What Home shows. `short`: a resistance is clearly short now. `both`: where the ways lead, and if that's something to decide.
fn choice_shown(chosen: Option<Choice>, open: bool, short: bool, both: Option<&(Outcomes, bool)>) -> Option<MapChoice> {
    let matter = both.map(|b| b.1);
    let show = match chosen {
        None => short && matter == Some(true),
        Some(Choice::Resistances) => open || short && matter != Some(false),
        Some(Choice::Damage) => true, // the way back
    };
    show.then(|| MapChoice { chosen, open: open || chosen.is_none(), both: both.map(|b| b.0.clone()), shown: None, failed: false })
}
/// What a click on a way takes.
#[derive(Debug, PartialEq)]
enum Take {
    /// it's the one on screen
    Nothing,
    /// the other one is ready
    Switch,
    /// it's nearly there
    Wait,
    Calculate,
}
/// `used`: the way on screen. `busy`: an analysis is running, and what it was asked for may be the other way. `ready`: the other one
/// fits the character as it is now.
fn take(c: Choice, used: Option<Choice>, busy: bool, ready: bool, going: bool) -> Take {
    match used {
        _ if busy => Take::Calculate,
        Some(u) if u == c => Take::Nothing,
        Some(_) if ready => Take::Switch,
        Some(_) if going => Take::Wait,
        _ => Take::Calculate,
    }
}

/// Maps (road.rs has the rules).
impl Store {
    fn in_maps(&self) -> bool {
        act_num(&self.st.act) >= 7
    }
    /// What's next; None outside maps.
    pub fn goal(&self) -> Option<Goal> {
        self.in_maps().then(|| road::goal(&self.boss_progress()))
    }
    /// What is known about maps for the character shown.
    pub fn trail(&self) -> Trail {
        self.st.bosses.get(&self.boss_who).map(|p| p.trail.clone()).unwrap_or_default()
    }
    pub fn is_beaten(&self, b: &Boss) -> bool {
        self.st.bosses.get(&self.boss_who).map_or(false, |p| road::is_beaten(p, b))
    }
    /// Ticked or unticked on the path, with what follows from it.
    pub fn set_beaten(&mut self, b: &'static Boss, on: bool, cx: &mut Context<Self>) {
        let before = self.maps_now();
        let p = self.boss_progress_mut();
        if on { road::beat(p, b) } else { road::unbeat(p, b) }
        self.save(cx);
        if self.leave_boss(cx) {
            self.analyze(cx);
        } else {
            self.maps_moved(before, cx);
        }
    }
    /// "Not yet", when Home asks whether a boss is beaten.
    pub fn not_beaten_yet(&mut self, b: &'static Boss, cx: &mut Context<Self>) {
        road::not_yet(self.boss_progress_mut(), b);
        self.save(cx);
    }
    /// For `Request::maps`.
    pub(super) fn maps_now(&self) -> Option<Maps> {
        let p = self.st.bosses.get(&self.boss_who).cloned().unwrap_or_default();
        self.in_maps().then(|| Maps::new(road::aim_level(&p), p.trail.choice))
    }
    /// You got further. The next places may ask for more than the ones before.
    fn maps_moved(&mut self, before: Option<Maps>, cx: &mut Context<Self>) {
        match self.maps_now() {
            now if now == before => {}
            // it only makes a difference to the other way, unless that's what was chosen a moment ago and isn't there yet
            Some(m) if !m.caps => {
                if self.stop_waiting() {
                    return self.analyze(cx);
                }
                self.ways.outdated();
                self.think_of_other(cx);
            }
            _ => self.analyze(cx),
        }
    }
    /// The block for the coach; "" outside maps.
    pub(super) fn maps_for_coach(&self, a: &Analysis) -> String {
        self.goal().map_or(String::new(), |g| crate::mapwords::coach_note(a, &g, &self.trail(), now_ms()))
    }

    // ───────── resistances first, or more damage ─────────

    /// None = nothing to decide, or not known yet: show nothing.
    pub fn map_choice(&self) -> Option<MapChoice> {
        let a = self.analysis.as_ref().filter(|a| self.in_maps() && a.you.is_some())?;
        let mut c = choice_shown(self.trail().choice, self.ways.open, short(a), self.ways.both.as_ref())?;
        c.shown = self.brain.as_ref().filter(|p| p.maps.map(Maps::choice) == Some(c.used())).map(|p| Outcome::of(p));
        c.failed = self.ways.tries > TRIES;
        Some(c)
    }
    /// Take a way. Also folds the rows, when it's the one in use.
    pub fn choose_way(&mut self, c: Choice, cx: &mut Context<Self>) {
        self.boss_progress_mut().trail.choice = Some(c);
        if let (true, Some(t), Some(a)) = (self.boss_who.is_empty(), self.track.as_deref(), self.analysis.as_ref()) {
            self.st.learn.choose(t, c, &a.you().details);
        }
        self.ways.open = false;
        self.save(cx);
        if self.stop_waiting() {
            self.replanning = false;
        }
        let used = self.made_from.as_ref().and_then(|r| r.maps).map(Maps::choice);
        let ready = self.ways.other.as_ref().map_or(false, |w| w.req.key() == self.request().key());
        match take(c, used, self.busy, ready, self.ways.going) {
            Take::Nothing => {}
            Take::Switch => self.switch_way(cx),
            t => {
                // (the page says that the plan on it isn't the one asked for any more)
                self.replanning = self.brain.is_some();
                if t == Take::Wait {
                    (self.ways.waiting, self.brain_busy) = (true, true);
                } else {
                    self.analyze(cx);
                }
            }
        }
    }
    /// "Change": the two rows again, until one is taken.
    pub fn reopen_choice(&mut self, cx: &mut Context<Self>) {
        self.ways.open = true;
        self.think_of_other(cx);
        cx.notify();
    }
    /// Nobody waits for the way that was taken any more. True = somebody did.
    pub(super) fn stop_waiting(&mut self) -> bool {
        let was = std::mem::take(&mut self.ways.waiting);
        if was {
            self.brain_busy = false;
        }
        was
    }
    /// The other way is on its way. (Nothing on the pages waits for it.)
    #[cfg(feature = "shots")]
    pub fn thinking_of_other(&self) -> bool {
        self.ways.going || self.ways.taking
    }

    /// The plan is on screen and nothing else runs: work out where the other way leads, if that can be of interest.
    pub(super) fn think_of_other(&mut self, cx: &mut Context<Self>) {
        // (what to do to your items is worked out on the same character: it goes first, and calls this when done)
        if self.busy || self.brain_busy || self.improve_busy || self.ways.going || self.ways.other.is_some() {
            return;
        }
        let (Some(shown), Some(a), Some(p), Some(asked), Some(m)) = (self.made_from.clone(), self.analysis.clone(), self.brain.clone(), self.ways.asked.clone(), self.maps_now()) else {
            self.ways.both = None;
            return;
        };
        if shown.maps.map(Maps::choice) != Some(m.choice()) || self.ways.tries > TRIES || !(short(&a) || self.ways.open) {
            self.ways.both = None;
            return;
        }
        let req = Request { maps: Some(Maps::new(m.level, Some(m.choice().other()))), ..shown.clone() };
        self.ways.stop();
        self.ways.going = true;
        let (svc, run) = (self.svc.clone(), self.ways.run.clone());
        let no = run.load(Ordering::SeqCst);
        let on_screen = a.clone();
        let rx = bg(move || crate::brain::think_aside(&svc, &on_screen, &req, &asked, &|| run.load(Ordering::SeqCst) != no));
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await.unwrap_or_else(|_| Err(anyhow::anyhow!("failed")));
            let _ = this.update(cx, |s, cx| {
                if s.ways.run.load(Ordering::SeqCst) != no {
                    return;
                }
                s.ways.going = false;
                match r {
                    Ok(Some(w)) => {
                        let both = Outcomes::of(m, &p, &w.plan);
                        let matter = both.matter(&a.you().state.stats);
                        s.ways.both = Some((both, matter));
                        s.ways.other = Some(w);
                        if s.stop_waiting() {
                            s.switch_way(cx);
                        }
                    }
                    other => {
                        if let Err(e) = other {
                            crate::logfile::log(format!("the other way: {e:#}"));
                        }
                        s.ways.tries += 1;
                        if s.stop_waiting() {
                            s.analyze(cx);
                        } else {
                            s.think_of_other(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The pages change to the other way at once, and it's the plan everything counts for from here on: item checks, the coach, and
    /// what is remembered about its steps.
    fn switch_way(&mut self, cx: &mut Context<Self>) {
        let (Some(w), Some(now)) = (self.ways.other.take(), self.on_screen()) else { return };
        self.ways.other = Some(now);
        (self.made_from, self.analysis, self.brain, self.ways.asked) = (Some(w.req), Some(w.analysis.clone()), Some(w.plan.clone()), Some(w.ctx));
        self.replanning = false;
        self.coach = None; // it was about the other plan
        if let Some(t) = self.st.learn.get_mut(self.track.as_deref()) {
            t.switch(&w.analysis, &w.plan, now_ms());
        }
        self.save(cx);
        self.offers_into_plan();
        self.refresh_filter(false, cx);
        self.take_over(cx);
        self.improve_worn(cx);
        self.recheck_waiting(cx); // (with more damage nothing waits for resistances)
    }
    fn on_screen(&self) -> Option<Worked> {
        Some(Worked { req: self.made_from.clone()?, analysis: self.analysis.clone()?, plan: self.brain.clone()?, ctx: self.ways.asked.clone()? })
    }
    fn take_over(&mut self, cx: &mut Context<Self>) {
        let Some(w) = self.on_screen().filter(|_| !self.ways.taking) else { return };
        self.ways.taking = true;
        let (svc, key) = (self.svc.clone(), w.analysis.key.clone());
        let rx = bg(move || crate::brain::take_over(&svc, &w));
        cx.spawn(async move |this, cx| {
            let r = rx.recv_async().await;
            let _ = this.update(cx, |s, cx| {
                s.ways.taking = false;
                if let Ok(Err(e)) = r {
                    crate::logfile::log(format!("the way taken: {e:#}"));
                }
                // changed back meanwhile (a new analysis or plan sees to it by itself)
                if !s.busy && !s.brain_busy && s.analysis.as_ref().map_or(false, |a| a.key != key) {
                    s.take_over(cx);
                }
            });
        })
        .detach();
    }
}
/// A resistance is clearly short on the character as it is.
fn short(a: &Analysis) -> bool {
    a.you.as_ref().map_or(false, |y| !crate::maps::gaps(&y.state.stats).is_empty())
}

impl Store {
    /// One of your own characters.
    pub(super) fn yours(&self, name: &str) -> bool {
        (!name.is_empty() && self.boss_who == name) || self.chars.iter().any(|c| c.name == name) || self.st.acts.contains_key(name)
    }
    /// The game's log names whoever levels up, which is rare in maps. Something else showed that this one is being played.
    pub(super) fn plays(&mut self, name: &str) {
        self.svc.log.status.lock().unwrap().character = Some(name.to_string());
        self.st.bosses.iter_mut().filter(|b| !b.0.is_empty() && b.0 != name).for_each(|b| road::not_me(b.1));
    }
    /// The character the app shows. (Reads a file: kept in `boss_who`.)
    pub(super) fn playing(&self) -> String {
        if !self.st.use_account {
            return String::new();
        }
        self.svc.account.poe().character.or_else(|| crate::config::stored_character().map(|c| c.name)).unwrap_or_default()
    }
    /// The game's log is about another character of yours than the one the app shows. (It names whoever levels up near you, so a
    /// name that isn't one of yours says nothing.)
    pub(super) fn someone_else(&self) -> Option<String> {
        let who = self.svc.log.status.lock().unwrap().character.clone()?;
        Some(who).filter(|w| self.yours(w) && !self.boss_who.is_empty() && *w != self.boss_who)
    }
    /// With the area the game's log last named, also when the app wasn't running then.
    fn boss_progress(&self) -> Progress {
        let mut p = self.st.bosses.get(&self.boss_who).cloned().unwrap_or_default();
        let area = self.svc.log.status.lock().unwrap().area_code.clone();
        if let Some(c) = area.filter(|_| self.someone_else().is_none()) {
            p.area = c;
        }
        p
    }
    pub(super) fn boss_progress_mut(&mut self) -> &mut Progress {
        self.st.bosses.entry(self.boss_who.clone()).or_default()
    }
    /// The boss the plan aims at. (One in maps only counts there: the act can be set back by hand.)
    pub fn boss_aim(&self) -> Option<&'static Boss> {
        self.st.bosses.get(&self.boss_who)?.aimed().filter(|b| b.act < 7 || self.in_maps())
    }
    /// The one to show: what the plan aims at, else the next one.
    pub fn boss_shown(&self) -> Option<&'static Boss> {
        self.boss_aim().or_else(|| self.boss_progress().next(act_num(&self.st.act), &self.rewards_done()))
    }
    /// Every number is for a boss fight: picked on the Combat page, or because the plan aims at one.
    pub fn fighting_boss(&self) -> bool {
        self.st.combat_mode == "boss" || self.boss_aim().is_some()
    }
    pub fn aim_at_boss(&mut self, to: Option<String>, cx: &mut Context<Self>) {
        self.boss_progress_mut().aim = to;
        self.save(cx);
        self.analyze(cx);
    }
    /// "I've beaten it": the log doesn't say so.
    pub fn boss_beaten(&mut self, b: &'static Boss, cx: &mut Context<Self>) {
        if b.act >= 7 {
            return self.set_beaten(b, true, cx);
        }
        self.boss_progress_mut().past.insert(b.key());
        self.save(cx);
        if self.leave_boss(cx) {
            self.analyze(cx);
        }
    }
    /// Past the boss the plan aims at: back to the normal plan. True = everything has to be calculated again.
    pub(super) fn leave_boss(&mut self, cx: &mut Context<Self>) -> bool {
        let (act, done) = (act_num(&self.st.act), self.rewards_done());
        let Some(b) = self.boss_progress_mut().leave(act, &done) else { return false };
        self.save(cx);
        self.toast(format!("You're past {}. The plan is {}.", b.name, if b.act >= 7 { "for maps again" } else { "back to normal" }), Tone::Blue, cx);
        true
    }
    /// The log named a new area.
    pub(super) fn boss_area(&mut self, code: &str, level: u32, cx: &mut Context<Self>) {
        let (before, new) = (self.maps_now(), act_num(&self.st.act) == 6);
        let p = self.boss_progress_mut();
        road::step(p, code, level, now_ms(), new, true);
        p.enter(code, level);
        self.save(cx);
        if self.leave_boss(cx) {
            self.analyze(cx);
        } else {
            self.maps_moved(before, cx);
        }
    }
}

/// Home's sentence and the line under it when the plan is for a fight: damage or tankiness as always, or the hits you survive when
/// that's what it does most.
pub(super) fn headline(p: &BrainPlan, f: &BossFight, says: Vec<(String, u32)>, note: String) -> (Vec<(String, u32)>, String) {
    use crate::combat::{dps_of, ehp_of};
    let n = p.steps.iter().filter(|s| s.cost == Cost::Free).count();
    let free = n > 0;
    let to = if free { &p.free } else { &p.full };
    let up = |g: fn(&crate::model::Stats) -> f64| g(to) / g(&p.now).max(1.0) - 1.0;
    let most = up(dps_of).max(up(ehp_of));
    let note = format!("For {}. {note}", f.name);
    if p.steps.is_empty() {
        return (says, note);
    }
    match crate::boss::headline(to, &p.now, f) {
        Some((a, b, what, by)) if by > most => {
            // the line under it goes on about the same number
            let then = crate::boss::headline(&p.full, to, f).map(|x| format!(" After that, the steps below can take you to {}.", x.1)).unwrap_or_default();
            let note = match n {
                0 => note,
                1 => format!("For {}. One change you can make right now.{then}", f.name),
                k => format!("For {}. {} changes you can make right now, in this order.{then}", f.name, crate::assess::cap(&count(k))),
            };
            (vec![(format!("{a} → "), SOFT), (format!("{b} {what}{}", if free { ", for free" } else { "" }), INK)], note)
        }
        // a charm alone: it's in no number
        _ if most < 0.005 => (vec![(format!("Get ready for {}", f.name), INK)], note),
        _ => (says, note),
    }
}

impl MainView {
    /// Who's next, what it hits with, how you stand against that, and the switch that makes the plan aim at it.
    pub(super) fn next_boss(&self, s: &Store, a: &Analysis, store: &Entity<Store>) -> Option<Div> {
        if let Some(g) = s.goal() {
            return Some(self.next_in_maps(s, a, g, store));
        }
        let b = s.boss_shown()?;
        let gap = b.level as f64 - a.level();
        let text = [
            Some(b.hits_with()),
            crate::boss::stand(&a.you().state.stats, &b.damage),
            (gap >= 3.0).then(|| format!("The area is level {}, {gap:.0} above you.", b.level)),
        ];
        Some(
            section(format!("Next: {}, {}", b.name, b.place), Some(text.into_iter().flatten().collect::<Vec<_>>().join(" ").into())).child(
                col()
                    .gap(px(0.))
                    .child(aim_switch(s, b, store))
                    .child(row().child(link("boss-beaten", "I've beaten it").on_click(on(store, move |s, cx| s.boss_beaten(b, cx))))),
            ),
        )
    }
    /// The same in maps: the next place on the main path, and how ready you are for it.
    fn next_in_maps(&self, s: &Store, a: &Analysis, g: Goal, store: &Entity<Store>) -> Div {
        // the boss the plan gets you ready for comes first
        let g = match s.boss_aim() {
            Some(b) if g != Goal::Ask(b) => Goal::Boss(b),
            _ => g,
        };
        let plan = s.brain.as_deref().filter(|_| !s.replanning);
        let (title, text) = crate::mapwords::next_text(&g, &a.you().state.stats, plan, &s.trail(), s.hc_mode(), now_ms());
        let part = section(title, Some(text.into()));
        let links = || row().flex_wrap().gap(px(S16));
        match g {
            Goal::First | Goal::Done => part,
            Goal::Boss(b) => part.child(
                col().gap(px(0.)).child(aim_switch(s, b, store)).child(
                    links()
                        .child(link("boss-beaten", "I've beaten it").on_click(on(store, move |s, cx| s.boss_beaten(b, cx))))
                        .child(link("boss-further", "I'm further along").on_click(on(store, |s, cx| s.set_tab(Tab::Journey, cx)))),
                ),
            ),
            Goal::Ask(b) => part.child(
                links()
                    .child(link("boss-yes", "Yes").on_click(on(store, move |s, cx| s.set_beaten(b, true, cx))))
                    .child(link("boss-no", "Not yet").on_click(on(store, move |s, cx| s.not_beaten_yet(b, cx)))),
            ),
        }
    }
}
/// Makes the plan aim at this boss.
fn aim_switch(s: &Store, b: &'static Boss, store: &Entity<Store>) -> impl IntoElement {
    let on_ = s.boss_aim().is_some();
    let ready = s.brain.as_ref().map_or(false, |p| p.boss == Some(b.fight()));
    let about = match (on_, ready) {
        (false, _) => "Turn it on and the plan above goes for what helps you here.",
        (true, false) => "Working out the plan for it.",
        (true, true) if b.act >= 7 => "The plan above is for this fight, and every number is against a boss. Say when you've beaten it.",
        (true, true) => "The plan above is for this fight, and every number is against a boss. This goes off by itself once you're past it.",
    };
    switch_row("boss-aim", "Get ready for this fight", Some(about.into()), on_, store, move |s, cx| {
        let to = (s.boss_aim().is_none()).then(|| b.key());
        s.aim_at_boss(to, cx)
    })
}

#[cfg(test)]
mod tests {
    // (not everything: gpui has a `test` of its own)
    use super::{choice_shown, take, Arc, Choice, Ordering, Outcomes, Take, Ways};
    use Choice::{Damage, Resistances};

    #[test]
    fn the_choice_shows_when_theres_something_to_decide() {
        let (yes, no) = ((Outcomes::default(), true), (Outcomes::default(), false));
        // (rows open?, with numbers?)
        let shown = |chosen, open, short, both| choice_shown(chosen, open, short, both).map(|c| (c.open, c.both.is_some()));
        // not chosen yet: only once both ways are known, and lead to different places
        assert_eq!(shown(None, false, true, Some(&yes)), Some((true, true)));
        for (short, both) in [(true, None), (true, Some(&no)), (false, Some(&yes)), (false, None)] {
            assert_eq!(shown(None, false, short, both), None);
        }
        // chosen: one quiet line, as long as it matters
        assert_eq!(shown(Some(Resistances), false, true, None), Some((false, false)));
        assert_eq!(shown(Some(Resistances), false, true, Some(&yes)), Some((false, true)));
        assert_eq!(shown(Some(Resistances), false, true, Some(&no)), None);
        assert_eq!(shown(Some(Resistances), false, false, None), None);
        // the way back from more damage is always there
        for (short, both) in [(true, None), (true, Some(&no)), (false, None), (false, Some(&yes))] {
            assert_eq!(shown(Some(Damage), false, short, both).map(|c| c.0), Some(false));
        }
        // "Change" keeps the rows until one is taken, with the numbers or still without
        for c in [Resistances, Damage] {
            assert_eq!(shown(Some(c), true, false, None), Some((true, false)));
            assert_eq!(shown(Some(c), true, true, Some(&no)), Some((true, true)));
        }
        assert_eq!(choice_shown(None, false, true, Some(&yes)).unwrap().used(), Resistances);
        assert_eq!(choice_shown(Some(Damage), false, true, None).unwrap().used(), Damage);
    }
    #[test]
    fn the_way_on_screen_has_its_numbers_from_the_start() {
        let mut c = choice_shown(Some(Damage), true, false, None).unwrap();
        c.shown = Some(crate::maps::Outcome { damage: 3723.0, tanky: 6370.0, ..Default::default() });
        assert!(c.line(Damage).ends_with("3,723 damage, 6,370 tankiness.") && c.line(Resistances) == "Being worked out.");
        c.failed = true;
        assert_eq!(c.line(Resistances), "This couldn't be worked out right now.");
        c.both = Some(Outcomes::default());
        assert!(c.line(Resistances).contains("0 damage"));
    }
    #[test]
    fn a_way_is_taken_with_as_little_work_as_possible() {
        let on = |used, busy, ready, going| take(Damage, used, busy, ready, going);
        assert_eq!(on(Some(Damage), false, true, false), Take::Nothing);
        assert_eq!(on(Some(Resistances), false, true, false), Take::Switch);
        assert_eq!(on(Some(Resistances), false, false, true), Take::Wait);
        assert_eq!(on(Some(Resistances), false, false, false), Take::Calculate);
        // an analysis is running: for new gear, or for the way that was taken a moment ago. It's asked again
        assert_eq!(on(Some(Damage), true, false, false), Take::Calculate);
        assert_eq!(on(Some(Resistances), true, true, false), Take::Calculate);
        // nothing on screen yet, or a plan of the campaign
        assert_eq!(on(None, false, false, false), Take::Calculate);
    }
    #[test]
    fn what_was_worked_out_goes_with_the_character() {
        let mut w = Ways { both: Some((Outcomes::default(), true)), open: true, going: true, waiting: true, tries: 2, ..Default::default() };
        let run = w.run.clone();
        // new gear: the run stops, and what's on screen stays until there's something newer
        w.outdated();
        assert_eq!((run.load(Ordering::SeqCst), w.going, w.tries, w.both.is_some(), w.open), (1, false, 0, true, true));
        // another character: nothing stays
        w.forget();
        assert_eq!((run.load(Ordering::SeqCst), w.both.is_some(), w.open, w.waiting), (2, false, false, false));
        assert!(Arc::ptr_eq(&run, &w.run));
    }
}
