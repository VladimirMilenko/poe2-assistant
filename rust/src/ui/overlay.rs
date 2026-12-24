//! In-game overlay: two small always-on-top windows, each exactly the size of its card: the HUD (the next thing to do,
//! your numbers, what's wrong) and the item card when you Ctrl+C an item (one word, the numbers behind it). Nothing covers the rest of the screen; a card
//! that isn't showing is hidden entirely. Drag a card by its header (the window moves); positions are remembered.
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::store::Store;
use super::ways::Promise;
use super::item::{card_failed, card_item, card_waystone};
use super::*;
use crate::assess::{build_advice, cap, fmt_num, health_checks};
use crate::brain::StepKind;
use crate::combat::{dps_of, ehp_of};

const VERDICT_SECS: u64 = 12;
const CARD_W: f32 = 360.;
/// How long after a change a card is looked after closely.
const LIVELY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq)]
enum Card {
    Hud,
    Verdict,
}

pub struct OverlayView {
    store: Entity<Store>,
    which: Card,
    /// the card's size as laid out (the window is resized to it)
    rect: Rc<RefCell<Option<Bounds<Pixels>>>>,
    /// Windows is moving the card (its own smooth move loop, like dragging a title bar)
    drag: bool,
    dismissed: Option<std::time::Instant>,
    /// last time the mouse was over the item card: it stays up while you read it
    hover_at: Option<std::time::Instant>,
    was_visible: bool,
    /// the card may change its height until then: it's looked after with every frame
    lively: std::time::Instant,
    hwnd: isize,
    /// device pixels per logical pixel, of the screen the card is on
    scale: f32,
}
/// What the window has to do next.
enum Move {
    Place((i32, i32, i32, i32)),
    Hide,
}

pub fn open(store: Entity<Store>, cx: &mut App) {
    for which in [Card::Hud, Card::Verdict] {
        let Some(display) = cx.primary_display() else { return };
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(360.), px(300.))))),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Opaque,
            display_id: Some(display.id()),
            ..Default::default()
        };
        let store = store.clone();
        let r = cx.open_window(opts, move |window, cx| {
            let hwnd = native::hwnd(window);
            native::init_overlay(hwnd);
            cx.new(|cx| OverlayView::new(store, which, hwnd, window, cx))
        });
        r.detach();
    }
}

impl OverlayView {
    fn new(store: Entity<Store>, which: Card, hwnd: isize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |v, _, cx| {
            v.lively = std::time::Instant::now() + LIVELY;
            cx.notify();
        })
        .detach();
        // keep the window on the card: shown where the card belongs, sized to it, hidden when there's no card.
        // The window itself is only touched after `update` has returned: Windows reports the new size at once, and gpui drops
        // that report while the app is in use. The card would then stay painted at its old height, with the rest left blank.
        cx.spawn(async move |this, cx| {
            let mut placed: Option<(i32, i32, i32, i32)> = None;
            let mut lively = true;
            loop {
                // (most of the time nothing changes, and the game needs the time more)
                cx.background_executor().timer(Duration::from_millis(if lively { 16 } else { 100 })).await;
                let r = this.update(cx, |v, cx| {
                    lively = v.drag || v.lively > std::time::Instant::now();
                    let scale = v.scale;
                    // while Windows moves the card, leave the window alone; when it's dropped, remember where
                    if v.drag {
                        if native::left_button_down() {
                            return None;
                        }
                        v.drag = false;
                        if let (Some((x, y)), Some(p)) = (native::client_origin(v.hwnd), placed) {
                            let pos = (x as f32 / scale, y as f32 / scale);
                            v.store.update(cx, |s, cx| {
                                match v.which {
                                    Card::Hud => s.st.hud_pos = Some(pos),
                                    Card::Verdict => s.st.verdict_pos = Some(pos),
                                }
                                s.save(cx);
                            });
                            // it's already there: don't move it again over rounding
                            let (x, y) = v.pos(cx);
                            placed = Some(native::on_screen(((x * scale).round() as i32, (y * scale).round() as i32, p.2, p.3)));
                        }
                    }
                    if v.which == Card::Verdict && native::cursor_over(v.hwnd) {
                        v.hover_at = Some(std::time::Instant::now());
                    }
                    let want = v.visible(cx);
                    if want != v.was_visible {
                        v.was_visible = want;
                        v.lively = std::time::Instant::now() + LIVELY;
                        *v.rect.borrow_mut() = None; // the last card's size says nothing about this one
                        cx.notify();
                    }
                    // an upgrade flash animates for 1.6 s
                    if v.which == Card::Verdict && v.store.read(cx).flash_at.map_or(false, |t| t.elapsed() < Duration::from_millis(1700)) {
                        lively = true;
                        cx.notify();
                    }
                    // the tracker sits inside the card's 1 px border
                    let size = v.rect.borrow().as_ref().map(|b| (f32::from(b.size.width) + 2.0, f32::from(b.size.height) + 2.0));
                    match (want, size) {
                        (true, Some((w, h))) if w > 1.0 && h > 1.0 => {
                            let (x, y) = v.pos(cx);
                            let want_px = native::on_screen(((x * scale).round() as i32, (y * scale).round() as i32, (w * scale).ceil() as i32, (h * scale).ceil() as i32));
                            (placed != Some(want_px)).then_some(Move::Place(want_px))
                        }
                        (true, _) => {
                            // not laid out yet (a hidden window doesn't draw): show it at a default size, it shrinks to the card next tick
                            placed.is_none().then(|| {
                                let (x, y) = v.pos(cx);
                                cx.notify();
                                Move::Place(((x * scale).round() as i32, (y * scale).round() as i32, (CARD_W * scale) as i32, (120.0 * scale) as i32))
                            })
                        }
                        (false, _) => placed.map(|_| Move::Hide),
                    }
                });
                match r {
                    Ok(Some(Move::Place(to))) => {
                        native::place(hwnd, to);
                        placed = Some(to);
                    }
                    Ok(Some(Move::Hide)) => {
                        native::hide(hwnd);
                        placed = None;
                    }
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        })
        .detach();
        OverlayView { store, which, rect: Default::default(), drag: false, dismissed: None, hover_at: None, was_visible: false, lively: std::time::Instant::now() + LIVELY, hwnd, scale: window.scale_factor() }
    }

    /// A card that isn't tied to a desktop position (screenshots).
    #[cfg(feature = "shots")]
    pub fn preview(store: Entity<Store>, hud: bool, _: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        OverlayView { store, which: if hud { Card::Hud } else { Card::Verdict }, rect: Default::default(), drag: false, dismissed: None, hover_at: None, was_visible: true, lively: std::time::Instant::now(), hwnd: 0, scale: 1.0 }
    }

    /// Where the card goes on screen (logical px).
    fn pos(&self, cx: &App) -> (f32, f32) {
        let st = &self.store.read(cx).st;
        match self.which {
            Card::Hud => st.hud_pos.unwrap_or((24., 140.)),
            Card::Verdict => st.verdict_pos.unwrap_or((native::screen_width_logical() / 2.0 - 180.0, 90.0)),
        }
    }

    fn visible(&self, cx: &App) -> bool {
        let s = self.store.read(cx);
        s.overlay_visible
            && match self.which {
                Card::Hud => s.st.hud,
                Card::Verdict => self.verdict_visible(cx),
            }
    }

    fn verdict_visible(&self, cx: &App) -> bool {
        let s = self.store.read(cx);
        let held = self.hover_at.map_or(false, |h| h.elapsed() < Duration::from_millis(1500));
        let recent = |at: std::time::Instant| (at.elapsed() < Duration::from_secs(VERDICT_SECS) || held) && self.dismissed.map_or(true, |d| d < at);
        s.overlay_visible
            && ((s.checking && s.checking_game) || s.check_failed.as_ref().map_or(false, |f| f.from_game && recent(f.at)) || s.check.as_ref().map_or(false, |c| c.from_game && recent(c.at)) || s.way.as_ref().map_or(false, |w| w.2 && recent(w.1)))
    }

    /// Card header: drag anywhere on it; ✕ hides the numbers (the switch in the app then reads "off") / dismisses the item card.
    fn header(&self, which: Card, title_el: AnyElement, cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .id(if which == Card::Hud { "hud-h" } else { "ver-h" })
            .items_start()
            .justify_between()
            .gap(px(S8))
            .cursor_move()
            .child(div().flex_1().min_w_0().pt(px(2.5)).child(title_el))
            .child(
                div()
                    .id(if which == Card::Hud { "hud-x" } else { "ver-x" })
                    .flex_none()
                    .size(px(24.))
                    .mr(px(-6.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|d| d.bg(ca(0xffffff, 0.08)))
                    .child(icon(Ico::Close, 14., c(FAINT)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if which == Card::Hud {
                            this.store.update(cx, |s, cx| {
                                s.st.hud = false;
                                s.save(cx);
                            });
                        } else {
                            this.dismissed = Some(std::time::Instant::now());
                        }
                        cx.notify();
                    })),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, _| {
                    let _ = which;
                    this.drag = true;
                    native::begin_move(this.hwnd);
                }),
            )
    }
}

/// Developer check (`--shots x --overlay-check`): the real overlay windows, far outside the screen, with cards of different
/// heights one after another. Each time the window, what the UI draws for and the card must have the same size.
#[cfg(feature = "shots")]
pub async fn size_check(store: &Entity<Store>, cx: &mut AsyncApp) -> i32 {
    store.update(cx, |s, _| {
        (s.st.hud_pos, s.st.verdict_pos) = (Some((-9000., 40.)), Some((-8000., 40.)));
        (s.st.hud, s.overlay_visible) = (true, true);
        (s.check, s.way) = (None, None);
    });
    cx.update(|cx| open(store.clone(), cx));
    let mut fails = 0;
    let mut heights = std::collections::BTreeSet::new();
    for (i, lines) in [1usize, 30, 2, 45, 1, 18].into_iter().enumerate() {
        // every other card comes after the card was away
        if i % 2 == 0 {
            store.update(cx, |s, cx| {
                s.check_failed = None;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(400)).await;
        }
        store.update(cx, |s, cx| {
            s.check_failed = Some(super::store::Failed { name: "Test item".into(), head: "A card", text: "One line of text that fills it. ".repeat(lines), from_game: true, at: std::time::Instant::now() });
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(600)).await;
        for w in cx.update(|cx| cx.windows()) {
            let Some(w) = w.downcast::<OverlayView>() else { continue };
            let _ = w.update(cx, |v, window, _| {
                let k = window.scale_factor();
                let card = v.rect.borrow().map_or(0.0, |b| f32::from(b.size.height) + 2.0);
                let (drawn, real) = (f32::from(window.viewport_size().height), native::client_height(v.hwnd) as f32 / k);
                let ok = card > 1.0 && (drawn - card).abs() < 1.5 && (real - card).abs() < 1.5;
                fails += i32::from(!ok);
                heights.insert(card as i32);
                println!("{} {} card {card:.0}, window {real:.0}, drawn for {drawn:.0}", if ok { "OK  " } else { "FAIL" }, if v.which == Card::Hud { "numbers" } else { "item   " });
            });
        }
    }
    if heights.len() < 5 {
        println!("FAIL the cards weren't of different heights: {heights:?}");
        fails += 1;
    }
    fails
}

/// Developer check (`--shots x --idle`): what the app costs next to a game. The real windows, far outside the screen: doing nothing,
/// and while a plan is worked out.
#[cfg(feature = "shots")]
pub async fn cost_check(store: &Entity<Store>, main: isize, cx: &mut AsyncApp) {
    store.update(cx, |s, _| {
        (s.st.hud_pos, s.st.verdict_pos) = (Some((-9000., 40.)), Some((-8000., 40.)));
        (s.st.hud, s.overlay_visible) = (true, true);
        (s.check, s.way) = (None, None);
    });
    cx.update(|cx| open(store.clone(), cx));
    native::place(main, (-14000, 40, 1980, 1320));
    cx.background_executor().timer(Duration::from_secs(3)).await;
    let drawn = |cx: &mut AsyncApp| cx.update(|_| DRAWN.with(|d| d.replace(0)));
    drawn(cx);
    let (a, t) = (crate::winsys::cpu_ms(), std::time::Instant::now());
    cx.background_executor().timer(Duration::from_secs(12)).await;
    let (b, s) = (crate::winsys::cpu_ms(), t.elapsed().as_secs_f64());
    println!("idle: {:.2}% of a core ({:.2}% system), overlay drawn {} times in {s:.0} s", (b.0 - a.0) / s / 10.0, (b.1 - a.1) / s / 10.0, drawn(cx));
    store.update(cx, |s, cx| s.think(cx));
    let (a, t) = (crate::winsys::cpu_ms(), std::time::Instant::now());
    while store.read_with(cx, |s, _| s.brain_busy || s.improve_busy) && t.elapsed() < Duration::from_secs(40) {
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
    let (b, s) = (crate::winsys::cpu_ms(), t.elapsed().as_secs_f64());
    println!("planning for {s:.1} s: {:.0} ms of processor time in the app itself, overlay drawn {} times", b.0 - a.0, drawn(cx));
}
#[cfg(feature = "shots")]
pub fn handle(w: &Window) -> isize {
    native::hwnd(w)
}
#[cfg(feature = "shots")]
thread_local!(static DRAWN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });

/// The card: one flat, opaque surface with a hairline edge, so it holds against any scene behind it. The 1 px border is part
/// of how the window is sized.
fn panel(width: f32) -> Div {
    div().flex().flex_col().w(px(width)).bg(c(BG)).border_1().border_color(c(EDGE))
}
/// A number of the HUD, its label under it.
fn number(value: String, what: &str) -> Div {
    col()
        .gap(px(0.))
        .flex_none()
        .child(div().font_family(display_font()).text_size(px(T_TITLE)).line_height(px(26.)).font_features(tabular()).text_color(c(INK)).child(value))
        .child(label(what.to_string()))
}

fn rect_tracker(slot: Rc<RefCell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(move |b, _, _| *slot.borrow_mut() = Some(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "shots")]
        DRAWN.with(|d| d.set(d.get() + 1));
        let store = self.store.clone();
        let s = store.read(cx);
        self.scale = window.scale_factor();
        // the whole window, not only the card: until the window has the card's new height, the rest is the card's colour
        let root = div().size_full().bg(c(BG)).text_color(c(INK)).font_family(text_font());
        *self.rect.borrow_mut() = None;
        if !self.visible(cx) {
            return root;
        }
        if self.which == Card::Hud {
            let who = match s.analysis.as_ref().and_then(|a| a.you.as_ref()) {
                Some(y) => format!("{}, level {}", y.state.who(), y.state.level),
                None => "PoE2 Assistant".to_string(),
            };
            let head = self.header(Card::Hud, label(who).into_any_element(), cx).into_any_element();
            let hud = hud_body(store.read(cx), &store);
            let card = panel(CARD_W).relative().child(rect_tracker(self.rect.clone()));
            return root.child(card.child(col().gap(px(S4)).px(px(S16)).pt(px(S8)).pb(px(S16)).child(head).child(hud)));
        }

        // item card
        let s = store.read(cx);
        let way = s.way.as_ref().filter(|w| w.2).map(|w| &w.0);
        let name = match (way, &s.check) {
            _ if s.checking => crate::extras::item_title(&s.st.candidate),
            _ if s.check_failed.is_some() => s.check_failed.as_ref().map(|f| f.name.clone()).unwrap_or_default(),
            (Some(w), _) => w.way.name.clone(),
            (_, Some(ch)) => ch.compare.item.display_name(),
            _ => String::new(),
        };
        let answer = match (way, &s.check) {
            _ if s.checking => hero("One moment", T_HERO_SMALL, SOFT),
            _ if s.check_failed.is_some() => s.check_failed.as_ref().map(card_failed).unwrap_or_else(div),
            (Some(w), _) => card_waystone(w),
            (_, Some(ch)) => card_item(ch, s),
            _ => div(),
        };
        let mut card = panel(CARD_W).relative().child(rect_tracker(self.rect.clone()));
        // upgrade found in game: the edge pulses green three times
        if let Some(t) = s.flash_at.filter(|t| t.elapsed() < Duration::from_millis(1600)) {
            let k = (t.elapsed().as_secs_f32() * std::f32::consts::PI * 2.0 / 0.53).sin().abs() * (1.0 - t.elapsed().as_secs_f32() / 1.6);
            card = card.border_color(ca(GOOD, 0.25 + 0.75 * k));
        }
        let head = self.header(Card::Verdict, label(name).into_any_element(), cx).into_any_element();
        root.child(card.child(col().gap(px(0.)).px(px(S16)).pt(px(S8)).pb(px(S16)).child(head).child(answer)))
    }
}

/// The area you're in, when it's too hard for you.
fn area_danger(s: &Store, a: &crate::model::Analysis) -> Option<String> {
    let (level, code) = (s.area_level?, s.area_code.as_deref()?);
    if crate::road::is_map(code, level) {
        let st = &a.you().state.stats;
        // (whoever chose the damage knows about the resistances, and the check below still names them)
        let known = s.trail().choice == Some(crate::maps::Choice::Damage) && !crate::maps::gaps(st).is_empty();
        return crate::mapwords::danger(st, level, s.trail().through).filter(|_| !known);
    }
    let above = level as f64 - a.level();
    (above >= 3.0 && crate::road::in_campaign(code, level)).then(|| format!("This area is {above:.0} levels above you. Play carefully."))
}

impl Store {
    /// The plan's steps, else the best tips.
    fn hud_advice(&self) -> Vec<(String, Option<Promise>)> {
        match (&self.brain, &self.analysis) {
            (Some(p), _) => p.steps.iter().map(|x| (x.title.clone(), Some(Promise::of(x)))).collect(),
            (None, Some(a)) if a.you.is_some() => build_advice(a).into_iter().map(|x| (x.title, x.impact.map(|d| super::home::tip_promise(&x.id, &d)))).collect(),
            _ => vec![],
        }
    }
    /// The one on the overlay: the first that wasn't passed over.
    fn hud_at(&self, all: &[(String, Option<Promise>)]) -> usize {
        all.iter().position(|x| !self.hud_skipped.contains(&x.0)).unwrap_or(0)
    }
    #[cfg(feature = "shots")]
    pub fn hud_title(&self) -> Option<String> {
        let all = self.hud_advice();
        all.get(self.hud_at(&all)).map(|x| x.0.clone())
    }
    /// Not this now: the overlay shows the next one. After the last it begins again.
    pub fn next_advice(&mut self, cx: &mut Context<Self>) {
        let all = self.hud_advice();
        if let Some((title, _)) = all.get(self.hud_at(&all)) {
            self.hud_skipped.insert(title.clone());
        }
        if all.iter().all(|x| self.hud_skipped.contains(&x.0)) {
            self.hud_skipped.clear();
        }
        cx.notify();
    }
}

/// The HUD, most urgent first: what just killed you, the next thing to do, your numbers, what's wrong.
fn hud_body(s: &Store, store: &Entity<Store>) -> Div {
    let Some(a) = s.analysis.as_ref().filter(|a| a.you.is_some()) else {
        return small(if s.waiting() { "Reading your character…" } else if s.busy { "Working out your numbers…" } else { "Open the assistant to load your character." });
    };
    let st = &a.you().state.stats;
    let mut out = col().gap(px(S16));

    let mut danger = vec![];
    if let Some((d, _)) = s.death.as_ref().filter(|d| d.1.elapsed() < Duration::from_secs(120)) {
        let place = if d.area.is_empty() { String::new() } else { format!(" in {}", d.area) };
        danger.push(caution(Tone::Red, col().gap(px(0.)).child(fact(format!("You died{place}."))).children(d.cause.iter().take(2).map(|t| small(sentences(t))))));
    }
    let area = area_danger(s, a);
    danger.extend(area.clone().map(|t| caution(Tone::Orange, fact(t))));
    if !danger.is_empty() {
        out = out.child(col().gap(px(S8)).children(danger));
    }

    // the next step: from the plan, else the best tip
    let all = s.hud_advice();
    let (at, many) = (s.hud_at(&all), all.len());
    let then = all.iter().skip(at + 1).find(|x| !s.hud_skipped.contains(&x.0)).map(|x| x.0.clone());
    if let Some((t, d)) = all.into_iter().nth(at) {
        let store = store.clone();
        let button = div()
            .id("hud-next")
            .flex_none()
            .px(px(10.))
            .py(px(3.))
            .rounded(px(6.))
            .bg(ca(0xffffff, 0.08))
            .hover(|d| d.bg(ca(0xffffff, 0.14)))
            .cursor_pointer()
            .child(small("Next advice"))
            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.next_advice(cx)));
        out = out.child(
            col()
                .gap(px(S4))
                .children(s.boss_aim().map(|b| label(format!("Getting ready for {}", b.name))))
                .child(title(t))
                .children(d.map(|d| d.main()))
                .children(then.map(|t| small(format!("Then: {t}"))))
                .children((many > 1).then(|| row().justify_between().pt(px(S4)).child(label(format!("{} of {many}", at + 1))).child(button))),
        );
    }

    let n = |x: f64| fmt_num(Some(x), 0);
    out = out.child(
        row()
            .gap(px(S32))
            .child(number(n(dps_of(st)), &crate::army::short(&a.you().state.army).map_or("damage".to_string(), |w| format!("damage, {w}"))))
            .child(number(n(st.g("Life")), "life"))
            .child(number(n(ehp_of(st)), "tankiness")),
    );

    let gems_planned = s.brain.as_ref().map_or(false, |p| p.steps.iter().any(|x| x.kind == StepKind::Gems));
    // (what the warning at the top names isn't said twice)
    let named = area.as_ref().map_or(false, |t| t.contains("resistance"));
    let wrong: Vec<Div> = health_checks(a)
        .into_iter()
        .filter(|h| !h.ok && !(h.key == "gems" && gems_planned) && !(h.key == "res" && named))
        .map(|h| {
            // resistances speak for themselves; the others need their name. More damage chosen in maps: only the numbers
            let t = if h.key == "res" && a.maps.map_or(false, |m| !m.caps) {
                cap(&h.text.split(". Aim").next().unwrap_or_default().to_lowercase())
            } else if h.key == "res" { cap(&sentences(&h.text).to_lowercase()).replace(". aim", ". Aim") } else { format!("{}: {}", h.label, sentences(&h.text)) };
            caution(Tone::Orange, small(t))
        })
        .collect();
    out.when(!wrong.is_empty(), |d| d.child(col().gap(px(S4)).children(wrong)))
        .child(if s.busy {
            label("Updating…")
        } else {
            row().flex_wrap().gap_y(px(0.)).justify_between().child(label(if s.st.watch { "Ctrl+C checks an item" } else { "Ctrl+Shift+X checks an item" })).child(label("Ctrl+Shift+Space hides"))
        })
}

/// Win32 bits: tool window (no taskbar entry), never takes focus, click-through toggling.
mod native {
    use gpui_kit::Window;

    pub fn hwnd(window: &Window) -> isize {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(w)) => w.hwnd.get(),
            _ => 0,
        }
    }

    #[cfg(windows)]
    use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

    #[cfg(windows)]
    pub fn init_overlay(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            let h = hwnd as HWND;
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            // no taskbar entry, never takes focus from the game, above it
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST) as isize);
            // Windows 11 draws the rounded corners and the shadow
            let round: u32 = 2; // DWMWCP_ROUND
            windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(h, 33 /* DWMWA_WINDOW_CORNER_PREFERENCE */, &round as *const u32 as *const _, 4);
        }
    }
    /// Show the window at (x, y) with size (w, h), physical pixels, above everything, without taking focus.
    #[cfg(windows)]
    pub fn place(hwnd: isize, (x, y, w, h): (i32, i32, i32, i32)) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            // (x, y, w, h) is where the card's drawing area goes; gpui windows keep an invisible resize frame around
            // it (left, right, bottom), so grow the window by that frame and shift it so the card lands exactly there
            let h_ = hwnd as HWND;
            let mut wr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let mut cr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let mut origin = POINT { x: 0, y: 0 };
            let (mut fw, mut fh, mut ox, mut oy) = (0, 0, 0, 0);
            if GetWindowRect(h_, &mut wr) != 0 && GetClientRect(h_, &mut cr) != 0 && windows_sys::Win32::Graphics::Gdi::ClientToScreen(h_, &mut origin) != 0 && cr.right > 0 {
                fw = ((wr.right - wr.left) - cr.right).max(0);
                fh = ((wr.bottom - wr.top) - cr.bottom).max(0);
                ox = (origin.x - wr.left).max(0);
                oy = (origin.y - wr.top).max(0);
            }
            SetWindowPos(h_, HWND_TOPMOST, x - ox, y - oy, w + fw, h + fh, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }
    /// Moved up as far as needed so that the card's end isn't below the screen (its start stays visible in any case).
    #[cfg(windows)]
    pub fn on_screen((x, y, w, h): (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
        use windows_sys::Win32::Graphics::Gdi::*;
        unsafe {
            let m = MonitorFromPoint(POINT { x: x + w / 2, y: y.saturating_add(8) }, MONITOR_DEFAULTTONULL);
            let mut i: MONITORINFO = std::mem::zeroed();
            i.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if m.is_null() || GetMonitorInfoW(m, &mut i) == 0 {
                return (x, y, w, h);
            }
            (x, y.min(i.rcMonitor.bottom - h).max(i.rcMonitor.top.min(y)), w, h)
        }
    }
    /// Hand the drag to Windows (as if the title bar was grabbed): smooth, no per-frame work on our side.
    #[cfg(windows)]
    pub fn begin_move(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
            PostMessageW(hwnd as HWND, WM_SYSCOMMAND, (SC_MOVE | 2) as usize, 0);
        }
    }
    /// Top-left of the drawing area on screen, physical px.
    #[cfg(windows)]
    pub fn client_origin(hwnd: isize) -> Option<(i32, i32)> {
        if hwnd == 0 {
            return None;
        }
        unsafe {
            let mut p = POINT { x: 0, y: 0 };
            (windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd as HWND, &mut p) != 0).then_some((p.x, p.y))
        }
    }
    #[cfg(windows)]
    pub fn hide(hwnd: isize) {
        if hwnd != 0 {
            unsafe {
                ShowWindow(hwnd as HWND, SW_HIDE);
            }
        }
    }
    #[cfg(all(windows, feature = "shots"))]
    pub fn client_height(hwnd: isize) -> i32 {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetClientRect(hwnd as HWND, &mut r) };
        r.bottom
    }
    #[cfg(windows)]
    pub fn cursor_over(hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        unsafe {
            let mut p = POINT { x: 0, y: 0 };
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            IsWindowVisible(hwnd as HWND) != 0 && GetCursorPos(&mut p) != 0 && GetWindowRect(hwnd as HWND, &mut r) != 0 && p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
        }
    }
    #[cfg(windows)]
    pub fn left_button_down() -> bool {
        unsafe { (windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x01) as u16 & 0x8000) != 0 }
    }
    #[cfg(windows)]
    pub fn screen_width_logical() -> f32 {
        unsafe { GetSystemMetrics(SM_CXSCREEN) as f32 / super::super::system_scale() }
    }

    #[cfg(not(windows))]
    pub fn init_overlay(_: isize) {}
    #[cfg(not(windows))]
    pub fn place(_: isize, _: (i32, i32, i32, i32)) {}
    #[cfg(not(windows))]
    pub fn on_screen(r: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
        r
    }
    #[cfg(not(windows))]
    pub fn hide(_: isize) {}
    #[cfg(not(windows))]
    pub fn begin_move(_: isize) {}
    #[cfg(not(windows))]
    pub fn client_origin(_: isize) -> Option<(i32, i32)> {
        None
    }
    #[cfg(not(windows))]
    pub fn cursor_over(_: isize) -> bool {
        false
    }
    #[cfg(not(windows))]
    pub fn left_button_down() -> bool {
        false
    }
    #[cfg(not(windows))]
    pub fn screen_width_logical() -> f32 {
        1920.0
    }
}
