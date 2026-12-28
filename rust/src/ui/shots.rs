//! Developer tool (`--features shots`): draws every page into PNG files from windows that are never shown, so the UI can
//! be reviewed without touching the desktop.
//!   poe2-helper --shots <dir> [--tabs home,gear,…] [--size 1320x880] [--scroll 0,800] [--wait 20]
//!   --state noplan|loading|error|new|many|ready|full|offer|nothing|looking|advice   other situations (advice = things turned down and how steps
//!       turned out; full = made-up search results, alerts, a chat and
//!       saved setups; way = maps, resistances first or more damage: the two rows; way-resistances | way-damage = one chosen; way-long = the longest
//!       numbers; way-turned = more damage ends with less resistance missing; way-ahead = and is better on everything; way-soon = the rows before the other plan is there; maps-first|maps-gateway|maps-short|maps-far|maps-ask|maps-done = the next place; offer = the trade site answered for two steps of the plan, nothing = with nothing better, looking = it's being asked; many = the items checked before, all at once; new = nothing set up)
//!   --open "Weapon 1,step-points,shop"  rows to show opened
//!   --item file.txt   the item to check (else the last one copied)
//!   --light 123,456   passives to light up on the tree (as a step's "Show on the tree" does)
//!   --click 900,455/300,520   click these points (px) on the first tab before its picture is taken
//!   --time 60   also draw each page that often and say how long a frame takes (CPU only)
//! Tabs: home item journey coach gear skills tree combat stats setup hud verdict. No trade or update requests are made.
//!   poe2-helper --shots <dir> --drill   no pictures: turning advice down, doing a step, a level-up while planning, the engine dying, and a switch to another
//!       character, checked on the real store. Changes the state folder: only with POE2_STATE_DIR and POE2_CONFIG set.
use gpui_kit::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{overlay, view, Store};
use crate::assess::Tab;

/// Extra scroll applied to the page content while capturing (px).
pub static SCROLL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Made-up outcomes for the choice on Home, so its pictures need no second plan.
pub fn choice() -> Option<super::boss::MapChoice> {
    use crate::maps::{Choice, Outcome, Outcomes};
    let state = arg("--state")?;
    let of = |resist, damage, tanky| Outcome { resist, limit: [75.0; 3], damage, tanky, finds: true };
    let (mut resistances, mut damage) = (of([75.0; 3], 942.0, 6120.0), of([33.0, 25.0, -27.0], 1961.0, 5300.0));
    if state == "way-long" {
        (resistances, damage) = (of([75.0, 50.0, -28.0], 4_180_455.0, 112_480.0), of([-60.0; 3], 8_504_113.0, 105_306.0));
    }
    if state == "way-turned" {
        (resistances, damage) = (of([30.0, 75.0, -16.0], 345_879.0, 15_475.0), of([45.0, 63.0, 2.0], 303_952.0, 23_567.0));
    }
    if state == "way-ahead" {
        (resistances, damage) = (of([70.0, 70.0, 64.0], 156_321.0, 195_000.0), of([75.0; 3], 156_321.0, 196_553.0));
    }
    let (chosen, open) = match state.as_str() {
        "way" | "way-long" | "way-turned" | "way-ahead" => (None, true),
        "way-soon" => (Some(Choice::Damage), true),
        "way-resistances" => (Some(Choice::Resistances), false),
        "way-damage" => (Some(Choice::Damage), false),
        _ => return None,
    };
    Some(super::boss::MapChoice { chosen, open, shown: Some(damage.clone()), both: (state != "way-soon").then_some(Outcomes { resistances, damage, now: (439.0, 1736.0) }), failed: false })
}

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
fn stage(s: &mut Store, state: &str, cx: &mut Context<Store>) {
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
            let (owner, key) = (s.request().owner(), s.analysis.as_ref().and_then(|a| a.key.clone()).unwrap_or_default());
            let buy = |slot: &str, name: &str, price: f64, (dps_pct, ehp_pct): (f64, f64)| Buy {
                slot: slot.into(),
                name: name.into(),
                raw: String::new(),
                price,
                asked: None,
                delta: crate::assess::Delta { value: (1.0 + (dps_pct + ehp_pct) / 100.0).ln(), dps_pct, ehp_pct, ..Default::default() },
                value: 0.1,
                impact: crate::assess::impact_text(&crate::assess::Delta { dps_pct, ehp_pct, ..Default::default() }),
                kind: crate::assess::VerdictKind::Upgrade,
                whisper: "@seller hi".into(),
                seller: "Seller".into(),
                url: "https://example.invalid".into(),
                seller_url: "https://example.invalid".into(),
                hideout_token: None,
                whisper_token: None,
                listing: String::new(),
                fee: None,
                in_person: false,
                again: false,
                exact: crate::shop::Exact {
                    stats: ["Adds 21 to 34 Fire Damage", "Adds 3 to 61 Lightning Damage", "78% increased Physical Damage", "14% increased Attack Speed", "+18 to Dexterity"].map(String::from).to_vec(),
                    call: name.split(',').next().unwrap_or_default().into(),
                    place: Some("in the tab \u{201c}For Sale\u{201d}, column 5, row 4".into()),
                    done: (price == 6.0).then(|| "The gain counts with all of that done. As it's sold: damage +41%, tankiness -2%.".into()),
                    takes: if price == 6.0 { vec![("Artificer's Orb".into(), 2.0), ("Greater Storm Rune".into(), 2.0)] } else { vec![] },
                    replaces: (price == 6.0).then(|| crate::craftplan::replaces(&["Lesser Iron Rune".into(), "Lesser Iron Rune".into()])).flatten(),
                    icon: None,
                    extra: if price == 6.0 { 3.5 } else { 0.0 },
                    fits: (price == 6.0 || price == 8.0).then_some(crate::fits::Fit::Kind),
                    tipped: false,
                    like: None,
                },
            };
            // as with a trade site session: one to travel to, one that others want too, one to write to
            s.session_present = true;
            let token = || Some("made.up.token".to_string());
            let best = vec![
                buy("Weapon 1", "Bramble Thunder, Bombard Crossbow of the Exceptionally Long Name", 6.0, (64.0, -2.0)),
                buy("Ring 1", "Doom Loop, Two-Stone Ring", 3.0, (12.0, 8.0)),
                buy("Belt", "Corpse Lash, Wide Belt", 9.5, (0.0, 11.0)),
            ];
            let best: Vec<Buy> = best
                .into_iter()
                .enumerate()
                .map(|(i, b)| Buy { hideout_token: token().filter(|_| i < 2), whisper_token: token().filter(|_| i == 2), fee: Some(1200.0).filter(|_| i < 2), in_person: i == 2, again: i == 1, ..b })
                .collect();
            let mut offers: Vec<Buy> = [("Bramble Thunder, Bombard Crossbow of the Exceptionally Long Name", 6.0, (64.0, -2.0)), ("Doom Bolt, Bombard Crossbow", 9.5, (68.0, 0.0)), ("Rune Song, Tense Crossbow", 1.0, (21.0, 0.0)), ("Ghoul Core, Bombard Crossbow", 8.0, (30.0, 9.0)), ("Pain Thirst, Tense Crossbow", 7.0, (18.0, 0.0))]
                .into_iter()
                .map(|(name, price, by)| buy("Weapon 1", name, price, by))
                .map(|b| Buy { value: b.delta.value, hideout_token: token(), fee: Some(1200.0), ..b })
                .collect();
            crate::shop::rank(&mut offers, 10.0);
            s.got_offers(&owner, "Weapon 1".into(), Ok(SlotFind { slot: "Weapon 1".into(), budget: 10.0, total: 143, tried: 20, buys: offers, key: key.clone(), ..Default::default() }), cx);
            let mut like: Vec<Buy> = [("Dusk Pace, Lizardscale Boots", 4.0, (0.0, 9.0), "Has 4 of the 5 stats, short on chaos resistance"), ("Gale Tread, Lizardscale Boots", 2.0, (0.0, 5.0), "Has 3 of the 5 stats, short on maximum life and chaos resistance")].into_iter().map(|(n, p, by, l)| {
                let mut b = buy("Boots", n, p, by);
                (b.exact.like, b.hideout_token) = (Some(l.into()), token());
                b
            }).collect();
            like[1].kind = crate::assess::VerdictKind::Sidegrade;
            let guide = Some(crate::shop::GuideFind { from_level: None, wanted: vec!["movement speed 12+".into(), "maximum life 45+".into(), "evasion rating 30+".into(), "fire resistance 15+".into()], later: vec!["chaos resistance".into()] });
            s.got_offers(&owner, crate::shop::guide_key("Boots"), Ok(SlotFind { slot: "Boots".into(), budget: 10.0, total: 31, tried: 20, buys: like, key: key.clone(), guide, ..Default::default() }), cx);
            s.got_shop(&owner, key, Ok(ShopPlan { budget: 10.0, pick: best[..2].to_vec(), best, searched: vec!["Weapon 1".into(); 8], nothing: vec!["Helmet".into(), "Gloves".into(), "Boots".into()], stopped: None }), cx);
            let uniq = |name: &str, base: &str, slot: &str, impact: &str, price: Option<(f64, String)>| UniquePick { name: name.into(), base: base.into(), slot: slot.into(), req: 28.0, value: 0.1, impact: impact.into(), kind: crate::assess::VerdictKind::Upgrade, price, listed: 12, url: Some("https://example.invalid".into()) };
            // (the uniques were looked for with other gear on)
            s.got_uniques(&owner, String::new(), Ok(vec![uniq("Thief's Torment", "Prismatic Ring", "Ring 2", "damage +4%, tankiness +31%", Some((3.0, "exalted".into()))), uniq("Wanderlust", "Wrapped Sandals", "Boots", "tankiness +6%, movement +5%", None)]), cx);
            s.update.status = Some(Ok(crate::update::Status { current: "fe64d19".into(), latest: "4ca8cb2".into(), available: true }));
            (s.area_level, s.area_code) = (Some(42), Some("G3_14".into()));
            s.st.journal.deaths.insert(0, crate::journey::DeathEntry { at: crate::account::now_ms() - 180_000, area: "The Dreadnought".into(), area_level: Some(42), level: 37.0, cause: vec!["Your fire resistance is 16%: fire hits did three times the damage they should.".into()] });
            // the plan's points on the real tree, and two passives of yours as if the build didn't have them
            if let (Some(a), Some(b)) = (s.analysis.as_mut().map(Arc::make_mut), s.brain.as_mut().map(Arc::make_mut)) {
                let yours = a.you().details.node_ids.clone();
                if let Some(dv) = a.divergence.as_mut() {
                    let path = dv.missing_nodes.iter().find(|n| n.node.name == "Full Salvo").and_then(|n| n.path_ids.clone()).unwrap_or_default().into_iter().rev().collect::<Vec<_>>();
                    for st in b.steps.iter_mut().filter(|x| x.id == "points") {
                        st.nodes = path.clone();
                    }
                    if let Some(r) = dv.refunds.as_mut() {
                        for (i, (name, connector)) in [("Mana Regeneration", false), ("Heavy Buffer", false), ("Attribute", true)].into_iter().enumerate() {
                            let id = *yours.iter().filter(|y| !crate::journey::QUEST_NODES.iter().any(|q| q.0 == **y)).nth(6 + i * 3).unwrap_or(&yours[0]);
                            let mut without = r.base.clone();
                            if i == 1 {
                                let e = without.g("TotalEHP");
                                without.0.insert("TotalEHP".into(), e * 0.95);
                            }
                            r.nodes.push(crate::model::RefundNode { id, name: name.into(), ascendancy: None, connector, keeps: vec!["Full Salvo".into()], branch_ids: Some(vec![id]), without: Some(without) });
                        }
                    }
                }
            }
            s.death = s.st.journal.deaths.first().cloned().map(|d| (d, Instant::now()));
            s.key_present = true;
            let say = |role: &str, text: &str| crate::config::ChatLine { role: role.into(), text: text.into() };
            s.st.coach_chat = vec![
                say("user", "Is Double Vision still good for me?"),
                say("assistant", "Not really. It was fine ten levels ago.\n\n- **Damage:** a rare crossbow at your level gives +92%.\n- **What you'd lose:** nothing that matters for Permafrost Bolts."),
                say("user", "What's my biggest weakness right now?"),
                say("assistant", "Your **resistances**. Fire is at 16%, so a fire hit does more than three times what it should.\n\nDo this, in order:\n1. Put on the *Lizardscale Boots* from your backpack.\n2. Look for a ring with fire and cold resistance. Your left ring gives you the least, so replace that one first.\n3. Socket a resistance rune in your body armour."),
            ];
            s.coach = Some(Ok(serde_json::from_value(serde_json::json!({
                "headline": "Fix your resistances, then your weapon",
                "priorities": [
                    { "area": "gear", "urgency": "now", "action": "Wear the Lizardscale Boots", "why": "They bring cold resistance to 45% and cost nothing." },
                    { "area": "gear", "urgency": "soon", "action": "Buy a rare Bombard Crossbow with high physical damage", "why": "Your weapon is the biggest single limit on your damage." },
                    { "area": "passives", "urgency": "later", "action": "Finish the Full Salvo cluster", "why": "It pays off once the weapon is there." }
                ],
                "where_you_diverge": ["You use Herald of Ice instead of Herald of Thunder. That's fine while levelling."],
                "warnings": ["The act 3 boss deals mostly fire damage."]
            })).expect("demo coach")));
            let now = crate::account::now_ms();
            s.st.journal.acts = vec![(1, 7 * 60, 1), (2, 5 * 60, 14), (3, 2 * 60, 26)].into_iter().map(|(act, min, level)| crate::extras::ActMark { character: "Me".into(), act, at: now - min * 60_000, level }).collect();
            s.svc.log.status.lock().unwrap().character = Some("Me".into());
            s.st.journal.levels = vec![(now - 50 * 60_000, 36), (now - 20 * 60_000, 37)];
            s.st.combat_overrides.insert("conditionEnemyShocked".into(), false);
            if let Some(ch) = s.check.as_mut() {
                ch.price = Some(Ok(crate::trade::PriceInfo { total: 41, prices: vec![(3.0, "exalted".into()), (5.0, "exalted".into()), (8.0, "exalted".into())], url: "https://example.invalid".into(), basis: "with maximum life and fire resistance like yours".into(), range: Some((3.0, 8.0)), unit: ("exalted".into(), 1.0) }));
                ch.ai = Some(Ok(serde_json::from_value(serde_json::json!({ "verdict": "skip", "confidence": "high", "summary": "The damage rolls are low for its level, and the rest doesn't help a crossbow build.", "pros": ["+2 to projectile skills"], "cons": ["Physical damage is far below what you have"] })).expect("demo opinion")));
            }
            for n in ["Witchhunter, FragRound", "Second build with quite a long name"] {
                s.st.profiles.push(crate::config::Profile { name: n.into(), ..Default::default() });
            }
            s.st.active_profile = "Witchhunter, FragRound".into();
        }
        // the trade site has answered for the plan's first two slots to buy for: made-up listings, and none
        "offer" | "looking" | "nothing" => {
            let key = s.analysis.as_ref().and_then(|a| a.key.clone()).unwrap_or_default();
            let slots: Vec<String> = s.brain.iter().flat_map(|p| &p.steps).filter(|x| x.ways.iter().any(|w| w.kind == crate::brain::WayKind::Buy)).filter_map(|x| x.slot.clone()).collect();
            if state == "looking" {
                s.slot_busy = slots.first().cloned();
                return;
            }
            let buy = |slot: &str, name: &str, price: f64, asked: Option<(f64, String)>, dps_pct: f64| {
                let delta = crate::assess::Delta { value: (1.0 + dps_pct / 100.0).ln(), dps_pct, ehp_pct: -2.0, ..Default::default() };
                Buy { slot: slot.into(), name: name.into(), raw: String::new(), exact: Default::default(), price, asked, value: delta.value, impact: crate::assess::impact_text(&delta), delta, kind: crate::assess::VerdictKind::Upgrade, whisper: "@seller hi".into(), seller: "Seller".into(), url: "https://example.invalid".into(), seller_url: "https://example.invalid".into(), hideout_token: None, whisper_token: None, listing: String::new(), fee: None, in_person: false, again: false }
            };
            for (i, slot) in slots.into_iter().take(2).enumerate() {
                let buys = if i == 0 && state == "offer" { vec![buy(&slot, "Bramble Thunder, Bombard Crossbow of the Exceptionally Long Name", 6.0, None, 64.0), buy(&slot, "Doom Loop, Bombard Crossbow", 9.0, Some((1.0, "chaos".into())), 41.0), buy(&slot, "Rift Bane, Bombard Crossbow", 2.0, None, 22.0)] } else { vec![] };
                s.slot_finds.insert(slot.clone(), Ok(SlotFind { slot, budget: 10.0, total: 143, tried: 19, unpriced: 1 - i, buys, url: "https://example.invalid".into(), key: key.clone(), at: Some(Instant::now()), guide: None }));
            }
            s.offers_into_plan();
        }
        "advice" => {
            use crate::brain::{DeclineWhy, Declined};
            let now = crate::account::now_ms();
            let id = s.track.clone();
            if let Some(t) = s.st.learn.get_mut(id.as_deref()) {
                let d = |id: &str, title: &str, why| Declined { id: id.into(), title: title.into(), why, at: now, level: 37.0 };
                t.declined = vec![d("gear-Belt", "Find a better belt", DeclineWhy::CantGet), d("gem-Frost Bomb", "Level up Frost Bomb", DeclineWhy::Later), d("unique-The Pandemonius", "Get The Pandemonius, your build's amulet", DeclineWhy::Never)];
                let o = |key: &str, title: &str, text: &str, ago: i64| crate::learn::Outcome { key: key.into(), at: now - ago * 60_000, level: 37.0, title: title.into(), text: text.into(), ..Default::default() };
                t.results = vec![
                    o("a", "Better crossbow", "Promised +96% damage, you got +71% and −8% tankiness. A weaker roll than the plan looked for.", 4),
                    o("b", "Put your next 5 points toward Efficient Loading", "3 of 5 points are in: +6% damage so far. All of it promised +13%.", 190),
                    o("c", "Better ring than Golem Grasp", "Promised +16% damage, you got +30%. The promise counted on the steps before it, and not all of them are done.", 3000),
                ];
            }
        }
        // several items at once: the last ones checked
        "many" => {
            let raws: Vec<String> = s.st.history.iter().take(14).map(|h| h.raw.clone()).collect();
            s.check_many(raws, "backpack".into(), cx);
        }
        // the very first start
        "new" => {
            (s.analysis, s.brain, s.check) = (None, None, None);
            s.st = crate::config::AppState::default();
        }
        // the character of a player who just got to maps: what the plan is for, and what it does for the resistances
        way if way.starts_with("way") || way.starts_with("maps") => {
            let caps = !matches!(way, "way-damage" | "way-soon");
            s.st.act = "endgame".into();
            let maps = Some(crate::maps::Maps { level: 69, caps });
            let set = |st: &mut crate::model::Stats, res: [f64; 3]| ["Fire", "Cold", "Lightning"].iter().zip(res).for_each(|(e, r)| drop(st.0.insert(format!("{e}Resist"), r)));
            let fine = matches!(way, "maps-gateway" | "maps-far" | "maps-done");
            let now = if fine { [75.0; 3] } else { [-2.0, 7.0, -6.0] };
            if let Some(a) = s.analysis.as_mut().map(Arc::make_mut) {
                a.maps = maps;
                if let Some(y) = a.you.as_mut() {
                    set(&mut y.state.stats, now);
                    if fine {
                        ["Physical", "Fire", "Cold", "Lightning", "Chaos"].iter().zip([2310.0, 5120.0, 4870.0, 5300.0, 1900.0]).for_each(|(t, h)| drop(y.state.stats.0.insert(format!("{t}MaximumHitTaken"), h)));
                    }
                }
            }
            if let Some(p) = s.brain.as_mut().map(Arc::make_mut) {
                p.maps = maps;
                set(&mut p.now, now);
                set(&mut p.full, if caps { [75.0; 3] } else { [33.0, 25.0, -27.0] });
            }
            let who = s.boss_who.clone();
            let p = s.st.bosses.entry(who).or_default();
            *p = Default::default();
            p.trail.choice = choice().and_then(|c| c.chosen);
            let key = |id: &str| crate::boss::all().iter().find(|b| b.area_id == id).map(crate::boss::Boss::key);
            match way {
                "maps-first" => p.trail.fresh = true,
                "maps-ask" => p.seen = vec![("MapUniqueReactor_01".into(), 69)],
                // someone who dies in tier 15 maps, before the boss with the longest text
                "maps-far" => {
                    p.past = ["MapUniqueReactor_01", "MapUniqueReactor_03", "MapUberBoss_IronCitadel_Quest", "MapUberBoss_StoneCitadel_Quest", "MapUberBoss_Monolith", "MapMothersoul_Male_Quest"].iter().filter_map(|a| key(a)).collect();
                    (p.trail.through, p.trail.deaths) = (76, vec![(crate::account::now_ms() - 60_000, 79), (crate::account::now_ms() - 900_000, 79)]);
                }
                "maps-done" => p.past = crate::boss::all().iter().filter(|b| b.act == 7).map(crate::boss::Boss::key).collect(),
                _ => {}
            }
            (s.area_level, s.area_code) = (Some(72), Some("MapSteamingSprings".into()));
        }
        "ready" => s.st.filter.enabled = true,
        "getting" | "nogetting" => {
            stage(s, "new", cx);
            crate::update::pretend(if state == "getting" { crate::update::Stage::Getting(610, 1436) } else { crate::update::Stage::Failed("Couldn't reach GitHub. Check your internet connection.".into()) });
        }
        _ => {}
    }
}

/// Wait until nothing is calculated any more, the plan included.
async fn settle(store: &Entity<Store>, secs: u64, cx: &mut AsyncApp) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        cx.background_executor().timer(Duration::from_millis(100)).await;
        if store.read_with(cx, |s, _| !s.busy && !crate::update::missing() && !s.brain_busy && !s.improve_busy && !s.thinking_of_other() && !s.checking && !s.bulk_busy) {
            return true;
        }
    }
    false
}

/// What goes wrong when things happen at the same time. Returns the number of failures.
async fn drill(store: &Entity<Store>, cx: &mut AsyncApp) -> i32 {
    use crate::brain::Cost;
    use crate::config::{store_character, stored_character};
    use crate::service::Event;
    if std::env::var_os("POE2_STATE_DIR").is_none() || std::env::var_os("POE2_CONFIG").is_none() {
        println!("FAIL drill: set POE2_STATE_DIR and POE2_CONFIG to copies");
        return 1;
    }
    let mut fails = 0;
    let mut check = |ok: bool, what: &str| {
        println!("{} {what}", if ok { "OK  " } else { "FAIL" });
        fails += i32::from(!ok);
    };
    let wait = |ms: u64, cx: &mut AsyncApp| cx.background_executor().timer(Duration::from_millis(ms));
    // the plan on screen is for the character on screen
    let fits = |s: &Store| matches!((&s.brain, &s.analysis), (Some(p), Some(a)) if a.you.as_ref().map_or(false, |y| ["Life", "TotalEHP", "CombinedDPS"].iter().all(|k| (y.state.stats.g(k) - p.now.g(k)).abs() < 0.01)));

    let done = settle(store, 120, cx).await;
    check(done && store.read_with(cx, |s, _| fits(s)), "a plan after the start");
    check(store.read_with(cx, |s, _| s.brain.iter().flat_map(|p| p.steps.iter()).all(|x| x.cost != Cost::Gold(0.0))), "the first plan knows what a respec costs");
    let Some(was) = stored_character() else {
        println!("FAIL drill: needs a synced character");
        return 1;
    };
    let level = store.read_with(cx, |s, _| s.analysis.as_ref().map_or(0.0, |a| a.level()));
    let own = store.read_with(cx, |s, _| s.analysis.as_ref().and_then(|a| a.you().details.items.get("Weapon 1").map(|i| i.raw.clone()))).unwrap_or_default();
    // the same character under another name or level
    let save = |name: &str, level: f64| {
        let mut v: serde_json::Value = serde_json::from_str(&was.json).unwrap_or_default();
        let ch = if v["character"].is_object() { &mut v["character"] } else { &mut v };
        ch["level"] = serde_json::json!(level as i64);
        ch["name"] = serde_json::json!(name);
        store_character(&crate::config::StoredCharacter { hash: format!("{name}{level}"), at: 0, name: name.into(), json: v.to_string(), ..Default::default() });
    };
    let event = |name: &str| Event::Character { changed: true, level: None, name: name.into() };

    // ── kills between two looks at the account ──
    let key = store.read_with(cx, |s, _| s.request().key());
    {
        let mut v: serde_json::Value = serde_json::from_str(&was.json).unwrap_or_default();
        let ch = if v["character"].is_object() { &mut v["character"] } else { &mut v };
        ch["experience"] = serde_json::json!(ch["experience"].as_f64().unwrap_or(0.0) + 5000.0);
        store_character(&crate::config::StoredCharacter { json: v.to_string(), ..was.clone() });
    }
    check(store.read_with(cx, |s, _| s.request().key()) == key, "more experience: still the same character, nothing to calculate");
    store_character(&was);

    // ── the character changes while its items are tried ──
    for (i, late) in [0u64, 60, 200].into_iter().enumerate() {
        store.update(cx, |s, cx| s.improve_worn(cx));
        wait(late, cx).await;
        store.update(cx, |s, cx| {
            s.st.act = if i % 2 == 0 { "2" } else { "4" }.into();
            s.analyze(cx);
        });
        let done = settle(store, 60, cx).await;
        check(done && store.read_with(cx, |s, _| s.brain.is_some() && fits(s) && s.improved().is_some() && s.tried_again() == 0), &format!("changed {late} ms into trying items: the new plan and the new items are there at once"));
    }

    // ── the overlay goes through the advice, and round again ──
    let many = store.read_with(cx, |s, _| s.brain.as_ref().map_or(0, |p| p.steps.iter().map(|x| &x.title).collect::<std::collections::HashSet<_>>().len()));
    let mut seen = vec![];
    for _ in 0..many {
        seen.extend(store.read_with(cx, |s, _| s.hud_title()));
        store.update(cx, |s, cx| s.next_advice(cx));
    }
    let kinds = seen.iter().collect::<std::collections::HashSet<_>>().len();
    check(many > 1 && kinds == many && store.read_with(cx, |s, _| s.hud_title()) == seen.first().cloned(), &format!("the overlay's next advice: {kinds} of {many}, then the first again"));

    // ── advice turned down, by hand and by the coach, and brought back ──
    let first = store.read_with(cx, |s, _| s.brain.as_ref().and_then(|p| p.steps.first().map(|x| (p.about(x), x.id.clone(), x.title.clone()))));
    if let Some((parts, id, title)) = first {
        let planned = |s: &Store| s.brain.iter().any(|p| p.steps.iter().any(|x| x.id == id && p.about(x) == parts));
        store.update(cx, |s, cx| s.turn_down(&parts, title.clone(), crate::brain::DeclineWhy::Later, cx));
        check(store.read_with(cx, |s, _| !planned(s) && s.replanning && s.brain_busy && s.toasts.iter().any(|t| t.undo.is_some())), "advice turned down: gone at once");
        let done = settle(store, 60, cx).await;
        check(done && store.read_with(cx, |s, _| !planned(s) && !s.replanning && fits(s) && s.declined().len() == 1), "advice turned down: the plan without it arrives");
        let undo = store.read_with(cx, |s, _| s.declined().first().map(|d| d.id.clone())).unwrap_or_default();
        store.update(cx, |s, cx| s.bring_back(&undo, cx));
        let done = settle(store, 60, cx).await;
        check(done && store.read_with(cx, |s, _| planned(s) && s.declined().is_empty() && s.toasts.iter().all(|t| t.undo.is_none())), "brought back: it's in the plan again");
        for (tool, input, there) in [("turn_down", serde_json::json!({ "step": title, "why": "never" }), false), ("bring_back", serde_json::json!({ "what": title }), true)] {
            let (svc, req) = store.read_with(cx, |s, _| (s.svc.clone(), s.request()));
            let said = super::store::bg(move || crate::coach::run_tool(&svc, &req, tool, &input)).recv_async().await.unwrap_or_default();
            wait(300, cx).await;
            let done = settle(store, 60, cx).await;
            check(done && !said.starts_with("Error") && store.read_with(cx, |s, _| planned(s) == there && s.declined().is_empty() == there), &format!("the coach's {tool}: {}", said.lines().next().unwrap_or("")));
        }
    }
    // ── the passives of the plan are taken: how did that turn out? ──
    let nodes = store.read_with(cx, |s, _| s.brain.iter().flat_map(|p| &p.asks).find(|x| x.id == "points").map(|x| x.add.clone())).unwrap_or_default();
    for (n, want) in [(nodes.len().saturating_sub(1), 1), (nodes.len(), 1)] {
        let mut v: serde_json::Value = serde_json::from_str(&was.json).unwrap_or_default();
        let ch = if v["character"].is_object() { &mut v["character"] } else { &mut v };
        if let Some(h) = ch["passives"]["hashes"].as_array_mut() {
            h.extend(nodes[..n].iter().map(|n| serde_json::json!(n)));
        }
        store_character(&crate::config::StoredCharacter { hash: format!("points{n}"), at: 0, name: was.name.clone(), json: v.to_string(), ..Default::default() });
        store.update(cx, |s, cx| s.on_event(event(&was.name), cx));
        let done = settle(store, 60, cx).await;
        let r = store.read_with(cx, |s, _| s.st.learn.get(s.track.as_deref()).map(|t| t.results.clone())).unwrap_or_default();
        check(done && r.len() == want && r[0].title.contains("point"), &format!("{n} of {} passives of the plan taken: {}", nodes.len(), r.first().map_or("", |o| o.text.as_str())));
    }
    store_character(&was);
    store.update(cx, |s, cx| s.on_event(event(&was.name), cx));
    let _ = settle(store, 60, cx).await;

    // ── a passive taken in the game, which the account doesn't show yet ──
    let links = crate::taken::Links::newest();
    let ids: Vec<String> = nodes.iter().filter_map(|n| links.as_ref()?.name(*n)).collect();
    if !ids.is_empty() && ids.len() == nodes.len() {
        let svc = store.read_with(cx, |s, _| s.svc.clone());
        let picked = svc.account.poe().character;
        svc.account.set_poe(serde_json::json!({ "character": was.name }));
        let left = store.read_with(cx, |s, _| s.request().key());
        // (this PC's own log may be about the same character, further on)
        let empty = || {
            let mut s = svc.log.status.lock().unwrap();
            s.passives.clear();
            s.levels.clear();
        };
        empty();
        for on in [true, false] {
            svc.log.status.lock().unwrap().passives.extend(ids.iter().map(|id| crate::taken::Logged { id: id.clone(), on }));
            let svc = svc.clone();
            let _ = super::store::bg(move || svc.count_log()).recv_async().await;
            wait(300, cx).await;
            let done = settle(store, 60, cx).await;
            let (has, same, fit) = store.read_with(cx, |s, _| {
                let has = |a: &crate::model::Analysis| nodes.iter().filter(|n| a.you().details.node_ids.contains(n)).count();
                (s.analysis.as_deref().map_or(0, has), s.request().key() == left, fits(s))
            });
            let what = format!("passives {} in the game's log count at once", if on { "taken" } else { "refunded" });
            check(done && fit && same != on && has == if on { nodes.len() } else { 0 }, &format!("{what} ({has} of {} there, plan in: {done}, for this character: {fit}, as before: {same})", nodes.len()));
        }
        empty();
        svc.account.set_poe(serde_json::json!({ "character": picked }));
    } else {
        check(false, "the passives of the plan by their names in the log");
    }

    // ── a level-up, and an item checked while the plan for it is being worked out ──
    let kept = own.lines().map(|l| if l.starts_with("Physical Damage:") { "Physical Damage: 300-500".to_string() } else { l.to_string() }).collect::<Vec<_>>().join("\n");
    let kept = regex::Regex::new(r"(?m)^(LevelReq:|Requires:? Level:?|Level:) *\d+").unwrap().replace(&kept, format!("$1 {}", level + 1.0).as_str()).to_string() + "\n100% increased Physical Damage\nAdds 50 to 90 Physical Damage\n";
    save(&was.name, level + 1.0);
    store.update(cx, |s, cx| {
        s.st.level = level;
        s.st.history.insert(0, crate::config::HistoryEntry { at: 0, name: "Kept".into(), rarity: "RARE".into(), slot: "Weapon 1".into(), verdict: "KEEP FOR LATER".into(), impact: String::new(), raw: kept.clone(), waits: false });
        // (this one waits for resistances: a level changes nothing about it)
        s.st.history.insert(0, crate::config::HistoryEntry { name: "Waits".into(), raw: kept.clone() + "+5 to maximum Life\n", waits: true, ..s.st.history[0].clone() });
        s.on_event(event(&was.name), cx);
    });
    while store.read_with(cx, |s, _| s.busy) {
        wait(50, cx).await;
    }
    wait(700, cx).await;
    store.update(cx, |s, cx| s.check_item(own.clone(), true, cx));
    let done = settle(store, 60, cx).await;
    check(done && store.read_with(cx, |s, _| fits(s) && s.analysis.as_ref().map_or(false, |a| a.level() == level + 1.0)), "level-up and item check while planning: the new plan arrives");
    check(store.read_with(cx, |s, _| s.bulk.iter().any(|b| b.source == "kept" && b.rows.len() == 1 && b.rows[0].raw == kept && b.rows[0].kind.map_or(false, |k| k.is_upgrade()))), "the level-up: an item kept for this level can be worn now, and one that waits for resistances isn't looked at");
    store.update(cx, |s, _| s.st.history.retain(|h| !h.waits));

    // ── the engine dies: before an item check, and in the middle of a plan ──
    let answer = |s: &Store| s.check.as_ref().map(|c| (c.compare.base.g("Life"), c.compare.base.g("CombinedDPS"), c.verdict.as_ref().map(|v| v.kind)));
    let before = store.read_with(cx, |s, _| answer(s));
    store.update(cx, |s, cx| {
        s.svc.pob.kill();
        s.check_item(own.clone(), true, cx);
    });
    let done = settle(store, 60, cx).await;
    let after = store.read_with(cx, |s, _| answer(s));
    check(done && before.is_some() && before == after, &format!("the engine died: an item check gives the same answer ({before:?}, {after:?})"));
    store.update(cx, |s, cx| {
        s.brain = None;
        s.think(cx);
    });
    wait(700, cx).await;
    store.update(cx, |s, _| s.svc.pob.kill());
    let done = settle(store, 60, cx).await;
    check(done && store.read_with(cx, |s, _| fits(s)), "the engine died in the middle of a plan: the plan still arrives");

    // ── getting ready for a boss, and going past it ──
    let boss = crate::boss::all().iter().find(|b| b.name.starts_with("Ketzuli")).expect("boss");
    store.update(cx, |s, cx| {
        s.st.act = "3".into();
        s.on_event(Event::AreaLevel(boss.level, boss.area_id.clone()), cx);
        s.svc.log.status.lock().unwrap().area_code = Some(boss.area_id.clone());
    });
    check(store.read_with(cx, |s, _| s.boss_shown() == Some(boss)), "in a boss's area: that boss is next");
    store.update(cx, |s, cx| s.aim_at_boss(Some(boss.key()), cx));
    let done = settle(store, 60, cx).await;
    check(done && store.read_with(cx, |s, _| fits(s) && s.brain.as_ref().and_then(|p| p.boss.clone()) == Some(boss.fight())), "the switch is on: the plan is for that boss");
    store.update(cx, |s, cx| s.on_event(Event::AreaLevel(33, "G3_1".into()), cx));
    check(store.read_with(cx, |s, _| s.boss_aim() == Some(boss)), "going back changes nothing");
    store.update(cx, |s, cx| {
        s.svc.log.status.lock().unwrap().area_code = Some("G3_14".into());
        s.on_event(Event::AreaLevel(43, "G3_14".into()), cx)
    });
    check(store.read_with(cx, |s, _| s.boss_aim().is_none() && s.boss_shown().map_or(false, |b| b.name.starts_with("Viper"))), "past the boss: the switch goes off");
    let done = settle(store, 60, cx).await;
    check(done && store.read_with(cx, |s, _| fits(s) && s.brain.as_ref().map_or(false, |p| p.boss.is_none())), "and the plan is the normal one again");

    // ── what counts: damage or staying alive ──
    use crate::combat::{play, tank_weight, Balance};
    // (each slot's best rare and what it's worth)
    let worth = |s: &Store| s.analysis.as_ref().and_then(|a| a.items.as_ref().map(|i| i.slots.values().map(|x| format!("{} {:.4}", x.slot, x.priority)).collect::<Vec<_>>().join(", ")));
    let even = store.read_with(cx, |s, _| worth(s));
    store.update(cx, |s, cx| s.set_balance(Balance::Safer, cx));
    let done = settle(store, 60, cx).await;
    let safer = store.read_with(cx, |s, _| worth(s));
    check(done && safer != even && tank_weight() == 1.2 && store.read_with(cx, |s, _| fits(s) && s.play() == play()), "staying alive counts more: everything is worked out again");
    // changed twice while it's being worked out
    store.update(cx, |s, cx| s.set_balance(Balance::Damage, cx));
    wait(900, cx).await;
    store.update(cx, |s, cx| s.set_balance(Balance::Safer, cx));
    wait(300, cx).await;
    store.update(cx, |s, cx| s.set_balance(Balance::Build, cx));
    let done = settle(store, 60, cx).await;
    let back = store.read_with(cx, |s, _| worth(s));
    check(done && back == even && store.read_with(cx, |s, _| fits(s) && s.play() == play()), "back and forth in the middle of it: the numbers are the first ones again");
    check(store.read_with(cx, |s, _| s.improved().map_or(false, |i| !i.items.is_empty())), "what to do to the items you wear is there, for the character as it is");

    // ── another character ──
    let other = "Someone else";
    // the first one is through with the campaign, and the trade site is still looking for it
    let before = store.read_with(cx, |s, _| s.request().owner());
    store.update(cx, |s, cx| {
        s.st.act = "endgame".into();
        s.st.campaign_done.insert("a3-silverfist".into());
        s.save(cx);
    });
    store.update(cx, |s, cx| {
        s.svc.account.set_poe(serde_json::json!({ "character": other }));
        s.st.use_account = true;
        s.analyze(cx);
        s.check_item(own.clone(), true, cx);
    });
    check(store.read_with(cx, |s, _| s.waiting() && s.analysis.is_none() && s.brain.is_none() && s.check.is_none()), "another character is picked: nothing of the first one stays");
    save(other, level - 5.0);
    let late = |s: &mut Store, owner: &(String, String), key: &str, cx: &mut Context<Store>| {
        s.got_shop(owner, key.into(), Ok(Default::default()), cx);
        s.got_uniques(owner, key.into(), Ok(vec![]), cx);
        s.got_offers(owner, "Weapon 1".into(), Ok(crate::shop::SlotFind { key: key.into(), ..Default::default() }), cx);
        s.got_offers(owner, "Belt".into(), Err("The trade site said no.".into()), cx);
    };
    store.update(cx, |s, cx| {
        s.on_event(event(other), cx);
        late(s, &before, "", cx);
    });
    check(store.read_with(cx, |s, _| s.shop.is_none() && s.uniques.is_none() && s.slot_finds.is_empty()), "what the trade site had for the first character isn't shown for the other one");
    let mut mixed = false;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(60) && store.read_with(cx, |s, _| s.busy || s.brain_busy) {
        mixed |= store.read_with(cx, |s, _| s.brain.is_some() && !fits(s));
        wait(50, cx).await;
    }
    check(store.read_with(cx, |s, _| s.declined().is_empty() && s.st.learn.get(s.track.as_deref()).map_or(false, |t| t.results.is_empty())), "the other character starts without results of the first one");
    check(!mixed && store.read_with(cx, |s, _| fits(s) && s.analysis.as_ref().map_or(false, |a| a.level() == level - 5.0)), "the other character gets its own plan");
    check(store.read_with(cx, |s, _| s.st.act == "3" && !s.st.campaign_done.contains("a3-silverfist") && s.boss_shown().is_some()), "the other character has its own act and its own next boss");
    store.update(cx, |s, cx| {
        let (owner, key) = (s.request().owner(), s.analysis.as_ref().and_then(|a| a.key.clone()).unwrap_or_default());
        late(s, &owner, &key, cx);
    });
    check(store.read_with(cx, |s, _| s.shop.is_some() && s.shop_is_current() && s.uniques_are_current() && matches!(s.found("Weapon 1"), Some(Ok(_))) && matches!(s.found("Belt"), Some(Err(_)))), "its own trade results do show");
    store.update(cx, |s, _| s.slot_finds.values_mut().flatten().for_each(|f| f.key = "before".into()));
    check(store.read_with(cx, |s, _| s.found("Weapon 1").is_none()), "and not any more once its gear has changed");
    store.update(cx, |s, cx| {
        s.svc.account.set_poe(serde_json::json!({ "character": was.name }));
        s.follow_act();
        let back = s.st.act == "endgame" && s.st.campaign_done.contains("a3-silverfist") && s.st.acts.get(other).map_or(false, |r| r.act == "3");
        check(back, "back to the first one: its act comes back");
        // the other one is played in the game while the app shows this one
        s.st.act = "2".into();
        let plays = |s: &mut Store, who: &str, cx: &mut Context<Store>| {
            s.svc.log.status.lock().unwrap().character = Some(who.into());
            s.on_event(crate::service::Event::AreaLevel(47, "G4_1".into()), cx);
        };
        plays(s, other, cx);
        let theirs = s.st.act == "2" && s.st.acts.get(other).map_or(false, |r| r.act == "4");
        plays(s, "A friend", cx);
        check(theirs && s.st.act == "4", "an act another of your characters reaches is that one's, and a friend who levels up changes nothing");
        s.svc.log.status.lock().unwrap().character = None;
        s.svc.account.set_poe(serde_json::json!({ "character": other }));
        s.follow_act();
        cx.notify();
    });
    store.update(cx, |s, cx| s.set_plan_text(if s.st.plan_text.is_empty() { was.json.clone() } else { String::new() }, String::new(), cx));
    check(store.read_with(cx, |s, _| s.brain.is_none()), "another target build: the old plan goes away");
    let _ = settle(store, 60, cx).await;

    // ── nobody set up yet, several items pasted ──
    store.update(cx, |s, cx| {
        stage(s, "new", cx);
        s.check_many(vec![own.clone(), own.clone()], "pasted".into(), cx);
    });
    check(store.read_with(cx, |s, _| s.check_failed.is_some()), "several items without a character: the page says what's missing");

    store.update(cx, |s, _| s.svc.account.set_poe(serde_json::json!({ "character": null })));
    store_character(&was);
    fails
}

pub fn start(store: Entity<Store>, cx: &mut App) {
    let dir = std::path::PathBuf::from(arg("--shots").unwrap_or_else(|| "shots".into()));
    let _ = std::fs::create_dir_all(&dir);
    let tabs: Vec<String> = arg("--tabs").unwrap_or_else(|| "home,item,journey,coach,gear,skills,tree,combat,stats,setup,hud,verdict".into()).split(',').map(String::from).collect();
    let dim = arg("--size").unwrap_or_else(|| "1320x880".into());
    let (dim_w, h) = dim.split_once('x').and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?))).unwrap_or((1320., 880.));
    let scrolls: Vec<i32> = arg("--scroll").unwrap_or_else(|| "0".into()).split(',').filter_map(|x| x.parse().ok()).collect();
    let wait = arg("--wait").and_then(|x| x.parse().ok()).unwrap_or(40u64);
    cx.spawn(async move |cx| {
        let s2 = store.clone();
        let main = match cx.update(|cx| gpui_kit::open_window(hidden(dim_w, h), cx, move |window, cx| cx.new(|cx| {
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
        // wait for the analysis and the plan
        let t0 = Instant::now();
        if std::env::args().any(|a| a == "--overlay-check") {
            settle(&store, wait, cx).await;
            let fails = overlay::size_check(&store, cx).await;
            println!("{}", if fails == 0 { "OVERLAY OK" } else { "OVERLAY FAILED" });
            store.update(cx, |s, _| s.svc.pob.kill());
            std::process::exit(fails);
        }
        // answers the browser extension for a while, like the app does
        if let Some(secs) = arg("--trade-page").and_then(|n| n.parse().ok()) {
            settle(&store, wait, cx).await;
            let on = store.read_with(cx, |s, _| s.svc.page.start(&s.svc));
            println!("TRADE PAGE {on:?}");
            cx.background_executor().timer(Duration::from_secs(secs)).await;
            store.update(cx, |s, _| s.svc.pob.kill());
            std::process::exit(0);
        }
        if std::env::args().any(|a| a == "--idle") {
            settle(&store, wait, cx).await;
            let h = main.0.update(cx, |_, w, _| overlay::handle(w)).unwrap_or(0);
            overlay::cost_check(&store, h, cx).await;
            store.update(cx, |s, _| s.svc.pob.kill());
            std::process::exit(0);
        }
        if std::env::args().any(|a| a == "--drill") {
            let fails = drill(&store, cx).await;
            println!("{} in {:.0} s", if fails == 0 { "DRILL OK" } else { "DRILL FAILED" }, t0.elapsed().as_secs_f64());
            store.update(cx, |s, _| s.svc.pob.kill());
            std::process::exit(fails);
        }
        if std::env::args().any(|a| a == "--drill-maps") {
            let fails = super::shots_maps::drill(&store, cx).await;
            println!("{} in {:.0} s", if fails == 0 { "DRILL OK" } else { "DRILL FAILED" }, t0.elapsed().as_secs_f64());
            store.update(cx, |s, _| s.svc.pob.kill());
            std::process::exit(fails);
        }
        settle(&store, wait, cx).await;
        println!("fonts: {} / {}", super::display_font(), super::text_font());
        println!("ready after {} ms", t0.elapsed().as_millis());
        store.update(cx, |s, cx| {
            let raw = arg("--item").and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_else(|| if arg("--item").is_some() { String::new() } else { s.st.candidate.clone() });
            if !raw.is_empty() && s.analysis.is_some() {
                s.check_item(raw, true, cx);
            }
            s.load_tree(cx);
        });
        cx.background_executor().timer(Duration::from_millis(2500)).await;
        store.update(cx, |s, cx| {
            stage(s, &arg("--state").unwrap_or_default(), cx);
            if arg("--state").as_deref() == Some("full") {
                s.toast("Copied. Paste it in the game's chat.", crate::assess::Tone::Green, cx);
            }
        });
        if arg("--state").as_deref() == Some("many") {
            while store.read_with(cx, |s, _| s.bulk_busy) {
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        }
        let mut clicks: Vec<Point<Pixels>> = arg("--click").unwrap_or_default().split('/').filter_map(|p| p.split_once(',').and_then(|(x, y)| Some(point(px(x.parse().ok()?), px(y.parse().ok()?))))).collect();
        for t in &tabs {
            if t == "hud" || t == "verdict" {
                // the item card goes away by itself; take its picture as if the item was just copied
                store.update(cx, |s, _| {
                    if let Some(ch) = s.check.as_mut() {
                        ch.at = Instant::now();
                    }
                    if let Some(w) = s.way.as_mut() {
                        w.1 = Instant::now();
                    }
                });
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
                snap(main.0, (dim_w, h), dir.join("click-before.png"), cx).await;
                let _ = main.0.update(cx, |_, w, cx| {
                    let m = Modifiers::default();
                    w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: None, modifiers: m }), cx);
                    w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: p, modifiers: m, click_count: 1, first_mouse: false }), cx);
                    w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: p, modifiers: m, click_count: 1 }), cx);
                });
            }
            if let Some(n) = arg("--time").and_then(|n| n.parse::<u32>().ok()).filter(|n| *n > 0) {
                let _ = main.0.update(cx, |_, w, _| w.resize(size(px(dim_w), px(h))));
                cx.background_executor().timer(Duration::from_millis(150)).await;
                for moving in [false, true].into_iter().take(if t == "tree" { 2 } else { 1 }) {
                    let mut ms: Vec<f64> = vec![];
                    for _ in 0..n {
                        if moving {
                            main.1.update(cx, |v, cx| v.tree_view.update(cx, |t, _| t.nudge()));
                        }
                        let _ = main.0.update(cx, |_, w, cx| {
                            w.refresh();
                            let t = Instant::now();
                            w.draw(cx).clear(cx);
                            ms.push(t.elapsed().as_secs_f64() * 1000.0);
                        });
                    }
                    ms.sort_by(|a, b| a.total_cmp(b));
                    println!("{t}{}: {:.2} ms a frame in the middle, {:.2} at worst", if moving { ", moving" } else { "" }, ms[ms.len() / 2], ms[ms.len() - 1]);
                }
            }
            for y in &scrolls {
                SCROLL.store(*y, std::sync::atomic::Ordering::Relaxed);
                let name = if *y == 0 { format!("{t}.png") } else { format!("{t}-{y}.png") };
                snap(main.0, (dim_w, h), dir.join(name), cx).await;
            }
            SCROLL.store(0, std::sync::atomic::Ordering::Relaxed);
        }
        store.update(cx, |s, _| s.svc.pob.kill());
        std::process::exit(0);
    })
    .detach();
}
