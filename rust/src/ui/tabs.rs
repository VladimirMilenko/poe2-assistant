//! What several pages share: click handlers for store actions, the "nothing to show yet" page, a setting that is on or off.
use gpui_kit::component::switch::Switch;
use gpui_kit::*;

use super::store::Store;
use super::view::MainView;
use super::*;
use crate::assess::Tab;
use crate::model::Analysis;

/// Click handler that runs a store action.
pub fn on<E: ?Sized>(store: &Entity<Store>, f: impl Fn(&mut Store, &mut Context<Store>) + 'static) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, _, cx| store.update(cx, |s, cx| f(s, cx))
}

/// A setting that is on or off. The whole row can be clicked.
pub fn switch_row(id: impl Into<SharedString>, name: impl IntoElement, about: Option<SharedString>, checked: bool, store: &Entity<Store>, f: impl Fn(&mut Store, &mut Context<Store>) + 'static) -> Stateful<Div> {
    let id: SharedString = id.into();
    let f = std::rc::Rc::new(f);
    let run = || {
        let (f, store) = (f.clone(), store.clone());
        move |cx: &mut App| store.update(cx, |s, cx| f(s, cx))
    };
    let (by_switch, by_row) = (run(), run());
    press_row(id.clone())
        .child(col().gap(px(0.)).flex_1().child(body(name)).children(about.map(small)))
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
            _ if s.busy => Err(empty("One moment", "Working out your character's numbers. The first time takes a few seconds.").into_any_element()),
            _ if s.error.is_some() => Err(col()
                .gap(px(S24))
                .child(empty("That didn't work", s.error.clone().unwrap_or_default()))
                .child(row().gap(px(S16)).child(primary("retry", "Try again").on_click(on(&self.store, |s, cx| s.analyze(cx)))).child(link("err-setup", "Open setup").on_click(on(&self.store, |s, cx| s.set_tab(Tab::Setup, cx)))))
                .into_any_element()),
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
/// The best part of a change in words, for a page's sentence: "+11% damage".
pub fn best_gain(d: &crate::assess::Delta) -> String {
    crate::assess::phrases(d, true).0.into_iter().next().unwrap_or_else(|| "a little".into())
}
