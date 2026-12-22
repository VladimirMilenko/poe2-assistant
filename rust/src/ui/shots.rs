//! Developer tool (`--features shots`): draws every page into PNG files from windows that are never shown, so the UI can
//! be reviewed without touching the desktop.
//!   poe2-helper --shots <dir> [--tabs home,gear,…] [--size 1320x880] [--scroll 0,800] [--wait 20]
//!   --state noplan|loading|error|full   other situations (full = made-up search results, alerts and saved setups)
//!   --open "Weapon 1,step-points,shop"  rows to show opened
//!   --light 123,456   passives to light up on the tree (as a step's "Show on the tree" does)
//!   --click 900,455/300,520   click these points (px) on the first tab before its picture is taken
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

/// Put the store in a situation that's hard to reach offline.
fn stage(s: &mut Store, state: &str) {
    use crate::shop::{Buy, ShopPlan, SlotFind, UniquePick};
    match state {
        "noplan" => {
            s.brain = None;
            s.brain_busy = true;
        }
        "loading" => {
            (s.analysis, s.brain) = (None, None);
            s.busy = true;
        }
        "error" => {
            (s.analysis, s.brain) = (None, None);
            s.error = Some("Path of Building couldn't read this character: the code is incomplete. Copy it again from Path of Building and paste it in Setup.".into());
        }
        "full" => {
            let buy = |slot: &str, name: &str, price: f64, impact: &str| Buy {
                slot: slot.into(),
                name: name.into(),
                raw: String::new(),
                price,
                value: 0.1,
                impact: impact.into(),
                kind: crate::assess::VerdictKind::Upgrade,
                whisper: "@seller hi".into(),
                seller: "Seller".into(),
                url: "https://example.invalid".into(),
                seller_url: "https://example.invalid".into(),
                hideout_token: None,
                whisper_token: None,
            };
            let best = vec![
                buy("Weapon 1", "Bramble Thunder, Bombard Crossbow of the Exceptionally Long Name", 6.0, "damage +64%, tankiness -2%"),
                buy("Ring 1", "Doom Loop, Two-Stone Ring", 3.0, "damage +12%, tankiness +8%"),
                buy("Belt", "Corpse Lash, Wide Belt", 9.5, "tankiness +11%"),
            ];
            s.slot_finds.insert("Weapon 1".into(), Ok(SlotFind { slot: "Weapon 1".into(), budget: 10.0, total: 143, tried: 20, buys: best[..2].to_vec(), url: String::new() }));
            s.shop = Some(Ok(ShopPlan { budget: 10.0, pick: best[..2].to_vec(), best, searched: vec!["Weapon 1".into(); 8], nothing: vec!["Helmet".into(), "Gloves".into(), "Boots".into()], stopped: None }));
            let uniq = |name: &str, base: &str, slot: &str, impact: &str, price: Option<(f64, String)>| UniquePick { name: name.into(), base: base.into(), slot: slot.into(), req: 28.0, value: 0.1, impact: impact.into(), kind: crate::assess::VerdictKind::Upgrade, price, listed: 12, url: Some("https://example.invalid".into()) };
            s.uniques = Some(Ok(vec![uniq("Thief's Torment", "Prismatic Ring", "Ring 2", "damage +4%, tankiness +31%", Some((3.0, "exalted".into()))), uniq("Wanderlust", "Wrapped Sandals", "Boots", "tankiness +6%, movement +5%", None)]));
            s.update.status = Some(Ok(crate::update::Status { current: "fe64d19".into(), latest: "4ca8cb2".into(), available: true }));
            s.area_level = Some(42);
            s.st.journal.deaths.insert(0, crate::journey::DeathEntry { at: crate::account::now_ms() - 180_000, area: "The Dreadnought".into(), area_level: Some(42), level: 37.0, cause: vec!["Your fire resistance is 16%: fire hits did three times the damage they should.".into()] });
            for n in ["Witchhunter, FragRound", "Second build with quite a long name"] {
                s.st.profiles.push(crate::config::Profile { name: n.into(), ..Default::default() });
            }
            s.st.active_profile = "Witchhunter, FragRound".into();
        }
        _ => {}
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
        let main = match cx.update(|cx| gpui_kit::open_window(hidden(w, h), cx, move |window, cx| cx.new(|cx| {
            let mut v = view::MainView::new(s2, window, cx);
            let light: Vec<i64> = arg("--light").unwrap_or_default().split(',').filter_map(|x| x.parse().ok()).collect();
            if !light.is_empty() {
                v.tree_view.update(cx, |t, cx| t.show(light, cx));
            }
            v.expanded.extend(arg("--open").unwrap_or_default().split(',').map(String::from));
            v
        }))).await {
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
        println!("fonts: {} / {}", super::display_font(), super::text_font());
        println!("ready after {} ms", t0.elapsed().as_millis());
        store.update(cx, |s, cx| {
            let raw = s.st.candidate.clone();
            if !raw.is_empty() && s.analysis.is_some() {
                s.check_item(raw, true, cx);
            }
            s.load_tree(cx);
        });
        cx.background_executor().timer(Duration::from_millis(2500)).await;
        store.update(cx, |s, cx| {
            stage(s, &arg("--state").unwrap_or_default());
            if arg("--state").as_deref() == Some("full") {
                s.toast("Copied. Paste it in the game's chat.", crate::assess::Tone::Green, cx);
            }
        });
        let mut clicks: Vec<Point<Pixels>> = arg("--click").unwrap_or_default().split('/').filter_map(|p| p.split_once(',').and_then(|(x, y)| Some(point(px(x.parse().ok()?), px(y.parse().ok()?))))).collect();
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
            for p in clicks.drain(..) {
                snap(main.0, (w, h), dir.join("click-before.png"), cx).await;
                let _ = main.0.update(cx, |_, w, cx| {
                    let m = Modifiers::default();
                    w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: None, modifiers: m }), cx);
                    w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: p, modifiers: m, click_count: 1, first_mouse: false }), cx);
                    w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: p, modifiers: m, click_count: 1 }), cx);
                });
            }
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
