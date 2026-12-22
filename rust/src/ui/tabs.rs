//! What several pages share: click handlers for store actions, the "nothing to show yet" page, a setting that is on or off.
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::store::Store;
use super::view::MainView;
use super::*;
use crate::assess::Tab;
use crate::brain::{BrainPlan, Step};
use crate::model::Analysis;

/// Click handler that runs a store action.
pub fn on<E: ?Sized>(store: &Entity<Store>, f: impl Fn(&mut Store, &mut Context<Store>) + 'static) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, _, cx| store.update(cx, |s, cx| f(s, cx))
}

/// A setting that is on or off. The whole row can be clicked.
pub fn switch_row(id: impl Into<SharedString>, name: impl IntoElement, about: Option<SharedString>, checked: bool, store: &Entity<Store>, f: impl Fn(&mut Store, &mut Context<Store>) + 'static) -> Stateful<Div> {
    switch_row_with(id, name, about, None, checked, store, f)
}
/// The same with something before the switch: what it's worth.
pub fn switch_row_with(id: impl Into<SharedString>, name: impl IntoElement, about: Option<SharedString>, end: Option<Div>, checked: bool, store: &Entity<Store>, f: impl Fn(&mut Store, &mut Context<Store>) + 'static) -> Stateful<Div> {
    let id: SharedString = id.into();
    let f = std::rc::Rc::new(f);
    let run = || {
        let (f, store) = (f.clone(), store.clone());
        move |cx: &mut App| store.update(cx, |s, cx| f(s, cx))
    };
    let (by_switch, by_row) = (run(), run());
    press_row(id.clone())
        .child(col().gap(px(0.)).flex_1().child(body(name)).children(about.map(small)))
        .children(end)
        .child(Switch::new(SharedString::from(format!("{id}-switch"))).cursor_pointer().checked(checked).on_click(move |_, _, cx| {
            cx.stop_propagation(); // or the row would switch it back
            by_switch(cx)
        }))
        .on_click(move |_, _, cx| by_row(cx))
}

/// Something you can do: what it is, a line about it, the button.
pub fn action_row(name: impl IntoElement, about: impl IntoElement, action: impl IntoElement) -> Div {
    plain_row().child(col().gap(px(0.)).flex_1().child(body(name)).child(small(about))).child(div().flex_none().child(action))
}

impl MainView {
    /// Shared "nothing to show yet" handling. Returns the analysis with a character, or a placeholder element.
    pub fn need_analysis(&self, cx: &mut Context<Self>) -> Result<std::sync::Arc<Analysis>, AnyElement> {
        let s = self.store.read(cx);
        match &s.analysis {
            Some(a) if a.you.is_some() => Ok(a.clone()),
            _ if s.waiting() => Err(match s.svc.account.poe().last_error.filter(|_| !s.syncing) {
                Some(e) => {
                    let retry = on(&self.store, |s: &mut Store, cx| s.sync_now(cx));
                    let setup = on(&self.store, |s: &mut Store, cx| s.set_tab(Tab::Setup, cx));
                    let buttons = row().gap(px(S16)).child(primary("retry", "Try again").on_click(retry)).child(link("err-setup", "Open setup").on_click(setup));
                    col().gap(px(S24)).child(empty("Your character couldn't be read", sentences(&e))).child(buttons).into_any_element()
                }
                None => col().gap(px(S16)).child(lead("Reading your character")).child(working("From the game's website. This takes a few seconds.")).into_any_element(),
            }),
            _ if s.busy => Err(col().gap(px(S16)).child(lead("Working out your numbers")).child(working("The first time takes a few seconds.")).into_any_element()),
            _ if crate::update::missing() && s.st.configured() => Err(empty("Your numbers come next", "They're worked out as soon as Path of Building is here.").into_any_element()),
            _ if s.error.is_some() => {
                let e = s.error.clone().unwrap_or_default();
                // trying again only helps when it was slow or fell over; anything else needs a look at the character
                let again = ["took too long", "timed out", "stopped", "not running", "busy", "bad reply", "went wrong"].iter().any(|k| e.contains(k));
                let (retry, setup) = (on(&self.store, |s: &mut Store, cx| s.analyze(cx)), on(&self.store, |s: &mut Store, cx| s.set_tab(Tab::Setup, cx)));
                let buttons = if again {
                    row().gap(px(S16)).child(primary("retry", "Try again").on_click(retry)).child(link("err-setup", "Open setup").on_click(setup))
                } else {
                    row().gap(px(S16)).child(primary("err-setup", "Open setup").on_click(setup)).child(link("retry", "Try again").on_click(retry))
                };
                Err(col().gap(px(S24)).child(empty(if again { "That didn't work" } else { "Your character couldn't be read" }, sentences(&e))).child(buttons).into_any_element())
            }
            _ => Err(col()
                .gap(px(S24))
                .child(empty("Who are you playing?", "Load your character and this page fills itself in."))
                .child(row().child(primary("go-setup", "Set up").on_click(on(&self.store, |s, cx| s.set_tab(Tab::Setup, cx)))))
                .into_any_element()),
        }
    }
}

/// 12345 → "12,345"
pub fn gold(x: f64) -> String {
    crate::assess::fmt_num(Some(x), 0)
}
pub fn trim_num(x: f64) -> String {
    if x.fract() == 0.0 { format!("{x:.0}") } else { format!("{x:.1}") }
}
/// The best part of a change in words, for a page's sentence: "+11% damage". It stays in one piece when the line wraps.
pub fn best_gain(d: &crate::assess::Delta) -> String {
    let mut k = d.clone();
    if d.ehp_pct > d.dps_pct {
        k.dps_pct = 0.0; // the bigger of the two
    }
    crate::assess::phrases(&k, true).0.into_iter().next().unwrap_or_else(|| "a little".into()).replace(' ', "\u{a0}")
}
/// Under a step's gain, away from Home: the plan counts it on top of the steps before it, if there are any.
pub fn counted(plan: Option<&BrainPlan>, step: &Step) -> Option<Div> {
    plan?.steps.first().filter(|f| f.id != step.id).map(|_| label("Counted after the steps before it on Home."))
}
/// A step of the plan (or a tip) leading a page: what to do in display type, what it gives, and why.
pub fn step_head(title: &str, gain_: &crate::assess::Delta, why: &str) -> Div {
    col().gap(px(S12)).child(lead(sentences(title))).child(gain(gain_, false).text_size(px(T_TITLE)).line_height(px(28.))).when(!why.is_empty(), |d| d.child(body(why.to_string()).max_w(px(620.)).text_color(c(SOFT))))
}
