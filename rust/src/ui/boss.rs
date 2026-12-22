//! The next boss on Home, and what the store keeps about it (boss.rs has the rules).
use gpui_kit::*;

use super::store::Store;
use super::tabs::{on, switch_row};
use super::view::MainView;
use super::*;
use crate::boss::{Boss, Progress};
use crate::brain::{BossFight, BrainPlan, Cost};
use crate::maps::{Choice, Outcomes};
use crate::model::Analysis;
use crate::road::{Goal, Trail};

/// Resistances first or more damage, as Home shows it.
pub struct MapChoice {
    /// none = not chosen yet: the rows are open, and the plan on screen is resistances first
    pub chosen: Option<Choice>,
    /// the two rows; false = one quiet line with "Change"
    pub open: bool,
    /// where each way leads. None = the other one isn't worked out (yet): the rows go without their lines. Never None before the
    /// first choice
    pub both: Option<Outcomes>,
}
impl MapChoice {
    /// The one the plan on screen follows.
    pub fn used(&self) -> Choice {
        self.chosen.unwrap_or(Choice::Resistances)
    }
}

/// Maps (road.rs has the rules).
impl Store {
    /// What's next; None outside maps.
    pub fn goal(&self) -> Option<Goal> {
        None
    }
    /// What is known about maps for the character shown.
    pub fn trail(&self) -> Trail {
        self.st.bosses.get(&self.boss_who).map(|p| p.trail.clone()).unwrap_or_default()
    }
    pub fn is_beaten(&self, b: &Boss) -> bool {
        self.st.bosses.get(&self.boss_who).map_or(false, |p| crate::road::is_beaten(p, b))
    }
    /// Ticked or unticked on the path, with what follows from it.
    pub fn set_beaten(&mut self, _b: &'static Boss, _on: bool, _cx: &mut Context<Self>) {}
    /// "Not yet", when Home asks whether a boss is beaten.
    pub fn not_beaten_yet(&mut self, _b: &'static Boss, _cx: &mut Context<Self>) {}

    /// None = nothing to decide, or not known yet: show nothing.
    pub fn map_choice(&self) -> Option<MapChoice> {
        None
    }
    /// Take a way. Also folds the rows, when it's the one in use.
    pub fn choose_way(&mut self, _c: Choice, _cx: &mut Context<Self>) {}
    /// "Change": the two rows again, until one is taken.
    pub fn reopen_choice(&mut self, _cx: &mut Context<Self>) {}
}

impl Store {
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
        let yours = self.chars.iter().any(|c| c.name == who) || self.st.acts.contains_key(&who);
        Some(who).filter(|w| yours && !self.boss_who.is_empty() && *w != self.boss_who)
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
    /// The boss the plan aims at.
    pub fn boss_aim(&self) -> Option<&'static Boss> {
        self.st.bosses.get(&self.boss_who)?.aimed()
    }
    /// The one to show: what the plan aims at, else the next one.
    pub fn boss_shown(&self) -> Option<&'static Boss> {
        self.boss_aim().or_else(|| self.boss_progress().next(crate::journey::act_num(&self.st.act), &self.rewards_done()))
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
        self.boss_progress_mut().past.insert(b.key());
        self.save(cx);
        if self.leave_boss(cx) {
            self.analyze(cx);
        }
    }
    /// Past the boss the plan aims at: back to the normal plan. True = everything has to be calculated again.
    pub(super) fn leave_boss(&mut self, cx: &mut Context<Self>) -> bool {
        let (act, done) = (crate::journey::act_num(&self.st.act), self.rewards_done());
        let Some(b) = self.boss_progress_mut().leave(act, &done) else { return false };
        self.save(cx);
        self.toast(format!("You're past {}. The plan is back to normal.", b.name), Tone::Blue, cx);
        true
    }
    /// The log named a new area.
    pub(super) fn boss_area(&mut self, code: &str, level: u32, cx: &mut Context<Self>) {
        self.boss_progress_mut().enter(code, level);
        self.save(cx);
        if self.leave_boss(cx) {
            self.analyze(cx);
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
        let b = s.boss_shown()?;
        let on_ = s.boss_aim().is_some();
        let gap = b.level as f64 - a.level();
        let text = [
            Some(b.hits_with()),
            crate::boss::stand(&a.you().state.stats, &b.damage),
            (gap >= 3.0).then(|| format!("The area is level {}, {gap:.0} above you.", b.level)),
        ];
        let ready = s.brain.as_ref().map_or(false, |p| p.boss.as_ref().map(|f| &f.name) == Some(&b.name));
        let about = match (on_, ready) {
            (false, _) => "Turn it on and the plan above goes for what helps you here.",
            (true, false) => "Working out the plan for it.",
            (true, true) => "The plan above is for this fight, and every number is against a boss. This goes off by itself once you're past it.",
        };
        let key = b.key();
        Some(
            section(format!("Next: {}, {}", b.name, b.place), Some(text.into_iter().flatten().collect::<Vec<_>>().join(" ").into())).child(
                col()
                    .gap(px(0.))
                    .child(switch_row("boss-aim", "Get ready for this fight", Some(about.into()), on_, store, move |s, cx| {
                        let to = (s.boss_aim().is_none()).then(|| key.clone());
                        s.aim_at_boss(to, cx)
                    }))
                    .child(row().child(link("boss-beaten", "I've beaten it").on_click(on(store, move |s, cx| s.boss_beaten(b, cx))))),
            ),
        )
    }
}
