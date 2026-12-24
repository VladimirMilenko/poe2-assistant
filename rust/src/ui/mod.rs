//! Native UI (GPUI + gpui-component): main window, in-game overlay, tray icon and global hotkeys.
mod better;
mod boss;
mod coach;
mod gear;
mod home;
mod item;
mod journey;
mod kit;
mod learn;
mod numbers;
mod overlay;
mod path;
mod setup;
#[cfg(feature = "shots")]
mod shots;
#[cfg(feature = "shots")]
mod shots_maps;
mod skills;
mod store;
mod tabs;
mod tree;
mod view;
mod ways;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
#[allow(unused_imports)]
use gpui_kit::component::{Disableable, Selectable, Sizable};
use std::time::Duration;

use crate::assess::Tone;
pub use kit::*;
pub use store::Store;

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

/// The window's own caption (drag, snap and window buttons stay Windows') in exactly the app's background colour, so on
/// Windows 11 the window reads as one piece. Windows 10 shows its plain dark caption.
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
            let colorref = |hex: u32| ((hex & 0xff) << 16) | (hex & 0xff00) | ((hex >> 16) & 0xff);
            let (caption, text, edge) = (colorref(BG), colorref(FAINT), colorref(LINE));
            unsafe {
                DwmSetWindowAttribute(h, 20, &on as *const i32 as _, 4); // DWMWA_USE_IMMERSIVE_DARK_MODE
                DwmSetWindowAttribute(h, 35, &caption as *const u32 as _, 4); // DWMWA_CAPTION_COLOR
                DwmSetWindowAttribute(h, 36, &text as *const u32 as _, 4); // DWMWA_TEXT_COLOR
                DwmSetWindowAttribute(h, 34, &edge as *const u32 as _, 4); // DWMWA_BORDER_COLOR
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
///   Ctrl+Shift+Space — show/hide the overlay;  Ctrl+Shift+PageDown — its next advice;  Ctrl+Shift+X — check the item on the clipboard.
fn system_integration(store: Entity<Store>, cx: &mut App) {
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};

    let hk_overlay = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::Space);
    let hk_check = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyX);
    let hk_next = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::PageDown);
    match GlobalHotKeyManager::new() {
        Ok(m) => {
            let _ = m.register(hk_overlay);
            let _ = m.register(hk_check);
            let _ = m.register(hk_next);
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
                } else if ev.id == hk_next.id() {
                    if s.overlay_on() {
                        s.next_advice(cx);
                    }
                } else if ev.id == hk_check.id() {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let t = cb.get_text().unwrap_or_default();
                        if crate::service::looks_like_item(&t) {
                            s.check_item(t, true, cx);
                        } else {
                            s.toast("No item copied yet. Point at one in the game and press Ctrl+C.", Tone::Orange, cx);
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
