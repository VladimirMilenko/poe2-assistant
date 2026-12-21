//! In-game overlay: a transparent, always-on-top window over the whole screen. It shows a small HUD (who you are,
//! damage, problems, next steps) and the verdict when you Ctrl+C an item. Mouse clicks pass through to the game
//! everywhere except over the cards; both cards can be dragged by their header and remember where they were left.
use gpui_kit::*;
#[allow(unused_imports)]
use gpui_kit::component::{Disableable, Selectable, Sizable};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::store::Store;
use super::tabs::verdict_card;
use super::*;
use crate::assess::{build_advice, health_checks, impact_level};
use crate::combat::dps_of;

const VERDICT_SECS: u64 = 25;

#[derive(Clone, Copy, PartialEq)]
enum Card {
    Hud,
    Verdict,
}

pub struct OverlayView {
    store: Entity<Store>,
    hud_rect: Rc<RefCell<Option<Bounds<Pixels>>>>,
    verdict_rect: Rc<RefCell<Option<Bounds<Pixels>>>>,
    drag: Option<(Card, Point<Pixels>, (f32, f32))>,
    dismissed: Option<std::time::Instant>,
    verdict_was_visible: bool,
    hwnd: isize,
}

pub fn open(store: Entity<Store>, cx: &mut App) {
    let Some(display) = cx.primary_display() else { return };
    let b = display.bounds();
    let k = super::system_scale();
    let b = Bounds::new(point(b.origin.x / k, b.origin.y / k), size(b.size.width / k, b.size.height / k));
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(b)),
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        display_id: Some(display.id()),
        ..Default::default()
    };
    let r = cx.open_window(opts, move |window, cx| {
        let hwnd = native::hwnd(window);
        native::init_overlay(hwnd);
        cx.new(|cx| OverlayView::new(store, hwnd, window, cx))
    });
    r.detach();
}

impl OverlayView {
    fn new(store: Entity<Store>, hwnd: isize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let scale = window.scale_factor();
        // click-through everywhere except over the cards
        cx.spawn(async move |this, cx| {
            let mut interactive = false;
            loop {
                cx.background_executor().timer(Duration::from_millis(60)).await;
                let r = this.update(cx, |v, cx| {
                    let pos = native::cursor_in(v.hwnd, scale);
                    let over = pos.map_or(false, |p| {
                        [v.hud_rect.borrow().as_ref(), v.verdict_rect.borrow().as_ref()].into_iter().flatten().any(|b| b.contains(&point(px(p.0), px(p.1))))
                    });
                    let want = over || v.drag.is_some();
                    if want != interactive {
                        interactive = want;
                        native::set_click_through(v.hwnd, !want);
                    }
                    // the verdict card hides by itself after a while
                    let visible = v.verdict_visible(cx);
                    if visible != v.verdict_was_visible {
                        v.verdict_was_visible = visible;
                        cx.notify();
                    }
                });
                if r.is_err() {
                    break;
                }
            }
        })
        .detach();
        OverlayView { store, hud_rect: Default::default(), verdict_rect: Default::default(), drag: None, dismissed: None, verdict_was_visible: false, hwnd }
    }

    fn verdict_visible(&self, cx: &App) -> bool {
        let s = self.store.read(cx);
        s.overlay_visible
            && (s.checking
                || s.check.as_ref().map_or(false, |c| c.from_game && c.at.elapsed() < Duration::from_secs(VERDICT_SECS) && self.dismissed.map_or(true, |d| d < c.at)))
    }

    fn header(&self, which: Card, label: &str, cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .id(if which == Card::Hud { "hud-h" } else { "ver-h" })
            .justify_between()
            .cursor_move()
            .child(row().gap_1().child(div().text_xs().text_color(c(MUTED)).child("⠿")).child(div().text_xs().text_color(c(GOLD)).font_weight(FontWeight::SEMIBOLD).child(label.to_string())))
            .child(
                div()
                    .id(if which == Card::Hud { "hud-x" } else { "ver-x" })
                    .px_1()
                    .text_xs()
                    .text_color(c(MUTED))
                    .cursor_pointer()
                    .hover(|d| d.text_color(c(TEXT)))
                    .child("✕")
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
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    let st = &this.store.read(cx).st;
                    let start = match which {
                        Card::Hud => st.hud_pos.unwrap_or((24., 140.)),
                        Card::Verdict => st.verdict_pos.unwrap_or((0., 0.)),
                    };
                    this.drag = Some((which, ev.position, start));
                }),
            )
    }
}

fn rect_tracker(slot: Rc<RefCell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(move |b, _, _| *slot.borrow_mut() = Some(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let s = store.read(cx);
        let vp = window.viewport_size();
        let mut root = div().size_full().relative();
        *self.hud_rect.borrow_mut() = None;
        *self.verdict_rect.borrow_mut() = None;
        if !s.overlay_visible {
            return root;
        }
        let card_style = |d: Div| d.flex().flex_col().gap_1().p_2().w(px(330.)).overflow_hidden().bg(ca(0x14110e, 0.93)).border_1().border_color(ca(BORDER, 0.9)).rounded_md().shadow_lg();

        // HUD
        if s.st.hud {
            let (x, y) = s.st.hud_pos.unwrap_or((24., 140.));
            let mut hud = card_style(div()).absolute().left(px(x)).top(px(y)).child(rect_tracker(self.hud_rect.clone())).child(self.header(Card::Hud, "PoE2 Assistant", cx));
            let s = store.read(cx);
            match s.analysis.as_ref().filter(|a| a.you.is_some()) {
                Some(a) => {
                    let you = a.you();
                    hud = hud.child(row().justify_between().flex_wrap().child(text(format!("{} {}", you.state.who(), you.state.level))).child(muted(format!("{} DPS · {} life", crate::assess::fmt_num(Some(dps_of(&you.state.stats)), 0), crate::assess::fmt_num(you.state.stats.get("Life"), 0)))));
                    if let Some((d, at)) = s.death.as_ref().filter(|d| d.1.elapsed() < Duration::from_secs(120)) {
                        let _ = at;
                        hud = hud.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .p_1()
                                .rounded_sm()
                                .bg(ca(0x5a1a1a, 0.6))
                                .child(div().text_xs().text_color(tone(Tone::Red)).font_weight(FontWeight::SEMIBOLD).child(format!("☠ You died{}", if d.area.is_empty() { String::new() } else { format!(" in {}", d.area) })))
                                .children(d.cause.iter().take(2).map(|c_| div().text_xs().text_color(c(TEXT)).child(c_.clone()))),
                        );
                    }
                    if let Some(al) = s.area_level {
                        let gap = al as f64 - you.state.level;
                        if gap >= 3.0 {
                            hud = hud.child(row().gap_1().items_start().child(div().mt(px(4.)).flex_none().child(dot(Tone::Orange))).child(div().flex_1().min_w_0().text_xs().text_color(c(TEXT)).child(format!("Area level {al} — {gap:.0} above you, play carefully"))));
                        }
                    }
                    let problems: Vec<_> = health_checks(a).into_iter().filter(|h| !h.ok).collect();
                    if !problems.is_empty() {
                        hud = hud.child(div().flex().flex_col().gap_0p5().children(problems.into_iter().map(|h| row().gap_1().items_start().child(div().mt(px(4.)).flex_none().child(dot(Tone::Orange))).child(div().flex_1().min_w_0().text_xs().text_color(c(TEXT)).child(format!("{}: {}", h.label, h.text))))));
                    }
                    let adv = build_advice(a);
                    hud = hud.child(div().text_xs().text_color(c(MUTED)).child("Next:"));
                    for ad in adv.iter().take(3) {
                        let (_, tn) = impact_level(ad.score);
                        hud = hud.child(row().gap_1().items_start().child(div().mt(px(4.)).flex_none().child(dot(tn))).child(div().flex_1().min_w_0().text_xs().text_color(c(TEXT)).child(ad.title.clone())));
                    }
                    if s.busy {
                        hud = hud.child(muted("updating…"));
                    }
                }
                None if s.busy => hud = hud.child(muted("Calculating…")),
                None => hud = hud.child(muted("Open the assistant to set up your character.")),
            }
            hud = hud.child(div().text_xs().text_color(ca(MUTED, 0.7)).child("Ctrl+C an item to check it · Ctrl+Shift+Space hides"));
            root = root.child(hud);
        }

        // verdict
        if self.verdict_visible(cx) {
            let s = store.read(cx);
            let (x, y) = s.st.verdict_pos.unwrap_or((f32::from(vp.width) / 2.0 - 175.0, 90.0));
            let mut v = card_style(div()).w(px(350.)).absolute().left(px(x)).top(px(y)).child(rect_tracker(self.verdict_rect.clone())).child(self.header(Card::Verdict, "Item check", cx));
            let s = store.read(cx);
            if s.checking {
                v = v.child(muted("Checking the item…"));
            } else if let Some(ch) = &s.check {
                v = v.child(verdict_card(ch, s, &store, false).p_0().border_0().bg(ca(0, 0.0)));
            }
            root = root.child(v);
        }

        root.on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
            let Some((which, start, from)) = this.drag else { return };
            if ev.pressed_button != Some(MouseButton::Left) {
                this.drag = None;
                this.store.update(cx, |s, cx| s.save(cx));
                return;
            }
            let pos = (from.0 + f32::from(ev.position.x - start.x), from.1 + f32::from(ev.position.y - start.y));
            this.store.update(cx, |s, cx| {
                match which {
                    Card::Hud => s.st.hud_pos = Some(pos),
                    Card::Verdict => s.st.verdict_pos = Some(pos),
                }
                cx.notify();
            });
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if this.drag.take().is_some() {
                    this.store.update(cx, |s, cx| s.save(cx));
                }
            }),
        )
    }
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
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize);
            SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA);
            SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
    #[cfg(windows)]
    pub fn set_click_through(hwnd: isize, on: bool) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            let h = hwnd as HWND;
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let t = WS_EX_TRANSPARENT as isize;
            SetWindowLongPtrW(h, GWL_EXSTYLE, if on { ex | t } else { ex & !t });
            // stay above the game (it can push itself to the top when it gets focus)
            SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
    /// Cursor position in the window's logical pixels.
    #[cfg(windows)]
    pub fn cursor_in(hwnd: isize, scale: f32) -> Option<(f32, f32)> {
        if hwnd == 0 {
            return None;
        }
        unsafe {
            let mut p = POINT { x: 0, y: 0 };
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if GetCursorPos(&mut p) == 0 || GetWindowRect(hwnd as HWND, &mut r) == 0 {
                return None;
            }
            Some(((p.x - r.left) as f32 / scale, (p.y - r.top) as f32 / scale))
        }
    }

    #[cfg(not(windows))]
    pub fn init_overlay(_: isize) {}
    #[cfg(not(windows))]
    pub fn set_click_through(_: isize, _: bool) {}
    #[cfg(not(windows))]
    pub fn cursor_in(_: isize, _: f32) -> Option<(f32, f32)> {
        None
    }
}
