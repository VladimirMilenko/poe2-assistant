//! Native UI (GPUI + gpui-component): main window, in-game overlay, tray icon and global hotkeys.
mod overlay;
#[cfg(feature = "shots")]
mod shots;
mod store;
mod tabs;
mod tabs2;
mod tree;
mod view;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
#[allow(unused_imports)]
use gpui_kit::component::{Disableable, Selectable, Sizable};
use std::time::Duration;

use crate::assess::Tone;
pub use store::Store;

// ───────── design tokens ─────────
// A calm, warm-neutral dark theme. Gold is the only accent and is used sparingly (active nav, key numbers).
// Elevation goes BG (canvas) → SIDEBAR → PANEL (cards) → PANEL2 (insets, hover).
pub const BG: u32 = 0x0d0c0b;
pub const SIDEBAR: u32 = 0x121110;
pub const PANEL: u32 = 0x181614;
pub const PANEL2: u32 = 0x211e1b;
pub const BORDER: u32 = 0x2b2723;
pub const BORDER_STRONG: u32 = 0x3d3731;
pub const TEXT: u32 = 0xeee7dc;
pub const MUTED: u32 = 0x9c9285;
pub const FAINT: u32 = 0x6e665c;
pub const GOLD: u32 = 0xd6b068;
/// Corner radii.
pub const R_CARD: f32 = 10.;
pub const R_CTRL: f32 = 6.;

gpui_kit::assets::icon_assets!(pub AppIcons, [
    House, ScanSearch, Shield, Gem, Waypoints, Swords, Map, MessageCircle, ChartColumn, Settings, Skull, Heart, Zap, RefreshCw,
    Eye, EyeOff, Gauge, Sparkles, Crosshair, Footprints, TrendingUp, CircleAlert, CircleCheck, ArrowRight, Hammer, ShoppingCart, Flame,
    HardHat, Shirt, Hand, Ribbon, CircleDot, FlaskConical, Crown, Star, Hexagon, Diamond, Backpack, Clock, Coins, ExternalLink,
    Timer, Trophy, ArrowLeftRight, Download, Power, Monitor, ClipboardCopy, FolderOpen, Users, RotateCcw, Send, DoorOpen
]);

/// Our icons first, then the component library's own.
pub struct AppAssets;
impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(b) = AppIcons.load(path)? {
            return Ok(Some(b));
        }
        gpui_kit::assets::Assets.load(path)
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut v = gpui_kit::assets::Assets.list(path)?;
        v.extend(AppIcons.list(path)?);
        v.sort();
        v.dedup();
        Ok(v)
    }
}

pub use gpui_kit::assets::IconName as Ico;
/// A Lucide icon at `size` px in `color`.
pub fn icon(name: Ico, size: f32, color: Hsla) -> gpui_kit::component::Icon {
    gpui_kit::component::Icon::new(name).size(px(size)).text_color(color)
}

pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}
pub fn ca(hex: u32, alpha: f32) -> Hsla {
    let mut h: Hsla = rgb(hex).into();
    h.a = alpha;
    h
}
pub fn tone_hex(t: Tone) -> u32 {
    match t {
        Tone::Red => 0xe5735f,
        Tone::Orange => 0xe39a52,
        Tone::Yellow => 0xdcc566,
        Tone::Gray => 0x8d857b,
        Tone::Teal => 0x58c4b2,
        Tone::Green => 0x74c27a,
        Tone::Blue => 0x72a6e3,
        Tone::Gold => GOLD,
        Tone::Violet => 0xab8fe3,
    }
}
pub fn tone(t: Tone) -> Hsla {
    c(tone_hex(t))
}

/// Surface: rounded, hairline border, generous padding.
pub fn card() -> Div {
    div().flex().flex_col().gap_3().p_4().bg(c(PANEL)).border_1().border_color(c(BORDER)).rounded(px(R_CARD))
}
/// Card with a coloured left accent (alerts, verdicts).
pub fn accent_card(tn: Tone) -> Div {
    card().border_color(ca(tone_hex(tn), 0.35)).bg(ca(tone_hex(tn), 0.06))
}
pub fn row() -> Div {
    div().flex().flex_row().items_center().gap_2().min_w_0()
}
pub fn col() -> Div {
    div().flex().flex_col().gap_2().min_w_0()
}
/// Card / item title.
pub fn title(t: impl Into<SharedString>) -> Div {
    div().min_w_0().text_color(c(TEXT)).font_weight(FontWeight::SEMIBOLD).child(t.into())
}
/// Section heading inside a page.
pub fn h2(t: impl Into<SharedString>) -> Div {
    div().min_w_0().text_lg().text_color(c(TEXT)).font_weight(FontWeight::SEMIBOLD).child(t.into())
}
/// Small uppercase label above a group ("YOUR GEAR").
pub fn eyebrow(t: impl Into<SharedString>) -> Div {
    let s: SharedString = t.into();
    div().min_w_0().text_xs().text_color(c(FAINT)).font_weight(FontWeight::SEMIBOLD).child(SharedString::from(s.to_uppercase()))
}
pub fn muted(t: impl Into<SharedString>) -> Div {
    div().min_w_0().text_sm().text_color(c(MUTED)).child(t.into())
}
pub fn text(t: impl Into<SharedString>) -> Div {
    div().min_w_0().text_sm().text_color(c(TEXT)).child(t.into())
}
/// Small coloured label: tinted fill, no hard outline.
pub fn pill(t: impl Into<SharedString>, tn: Tone) -> Div {
    let h = tone_hex(tn);
    div().flex_none().px_2().py(px(2.)).rounded(px(5.)).text_xs().font_weight(FontWeight::MEDIUM).bg(ca(h, 0.14)).text_color(c(h)).child(t.into())
}
pub fn dot(tn: Tone) -> Div {
    div().size(px(8.)).rounded_full().bg(tone(tn)).flex_none()
}
/// Square picture tile: game art when we have it, else a glyph. `size` in px.
pub fn art_tile(p: Option<std::path::PathBuf>, fallback: Ico, size: f32) -> Div {
    let d = div()
        .size(px(size))
        .flex_none()
        .rounded(px((size * 0.18).max(4.)))
        .bg(c(0x15130f))
        .border_1()
        .border_color(c(BORDER))
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden();
    match p {
        Some(p) => d.child(img(p).size(px(size - 4.)).object_fit(ObjectFit::Contain)),
        None => d.child(icon(fallback, size * 0.48, c(FAINT))),
    }
}
/// Glyph for an equipment slot (engine slot names: "Weapon 1", "Helmet", "Ring 1", …).
pub fn slot_icon(slot: &str) -> Ico {
    let s = slot.to_lowercase();
    if s.starts_with("weapon 2") || s.contains("offhand") {
        Ico::Shield
    } else if s.starts_with("weapon") {
        Ico::Swords
    } else if s.contains("helm") {
        Ico::HardHat
    } else if s.contains("body") {
        Ico::Shirt
    } else if s.contains("glove") {
        Ico::Hand
    } else if s.contains("boot") {
        Ico::Footprints
    } else if s.contains("belt") {
        Ico::Ribbon
    } else if s.contains("amulet") {
        Ico::Gem
    } else if s.contains("ring") {
        Ico::CircleDot
    } else if s.contains("flask") || s.contains("charm") {
        Ico::FlaskConical
    } else {
        Ico::Diamond
    }
}

/// Thin horizontal bar showing a 0..1 share (relative value in ranked lists).
pub fn value_bar(frac: f32, width: f32) -> Div {
    let f = frac.clamp(0.0, 1.0);
    div().w(px(width)).h(px(6.)).flex_none().rounded_full().bg(c(PANEL2)).child(div().h_full().w(px((width * f).max(if f > 0.0 { 4.0 } else { 0.0 }))).rounded_full().bg(ca(GOLD, 0.75)))
}
/// Big number with a label underneath (stat tiles).
pub fn metric(label: impl Into<SharedString>, value: impl Into<SharedString>, sub: Option<(String, Tone)>, ic: Ico, accent: Tone) -> Div {
    card()
        .flex_1().min_w_0()
        .min_w(px(150.))
        .gap_1()
        .child(row().justify_between().child(eyebrow(label)).child(icon(ic, 16., ca(tone_hex(accent), 0.9))))
        .child(div().min_w_0().text_2xl().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(value.into()))
        .children(sub.map(|(t, tn)| div().min_w_0().text_xs().text_color(tone(tn)).child(t)))
}

pub fn run() {
    let svc = crate::service::Services::new();
    svc.start();
    gpui_kit::application().with_assets(AppAssets).run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        apply_theme(cx);
        let store = cx.new(|cx| Store::new(svc.clone(), cx));
        #[cfg(feature = "shots")]
        if std::env::args().any(|a| a == "--shots") {
            shots::start(store, cx);
            return;
        }

        // centre on the primary screen, at most 90% of it
        let bounds = match cx.primary_display() {
            Some(d) => {
                // display bounds come in device pixels, window bounds are logical: divide by the system scale
                let k = system_scale();
                let db = d.bounds();
                let (dw, dh) = (db.size.width / k, db.size.height / k);
                let w = px(1320.).min(dw * 0.9);
                let h = px(880.).min(dh * 0.88);
                Bounds::new(point(db.origin.x / k + (dw - w) / 2.0, db.origin.y / k + (dh - h) / 2.0), size(w, h))
            }
            None => Bounds::centered(None, size(px(1320.), px(880.)), cx),
        };
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("PoE2 Assistant".into()), ..Default::default() }),
            window_min_size: Some(size(px(820.), px(560.))),
            ..Default::default()
        };
        let s2 = store.clone();
        let start_hidden = std::env::args().any(|a| a == "--tray");
        gpui_kit::open_window(opts, cx, move |window, cx| {
            let s3 = s2.clone();
            window.on_window_should_close(cx, move |_, cx| {
                // "close to tray": keep running for the overlay and item checks
                let (to_tray, hwnd) = s3.read(cx).close_target();
                match (to_tray, hwnd) {
                    (true, Some(h)) => {
                        crate::winsys::show_window(h, false);
                        false
                    }
                    _ => {
                        cx.quit();
                        true
                    }
                }
            });
            let hwnd = dark_titlebar(window);
            s2.update(cx, |s, _| s.hwnd = hwnd);
            if start_hidden {
                if let Some(h) = hwnd {
                    crate::winsys::show_window(h, false);
                }
            }
            cx.new(|cx| view::MainView::new(s2, window, cx))
        })
        .detach_and_log_err(cx);

        overlay::open(store.clone(), cx);
        system_integration(store, cx);
    });
}

/// Map the component library's theme onto our tokens: gold primary buttons, warm inputs/switches, our radii.
pub(crate) fn apply_theme(cx: &mut App) {
    let t = Theme::global_mut(cx);
    t.radius = px(R_CTRL);
    t.radius_lg = px(R_CARD);
    let k = &mut t.colors;
    k.background = c(BG);
    k.foreground = c(TEXT);
    k.border = c(BORDER_STRONG);
    k.input = c(BORDER_STRONG);
    k.ring = ca(GOLD, 0.7);
    k.caret = c(GOLD);
    k.selection = ca(GOLD, 0.28);
    k.muted = c(PANEL2);
    k.muted_foreground = c(MUTED);
    k.accent = c(PANEL2);
    k.accent_foreground = c(TEXT);
    k.popover = c(PANEL2);
    k.popover_foreground = c(TEXT);
    k.primary = c(GOLD);
    k.primary_hover = c(0xe0bd7a);
    k.primary_active = c(0xc49d55);
    k.primary_foreground = c(0x1a1408);
    k.button_primary = c(GOLD);
    k.button_primary_hover = c(0xe0bd7a);
    k.button_primary_active = c(0xc49d55);
    k.button_primary_foreground = c(0x1a1408);
    k.secondary = c(PANEL2);
    k.secondary_hover = c(0x2a2622);
    k.secondary_active = c(0x312c27);
    k.secondary_foreground = c(TEXT);
    k.button = c(PANEL2);
    k.button_hover = c(0x2a2622);
    k.button_active = c(0x312c27);
    k.button_foreground = c(TEXT);
    k.switch = c(0x3a342e);
    k.switch_thumb = c(TEXT);
    k.scrollbar = ca(BG, 0.0);
    k.scrollbar_thumb = ca(TEXT, 0.14);
    k.scrollbar_thumb_hover = ca(TEXT, 0.26);
    k.list_hover = c(PANEL2);
    k.list_active = ca(GOLD, 0.12);
    k.list_active_border = ca(GOLD, 0.5);
    k.link = c(GOLD);
    k.link_hover = c(0xe0bd7a);
    k.window_border = c(BORDER);
    k.progress_bar = c(GOLD);
    k.slider_bar = c(GOLD);
    k.slider_thumb = c(TEXT);
    k.success = tone(Tone::Green);
    k.danger = tone(Tone::Red);
    k.warning = tone(Tone::Orange);
    k.info = tone(Tone::Blue);
    // components read these derived tokens, not the colours directly
    t.tokens = gpui_kit::component::ThemeTokens::from(&t.colors);
}

/// Dark window caption to match the app (Windows 11 / 10 20H1+), with the caption tinted to the sidebar colour.
/// Returns the window handle.
fn dark_titlebar(window: &Window) -> Option<isize> {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
        if let Ok(RawWindowHandle::Win32(w)) = HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            let h = w.hwnd.get() as windows_sys::Win32::Foundation::HWND;
            let on: i32 = 1;
            // COLORREF is 0x00BBGGRR
            let caption: u32 = ((SIDEBAR & 0xff) << 16) | (SIDEBAR & 0xff00) | ((SIDEBAR >> 16) & 0xff);
            let text: u32 = ((TEXT & 0xff) << 16) | (TEXT & 0xff00) | ((TEXT >> 16) & 0xff);
            unsafe {
                DwmSetWindowAttribute(h, 20, &on as *const i32 as _, 4); // DWMWA_USE_IMMERSIVE_DARK_MODE
                DwmSetWindowAttribute(h, 35, &caption as *const u32 as _, 4); // DWMWA_CAPTION_COLOR
                DwmSetWindowAttribute(h, 36, &text as *const u32 as _, 4); // DWMWA_TEXT_COLOR
            }
            return Some(h as isize);
        }
    }
    #[cfg(not(windows))]
    let _ = window;
    None
}

pub(crate) fn system_scale() -> f32 {
    #[cfg(windows)]
    {
        let dpi = unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForSystem() };
        if dpi > 0 {
            return dpi as f32 / 96.0;
        }
    }
    1.0
}

/// Tray icon (show / overlay / quit) and global hotkeys:
///   Ctrl+Shift+Space — show/hide the overlay;  Ctrl+Shift+X — check the item on the clipboard.
fn system_integration(store: Entity<Store>, cx: &mut App) {
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};

    let hk_overlay = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::Space);
    let hk_check = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyX);
    match GlobalHotKeyManager::new() {
        Ok(m) => {
            let _ = m.register(hk_overlay);
            let _ = m.register(hk_check);
            Box::leak(Box::new(m));
        }
        Err(e) => eprintln!("hotkeys unavailable: {e}"),
    }

    let menu = Menu::new();
    let show = MenuItem::new("Show assistant", true, None);
    let ov = MenuItem::new("Show / hide overlay   Ctrl+Shift+Space", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let _ = menu.append(&show);
    let _ = menu.append(&ov);
    let _ = menu.append(&quit);
    let (show_id, ov_id, quit_id) = (show.id().clone(), ov.id().clone(), quit.id().clone());
    // a small gold diamond
    let n = 32u32;
    let mut px_ = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let d = (x as i32 - 15).abs() + (y as i32 - 15).abs();
            if d <= 14 {
                let i = ((y * n + x) * 4) as usize;
                let edge = d >= 12;
                px_[i..i + 4].copy_from_slice(if edge { &[0x3a, 0x2c, 0x16, 255] } else { &[0xc8, 0xa4, 0x5a, 255] });
            }
        }
    }
    if let Ok(icon) = tray_icon::Icon::from_rgba(px_, n, n) {
        match tray_icon::TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("PoE2 Assistant").with_icon(icon).build() {
            Ok(t) => {
                Box::leak(Box::new(t));
            }
            Err(e) => eprintln!("tray unavailable: {e}"),
        }
    }

    let store2 = store.clone();
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(Duration::from_millis(120)).await;
        while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
            if ev.state != HotKeyState::Pressed {
                continue;
            }
            let _ = store.update(cx, |s, cx| {
                if ev.id == hk_overlay.id() {
                    s.toggle_overlay(cx);
                } else if ev.id == hk_check.id() {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let t = cb.get_text().unwrap_or_default();
                        if crate::service::looks_like_item(&t) {
                            s.check_item(t, true, cx);
                        } else {
                            s.toast("No item on the clipboard — hover an item in game and press Ctrl+C.", Tone::Orange, cx);
                        }
                    }
                }
            });
        }
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == quit_id {
                let _ = cx.update(|cx| cx.quit());
            } else if ev.id == ov_id {
                let _ = store.update(cx, |s, cx| s.toggle_overlay(cx));
            } else if ev.id == show_id {
                if let Some(h) = store.read_with(cx, |s, _| s.hwnd) {
                    crate::winsys::show_window(h, true);
                }
                let _ = cx.update(|cx| cx.activate(true));
            }
        }
    })
    .detach();

    // notice the game starting / quitting (overlay follows it when that's switched on)
    cx.spawn(async move |cx| {
        let mut was = None;
        loop {
            let rx = crate::ui::store::bg(crate::winsys::game_running);
            let now = rx.recv_async().await.unwrap_or(false);
            if was != Some(now) {
                was = Some(now);
                store2.update(cx, |s, cx| s.set_game_running(now, cx));
            }
            cx.background_executor().timer(Duration::from_secs(5)).await;
        }
    })
    .detach();
}
