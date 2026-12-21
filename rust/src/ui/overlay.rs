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

const VERDICT_SECS: u64 = 12;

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
    /// last time the mouse was over the item card: it stays up while you read it
    hover_at: Option<std::time::Instant>,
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
                    if pos.map_or(false, |p| v.verdict_rect.borrow().as_ref().map_or(false, |b| b.contains(&point(px(p.0), px(p.1))))) {
                        v.hover_at = Some(std::time::Instant::now());
                    }
                    let want = over || v.drag.is_some();
                    if want != interactive {
                        interactive = want;
                        native::set_click_through(v.hwnd, !want);
                    }
                    // the verdict card hides by itself after a while; an upgrade flash animates for 1.6 s
                    let visible = v.verdict_visible(cx);
                    let flashing = v.store.read(cx).flash_at.map_or(false, |t| t.elapsed() < Duration::from_millis(1700));
                    if flashing {
                        cx.notify();
                    }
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
        OverlayView { store, hud_rect: Default::default(), verdict_rect: Default::default(), drag: None, dismissed: None, hover_at: None, verdict_was_visible: false, hwnd }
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

/// Overlay card: opaque dark body with a soft wash of the accent colour at the top, accent-tinted hairline border.
fn glass(width: f32, accent: u32) -> Div {
    const BASE: u32 = 0x110f0d;
    div()
        .flex()
        .flex_col()
        .w(px(width))
        .rounded(px(12.))
        .bg(linear_gradient(180., linear_color_stop(c(mix(BASE, accent, 0.16)), 0.), linear_color_stop(c(BASE), 0.32)))
        .border_1()
        .border_color(c(mix(BASE, accent, 0.45)))
        .shadow_lg()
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
        let vp = window.viewport_size();
        let mut root = div().size_full().relative();
        *self.hud_rect.borrow_mut() = None;
        *self.verdict_rect.borrow_mut() = None;
        if !s.overlay_visible {
            return root;
        }
        // HUD
        if s.st.hud {
            let (x, y) = s.st.hud_pos.unwrap_or((24., 140.));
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
            let mut hud = glass(340., GOLD).absolute().left(px(x)).top(px(y)).child(rect_tracker(self.hud_rect.clone()));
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
            root = root.child(hud);
        }

        // item card
        if self.verdict_visible(cx) {
            let s = store.read(cx);
            let (x, y) = s.st.verdict_pos.unwrap_or((f32::from(vp.width) / 2.0 - 180.0, 90.0));
            let way = s.way.as_ref().filter(|w| w.2).map(|w| &w.0);
            let accent = match way {
                Some(w) => tone_hex(w.tone),
                None => s.check.as_ref().and_then(|ch| ch.verdict.as_ref()).filter(|_| !s.checking).map_or(GOLD, |v| tone_hex(v.kind.text("", v.req_level).1)),
            };
            let title_el = row().gap_2().child(icon(if way.is_some() { Ico::Map } else { Ico::ScanSearch }, 14., c(accent))).child(div().min_w_0().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(c(MUTED)).child(if way.is_some() { "WAYSTONE CHECK" } else { "ITEM CHECK" })).into_any_element();
            let mut v = glass(360., accent).absolute().left(px(x)).top(px(y)).child(rect_tracker(self.verdict_rect.clone()));
            // upgrade found in game: three soft pulses of the border and a glow
            if let Some(t) = s.flash_at.filter(|t| t.elapsed() < Duration::from_millis(1600)) {
                let k = (t.elapsed().as_secs_f32() * std::f32::consts::PI * 2.0 / 0.53).sin().abs() * (1.0 - t.elapsed().as_secs_f32() / 1.6);
                v = v.border_2().border_color(ca(tone_hex(Tone::Green), 0.35 + 0.65 * k)).shadow(vec![BoxShadow { color: ca(tone_hex(Tone::Green), 0.55 * k), offset: point(px(0.), px(0.)), blur_radius: px(24.), spread_radius: px(4.), inset: false }]);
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
            // exactly the primary screen, in physical pixels (sizing through display scale came out at 2/3 of a 150% screen)
            let (w, hgt) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            SetWindowPos(h, HWND_TOPMOST, 0, 0, w, hgt, SWP_NOACTIVATE);
            if std::env::var("POE2_OVERLAY_ACCENT").is_err() {
                no_accent(h);
            }
        }
    }

    /// gpui makes "transparent" windows with a DWM accent gradient, which leaves a faint dark tint over everything
    /// under the overlay. The content is already transparent (premultiplied alpha), so switch the accent off.
    #[cfg(windows)]
    unsafe fn no_accent(h: HWND) {
        #[repr(C)]
        struct AccentPolicy {
            state: u32,
            flags: u32,
            color: u32,
            animation: u32,
        }
        #[repr(C)]
        struct CompData {
            attrib: u32,
            data: *mut core::ffi::c_void,
            size: usize,
        }
        type SetWca = unsafe extern "system" fn(HWND, *mut CompData) -> BOOL;
        let user32 = windows_sys::Win32::System::LibraryLoader::GetModuleHandleA(c"user32.dll".as_ptr() as *const u8);
        if user32.is_null() {
            return;
        }
        let Some(f) = windows_sys::Win32::System::LibraryLoader::GetProcAddress(user32, c"SetWindowCompositionAttribute".as_ptr() as *const u8) else { return };
        let f: SetWca = std::mem::transmute(f);
        let mut accent = AccentPolicy { state: 0, flags: 0, color: 0, animation: 0 };
        let mut d = CompData { attrib: 19 /* WCA_ACCENT_POLICY */, data: &mut accent as *mut _ as *mut _, size: std::mem::size_of::<AccentPolicy>() };
        f(h, &mut d);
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
