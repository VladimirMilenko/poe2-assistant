// PoE2 Assistant — native app (Rust + GPUI).
//  • Path of Building (PoE2)'s calculation engine in a child process (exact DPS / EHP / resistances / attributes)
//  • Assistant: plan vs. your character, slot values, divergence, new-drop impact, combat understanding
//  • PoE account sync (PoB's OAuth flow), game log watcher, clipboard watcher, optional Claude coaching
//  • Main window + in-game overlay
#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]

mod account;
mod army;
mod ai;
mod assess;
mod art;
mod assistant;
mod boss;
mod buildfile;
mod buildsites;
mod clientlog;
mod coach;
mod combat;
mod config;
mod craft;
mod craftplan;
mod decline;
mod filter;
mod fits;
mod improve;
mod journey;
mod lean;
mod like;
mod learn;
mod logfile;
mod trade;
mod tradepage;
mod travel;
mod update;
mod brain;
mod engine;
mod golden;
mod extras;
mod flask;
mod shop;
mod waystone;
mod uniqueloss;
mod selfupdate;
mod winsys;
mod maps;
mod mapwords;
mod model;
mod paths;
mod prices;
mod sale;
mod road;
mod pob;
mod service;
mod taken;
mod ui;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--pob-host") {
        pob::host_main();
    }
    logfile::init();
    if args.iter().any(|a| a == "--install") {
        // what the packaged app does on first start, headless
        let t = std::time::Instant::now();
        match update::install(&|| {}) {
            Ok(()) => {
                println!("installed in {:.0}s, PoB ready: {}", t.elapsed().as_secs_f32(), paths::pob_installed());
                if !args.iter().any(|a| a == "--selftest") {
                    std::process::exit(0);
                }
            }
            Err(e) => {
                println!("install failed: {e:#}");
                std::process::exit(1);
            }
        }
    }
    if args.iter().any(|a| a == "--self-update") {
        // headless: check the configured update source, apply if newer (the helper restarts the app)
        match selfupdate::check() {
            Ok(Some(r)) => {
                println!("update {} → {}", selfupdate::VERSION, r.version);
                match selfupdate::apply(&r) {
                    Ok(()) => println!("applying after exit"),
                    Err(e) => {
                        println!("apply failed: {e:#}");
                        std::process::exit(1);
                    }
                }
            }
            Ok(None) => println!("up to date ({})", selfupdate::VERSION),
            Err(e) => {
                println!("check failed: {e:#}");
                std::process::exit(1);
            }
        }
        std::process::exit(0);
    }
    if args.iter().any(|a| a == "--replay") {
        std::process::exit(golden::replay());
    }
    if args.iter().any(|a| a == "--selftest") {
        std::process::exit(selftest::run());
    }
    ui::run();
}

/// Headless check of the whole pipeline: `poe2-helper --selftest [plan-file] [character-file]`.
mod selftest {
    use crate::assess::{build_advice, drop_verdict, impact_text};
    use crate::assistant::Request;
    use crate::service::Services;

    pub fn run() -> i32 {
        let args: Vec<String> = std::env::args().skip_while(|a| a != "--selftest").skip(1).filter(|a| !a.starts_with("--")).collect();
        let root = crate::paths::root().to_path_buf();
        let fx = root.join("test").join("fixtures");
        let plan = args.first().map(std::path::PathBuf::from).unwrap_or(fx.join("target.build"));
        let chr = args.get(1).map(std::path::PathBuf::from).unwrap_or(fx.join("user-build.txt"));
        let t0 = std::time::Instant::now();
        let s = Services::new();
        if !s.load_game_data(false) {
            println!("game data: exporting from PoB…");
            if !s.load_game_data(true) {
                println!("FAIL: no game data");
                return 1;
            }
        }
        println!("game data ok ({} ms)", t0.elapsed().as_millis());
        let act = std::env::var("POE2_ACT").unwrap_or_else(|_| "3".into());
        let req = Request {
            plan: std::fs::read_to_string(&plan).unwrap_or_default(),
            character: std::fs::read_to_string(&chr).unwrap_or_default().trim().to_string(),
            level: 32.0,
            // POE2_ACT=endgame: in maps
            act: act.clone(),
            combat: crate::assistant::CombatReq { mode: "clear".into(), overrides: Default::default() },
            // --account: the character last synced from the PoE account (state dir), instead of a file
            character_json: std::env::args().any(|x| x == "--account").then(crate::config::stored_character).flatten().map(|c| c.json),
            // POE2_BOSS=Ketzuli: get ready for that fight (two bosses are in the campaign and in maps: the act says which)
            boss: std::env::var("POE2_BOSS").ok().and_then(|n| {
                let named = || crate::boss::all().iter().filter(|b| b.name.contains(&n));
                named().find(|b| (b.act >= 7) == (act == "endgame")).or(named().next()).map(|b| b.fight())
            }),
            // POE2_MAPS=74: for maps of that level. POE2_MAPS_CHOICE=damage: more damage first, instead of resistances
            maps: (act == "endgame").then(|| crate::maps::Maps::new(std::env::var("POE2_MAPS").ok().and_then(|l| l.parse().ok()).unwrap_or(69), (std::env::var("POE2_MAPS_CHOICE").as_deref() == Ok("damage")).then_some(crate::maps::Choice::Damage))),
            ..Default::default()
        };
        let a = match s.assistant.analyze(&req) {
            Ok(a) => a,
            Err(e) => {
                println!("FAIL analyze: {e:#}");
                return 1;
            }
        };
        if let Ok(f) = std::env::var("POE2_DUMP") {
            // the whole analysis as JSON, to compare two versions of the engine layer
            let _ = std::fs::write(f, serde_json::to_string_pretty(&*a).unwrap_or_default());
        }
        let you = a.you();
        println!("analysis ok ({} ms): {} level {} — DPS {:.0}, life {:.0}", t0.elapsed().as_millis(), you.state.who(), you.state.level, crate::combat::dps_of(&you.state.stats), you.state.stats.g("Life"));
        let mut early = 0; // failures before the feature checks below
        if std::env::args().any(|x| x == "--again") {
            // the same character under other circumstances, then the first request again: how fast, and is anything left over?
            let with = |act: &str, mode: &str| Request { act: act.into(), combat: crate::assistant::CombatReq { mode: mode.into(), overrides: Default::default() }, ..req.clone() };
            for (what, r) in [("boss", with("3", "boss")), ("act 5", with("5", "clear")), ("first", req.clone()), ("boss again", with("3", "boss")), ("first again", req.clone())] {
                let t = std::time::Instant::now();
                let b = s.assistant.analyze(&r);
                let same = b.as_ref().ok().map(|b| {
                    let j = |a: &crate::model::Analysis| { let mut v = serde_json::to_value(a).unwrap_or_default(); v["at"] = 0.into(); v };
                    j(b) == j(&a)
                });
                early += usize::from(what.starts_with("first") && same != Some(true));
                println!("re-analysis, {what}: {} ms{}", t.elapsed().as_millis(), if !what.starts_with("first") { "" } else if same == Some(true) { ", same as before" } else { ", FAIL: differs" });
            }
        }
        println!("campaign rewards seen on the character: {:?}", crate::journey::inferred(&a));
        if let Some(p) = &a.plan {
            println!("plan: {} ({} nodes)", p.name, p.details.node_ids.len());
            println!("balance: {:?} from the build, tankiness counts {}. {}", crate::lean::weight(&p.details), crate::combat::tank_weight(), crate::lean::says(Some(&a)));
            // (what it wears itself has to fit)
            let fit = |i: &std::collections::BTreeMap<String, crate::model::DetailItem>| i.iter().map(|(slot, x)| format!("{slot} {:?}", s.assistant.fits(&a, &x.raw, slot))).collect::<Vec<_>>().join(", ");
            println!("fits the final build, its own: {}", fit(&p.details.items));
            let league = league(&req);
            for (what, ssf, market) in [("trade", false, crate::craftplan::Market { budget: 10.0, prices: league.and_then(|l| crate::prices::known(&l)) }), ("alone", true, crate::craftplan::Market { budget: 10.0, prices: None })] {
                let t = std::time::Instant::now();
                match crate::improve::all(&s.assistant, &req, ssf, &market) {
                    Ok(i) => {
                        println!("improve, {what}: {} tried in {} ms, together {} for {:?}; nothing {:?}, locked {:?}", i.tried, t.elapsed().as_millis(), crate::assess::summary(&i.gain), i.cost, i.nothing, i.locked);
                        for b in &i.items {
                            println!("improve  {} {}: {} for {:?}", b.slot, b.name, crate::assess::summary(&b.gain), b.cost.words());
                            let line = |k: &str, w: &crate::brain::Way| println!("improve    {k} {} | {} | {:?} {:?} {:?} | {}", w.title, w.gain.as_ref().map(crate::assess::summary).unwrap_or_default(), w.chance, w.price, w.takes, w.how.join(" "));
                            b.plan.sure.iter().for_each(|w| line("sure", w));
                            b.plan.luck.iter().for_each(|w| line("luck", w));
                            b.plan.dear.iter().for_each(|w| line("dear", w));
                        }
                    }
                    Err(e) => println!("improve, {what}: FAIL {e:#}"),
                }
            }
            // offers with something in their sockets already
            use serde_json::json;
            let offer = |runes: &[&str], says: &[&str]| {
                let it = json!({ "frameType": 2, "name": "Made Up", "typeLine": "Alloy Crossbow", "baseType": "Alloy Crossbow", "ilvl": 40, "sockets": [{ "group": 0, "type": "rune" }, { "group": 1, "type": "rune" }],
                    "socketedItems": runes.iter().enumerate().map(|(i, r)| json!({ "baseType": r, "socket": i })).collect::<Vec<_>>(), "runeMods": says, "explicitMods": ["Adds 11 to 22 Fire Damage"] });
                let raw = crate::extras::api_item_text(&it).unwrap_or_default();
                let named = s.assistant.finish_new(&a, &raw, "Weapon 1");
                match named { Ok(f) => f.map_or("nothing to do".into(), |f| format!("{:?} {}", f.takes, crate::craftplan::replaces(&f.lost).unwrap_or_default())), Err(e) => format!("FAIL {e:#}") }
            };
            let odd = "Adds 5 to 7 of something nobody has heard of";
            for (what, runes, says) in [
                ("empty", &[][..], &[][..]),
                ("one Greater Storm Rune", &["Greater Storm Rune"], &["Adds 1 to 30 Lightning Damage"]),
                ("the best already", &["Greater Storm Rune", "Greater Storm Rune"], &["Adds 2 to 60 Lightning Damage"]),
                ("weak ones", &["Lesser Iron Rune", "Lesser Iron Rune"], &["30% increased Physical Damage"]),
                ("one nobody knows", &["Rune of Tomorrow", "Rune of Tomorrow"], &[odd]),
                ("nameless, unknown", &[], &[odd]),
            ] {
                println!("sockets, {what}: {}", offer(runes, says));
            }
            println!("fits the final build, yours: {}", a.you.as_ref().map(|y| fit(&y.details.items)).unwrap_or_default());
        }
        if let Some(i) = &a.items {
            println!("item layer: {} slots, archetype {}, elements {:?}", i.slots.len(), i.archetype, i.elements);
            for (slot, e) in &i.slots {
                if let Some(id) = &e.ideal {
                    println!("  {slot}: {} — {} | {}", id.base.n, id.affixes.iter().map(|x| x.text.clone()).collect::<Vec<_>>().join("; "), e.regex);
                }
            }
        }
        if let Some(d) = &a.divergence {
            println!("divergence: shared {} missing {} refunds {}", d.shared_nodes, d.missing_nodes.len(), d.refunds.as_ref().map_or(0, |r| r.nodes.len()));
        }
        for ad in build_advice(&a).iter().take(10) {
            println!("  - {} {}", ad.title, ad.impact.as_ref().map(|d| format!("({})", impact_text(d))).unwrap_or_default());
        }
        match s.assistant.pob.call_value("selfCheck", serde_json::json!({})) {
            Ok(c) if c["differ"].as_array().map_or(true, |d| d.is_empty()) => println!("engine self-check: {} stats equal PoB's own full calculation", c["stats"]),
            Ok(c) => {
                println!("FAIL engine self-check: {}", c["differ"]);
                early += 1;
            }
            Err(e) => {
                println!("FAIL engine self-check: {e:#}");
                early += 1;
            }
        }
        // item check with one of the plan's items
        if let Some((slot, it)) = a.plan.as_ref().and_then(|p| p.details.items.iter().next()) {
            match s.assistant.compare(a.key.as_deref().unwrap_or(""), &it.raw) {
                Ok(c) => {
                    let v = drop_verdict(&c, &a);
                    println!("compare {slot}: {:?}", v.map(|v| (v.kind.code(), v.slot, v.impact)));
                }
                Err(e) => println!("FAIL compare: {e:#}"),
            }
        }
        match s.assistant.tree_layout() {
            Ok(t) => println!("tree: {} nodes, {} edges", t.nodes.len(), t.edges.len()),
            Err(e) => println!("FAIL tree: {e:#}"),
        }
        let mut fails = early;
        // new features on the real character
        let sv = crate::assess::stat_values(&a);
        println!("stat values: {}", sv.iter().take(5).map(|(v, d)| format!("{} → {}", v.roll_text, impact_text(d))).collect::<Vec<_>>().join(" | "));
        if sv.is_empty() {
            println!("FAIL stat values empty");
            fails += 1;
        }
        if let Some(i) = &a.items {
            for (slot, e) in &i.slots {
                if !e.craft.is_empty() {
                    println!("  craft {slot}: {}", e.craft.join(" / "));
                }
            }
        }
        let ups = crate::journey::upcoming(&a);
        println!("upcoming: {}", ups.iter().filter(|u| u.kind != "support").take(8).map(|u| format!("lv{} {}", u.level, u.text)).collect::<Vec<_>>().join(" | "));
        println!("points: {:?}", crate::journey::points_check(&a, &act, &Default::default()).map(|p| (p.allocated, p.from_level, p.unspent, p.maybe_missed.len())));
        println!("max hits: {:?}", ["Physical", "Fire", "Cold", "Lightning", "Chaos"].map(|k| a.you().state.stats.get(&format!("{k}MaximumHitTaken"))));
        println!("post-mortem: {:?}", crate::journey::post_mortem(&a, Some(36)));
        let gd = s.assistant.gd.read().unwrap().clone();
        if let Some(gd) = gd {
            let f = crate::filter::blocks(&a, &gd, true);
            println!("filter: {} blocks, {} bytes", f.matches("\nShow").count() + f.matches("\nHide").count() + usize::from(f.starts_with("Show")), f.len());
            if f.is_empty() {
                println!("FAIL filter empty");
                fails += 1;
            }
        }
        // coach tools (no API key needed: they only run PoB)
        let req2 = req.clone();
        let main_sup = a.you().details.groups.iter().find(|g| g.main).and_then(|g| g.gems.iter().find(|x| x.support).map(|x| x.name.clone()));
        let t = crate::coach::run_tool(&s, &req2, "try_supports", &serde_json::json!({ "supports": main_sup.into_iter().collect::<Vec<_>>() }));
        println!("tool try_supports: {t}");
        let notable = a.divergence.as_ref().and_then(|d| d.missing_nodes.iter().find(|n| n.node.ty == "Notable").map(|n| n.node.name.clone()));
        if let Some(n) = notable {
            let t = crate::coach::run_tool(&s, &req2, "try_passive", &serde_json::json!({ "notable": n }));
            println!("tool try_passive: {t}");
            if t.starts_with("Error") {
                fails += 1;
            }
        }
        if let Some((_, it)) = a.plan.as_ref().and_then(|p| p.details.items.iter().next()) {
            let t = crate::coach::run_tool(&s, &req2, "try_item", &serde_json::json!({ "item_text": it.raw }));
            println!("tool try_item: {}", t.lines().take(2).collect::<Vec<_>>().join(" / "));
            if t.starts_with("Error") {
                fails += 1;
            }
        }
        // respec prices / charm & flask data from PoB, respec plan, batch parsing
        match s.assistant.misc() {
            Ok(m) => {
                let charms = m.utility.iter().filter(|u| u.ty == "Charm").count();
                println!("misc: {} respec prices (level {} → {} gold/point), {} charms, {} flasks", m.respec.len(), a.level(), m.gold_per_point(a.level()), charms, m.utility.len() - charms);
                if m.respec.len() < 90 || charms < 10 {
                    println!("FAIL misc data incomplete");
                    fails += 1;
                }
                match crate::extras::respec_plan(&a, &m) {
                    Some(p) => println!("respec: {} steps, {} points, {} gold; spend on {}", p.steps.len(), p.points, p.gold, p.spend.iter().map(|w| format!("{} ({} pts, {})", w.name, w.points, impact_text(&w.gain))).collect::<Vec<_>>().join(", ")),
                    None => println!("respec: nothing cheap to refund"),
                }
                if let Some(u) = crate::extras::utility_advice(&a, &m, 0) {
                    println!("utility: {} flasks, {} charms, slots {:?}; suggest {:?}; flask upgrades {:?}", u.flasks.len(), u.charms.len(), u.charm_slots, u.suggest.iter().map(|x| &x.0).collect::<Vec<_>>(), u.flask_upgrades);
                    // read as the game and Path of Building do?
                    for t in ["Colossal Life Flask\n--------\nItem Level: 80\n--------\n60% increased Amount Recovered\n30% reduced Charges per use", "Ultimate Life Flask\n--------\nItem Level: 80\n--------\n98% increased Life Recovered\nRemoves 15% of Life Recovered from Mana when used\n65% increased maximum Charges", "Gargantuan Mana Flask\n--------\nQuality: +20%\n--------\nItem Level: 80\n--------\n66% increased Recovery rate\n28% increased Charges gained", "Ultimate Mana Flask\n--------\nItem Level: 80\n--------\n50% reduced Amount Recovered\nInstant Recovery", "Stone Charm\n--------\nItem Level: 80\n--------\n38% increased Duration\n16% reduced Charges per use"] {
                        let raw = format!("Rarity: Magic\n{t}");
                        let pob = s.assistant.pob.call_value("parseItem", serde_json::json!({ "raw": raw })).map(|v| v["flask"].clone()).unwrap_or_default();
                        let g = |k: &str| pob[k].as_f64().unwrap_or(0.0);
                        let same = crate::flask::Flask::read(&raw, &m).map_or(false, |f| (f.amount - g("amount")).abs() < 1.0 && (f.secs - g("secs")).abs() < 0.11 && (f.instant * 100.0 - g("instant")).abs() < 0.1 && (f.charges - g("charges")).abs() < 1.0 && f.per_use == g("perUse"));
                        println!("{} flask as in Path of Building: {} {pob}", if same { "OK  " } else { "FAIL" }, t.lines().next().unwrap_or_default());
                        fails += !same as usize;
                    }
                    for c in crate::extras::boss_prep(&a, Some(&u), req.boss.as_ref().and_then(|f| crate::boss::all().iter().find(|b| b.fight() == *f))) {
                        println!("  prep {} {}: {}", if c.ok { "ok " } else { "!! " }, c.label, c.text);
                    }
                }
            }
            Err(e) => {
                println!("FAIL misc: {e:#}");
                fails += 1;
            }
        }
        fails += plan_check(&s, &req, &a);
        if std::env::args().any(|x| x == "--cover") {
            fails += crate::brain::check_engine(&s).unwrap_or_else(|e| {
                println!("FAIL cover: {e:#}");
                1
            });
        }
        if std::env::args().any(|x| x == "--sweep") {
            fails += points_sweep(&s, &a);
        }
        if let Some(p) = &a.plan {
            let pasted: String = p.details.items.values().take(3).map(|i| i.raw.clone()).collect::<Vec<_>>().join("\n\n");
            let n = crate::extras::split_items(&pasted).len();
            println!("batch split: {n} items from 3 pasted");
        }
        if std::env::args().any(|x| x == "--net") {
            // (one slot only: nothing else is asked, the site's limits are the player's too)
            let one = std::env::var("POE2_NET_ONLY").map_or(false, |x| x.starts_with("slot:"));
            if !one && std::env::var("POE2_SHOP_ONLY").is_err() {
                fails += net_checks(&a);
            }
            let gd = s.assistant.gd.read().unwrap().clone(); // (no lock held below: the analysis may need to write it)
            if let (Some(gd), Some((_, it))) = (gd, a.you().details.items.iter().find(|(_, i)| i.summary.rarity == "RARE")) {
                let league = std::env::var("POE2_LEAGUE").unwrap_or_else(|_| crate::trade::current_league());
                match if one { Ok(Default::default()) } else { crate::trade::price_check(&it.raw, &gd, &league) } {
                    _ if one => {}
                    Ok(p) => println!("price check ({league}): {} listed ({}), cheapest {:?}", p.total, p.basis, p.prices.iter().take(5).collect::<Vec<_>>()),
                    Err(e) => {
                        println!("FAIL price check: {e:#}");
                        fails += 1;
                    }
                }
                let only = std::env::var("POE2_NET_ONLY").unwrap_or_default();
                if let Some(slot) = only.strip_prefix("slot:") {
                    // one ranked search for a slot, then the same again (served from the cache)
                    for round in 0..2 {
                        let t = std::time::Instant::now();
                        let guide = slot.strip_prefix("guide ");
                        let find = guide.map_or_else(|| crate::shop::slot_upgrades(&s.assistant, &req, slot, 10.0, &league), |g| crate::shop::like_guide(&s.assistant, &req, g, 10.0, &league));
                        match find {
                            Ok(f) => {
                                println!("slot {slot} round {round} ({} ms): {} listed, {} tried, {} upgrades", t.elapsed().as_millis(), f.total, f.tried, f.buys.len());
                                println!("  {:?}", f.guide);
                                for b in f.buys.iter().take(6) {
                                    println!("  like {:?} {:?}", b.exact.like, b.kind);
                                    println!("  {:>5} ex  {} — {}  {} fits {:?} tipped {}", b.price, b.name, b.impact, b.exact.done.as_deref().unwrap_or(""), b.exact.fits, b.exact.tipped);
                                    println!("           takes {:?}, picture {:?}", b.exact.takes, b.exact.icon.as_deref().map(|u| u.len()));
                                    println!("        {} [{}]", b.exact.place.as_deref().unwrap_or("no place"), b.exact.stats.join(", "));
                                }
                                // its link has to show that one item and nothing else
                                if let Some(b) = f.buys.first().filter(|_| round == 0) {
                                    let q = b.seller_url.split("?q=").nth(1).and_then(|q| serde_json::from_str(&urlencoding::decode(q).ok()?).ok()).unwrap_or_default();
                                    match crate::trade::search(&league, &q) {
                                        Ok((_, n, ids)) => println!("{} its own link shows {n}, itself among them: {}", if n == 1 { "OK  " } else { "NOTE" }, ids.contains(&b.listing)),
                                        Err(e) => println!("FAIL its own link: {e:#}"),
                                    }
                                }
                            }
                            Err(e) => {
                                println!("FAIL slot: {e:#}");
                                fails += 1;
                            }
                        }
                    }
                    let t = std::time::Instant::now();
                    let n = crate::trade::ninja_unique_prices(&league);
                    println!("poe.ninja ({} ms): {} uniques priced; Gloomform {:?}, Blackbraid {:?}", t.elapsed().as_millis(), n.len(), n.get("Gloomform"), n.get("Blackbraid"));
                    return fails as i32;
                }
                let t = std::time::Instant::now();
                match if only == "shop" { Ok(vec![]) } else { crate::shop::uniques(&s.assistant, &req, &league, true) } {
                    Ok(u) => {
                        println!("uniques ({} ms): {}", t.elapsed().as_millis(), u.len());
                        for p in &u {
                            println!("  u {:<28} {:<10} lvl {:>2}  {}  {:?} ({} listed)", p.name, p.slot, p.req, p.impact, p.price, p.listed);
                        }
                    }
                    Err(e) => {
                        println!("FAIL uniques: {e:#}");
                        fails += 1;
                    }
                }
                let t = std::time::Instant::now();
                match if only == "uniques" { Ok(Default::default()) } else { crate::shop::build(&s.assistant, &req, 10.0, &league) } {
                    Ok(p) => {
                        println!("shop (10 ex, {} ms): searched {:?}, nothing in {:?}, stopped {:?}", t.elapsed().as_millis(), p.searched, p.nothing, p.stopped);
                        for b in &p.best {
                            println!("  {} {:<10} {:>5} ex  {:.3}/ex  {} — {}{}", if p.pick.iter().any(|x| x.slot == b.slot) { "✓" } else { " " }, b.slot, b.price, b.per_ex(), b.name, b.impact, if b.whisper.is_empty() { " (no whisper)" } else { "" });
                        }
                    }
                    Err(e) => {
                        println!("FAIL shop: {e:#}");
                        fails += 1;
                    }
                }
            }
        }
        if std::env::args().any(|x| x == "--regress") {
            fails += regress(&s, &a, std::env::args().any(|x| x == "--update"));
            fails += crate::army::regress(&s, std::env::args().any(|x| x == "--update"));
        }
        if std::env::args().any(|x| x == "--maps") {
            fails += crate::maps::over_fixtures(&s, &req.plan);
        }
        if fails > 0 {
            println!("SELFTEST FAILED ({fails}) in {} ms", t0.elapsed().as_millis());
            return 1;
        }
        println!("SELFTEST OK in {} ms", t0.elapsed().as_millis());
        0
    }

    /// Every number of points to spend: one more point never makes the advice worse, and it never stops short of a passive
    /// that fits.
    fn points_sweep(s: &Services, a: &crate::model::Analysis) -> usize {
        let (mut fails, mut before) = (0, 0.0);
        let mut named: std::collections::BTreeMap<String, usize> = Default::default();
        for n in 1..=16 {
            let t = std::time::Instant::now();
            match crate::brain::points_step(s, a, n) {
                Ok(Some((title, v))) => {
                    println!("  {n:>2} points: worth {v:.3}, {title} ({} ms)", t.elapsed().as_millis());
                    if v < before - 0.005 {
                        println!("FAIL points: {n} points are worth less than {}", n - 1);
                        fails += 1;
                    }
                    before = v;
                    match title.split_once(" toward ") {
                        Some((_, goal)) if named.contains_key(goal) => {
                            println!("FAIL points: {n} points only go toward {goal}, which {} can buy", named[goal]);
                            fails += 1;
                        }
                        None => {
                            for g in title.split(" on ").nth(1).unwrap_or("").split(" and ") {
                                named.entry(g.to_string()).or_insert(n);
                            }
                        }
                        _ => {}
                    }
                }
                Ok(None) => println!("  {n:>2} points: nothing useful"),
                Err(e) => {
                    println!("FAIL points: {e:#}");
                    fails += 1;
                }
            }
        }
        fails
    }

    /// The synced character's league: its prices count if they were looked up before (nothing is asked here).
    fn league(req: &Request) -> Option<String> {
        let v: serde_json::Value = serde_json::from_str(req.character_json.as_deref()?).ok()?;
        v["character"]["league"].as_str().or(v["league"].as_str()).map(String::from)
    }

    /// The brain's plan: print it, then check that its numbers hold up. POE2_UNSPENT / POE2_OWNED (file of pasted items)
    /// stand in for what the app knows about the player; POE2_PLAN_OUT writes the engine cases of the final sequence.
    fn plan_check(s: &Services, req: &Request, a: &crate::model::Analysis) -> usize {
        use crate::assess::delta;
        let act = req.act.clone();
        let owned = std::env::var("POE2_OWNED").ok().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| crate::extras::split_items(&t)).unwrap_or_else(|| if req.character_json.is_some() { crate::extras::backpack_items() } else { vec![] });
        let ctx = crate::brain::Context {
            unspent: std::env::var("POE2_UNSPENT").ok().and_then(|v| v.parse().ok()).unwrap_or_else(|| crate::journey::points_check(a, &act, &Default::default()).map_or(0, |p| p.unspent)),
            owned,
            ssf: std::env::var_os("POE2_SSF").is_some(),
            market: crate::craftplan::Market { budget: 10.0, prices: league(req).and_then(|l| crate::prices::known(&l)) },
            boss: req.boss.clone(),
            gold_per_point: s.assistant.misc().map_or(0.0, |m| m.gold_per_point(a.level())),
            ..Default::default()
        };
        // an item check now and then while it thinks, as when you play: how long does it wait?
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let checks = a.you().details.items.values().next().map(|it| {
            let (raw, asst, key, done) = (it.raw.clone(), s.assistant.clone(), a.key.clone().unwrap_or_default(), done.clone());
            std::thread::spawn(move || {
                let mut ms: Vec<f64> = vec![];
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    let t = std::time::Instant::now();
                    let _ = asst.compare(&key, &raw);
                    ms.push(t.elapsed().as_secs_f64() * 1000.0);
                }
                ms.sort_by(|a, b| a.total_cmp(b));
                ms
            })
        });
        let r = crate::brain::think_cases(s, req, a, &ctx);
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(ms) = checks.and_then(|c| c.join().ok()).filter(|m| !m.is_empty()) {
            println!("item checks during the plan: {} done, waited {:.0} ms in the middle, {:.0} ms at worst", ms.len(), ms[ms.len() / 2], ms[ms.len() - 1]);
        }
        let (p, cases) = match r {
            Ok(p) => p,
            Err(e) => {
                println!("FAIL plan: {e:#}");
                return 1;
            }
        };
        let dps = crate::combat::dps_of;
        let ehp = crate::combat::ehp_of;
        println!("PLAN ({} evals, {} ms; {} points to spend, {} owned items): now {:.0} dps {:.0} ehp → free {:.0} / {:.0} → all {:.0} / {:.0}", p.evals, p.ms, ctx.unspent, ctx.owned.len(), dps(&p.now), ehp(&p.now), dps(&p.free), ehp(&p.free), dps(&p.full), ehp(&p.full));
        if let Some(b) = p.boss.as_ref().and_then(|f| crate::boss::all().iter().find(|b| b.fight() == *f)) {
            println!("  for {} in {}: {} {}", b.name, b.area, b.hits_with(), crate::boss::stand(&p.now, &b.damage).unwrap_or_default());
            let h = |s: &crate::model::Stats| ["Physical", "Fire", "Cold", "Lightning", "Chaos"].map(|t| format!("{} {:.0}", t.to_lowercase(), s.g(&format!("{t}MaximumHitTaken")))).join(", ");
            println!("  biggest hits survived: {} → {}", h(&p.now), h(&p.full));
        }
        for (i, x) in p.steps.iter().enumerate() {
            println!("  {}. [{:?}] {} — {} (value {:+.3})\n       {}", i + 1, x.cost, x.title, crate::assess::summary(&x.gain), x.gain.value, x.why);
            for h in &x.how {
                println!("       · {h}");
            }
            if let Some(n) = &x.note {
                println!("       ({n})");
            }
            for w in crate::craftplan::ways_text(x) {
                println!("    {w}");
            }
        }
        for i in &p.insights {
            println!("  ! {}: {}", i.title, i.text);
        }
        let mut fails = 0;
        let mut check = |ok: bool, what: &str| {
            if !ok {
                println!("FAIL plan: {what}");
                fails += 1;
            }
        };
        let same = |x: &crate::model::Stats, y: &crate::model::Stats| x.0.keys().chain(y.0.keys()).all(|k| (x.g(k) - y.g(k)).abs() <= 1e-6 * x.g(k).abs().max(1.0));
        // (without a main skill, the plan leaves the damage of the bare default attack out)
        let idle = crate::brain::main_group(&a.you().details).is_none();
        let clean = |x: crate::model::Stats| if idle { crate::brain::without_damage(x) } else { x };
        let you = &clean(a.you().state.stats.clone());
        check(same(&p.now, you), "'now' isn't the analysed character");
        // a focus goes in the off-hand (Path of Building calls its slot "Focus")
        let focus = s.assistant.compare(a.key.as_deref().unwrap_or(""), "Rarity: RARE\nTest Charge\nTwig Focus\n+20 to maximum Mana");
        check(focus.map_or(false, |c| c.results.iter().all(|r| r.slot == "Weapon 2")), "a focus isn't compared with the off-hand");
        // each step's gain is the difference to the step before, and the ends match
        let mut before = &p.now;
        for x in &p.steps {
            let d = delta(&x.after, before);
            check((d.value - x.gain.value).abs() < 1e-9 && (d.dps_pct - x.gain.dps_pct).abs() < 1e-9, &format!("gain of {}", x.id));
            check(d.attr_problems.is_empty() && d.spirit_problem.is_none(), &format!("{} breaks a requirement", x.id));
            before = &x.after;
        }
        check(same(before, &p.full), "'full' isn't the last step");
        check(same(&p.free, p.steps.iter().filter(|x| x.cost == crate::brain::Cost::Free).last().map_or(&p.now, |x| &x.after)), "'free' isn't the last free step");
        // the whole plan in a fresh call, and the character is as it was
        let key = a.key.as_deref().unwrap_or("");
        let ask = |c: Vec<serde_json::Value>| s.assistant.call_on(key, "evalPlan", serde_json::json!({ "cases": c })).ok().and_then(|v| serde_json::from_value::<crate::model::EvalGroups>(v).ok()).and_then(|e| e.results.into_iter().next().flatten()).map(clean).unwrap_or_default();
        check(same(&ask(vec![cases.last().cloned().unwrap_or_default()]), &p.full), "the full plan measured in one go differs");
        check(same(&ask(vec![serde_json::json!({})]), you), "the character changed");
        // the rare a step tells you to look for is the one it measured, stat for stat, and the one the item page counts with
        // (when crafting is the best way, it's what that typically gives that was measured)
        let shown = crate::brain::show(s, &std::sync::Arc::new(a.clone()), &p);
        for (x, c) in p.steps.iter().zip(cases.iter().skip(1)).filter(|(x, _)| x.kind == crate::brain::StepKind::Gear && x.how[0].starts_with("Look for") && !crate::craftplan::craft_first(&x.ways)) {
            let slot = x.slot.clone().unwrap_or_default();
            let raw = c["items"][&slot].as_str().unwrap_or_default();
            let mut measured: Vec<String> = raw.lines().filter_map(|l| l.strip_prefix("{range:0.7}")).map(crate::assess::tidy).collect();
            let mut told: Vec<String> = x.how[1..].iter().filter(|h| !h.starts_with("Take off")).flat_map(|h| h.split(" and ").map(String::from).collect::<Vec<_>>()).collect();
            // (" and " also joins two resistances in one line)
            let words = |v: &mut Vec<String>| { let mut w: Vec<String> = v.iter().flat_map(|l| l.split(' ').filter(|w| *w != "and").map(String::from).collect::<Vec<_>>()).collect(); w.sort(); w };
            check(words(&mut measured) == words(&mut told), &format!("{} doesn't say what it measured", x.id));
            check(x.how.len() <= 6 && shown.items.as_ref().and_then(|i| i.slots.get(&slot)?.ideal.as_ref()).map_or(false, |i| crate::engine::ideal_text(i, a.level()) == raw), &format!("{}: the rare isn't the one the rest of the app shows", x.id));
        }
        // the coach's tools: the plan, and the plan's own points and an item measured through names
        let t = crate::coach::run_tool(s, req, "current_plan", &serde_json::json!({}));
        println!("tool current_plan: {} lines", t.lines().count());
        check(t.lines().count() > p.steps.len() && !t.starts_with("Error"), "current_plan tool");
        let tree = s.assistant.tree_layout().ok();
        let notable = p.steps.iter().flat_map(|x| &x.nodes).rev().find_map(|i| tree.as_ref()?.nodes.iter().find(|n| n.id == *i && n.t == "notable").map(|n| n.name.clone())).or_else(|| a.nearby.as_ref().and_then(|n| n.notables.first().map(|n| n.name.clone())));
        let item = a.you().details.items.iter().next().map(|x| serde_json::json!({ "slot": x.0, "item_text": x.1.raw }));
        let t = crate::coach::run_tool(s, req, "what_if", &serde_json::json!({ "passives": notable.into_iter().collect::<Vec<_>>(), "items": item.into_iter().collect::<Vec<_>>() }));
        println!("tool what_if: {}", t.replace('\n', "\n    "));
        check(!t.starts_with("Error"), "what_if tool");
        check(same(&ask(vec![serde_json::json!({})]), you), "the character changed after the tools");
        // a second opinion: the last case really put on, taken and socketed, and calculated from scratch
        match s.assistant.pob.call::<crate::model::PobState>("applyPlan", cases.last().cloned().unwrap_or_default()) {
            Ok(st) => {
                let real = clean(st.stats);
                let off: Vec<String> = real.0.keys().filter(|k| (real.g(k) - p.full.g(k)).abs() > 1e-6 * real.g(k).abs().max(1.0)).map(|k| format!("{k} {:.1} / {:.1}", p.full.g(k), real.g(k))).collect();
                check(off.is_empty(), &format!("the plan carried out for real gives other numbers (plan / real): {}", off.join(", ")));
            }
            Err(e) => check(false, &format!("the plan can't be carried out: {e:#}")),
        }
        s.assistant.reset();
        check(s.assistant.analyze(req).map_or(false, |b| same(&clean(b.you().state.stats.clone()), you)), "the character isn't loaded again");
        if let Ok(f) = std::env::var("POE2_PLAN_OUT") {
            let _ = std::fs::write(f, serde_json::json!({ "cases": cases, "full": p.full.0 }).to_string());
        }
        println!("plan checks: {}", if fails == 0 { "ok" } else { "FAILED" });
        if req.maps.is_some() {
            fails += crate::maps::selftest(s, req, &ctx, &p);
        }
        if std::env::args().any(|x| x == "--learn") {
            fails += crate::learn::selftest(s, req, a, &ctx, &p);
        }
        fails
    }

    /// Network checks (public endpoints only): trade searches accepted by the trade API; coach request shape
    /// accepted by Anthropic's token counter (free, needs ANTHROPIC_API_KEY or the saved key).
    fn net_checks(a: &crate::model::Analysis) -> usize {
        let mut fails = 0;
        match crate::trade::stat_ids() {
            Ok(ids) => {
                println!("trade: {} stat ids", ids.len());
                for (slot, e) in a.items.as_ref().map(|i| i.slots.iter().collect::<Vec<_>>()).unwrap_or_default() {
                    let Some(url) = crate::trade::search_url(e, a.level(), &std::env::var("POE2_LEAGUE").unwrap_or("Standard".into()), &ids, None) else { continue };
                    let q = urlencoding::decode(url.split("?q=").nth(1).unwrap()).unwrap().to_string();
                    let n = serde_json::from_str::<serde_json::Value>(&q).unwrap()["query"]["stats"][0]["filters"].as_array().map_or(0, |f| f.len());
                    match crate::trade::search(&std::env::var("POE2_LEAGUE").unwrap_or("Standard".into()), &serde_json::from_str(&q).unwrap()) {
                        Ok((id, total, _)) => println!("  trade {slot}: accepted ({n} mod filters) — {total} results, id {id}"),
                        Err(e) => {
                            println!("  FAIL trade {slot}: {e:#}");
                            fails += 1;
                        }
                    }
                }
            }
            Err(e) => println!("trade stats: {e:#}"),
        }
        match crate::config::api_key() {
            Some(k) => match crate::ai::count_chat_tokens(&k, &crate::ai::analysis_context(a), "What's my biggest weakness?") {
                Ok(n) => println!("coach request shape OK ({n} input tokens)"),
                Err(e) => {
                    println!("FAIL coach request: {e:#}");
                    fails += 1;
                }
            },
            None => println!("coach: no API key, skipped"),
        }
        fails
    }

    /// Golden snapshot of the fixture analysis: key numbers (±3%) and decisions (exact). `--update` rewrites it.
    fn regress(s: &Services, a: &crate::model::Analysis, update: bool) -> usize {
        use serde_json::{json, Value};
        let st = &a.you().state.stats;
        let mut verdicts = serde_json::Map::new();
        if let Some(p) = &a.plan {
            for (slot, it) in &p.details.items {
                if let Ok(c) = s.assistant.compare(a.key.as_deref().unwrap_or(""), &it.raw) {
                    verdicts.insert(slot.clone(), json!(drop_verdict(&c, a).map(|v| v.kind.code().to_string())));
                }
            }
        }
        let snap = json!({
            "numbers": {
                "dps": crate::combat::dps_of(st), "life": st.g("Life"), "ehp": crate::combat::ehp_of(st),
                "fire": st.g("FireResist"), "cold": st.g("ColdResist"), "lightning": st.g("LightningResist"),
            },
            "verdicts": verdicts,
            "advice": build_advice(a).iter().take(6).map(|x| x.id.clone()).collect::<Vec<_>>(),
            "bases": a.items.as_ref().map(|i| i.slots.iter().map(|(k, e)| (k.clone(), json!(e.best_base.as_ref().map(|b| b.n.clone())))).collect::<serde_json::Map<_, _>>()),
            "topStats": crate::assess::stat_values(a).iter().take(3).map(|x| x.0.key.clone()).collect::<Vec<_>>(),
        });
        let file = crate::paths::root().join("test").join("fixtures").join("native-regress.json");
        if update || !file.exists() {
            let _ = std::fs::write(&file, serde_json::to_string_pretty(&snap).unwrap());
            println!("regress: baseline written to {}", file.display());
            return 0;
        }
        let old: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap_or_default()).unwrap_or_default();
        let mut fails = 0;
        for (k, v) in snap["numbers"].as_object().unwrap() {
            let (n, o) = (v.as_f64().unwrap_or(0.0), old["numbers"][k].as_f64().unwrap_or(f64::NAN));
            if !((n - o).abs() <= o.abs() * 0.03 + 0.5) {
                println!("REGRESS {k}: {o} → {n}");
                fails += 1;
            }
        }
        for k in ["verdicts", "advice", "bases", "topStats"] {
            if snap[k] != old[k] {
                println!("REGRESS {k}:\n  was {}\n  now {}", old[k], snap[k]);
                fails += 1;
            }
        }
        println!("regress: {}", if fails == 0 { "matches baseline".to_string() } else { format!("{fails} difference(s) — if intended, rerun with --update") });
        fails
    }
}
