//! Saying no to advice and taking it back, and how earlier advice turned out: the store's side and the pieces the pages show.
use gpui_kit::*;
use std::sync::Arc;

use super::store::Store;
use super::tabs::on;
use super::view::{ago, MainView};
use super::*;
use crate::account::now_ms;
use crate::brain::{BrainPlan, DeclineWhy, Declined, StepKind};
use crate::decline::{joined, No, Part};

impl Store {
    pub fn declined(&self) -> &[Declined] {
        self.st.learn.get(self.track.as_deref()).map_or(&[], |t| &t.declined)
    }
    /// No to `parts` of a step. Its row goes at once, the plan without it follows.
    pub fn turn_down(&mut self, parts: &[Part], title: String, why: DeclineWhy, cx: &mut Context<Self>) {
        let (Some(a), Some(t)) = (self.analysis.as_ref(), self.st.learn.get_mut(self.track.as_deref())) else { return };
        let d = Declined { id: joined(parts), title, why, at: now_ms(), level: a.level() };
        let text = match d.back_at() {
            None => "That stays out of the plan. You can bring it back at the end of Home.".to_string(),
            Some(l) if why == DeclineWhy::CantGet => format!("The plan looks for something else. This comes back at level {l:.0}."),
            Some(l) => format!("Out of the plan until level {l:.0}."),
        };
        let id = d.id.clone();
        t.turn_down(d);
        self.toasts.retain(|t| t.undo.is_none()); // only the last one can be undone here
        self.toast(text, crate::assess::Tone::Gray, cx);
        if let Some(t) = self.toasts.last_mut() {
            t.undo = Some(id);
        }
        self.replan(cx);
    }
    pub fn bring_back(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(t) = self.st.learn.get_mut(self.track.as_deref()) {
            t.bring_back(id);
        }
        self.toasts.retain(|t| t.undo.as_deref() != Some(id));
        self.replan(cx);
    }
    /// What is turned down changed: what no longer belongs in the plan goes from every page, and a new one is worked out.
    fn replan(&mut self, cx: &mut Context<Self>) {
        let no = No::new(self.declined());
        if let Some(p) = self.brain.as_mut() {
            let p = Arc::make_mut(p);
            let gone: Vec<String> = p.steps.iter().filter(|s| no.all(&p.about(s))).map(|s| s.id.clone()).collect();
            p.steps.retain(|s| !gone.contains(&s.id));
            self.replanning = true;
        }
        self.save(cx);
        self.think(cx);
    }
    pub(super) fn on_advice(&mut self, c: crate::coach::AdviceChange, cx: &mut Context<Self>) {
        // (another character may have been picked meanwhile)
        if self.request().owner() != c.owner {
            return;
        }
        let Some(t) = self.st.learn.get_mut(self.track.as_deref()) else { return };
        if let Some(d) = c.down {
            t.turn_down(d);
        }
        if let Some(id) = &c.back {
            t.bring_back(id);
        }
        self.replan(cx);
    }
    /// For the coach: what was turned down, and how earlier steps turned out.
    pub(super) fn known_advice(&self) -> String {
        self.st.learn.get(self.track.as_deref()).map(crate::learn::for_coach).unwrap_or_default()
    }
    fn read_outcome(&mut self, key: &str, cx: &mut Context<Self>) {
        for o in self.st.learn.get_mut(self.track.as_deref()).into_iter().flat_map(|t| &mut t.results) {
            o.seen |= o.key == key;
        }
        self.save(cx);
    }
}

/// The page's sentence when the plan's own doesn't fit: its totals still count on what was turned down, or nothing is left.
pub fn other_headline(s: &Store, p: &BrainPlan) -> Option<(Vec<(String, u32)>, String)> {
    if s.replanning && !s.brain_busy && !s.busy {
        return Some((vec![("The plan needs another try".into(), INK)], "It couldn't be worked out again after your change, so the gains below are from before it. Refresh to try again.".into()));
    }
    if s.replanning {
        return Some((vec![("Planning again".into(), INK)], "The steps below are measured again after your change. That takes a few seconds.".into()));
    }
    (p.steps.is_empty() && !s.declined().is_empty()).then(|| (vec![("Nothing else for now".into(), INK)], "What would still help is what you turned down. It's at the end of this page.".into()))
}

impl MainView {
    /// A quiet way to say no to a step of the plan: the link, and what it opens.
    pub(super) fn say_no(&self, s: &Store, id: &str, me: &Entity<Self>) -> Option<(Div, Option<AnyElement>)> {
        let plan = s.brain.as_ref()?;
        let step = plan.steps.iter().find(|x| x.id == id)?;
        let parts = plan.about(step);
        let get = matches!(step.kind, StepKind::Gear | StepKind::Jewel);
        let level = s.analysis.as_ref().map_or(0.0, |a| a.level()) + crate::decline::BACK_AFTER;
        let no = |what: &[Part], title: &str, why: DeclineWhy| {
            let (what, title) = (what.to_vec(), title.to_string());
            on(&self.store, move |s: &mut Store, cx| s.turn_down(&what, title.clone(), why, cx))
        };
        let whys = || [(DeclineWhy::Later, "later", "Not now"), (DeclineWhy::CantGet, "cant", "Can't get it"), (DeclineWhy::Never, "never", "Never")].into_iter().filter(|w| get || w.0 != DeclineWhy::CantGet);
        let (fold, some) = (format!("no-{id}"), format!("some-{id}"));
        let line = |key: String, text: String| press_row(SharedString::from(key)).py(px(S8)).min_h(px(38.)).child(body(text).flex_1());
        let choices = self.is_open(&fold).then(|| {
            let mut l: Vec<AnyElement> = whys()
                .map(|(why, key, _)| {
                    let text = match why {
                        DeclineWhy::Later => format!("Not now, ask again at level {level:.0}"),
                        DeclineWhy::CantGet => "I can't get it, look for another way".into(),
                        DeclineWhy::Never => "Never suggest this".into(),
                    };
                    line(format!("{key}-{id}"), text).on_click(no(&parts, &step.title, why)).into_any_element()
                })
                .collect();
            if parts.len() > 1 {
                let open = self.is_open(&some);
                l.push(line(format!("part-{id}"), "Only part of it".into()).child(chevron(open)).on_click(Self::toggler(me, &some)).into_any_element());
                if open {
                    let part = |p: &Part| {
                        let links = whys().map(|(why, key, text)| link(SharedString::from(format!("{key}-{}", p.id)), text).h(px(22.)).text_color(c(SOFT)).on_click(no(std::slice::from_ref(p), &p.title, why)));
                        slim_row().flex_wrap().child(small(p.title.clone()).flex_1().min_w(px(200.))).child(row().flex_wrap().gap_x(px(S16)).children(links))
                    };
                    l.push(self.reveal(&some, rows(parts.iter().map(part))));
                }
            }
            self.reveal(&fold, rows(l))
        });
        let link_ = link(SharedString::from(format!("not-{id}")), "Not for me").text_color(c(SOFT)).on_click(Self::toggler(me, &fold));
        Some((div().flex_none().child(link_), choices))
    }

    /// At the end of Home: what you turned down, and the way back.
    pub(super) fn turned_down(&self, s: &Store, me: &Entity<Self>) -> Option<Div> {
        let list = s.declined();
        if list.is_empty() {
            return None;
        }
        let content = || {
            rows(list.iter().map(|d| {
                let id = d.id.clone();
                let when = match d.back_at() {
                    None => "Until you bring it back".to_string(),
                    Some(l) if d.why == DeclineWhy::CantGet => format!("You can't get it. Back at level {l:.0}."),
                    Some(l) => format!("Back at level {l:.0}"),
                };
                let back = link(SharedString::from(format!("back-{}", d.id)), "Bring back").flex_none().on_click(on(&self.store, move |s, cx| s.bring_back(&id, cx)));
                plain_row().child(col().gap(px(0.)).flex_1().child(body(sentences(&d.title))).child(label(when))).child(back)
            }))
            .into_any_element()
        };
        Some(self.fold("turned-down", small(format!("{} you turned down", plural(list.len(), "thing"))), None, None, content, me))
    }

    /// How the last step you did turned out, for a while.
    pub(super) fn outcome_note(&self, s: &Store) -> Option<Div> {
        let o = s.st.learn.get(s.track.as_deref())?.news(now_ms())?;
        let key = o.key.clone();
        Some(
            row()
                .items_start()
                .gap(px(S16))
                .child(note(crate::assess::Tone::Gray, inks(&[(format!("{}. ", o.title), INK), (o.text.clone(), SOFT)])).flex_1())
                .child(link("outcome-ok", "OK").h(px(22.)).flex_none().on_click(on(&self.store, move |s, cx| s.read_outcome(&key, cx)))),
        )
    }

    /// Journey: what the steps you did gave.
    pub(super) fn outcomes(&self, s: &Store) -> Option<Div> {
        let r = &s.st.learn.get(s.track.as_deref())?.results;
        if r.is_empty() {
            return None;
        }
        Some(section("How the advice turned out", Some("Measured on your character after you did it.".into())).child(rows(r.iter().take(8).map(|o| {
            plain_row().items_start().child(col().gap(px(2.)).flex_1().child(body(o.title.clone())).child(small(o.text.clone()).max_w(px(560.)))).child(label(format!("Level {:.0}, {}", o.level, ago(o.at))).flex_none())
        }))))
    }
}
