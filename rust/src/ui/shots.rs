//! Developer tool (`--features shots`): draws every page into PNG files from windows that are never shown, so the UI can
//! be reviewed without touching the desktop.
//!   poe2-helper --shots <dir> [--tabs home,gear,…] [--size 1320x880] [--scroll 0,800] [--wait 20]
//! Tabs: home item journey coach gear skills tree combat stats setup hud verdict. No trade or update requests are made.
use gpui_kit::*;
use std::time::{Duration, Instant};

use super::{overlay, view, Store};
use crate::assess::Tab;

/// Extra scroll applied to the page content while capturing (px).
pub static SCROLL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
}

pub fn tab_of(s: &str) -> Option<Tab> {
    Some(match s {
        "home" => Tab::Home,
        "item" => Tab::Item,
        "journey" => Tab::Journey,
        "coach" => Tab::Coach,
        "gear" => Tab::Gear,
        "skills" => Tab::Skills,
        "tree" => Tab::Passives,
        "combat" => Tab::Combat,
        "stats" => Tab::Stats,
        "setup" => Tab::Setup,
        _ => return None,
    })
}

fn hidden(w: f32, h: f32) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(w), px(h))))),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        ..Default::default()
    }
}

/// Let time-based state settle, draw twice (layout measured in the first frame is used by the second), save.
async fn snap(win: AnyWindowHandle, dim: (f32, f32), path: std::path::PathBuf, cx: &mut AsyncApp) {
    // a window that was never shown ignores the size it was opened with
    let _ = win.update(cx, |_, w, _| w.resize(size(px(dim.0), px(dim.1))));
    cx.background_executor().timer(Duration::from_millis(150)).await;
    for _ in 0..3 {
        let _ = win.update(cx, |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        cx.background_executor().timer(Duration::from_millis(250)).await;
    }
    let img = win.update(cx, |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()
    });
    match img {
        Ok(Ok(i)) => match i.save(&path) {
            Ok(()) => println!("{} {}x{}", path.display(), i.width(), i.height()),
            Err(e) => println!("FAIL {}: {e}", path.display()),
        },
        Ok(Err(e)) | Err(e) => println!("FAIL {}: {e:#}", path.display()),
    }
}

pub fn start(store: Entity<Store>, cx: &mut App) {
    let dir = std::path::PathBuf::from(arg("--shots").unwrap_or_else(|| "shots".into()));
    let _ = std::fs::create_dir_all(&dir);
    let tabs: Vec<String> = arg("--tabs").unwrap_or_else(|| "home,item,journey,coach,gear,skills,tree,combat,stats,setup,hud,verdict".into()).split(',').map(String::from).collect();
    let dim = arg("--size").unwrap_or_else(|| "1320x880".into());
    let (w, h) = dim.split_once('x').and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?))).unwrap_or((1320., 880.));
    let scrolls: Vec<i32> = arg("--scroll").unwrap_or_else(|| "0".into()).split(',').filter_map(|x| x.parse().ok()).collect();
    let wait = arg("--wait").and_then(|x| x.parse().ok()).unwrap_or(40u64);
    cx.spawn(async move |cx| {
        let s2 = store.clone();
        let main = match cx.update(|cx| gpui_kit::open_window(hidden(w, h), cx, move |window, cx| cx.new(|cx| view::MainView::new(s2, window, cx)))).await {
            Ok(m) => m,
            Err(e) => {
                println!("FAIL window: {e:#}");
                std::process::exit(1);
            }
        };
        // wait for the analysis (and whatever it starts: art, item check)
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(wait) {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            if store.read_with(cx, |s, _| !s.busy) {
                break;
            }
        }
        println!("ready after {} ms", t0.elapsed().as_millis());
        store.update(cx, |s, cx| {
            let raw = s.st.candidate.clone();
            if !raw.is_empty() && s.analysis.is_some() {
                s.check_item(raw, true, cx);
            }
            s.load_tree(cx);
        });
        cx.background_executor().timer(Duration::from_millis(2500)).await;
        for t in &tabs {
            if t == "hud" || t == "verdict" {
                let s2 = store.clone();
                let hud = t == "hud";
                let r = cx.update(|cx| cx.open_window(hidden(380., 640.), move |window, cx| cx.new(|cx| overlay::OverlayView::preview(s2, hud, window, cx)))).await;
                match r {
                    Ok(o) => snap(o.into(), (380., 640.), dir.join(format!("{t}.png")), cx).await,
                    Err(e) => println!("FAIL {t}: {e:#}"),
                }
                continue;
            }
            let Some(tab) = tab_of(t) else {
                println!("FAIL unknown tab {t}");
                continue;
            };
            store.update(cx, |s, cx| {
                s.tab = tab; // not set_tab: that starts trade searches on Gear
                cx.notify();
            });
            for y in &scrolls {
                SCROLL.store(*y, std::sync::atomic::Ordering::Relaxed);
                let name = if *y == 0 { format!("{t}.png") } else { format!("{t}-{y}.png") };
                snap(main.0, (w, h), dir.join(name), cx).await;
            }
            SCROLL.store(0, std::sync::atomic::Ordering::Relaxed);
        }
        store.update(cx, |s, _| s.svc.pob.kill());
        std::process::exit(0);
    })
    .detach();
}
