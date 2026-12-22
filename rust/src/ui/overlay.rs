//! In-game overlay: two small always-on-top windows, each exactly the size of its card — the HUD (who you are, damage,
//! problems, next steps) and the item card when you Ctrl+C an item. Nothing covers the rest of the screen; a card
//! that isn't showing is hidden entirely. Drag a card by its header (the window moves); positions are remembered.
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

const VERDICT_SECS: u64 = 12;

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
    hwnd: isize,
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
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let scale = window.scale_factor();
        // keep the window on the card: shown where the card belongs, sized to it, hidden when there's no card
        cx.spawn(async move |this, cx| {
            let mut placed: Option<(i32, i32, i32, i32)> = None;
            loop {
                cx.background_executor().timer(Duration::from_millis(60)).await;
                let r = this.update(cx, |v, cx| {
                    // while Windows moves the card, leave the window alone; when it's dropped, remember where
                    if v.drag {
                        if native::left_button_down() {
                            return;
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
                            placed = Some(((x * scale).round() as i32, (y * scale).round() as i32, p.2, p.3));
                        }
                    }
                    if v.which == Card::Verdict && native::cursor_over(v.hwnd) {
                        v.hover_at = Some(std::time::Instant::now());
                    }
                    let want = v.visible(cx);
                    if want != v.was_visible {
                        v.was_visible = want;
                        cx.notify();
                    }
                    // an upgrade flash animates for 1.6 s
                    if v.which == Card::Verdict && v.store.read(cx).flash_at.map_or(false, |t| t.elapsed() < Duration::from_millis(1700)) {
                        cx.notify();
                    }
                    // the tracker sits inside the card's 1 px border
                    let size = v.rect.borrow().as_ref().map(|b| (f32::from(b.size.width) + 2.0, f32::from(b.size.height) + 2.0));
                    match (want, size) {
                        (true, Some((w, h))) if w > 1.0 && h > 1.0 => {
                            let (x, y) = v.pos(cx);
                            let want_px = ((x * scale).round() as i32, (y * scale).round() as i32, (w * scale).ceil() as i32, (h * scale).ceil() as i32);
                            if placed != Some(want_px) {
                                native::place(v.hwnd, want_px);
                                placed = Some(want_px);
                            }
                        }
                        (true, _) => {
                            // not laid out yet (a hidden window doesn't draw): show it at a default size, it shrinks to the card next tick
                            if placed.is_none() {
                                let (x, y) = v.pos(cx);
                                let first = ((x * scale).round() as i32, (y * scale).round() as i32, (360.0 * scale) as i32, (120.0 * scale) as i32);
                                native::place(v.hwnd, first);
                                placed = Some(first);
                                cx.notify();
                            }
                        }
                        (false, _) => {
                            if placed.is_some() {
                                native::hide(v.hwnd);
                                placed = None;
                            }
                        }
                    }
                });
                if r.is_err() {
                    break;
                }
            }
        })
        .detach();
        OverlayView { store, which, rect: Default::default(), drag: false, dismissed: None, hover_at: None, was_visible: false, hwnd }
    }

    /// A card that isn't tied to a desktop position (screenshots).
    #[cfg(feature = "shots")]
    pub fn preview(store: Entity<Store>, hud: bool, _: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        OverlayView { store, which: if hud { Card::Hud } else { Card::Verdict }, rect: Default::default(), drag: false, dismissed: None, hover_at: None, was_visible: true, hwnd: 0 }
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
            && (s.checking || s.check.as_ref().map_or(false, |c| c.from_game && recent(c.at)) || s.way.as_ref().map_or(false, |w| w.2 && recent(w.1)))
    }

    /// Card header: drag anywhere on it; ✕ hides the HUD / dismisses the item card.
    fn header(&self, which: Card, title_el: AnyElement, cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .id(if which == Card::Hud { "hud-h" } else { "ver-h" })
            .justify_between()
            .gap_2()
            .cursor_move()
            .child(div().flex_1().min_w_0().child(title_el))
            .child(
                div()
                    .id(if which == Card::Hud { "hud-x" } else { "ver-x" })
                    .flex_none()
                    .size(px(22.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|d| d.bg(ca(0xffffff, 0.08)))
                    .child(icon(Ico::Close, 12., c(FAINT)))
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

/// Overlay card: opaque dark body with a soft wash of the accent colour at the top, accent-tinted hairline border.
fn glass(width: f32, accent: u32) -> Div {
    const BASE: u32 = 0x110f0d;
    div()
        .flex()
        .flex_col()
        .w(px(width))
        .bg(linear_gradient(180., linear_color_stop(c(mix(BASE, accent, 0.16)), 0.), linear_color_stop(c(BASE), 0.32)))
        .border_1()
        .border_color(c(mix(BASE, accent, 0.45)))
}
/// Blend two colours (t = share of `b`), opaque.
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |x: u32, sh: u32| ((x >> sh) & 0xff) as f32;
    let m = |sh: u32| ((ch(a, sh) * (1.0 - t) + ch(b, sh) * t).round() as u32) << sh;
    m(16) | m(8) | m(0)
}
fn section(label: &str) -> Div {
    div().min_w_0().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(c(FAINT)).child(SharedString::from(label.to_uppercase()))
}
/// One stat tile in the HUD's strip.
fn stat(ic: Ico, value: String, label: &str, tn: Tone) -> Div {
    let h = tone_hex(tn);
    div()
        .flex_1().min_w_0()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .px_2()
        .py(px(7.))
        .rounded(px(8.))
        .bg(c(mix(0x110f0d, h, 0.1)))
        .child(row().gap_1().child(icon(ic, 12., c(h))).child(div().min_w_0().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(value)))
        .child(div().min_w_0().text_xs().text_color(c(MUTED)).child(label.to_string()))
}
fn kbd(k: &str) -> Div {
    div().min_w_0().px(px(5.)).py(px(1.)).rounded(px(4.)).border_1().border_color(c(BORDER_STRONG)).bg(ca(0xffffff, 0.04)).text_xs().text_color(c(MUTED)).child(k.to_string())
}
fn keys(ks: &[&str], what: &str) -> Div {
    row().gap(px(3.)).children(ks.iter().map(|k| kbd(k))).child(div().min_w_0().pl_1().text_xs().text_color(c(FAINT)).child(what.to_string()))
}
/// A warning line: tinted icon + text that wraps.
fn line(ic: Ico, tn: Tone, body: Div) -> Div {
    row().items_start().gap_2().child(div().mt(px(2.)).flex_none().child(icon(ic, 13., tone(tn)))).child(body.flex_1().min_w_0().text_xs().line_height(px(17.)))
}

fn rect_tracker(slot: Rc<RefCell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(move |b, _, _| *slot.borrow_mut() = Some(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let s = store.read(cx);
        let _ = window;
        let root = div().bg(c(0x110f0d));
        *self.rect.borrow_mut() = None;
        if !self.visible(cx) {
            return root;
        }
        // HUD
        if self.which == Card::Hud {
            let s = store.read(cx);
            let you = s.analysis.as_ref().filter(|a| a.you.is_some()).map(|a| a.you());
            let title_el = {
                let logo = div().flex_none().size(px(26.)).rounded(px(7.)).bg(ca(GOLD, 0.16)).flex().items_center().justify_center().child(icon(Ico::Gem, 14., c(GOLD)));
                let (name, sub) = match you {
                    Some(y) => (
                        y.state.who().to_string(),
                        {
                            let mut parts = vec![format!("Act {}", if s.st.act.is_empty() { "?" } else { s.st.act.as_str() })];
                            if let Some(al) = s.area_level {
                                parts.push(format!("area level {al}"));
                            }
                            parts.join(" · ")
                        },
                    ),
                    None => ("PoE2 Assistant".to_string(), "Levelling companion".to_string()),
                };
                let mut r = row()
                    .gap_2()
                    .child(logo)
                    .child(col().gap(px(0.)).min_w_0().child(div().min_w_0().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(name)).child(div().min_w_0().text_xs().text_color(c(FAINT)).child(sub)));
                if let Some(y) = you {
                    r = r.child(div().flex_none().px(px(7.)).py(px(1.)).rounded(px(5.)).bg(ca(GOLD, 0.16)).text_xs().font_weight(FontWeight::SEMIBOLD).text_color(c(GOLD)).child(format!("Lv {}", y.state.level)));
                }
                r.into_any_element()
            };
            let mut hud = glass(340., GOLD).relative().child(rect_tracker(self.rect.clone()));
            let mut body = div().flex().flex_col().gap_3().px_3().pt_2().pb_3().child(self.header(Card::Hud, title_el, cx));
            let s = store.read(cx);
            match s.analysis.as_ref().filter(|a| a.you.is_some()) {
                Some(a) => {
                    let st = &a.you().state.stats;
                    let res = ["FireResist", "ColdResist", "LightningResist"].iter().map(|k| st.get(*k).unwrap_or(0.0)).fold(f64::MAX, f64::min);
                    let life = st.get("Life").unwrap_or(0.0);
                    let es = st.get("EnergyShield").unwrap_or(0.0);
                    body = body.child(
                        row()
                            .gap(px(6.))
                            .child(stat(Ico::Swords, crate::assess::fmt_num(Some(dps_of(st)), 0), "DPS", Tone::Gold))
                            .child(stat(Ico::Heart, crate::assess::fmt_num(Some(life), 0), if es >= 1.0 { "life (+ES)" } else { "life" }, Tone::Red))
                            .child(stat(Ico::Shield, crate::assess::fmt_num(Some(crate::combat::ehp_of(st)), 0), "EHP", Tone::Blue))
                            .child(stat(Ico::Flame, format!("{res:.0}%"), "lowest res", if res >= 75.0 { Tone::Green } else if res >= 40.0 { Tone::Yellow } else { Tone::Orange })),
                    );
                    if let Some((d, _)) = s.death.as_ref().filter(|d| d.1.elapsed() < Duration::from_secs(120)) {
                        body = body.child(
                            col()
                                .gap_1()
                                .p_2()
                                .rounded(px(8.))
                                .bg(ca(tone_hex(Tone::Red), 0.12))
                                .border_1()
                                .border_color(ca(tone_hex(Tone::Red), 0.3))
                                .child(row().gap_2().child(icon(Ico::Skull, 14., tone(Tone::Red))).child(div().min_w_0().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(tone(Tone::Red)).child(format!("You died{}", if d.area.is_empty() { String::new() } else { format!(" in {}", d.area) }))))
                                .children(d.cause.iter().take(2).map(|c_| div().min_w_0().text_xs().line_height(px(17.)).text_color(c(TEXT)).child(c_.clone()))),
                        );
                    }
                    let mut warn: Vec<Div> = vec![];
                    if let Some(al) = s.area_level {
                        let gap = al as f64 - a.you().state.level;
                        if gap >= 3.0 {
                            warn.push(line(Ico::Skull, Tone::Orange, div().min_w_0().text_color(c(TEXT)).child(format!("Area level {al} is {gap:.0} above you — play carefully"))));
                        }
                    }
                    for h in health_checks(a).into_iter().filter(|h| !h.ok) {
                        warn.push(line(Ico::CircleAlert, Tone::Orange, div().text_color(c(MUTED)).child(div().min_w_0().text_color(c(TEXT)).font_weight(FontWeight::MEDIUM).child(h.label.to_string())).child(h.text)));
                    }
                    if !warn.is_empty() {
                        body = body.child(col().gap(px(7.)).child(section("Watch out")).children(warn));
                    }
                    let adv = build_advice(a);
                    if !adv.is_empty() {
                        body = body.child(col().gap(px(7.)).child(section("Next up")).children(adv.iter().take(3).enumerate().map(|(i, ad)| {
                            let (_, tn) = impact_level(ad.score);
                            let h = tone_hex(tn);
                            row()
                                .items_start()
                                .gap_2()
                                .child(div().flex_none().size(px(18.)).rounded_full().bg(ca(h, 0.18)).flex().items_center().justify_center().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(c(h)).child(format!("{}", i + 1)))
                                .child(div().flex_1().min_w_0().text_xs().line_height(px(17.)).text_color(c(TEXT)).child(ad.title.clone()))
                        })));
                    }
                    if s.busy {
                        body = body.child(row().gap_2().child(icon(Ico::RefreshCw, 12., c(FAINT))).child(div().text_xs().text_color(c(FAINT)).child("Updating…")));
                    }
                }
                None if s.busy => body = body.child(row().gap_2().child(icon(Ico::RefreshCw, 12., c(FAINT))).child(muted("Calculating…"))),
                None => body = body.child(muted("Open the assistant to set up your character.")),
            }
            body = body.child(row().flex_wrap().gap_3().pt_2().border_t_1().border_color(ca(0xffffff, 0.06)).child(keys(&["Ctrl", "C"], "check item")).child(keys(&["Ctrl", "Shift", "Space"], "hide")));
            hud = hud.child(body);
            return root.child(hud);
        }

        // item card
        {
            let s = store.read(cx);
            let way = s.way.as_ref().filter(|w| w.2).map(|w| &w.0);
            let accent = match way {
                Some(w) => tone_hex(w.tone),
                None => s.check.as_ref().and_then(|ch| ch.verdict.as_ref()).filter(|_| !s.checking).map_or(GOLD, |v| tone_hex(v.kind.text("", v.req_level).1)),
            };
            let title_el = row().gap_2().child(icon(if way.is_some() { Ico::Map } else { Ico::ScanSearch }, 14., c(accent))).child(div().min_w_0().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(c(MUTED)).child(if way.is_some() { "WAYSTONE CHECK" } else { "ITEM CHECK" })).into_any_element();
            let mut v = glass(360., accent).relative().child(rect_tracker(self.rect.clone()));
            // upgrade found in game: three soft pulses of the border and a glow
            if let Some(t) = s.flash_at.filter(|t| t.elapsed() < Duration::from_millis(1600)) {
                let k = (t.elapsed().as_secs_f32() * std::f32::consts::PI * 2.0 / 0.53).sin().abs() * (1.0 - t.elapsed().as_secs_f32() / 1.6);
                v = v.border_color(ca(tone_hex(Tone::Green), 0.35 + 0.65 * k)).bg(ca(tone_hex(Tone::Green), 0.10 * k + 0.0));
            }
            let mut body = div().flex().flex_col().gap_2().px_3().pt_2().pb_3().child(self.header(Card::Verdict, title_el, cx));
            let s = store.read(cx);
            if let Some(w) = s.way.as_ref().filter(|w| w.2) {
                body = body.child(super::tabs::waystone_card(&w.0, false).p_0().border_0().bg(ca(0, 0.0)));
            } else if s.checking {
                body = body.child(row().gap_2().child(icon(Ico::RefreshCw, 13., c(FAINT))).child(muted("Checking the item…")));
            } else if let Some(ch) = &s.check {
                body = body.child(verdict_card(ch, s, &store, false).p_0().border_0().bg(ca(0, 0.0)));
            }
            v = v.child(body);
            root.child(v)
        }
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
    #[cfg(windows)]
    pub fn cursor_screen(scale: f32) -> Option<(f32, f32)> {
        unsafe {
            let mut p = POINT { x: 0, y: 0 };
            (GetCursorPos(&mut p) != 0).then(|| (p.x as f32 / scale, p.y as f32 / scale))
        }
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
    pub fn hide(_: isize) {}
    #[cfg(not(windows))]
    pub fn begin_move(_: isize) {}
    #[cfg(not(windows))]
    pub fn client_origin(_: isize) -> Option<(i32, i32)> {
        None
    }
    #[cfg(not(windows))]
    pub fn cursor_screen(_: f32) -> Option<(f32, f32)> {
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
