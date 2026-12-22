//! `--shots <dir> --drill-maps`: the path in maps and the choice between resistances and damage on the real store, with what can happen
//! in between. Needs a state folder with a pasted character in maps that is short of resistances; changes it.
use gpui_kit::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::Store;
use crate::boss::Boss;
use crate::maps::Choice::{self, Damage, Resistances};
use crate::service::Event;

async fn wait(ms: u64, cx: &mut AsyncApp) {
    cx.background_executor().timer(Duration::from_millis(ms)).await
}
/// Until `f` is true, for up to a minute.
async fn until(store: &Entity<Store>, cx: &mut AsyncApp, f: impl Fn(&Store) -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(60) {
        if store.read_with(cx, |s, _| f(s)) {
            return true;
        }
        wait(20, cx).await;
    }
    false
}
fn idle(s: &Store) -> bool {
    !s.busy && !s.brain_busy && !s.checking && !s.replanning && !s.thinking_of_other()
}
/// Everything on screen is about the character as it is now, and the way that is chosen.
fn fits(s: &Store) -> bool {
    let (Some(a), Some(p), Some(r)) = (&s.analysis, &s.brain, &s.made_from) else { return false };
    let key = Some(s.request().key());
    let numbers = ["Life", "TotalEHP", "CombinedDPS"].iter().all(|k| (a.you().state.stats.g(k) - p.now.g(k)).abs() < 0.01);
    a.key == key && Some(r.key()) == key && p.maps.map(|m| m.caps) == s.maps_now().map(|m| m.caps) && numbers
}
/// The engine, the coach and the memory of what was advised mean the plan on screen.
fn followed(s: &Store) -> bool {
    let (Some(a), Some(p)) = (&s.analysis, &s.brain) else { return false };
    let latest = crate::brain::latest(a.key.as_deref()).map_or(false, |l| (l.ms, l.evals, l.maps) == (p.ms, p.evals, p.maps));
    let last = s.svc.assistant.last.lock().unwrap().as_ref().and_then(|l| l.key.clone()) == a.key;
    let t = s.st.learn.get(s.track.as_deref()).and_then(|t| serde_json::to_value(t).ok()).unwrap_or_default();
    let ids = |v: &serde_json::Value| v.as_array().into_iter().flatten().map(|x| x["id"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
    latest && last && ids(&t["last"]["asks"]) == p.asks.iter().map(|x| x.id.clone()).collect::<Vec<_>>()
}
fn caps(s: &Store) -> Option<bool> {
    s.brain.as_ref()?.maps.map(|m| m.caps)
}

pub async fn drill(store: &Entity<Store>, cx: &mut AsyncApp) -> i32 {
    let mut fails = 0;
    let mut check = |ok: bool, what: &str| {
        println!("{} {what}", if ok { "OK  " } else { "FAIL" });
        fails += i32::from(!ok);
    };
    let boss = |id: &str| -> &'static Boss { crate::boss::all().iter().find(|b| b.area_id == id).expect("boss") };
    let (west, east) = (boss("MapUniqueReactor_01"), boss("MapUniqueReactor_03"));
    let choose = |c: Choice, cx: &mut AsyncApp| store.update(cx, |s, cx| s.choose_way(c, cx));

    // ── the first plan, and the other way after it ──
    let ok = until(store, cx, |s| s.brain.is_some() && !s.brain_busy).await;
    // your own ring with a bit of life on top: as good as new gear, and as much to decide as before
    let own = store.read_with(cx, |s, _| s.analysis.as_ref().and_then(|a| a.you().details.items.get("Ring 1").map(|i| i.raw.clone()))).unwrap_or_default();
    let ring = |n: i64| format!("{}\n+{n} to maximum Life\n", own.trim_end());
    check(ok && store.read_with(cx, |s, _| fits(s) && caps(s) == Some(true) && s.map_choice().is_none()), "the first plan is resistances first, and nothing is asked yet");
    let t = Instant::now();
    let shown = store.read_with(cx, |s, _| (s.analysis.clone(), s.brain.clone()));
    let same = |s: &Store, x: &(Option<Arc<crate::model::Analysis>>, Option<Arc<crate::brain::BrainPlan>>)| s.analysis.as_ref().zip(x.0.as_ref()).map_or(false, |(a, b)| (&a.key, a.at) == (&b.key, b.at)) && s.brain.as_ref().zip(x.1.as_ref()).map_or(false, |(a, b)| Arc::ptr_eq(a, b));
    let mut calm = true;
    while store.read_with(cx, |s, _| s.thinking_of_other()) && t.elapsed() < Duration::from_secs(60) {
        calm &= store.read_with(cx, |s, _| same(s, &shown) && !s.busy && !s.brain_busy && s.toasts.is_empty() && followed(s));
        wait(20, cx).await;
    }
    let c = store.read_with(cx, |s, _| s.map_choice());
    check(calm && store.read_with(cx, |s, _| same(s, &shown) && followed(s)), &format!("the other way took {} ms on the side, and the page didn't notice", t.elapsed().as_millis()));
    check(c.as_ref().map_or(false, |c| c.chosen.is_none() && c.open && c.used() == Resistances && c.both.is_some()), "now there's something to decide");
    if let Some(b) = c.and_then(|c| c.both) {
        println!("     {b:?}");
        check(b.damage.damage > b.resistances.damage && b.resistances.resist.iter().sum::<f64>() > b.damage.resist.iter().sum::<f64>(), "each way is where it says");
    }

    // ── taking a way ──
    let t = Instant::now();
    choose(Damage, cx);
    check(store.read_with(cx, |s, _| fits(s) && caps(s) == Some(false) && !s.busy && !s.brain_busy && s.map_choice().map_or(false, |c| !c.open && c.chosen == Some(Damage))), &format!("more damage: it's there at once ({} ms)", t.elapsed().as_millis()));
    let ok = until(store, cx, idle).await;
    check(ok && store.read_with(cx, |s, _| followed(s)), "the engine, the coach and what is remembered follow");
    for c in [Resistances, Damage, Resistances, Damage, Resistances] {
        choose(c, cx);
    }
    let ok = until(store, cx, idle).await;
    check(ok && store.read_with(cx, |s, _| fits(s) && caps(s) == Some(true) && followed(s)), "back and forth quickly: the last click counts, everywhere");
    store.update(cx, |s, cx| s.reopen_choice(cx));
    check(store.read_with(cx, |s, _| s.map_choice().map_or(false, |c| c.open && c.both.is_some()) && !s.thinking_of_other()), "Change: both ways again, with their numbers");
    choose(Resistances, cx);
    check(store.read_with(cx, |s, _| s.map_choice().map_or(false, |c| !c.open) && idle(s)), "the one in use again: folded, and nothing is calculated");

    let put_on = |n: i64, cx: &mut AsyncApp| store.update(cx, |s, cx| { s.st.gear.insert("Ring 1".into(), ring(n)); s.analyze(cx) });
    // ── new gear, and new gear again while the other way is being worked out ──
    put_on(1, cx);
    check(store.read_with(cx, |s, _| s.map_choice().map_or(false, |c| c.both.is_some())), "new gear: what was there stays until there's something newer");
    let ok = until(store, cx, |s| s.thinking_of_other()).await;
    wait(500, cx).await;
    put_on(2, cx);
    let done = until(store, cx, |s| !s.busy && idle(s)).await;
    check(ok && done && store.read_with(cx, |s, _| fits(s) && followed(s)), "new gear while the other way is worked out: the plan is for the newest");
    choose(Damage, cx);
    check(store.read_with(cx, |s, _| fits(s) && idle_but_taking(s)), "and so is the other way");

    // ── chosen while it's being worked out ──
    let _ = until(store, cx, idle).await;
    put_on(3, cx);
    let ok = until(store, cx, |s| s.thinking_of_other() && !s.busy && !s.brain_busy).await;
    wait(300, cx).await;
    let t = Instant::now();
    choose(Resistances, cx);
    check(ok && store.read_with(cx, |s, _| s.replanning && s.brain_busy && !s.busy && s.map_choice().map_or(false, |c| !c.open)), "taken before it's ready: the page says it's planning");
    let ok = until(store, cx, idle).await;
    check(ok && store.read_with(cx, |s, _| fits(s) && followed(s) && caps(s) == Some(true)), &format!("it arrives by itself ({} ms)", t.elapsed().as_millis()));
    put_on(4, cx);
    let _ = until(store, cx, |s| s.thinking_of_other() && !s.busy && !s.brain_busy).await;
    choose(Damage, cx);
    choose(Resistances, cx);
    check(store.read_with(cx, |s, _| fits(s) && !s.replanning && !s.brain_busy && caps(s) == Some(true)), "and taken back: nothing changes");
    choose(Damage, cx);
    put_on(5, cx);
    let ok = until(store, cx, |s| !s.busy && idle(s)).await;
    check(ok && store.read_with(cx, |s, _| fits(s) && followed(s) && caps(s) == Some(false)), "taken, and new gear before it's ready: one plan for both");
    put_on(6, cx);
    choose(Resistances, cx);
    let ok = until(store, cx, |s| !s.busy && idle(s)).await;
    check(ok && store.read_with(cx, |s, _| fits(s) && followed(s) && caps(s) == Some(true)), "taken during an analysis: the plan follows it");

    // ── items checked in between ──
    store.update(cx, |s, cx| s.check_item(ring(40), true, cx));
    choose(Damage, cx);
    let ok = until(store, cx, idle).await;
    check(ok && store.read_with(cx, |s, _| s.check.is_some() && fits(s) && caps(s) == Some(false) && followed(s)), "an item check on its way when the way changes: it answers, and the new way stays");
    put_on(7, cx);
    let _ = until(store, cx, |s| s.thinking_of_other() && !s.busy && !s.brain_busy).await;
    wait(300, cx).await;
    let shown = store.read_with(cx, |s, _| (s.analysis.clone(), s.brain.clone()));
    let answer = |s: &Store| s.check.as_ref().and_then(|c| serde_json::to_value(&c.compare).ok());
    let (mut worst, mut said) = (0, vec![]);
    for n in 41..46 {
        let t = Instant::now();
        store.update(cx, |s, cx| s.check_item(ring(n), true, cx));
        let ok = until(store, cx, |s| !s.checking).await;
        worst = worst.max(t.elapsed().as_millis());
        check(ok && store.read_with(cx, |s, _| s.check.is_some() && same(s, &shown)), "an item check while the other way is worked out");
        said.push(store.read_with(cx, |s, _| answer(s)));
    }
    println!("     the slowest of them: {worst} ms");
    let ok = until(store, cx, idle).await;
    check(ok && store.read_with(cx, |s, _| s.map_choice().map_or(false, |c| c.both.is_some()) && followed(s)), "and the other way still arrives");
    // the same items again: with nothing else going on, and right after the way changed
    for (to, what) in [(None, "afterwards"), (Some(Resistances), "after switching"), (Some(Damage), "after switching back")] {
        if let Some(to) = to {
            choose(to, cx);
        }
        let mut same = said[0] != said[1];
        for (n, was) in (41..46).zip(&said) {
            store.update(cx, |s, cx| s.check_item(ring(n), true, cx));
            same &= until(store, cx, |s| !s.checking).await && store.read_with(cx, |s, _| was.is_some() && answer(s) == *was);
        }
        check(same && store.read_with(cx, |s, _| fits(s)), &format!("item checks answer the same {what}"));
    }
    let _ = until(store, cx, idle).await;
    // one of them waits for resistances: looked at again when they change, and shown when it fits
    let better = format!("{}\n+300 to maximum Life\n+25% to Fire Resistance\n", own.trim_end());
    store.update(cx, |s, _| s.st.history.insert(0, crate::config::HistoryEntry { at: 0, name: "Waits".into(), rarity: "RARE".into(), slot: "Ring 1".into(), verdict: "KEEP FOR LATER".into(), impact: String::new(), raw: better.clone(), waits: true }));
    put_on(9, cx);
    let _ = until(store, cx, |s| !s.busy && idle(s)).await;
    check(store.read_with(cx, |s, _| s.bulk.is_none() && s.st.history.iter().any(|h| h.waits)), "an item that waits for resistances: new gear without any says nothing about it");
    store.update(cx, |s, cx| { s.st.gear.insert("Ring 1".into(), format!("{}\n+10% to Fire Resistance\n", own.trim_end())); s.analyze(cx) });
    let ok = until(store, cx, |s| !s.bulk_busy && s.bulk.is_some()).await;
    check(ok && store.read_with(cx, |s, _| s.bulk.iter().any(|b| b.rows.iter().all(|r| r.raw == better && r.kind.map_or(false, |k| k.is_upgrade()))) && !s.st.history.iter().any(|h| h.waits)), "with other resistances it fits, and is shown");
    store.update(cx, |s, _| s.bulk = None);
    let _ = until(store, cx, |s| !s.busy && idle(s)).await;
    // several items, and the way changes in the middle: the engine ends on the old one, the page doesn't
    store.update(cx, |s, cx| s.check_many((60..75).map(ring).collect(), "pasted".into(), cx));
    wait(30, cx).await;
    choose(Resistances, cx);
    let _ = until(store, cx, |s| idle(s) && !s.bulk_busy).await;
    store.update(cx, |s, cx| s.think(cx));
    let ok = until(store, cx, idle).await;
    check(ok && store.read_with(cx, |s, _| fits(s) && caps(s) == Some(true) && s.map_choice().map_or(false, |c| c.both.is_some())), "changed while several items are checked: both ways are known after the next plan");
    choose(Damage, cx);
    let _ = until(store, cx, idle).await;

    // ── the path ──
    let go = |code: &str, level: u32, cx: &mut AsyncApp| store.update(cx, |s, cx| {
        s.svc.log.status.lock().unwrap().area_code = Some(code.into());
        s.on_event(Event::AreaLevel(level, code.into()), cx);
    });
    let goal = |cx: &mut AsyncApp| store.read_with(cx, |s, _| s.goal());
    use crate::road::Goal;
    check(goal(cx) == Some(Goal::Boss(west)), "the first gateway is next");
    store.update(cx, |s, cx| s.aim_at_boss(Some(west.key()), cx));
    let ok = until(store, cx, |s| !s.busy && idle(s)).await;
    check(ok && store.read_with(cx, |s, _| s.boss_aim() == Some(west) && s.brain.as_ref().map_or(false, |p| p.boss == Some(west.fight())) && fits(s) && s.map_choice().map_or(false, |c| c.both.is_some())), "getting ready for it: the plan is for that fight, both ways");
    choose(Resistances, cx);
    let ok = until(store, cx, idle).await;
    check(ok && store.read_with(cx, |s, _| s.brain.as_ref().map_or(false, |p| p.boss == Some(west.fight())) && fits(s) && followed(s)), "and the other way is for that fight, too");
    store.update(cx, |s, cx| { s.st.act = "6".into(); s.analyze(cx) });
    check(store.read_with(cx, |s, _| s.map_choice().is_none() && s.goal().is_none() && s.boss_aim().is_none() && s.request().maps.is_none()), "the act set back by hand: nothing of maps stays");
    let ok = until(store, cx, |s| !s.busy && idle(s)).await;
    check(ok && store.read_with(cx, |s, _| s.brain.as_ref().map_or(false, |p| p.maps.is_none() && p.boss.is_none()) && fits(s)), "and the plan is one for the campaign");
    go("G_Endgame_Town", 65, cx);
    check(goal(cx) == Some(Goal::First) && store.read_with(cx, |s, _| s.trail().choice == Some(Resistances)), "the town of maps ends the campaign, and what was chosen is still known");
    let _ = until(store, cx, |s| !s.busy && idle(s)).await;
    go("MapSteppe", 65, cx);
    check(goal(cx) == Some(Goal::Boss(west)), "in a map: the first gateway again");
    // someone called Me dies there twice, and someone else of yours dies in another map
    let play = |who: &str, cx: &mut AsyncApp| store.update(cx, |s, _| s.svc.log.status.lock().unwrap().character = Some(who.into()));
    let die = |who: &str, cx: &mut AsyncApp| store.update(cx, |s, cx| s.on_event(Event::Death(who.into()), cx));
    let shows = |cx: &mut AsyncApp| store.read_with(cx, |s, _| crate::mapwords::next_text(&s.goal().expect("in maps"), &s.analysis.as_ref().expect("a character").you().state.stats, s.brain.as_deref(), &s.trail(), s.hc_mode(), crate::account::now_ms()).1);
    play("Me", cx);
    die("Me", cx);
    let once = shows(cx);
    die("Me", cx);
    check(!once.contains("You died") && shows(cx).starts_with("You died twice in maps like these lately."), "two deaths in maps: the next place says so");
    check(store.read_with(cx, |s, _| s.death.as_ref().map_or(false, |d| !d.0.cause.join(" ").contains("campaign"))), "and what killed you isn't about the campaign");
    store.update(cx, |s, _| { s.boss_who = "Me".into(); s.st.bosses.insert("Me".into(), s.st.bosses.get("").cloned().unwrap_or_default()); s.st.acts.insert("Other".into(), Default::default()) });
    play("Other", cx);
    let mut mine = store.read_with(cx, |s, _| s.trail());
    go("MapCrypt", 70, cx);
    die("Other", cx);
    // (that Other died says how the first one's last map went isn't known)
    mine.inside.iter_mut().for_each(|i| i.missed = true);
    check(store.read_with(cx, |s, _| s.trail() == mine && s.st.bosses.get("Other").map_or(false, |p| p.trail.deaths.len() == 1)), "another character of yours: it's their map and their death");
    // back on the first one, which doesn't level up any more: nobody is given bosses, and a death says who it is
    go("MapUberBoss_Divinity", 79, cx);
    check(store.read_with(cx, |s, _| s.st.bosses["Other"].past.is_empty() && s.st.bosses["Me"].past == mine_past(s)), "a boss's area while it isn't certain who plays: nobody's bosses are ticked");
    go("MapCrypt", 79, cx);
    store.update(cx, |s, _| if let Some(i) = s.st.bosses.get_mut("Other").and_then(|p| p.trail.inside.as_mut()) { i.since -= 600_000 });
    die("Me", cx);
    check(store.read_with(cx, |s, _| s.someone_else().is_none()), "a death names the one who plays");
    play("Other", cx);
    go("MapSteppe", 65, cx);
    check(store.read_with(cx, |s, _| s.st.bosses["Other"].trail.through == 0), "and nobody else came through that map");
    play("Me", cx);
    let deaths = |cx: &mut AsyncApp| store.read_with(cx, |s, _| s.trail().deaths.len());
    go("MapSteppe", 70, cx);
    let n = deaths(cx);
    play("Friend", cx);
    die("Friend", cx);
    let a = store.update(cx, |s, _| s.analysis.take());
    die("Stranger", cx);
    store.update(cx, |s, _| s.analysis = a);
    check(deaths(cx) == n, "someone else dying nearby isn't you, whether they levelled up or the app is busy");
    play("Me", cx);
    die("Me", cx);
    check(deaths(cx) == n + 1, "you are");
    store.update(cx, |s, _| { s.boss_who = String::new(); (s.st.bosses.remove("Me"), s.st.bosses.remove("Other"), s.st.acts.remove("Other")); s.svc.log.status.lock().unwrap().character = None });
    go(&west.area_id, 69, cx);
    let back = |ms: i64, cx: &mut AsyncApp| store.update(cx, |s, _| if let Some(i) = s.boss_progress_mut().trail.inside.as_mut() { i.since -= ms });
    back(90_000, cx);
    go("HideoutFelled", 65, cx);
    check(goal(cx) == Some(Goal::Ask(west)), "back from the gateway: did you beat it?");
    store.update(cx, |s, cx| s.not_beaten_yet(west, cx));
    check(goal(cx) == Some(Goal::Boss(west)), "not yet: it's still next");
    let ok = until(store, cx, |s| !s.busy && idle(s)).await;
    check(ok && store.read_with(cx, |s, _| s.boss_aim() == Some(west)), "the fight it gets ready for stays");
    store.update(cx, |s, cx| s.set_beaten(west, true, cx));
    check(goal(cx) == Some(Goal::Boss(east)) && store.read_with(cx, |s, _| s.boss_aim().is_none() && s.busy), "beaten: the other gateway is next, and the plan is for maps again");
    let _ = until(store, cx, |s| !s.busy && idle(s)).await;
    store.update(cx, |s, cx| s.set_beaten(east, true, cx));
    check(store.read_with(cx, |s, _| s.busy && s.request().maps.map(|m| m.level) == Some(74)), "both beaten: the next places ask for more, so it's planned again");
    let _ = until(store, cx, |s| !s.busy && idle(s)).await;
    choose(Damage, cx);
    let _ = until(store, cx, idle).await;
    let shown = store.read_with(cx, |s, _| (s.analysis.clone(), s.brain.clone()));
    store.update(cx, |s, cx| s.set_beaten(boss("MapUberBoss_Monolith"), true, cx));
    check(store.read_with(cx, |s, _| !s.busy && !s.brain_busy && s.thinking_of_other() && same(s, &shown) && fits(s)), "with more damage a higher level only counts for the other way");
    let _ = until(store, cx, idle).await;
    choose(Resistances, cx);
    check(store.read_with(cx, |s, _| fits(s) && s.brain.as_ref().and_then(|p| p.maps).map(|m| m.level) == Some(79)), "which is ready, for the new level");
    let _ = until(store, cx, idle).await;

    // ── the path moves while the way that was just taken isn't there yet ──
    put_on(8, cx);
    let ok = until(store, cx, |s| s.thinking_of_other() && !s.busy && !s.brain_busy).await;
    wait(300, cx).await;
    choose(Damage, cx);
    let waits = store.read_with(cx, |s, _| s.replanning && s.brain_busy);
    store.update(cx, |s, cx| s.set_beaten(west, false, cx));
    let done = until(store, cx, |s| !s.busy && idle(s)).await;
    check(ok && waits && done && store.read_with(cx, |s, _| fits(s) && followed(s) && caps(s) == Some(false)), "another level to be ready for while the page waits for the other way: it arrives");
    choose(Resistances, cx);
    let _ = until(store, cx, idle).await;

    // ── solo self-found, someone else, and a new start of the app ──
    store.update(cx, |s, cx| s.set_play_mode(Some(true), None, cx));
    let ok = until(store, cx, |s| !s.busy && idle(s)).await;
    choose(Damage, cx);
    let buys = |s: &Store| s.brain.iter().flat_map(|p| &p.steps).flat_map(|x| &x.ways).any(|w| w.title.contains("trade site"));
    check(ok && store.read_with(cx, |s, _| fits(s) && !buys(s)), "without trading: neither way buys anything");
    let _ = until(store, cx, idle).await;
    store.update(cx, |s, cx| {
        // as after a start of the app
        s.st = serde_json::from_str(&serde_json::to_string(&s.st).unwrap()).unwrap();
        (s.analysis, s.brain, s.made_from) = (None, None, None);
        s.ways.forget();
        s.analyze(cx);
    });
    let ok = until(store, cx, |s| s.brain.is_some() && !s.brain_busy).await;
    check(ok && store.read_with(cx, |s, _| caps(s) == Some(false) && fits(s) && s.map_choice().map_or(false, |c| !c.open && c.chosen == Some(Damage))), "after a new start: the plan is for what was chosen, and it says so");
    store.update(cx, |s, cx| s.reopen_choice(cx));
    store.update(cx, |s, cx| {
        s.st.char_text = s.st.char_text.replacen("className=", "note=\"another\" className=", 1);
        s.analyze(cx);
    });
    check(store.read_with(cx, |s, _| s.map_choice().is_none() && !s.thinking_of_other() && s.brain.is_none()), "another character: nothing of the first one stays");
    let ok = until(store, cx, |s| !s.busy && idle(s)).await;
    check(ok && store.read_with(cx, |s, _| fits(s) && followed(s)), "and it gets its own plan");
    // that one looked like the first one a little later. This one can't be the same
    store.update(cx, |s, cx| {
        s.st.char_text = s.st.char_text.replacen("level=\"", "level=\"64\" was=\"", 1);
        s.analyze(cx);
    });
    let ok = until(store, cx, |s| s.brain.is_some() && !s.busy && !s.brain_busy).await;
    check(ok && store.read_with(cx, |s, _| s.trail().choice.is_none() && caps(s) == Some(true) && fits(s)), "someone who wasn't asked yet: resistances first until they choose");
    fails
}
fn mine_past(s: &Store) -> std::collections::BTreeSet<String> {
    s.st.bosses.get("").map(|p| p.past.clone()).unwrap_or_default()
}
fn idle_but_taking(s: &Store) -> bool {
    !s.busy && !s.brain_busy && !s.replanning
}
