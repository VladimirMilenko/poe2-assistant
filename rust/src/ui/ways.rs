//! Under a gear step: the ways to get it, the best first. Buying asks the trade site only when you press the button (its
//! requests are few, and shared with your browser).
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::gear::slot_find_list;
use super::tabs::{on, trim_num};
use super::view::MainView;
use super::*;
use crate::assess::Tone;
use crate::brain::{Way, WayKind};
use crate::craftplan::odds_and_price;

impl MainView {
    /// `worn`: there's something in the slot now. A step about crafting on that lists what else would improve it.
    pub fn ways(&self, s: &Store, slot: &str, ways: &[Way], worn: bool, me: &Entity<Self>) -> Option<Div> {
        if ways.is_empty() {
            return None;
        }
        let lines = ways.iter().enumerate().map(|(i, w)| {
            if w.kind == WayKind::Buy {
                return self.buy_way(s, slot, w, me);
            }
            let about = odds_and_price(w, worn);
            let inside = || how_lines(&w.how, w.kind == WayKind::CraftNew).into_any_element();
            self.fold(&format!("way-{slot}-{i}"), w.title.clone(), Some(about.into()), w.gain.as_ref().map(|g| gain_end(g, false).max_w(px(170.))), inside, me)
        });
        let guess = ways.iter().any(|w| w.chance.is_some());
        Some(
            col()
                .gap(px(S4))
                .child(label(if ways.iter().all(|w| w.kind == WayKind::CraftWorn && w.chance.is_none()) { "Also makes it better" } else { "Ways to do it" }))
                .child(rows(lines))
                .when(guess, |d| d.child(label("The odds are estimates, because the game doesn't tell how often each stat comes up. The gain next to them is what a good result typically gives.").max_w(px(620.)))),
        )
    }

    /// Buying: a button, then the best thing for sale and what it does for you.
    fn buy_way(&self, s: &Store, slot: &str, w: &Way, me: &Entity<Self>) -> Div {
        let busy = s.slot_busy.as_deref() == Some(slot);
        // (what was found for the character as it was before doesn't count any more)
        let key = s.analysis.as_ref().and_then(|a| a.key.clone()).unwrap_or_default();
        let found = s.slot_finds.get(slot).filter(|f| f.as_ref().map_or(true, |f| f.key == key));
        let budget = trim_num(s.st.shop_budget.max(1.0));
        let about = match found {
            _ if busy => "Trying what's for sale on your character. This takes a few seconds.".to_string(),
            Some(Ok(f)) => match f.at.map(|t| t.elapsed().as_secs() / 60) {
                Some(m) if m >= 2 => format!("Looked {m} minutes ago, for up to {} exalted.", trim_num(f.budget)),
                _ => format!("Looked just now, for up to {} exalted.", trim_num(f.budget)),
            },
            _ => format!("For up to {budget} exalted. The app tries what's for sale on your character."),
        };
        let sl = slot.to_string();
        let go = quiet(SharedString::from(format!("buy-{slot}")), if found.is_some() { "Look again" } else { "Look for one to buy" })
            .busy(busy)
            .blocked(s.slot_busy.is_some() && !busy)
            .tooltip("Asks the trade site once, for this slot only. Items priced in other orbs than Exalted aren't in the search. You can change the limit on the Gear page.")
            .on_click(on(&self.store, move |s, cx| s.find_slot_upgrades(sl.clone(), cx)));
        let head = plain_row().flex_wrap().gap_y(px(S8)).child(col().gap(px(0.)).flex_1().min_w(px(200.)).child(body(w.title.clone())).child(small(about))).child(go);
        let more = format!("buys-{slot}");
        let results = match found.filter(|_| !busy) {
            Some(Err(e)) => Some(note(Tone::Orange, sentences(e))),
            Some(Ok(f)) => {
                let n = if self.is_open(&more) { 6 } else { 1 };
                let rest = f.buys.len().min(6).saturating_sub(n);
                // buying replaces a unique: the gains leave out its skills and what can't be measured
                let lost = s.analysis.as_ref().and_then(|a| crate::uniqueloss::for_slot(a, slot)).filter(|_| !f.buys.is_empty()).and_then(|l| crate::uniqueloss::summary(&l));
                Some(
                    slot_find_list(f, slot, &self.store, s.session_present, n)
                        .when(rest > 0, |d| d.child(row().child(link(SharedString::from(format!("{more}-link")), format!("Show {rest} more")).on_click(Self::toggler(me, &more)))))
                        .children(lost.map(|t| note(Tone::Orange, t))),
                )
            }
            None => None,
        };
        col().gap(px(0.)).child(head).children(results.map(|r| div().min_w_0().pb(px(S16)).child(r)))
    }
}
