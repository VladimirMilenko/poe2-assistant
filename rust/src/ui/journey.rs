//! Journey: the campaign rewards you'd otherwise walk past, whether you're ready for the act's boss, what your build gets
//! next, and how the run is going.
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::store::Store;
use super::tabs::on;
use super::view::{ago, MainView};
use super::*;
use crate::assess::{cap, fmt_num, list, Tab, Tone};
use crate::journey::{act_num, points_check, upcoming, Reward, Upcoming, CAMPAIGN};
use crate::model::Analysis;

impl MainView {
    pub fn journey_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        let store = self.store.clone();
        let s = store.read(cx);
        let a = s.analysis.clone().filter(|a| a.you.is_some());
        let cur = act_num(&s.st.act);
        let done = s.rewards_done();
        let left = |f: &dyn Fn(u32) -> bool| CAMPAIGN.iter().filter(|r| f(r.act) && !done.contains(r.id)).count();
        let (here, missed) = (left(&|a| a == cur), left(&|a| a < cur));

        let rewards = |n: usize| format!("{} {}", cap(&count(n)), if n == 1 { "reward" } else { "rewards" });
        let (head, about) = if here > 0 {
            (lead(format!("{} to pick up in act {cur}", rewards(here))), "They last for the whole game and are easy to walk past. What your character already shows is ticked for you.")
        } else if missed > 0 {
            (lead(format!("{} you may have missed", rewards(missed))), "They last for the whole game. Go back for them, or tick them if you have them.")
        } else if cur <= 6 {
            (lead("Nothing missed so far"), "You have every lasting reward up to where you are.")
        } else {
            (lead("You have every campaign reward"), "Nothing was left behind.")
        };

        // rewards still waiting in this act are in the open, the other acts are one line each
        let mut checklist = col().gap(px(S32)).child(page_head(head, about));
        if here > 0 {
            checklist = checklist.child(rows(CAMPAIGN.iter().filter(|r| r.act == cur).map(|r| reward_row(r, s, &store))));
        }
        let acts = (1..=6u32).filter(|act| *act != cur || here == 0).map(|act| {
            let of: Vec<&Reward> = CAMPAIGN.iter().filter(|r| r.act == act).collect();
            let open = of.iter().filter(|r| !done.contains(r.id)).count();
            let state = match (open, act <= cur) {
                (0, _) => small("All picked up"),
                (n, true) => small(format!("{} may be missing", cap(&count(n)))).text_color(c(WARN)),
                (n, false) if n == of.len() => small(plural(n, "reward")),
                (n, false) => small(format!("{} of {} left", n, of.len())),
            };
            self.fold(&format!("act-{act}"), format!("Act {act}"), None, Some(state), || rows(of.into_iter().map(|r| reward_row(r, s, &store))).into_any_element(), &me)
        });
        // in maps the campaign is behind you, and the path through them takes its place
        let campaign = |missing: usize| {
            let state = if missing == 0 { small("All picked up") } else { small(format!("{} may be missing", cap(&count(missing)))).text_color(c(WARN)) };
            let act = |n: u32| col().gap(px(S4)).child(label(format!("Act {n}"))).child(rows(CAMPAIGN.iter().filter(|r| r.act == n).map(|r| reward_row(r, s, &store))));
            self.fold("campaign", "The campaign", None, Some(state), || col().gap(px(S24)).children((1..=6).map(act)).into_any_element(), &me)
        };
        let mut out = page();
        out = if cur <= 6 {
            out.child(checklist.child(rows(acts)))
        } else {
            let path = crate::road::path();
            let bosses = || rows(path.iter().map(|b| boss_row(b, s, &store)));
            if path.iter().all(|b| s.is_beaten(b)) {
                let story = self.fold("story", "The story in maps", None, Some(small("All done")), || bosses().into_any_element(), &me);
                out.child(checklist.child(rows([campaign(missed), story])))
            } else {
                out.child(checklist.child(campaign(missed))).child(section("The story in maps", Some("Tick what's behind you. The app notices most of it by itself.".into())).child(bosses()))
            }
        };

        if let Some((a, b)) = a.as_ref().zip(s.boss_shown()) {
            out = out.child(self.boss(s, a, b, &store, &me));
        }
        if let Some(d) = a.as_ref().and_then(|a| points(s, a, &store)) {
            out = out.child(d);
        }
        if let Some(d) = a.as_ref().and_then(|a| self.coming_up(a, &me)) {
            out = out.child(d);
        }
        if let Some(d) = pace(s, a.as_deref()) {
            out = out.child(d);
        }
        out.children(self.outcomes(s)).child(self.deaths(s, &me)).into_any_element()
    }

    /// Before the next boss: only what isn't ready; the rest on demand. (Home says how you stand against its hits.)
    fn boss(&self, s: &Store, a: &Analysis, b: &crate::boss::Boss, store: &Entity<Store>, me: &Entity<Self>) -> Div {
        let util = s.misc.as_ref().and_then(|m| crate::extras::utility_advice(a, m, s.rewards_done().contains("a2-relics") as usize));
        let (fine, weak): (Vec<_>, Vec<_>) = crate::extras::boss_prep(a, util.as_ref(), Some(b)).into_iter().partition(|x| x.ok);
        // (how hard a boss in maps hits isn't known, so nothing there says you're fine)
        let end = if !weak.is_empty() { "Worth fixing first:" } else if b.act >= 7 { "" } else { "Nothing here holds you back." };
        let about = [b.about.as_str(), &b.beware, end].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
        let q = format!("I'm about to fight {} {} ({}). What are its dangerous attacks and how do I deal with them, and is my character ready? Use my numbers.", b.name, b.place, if b.act >= 7 { "a map boss".into() } else { format!("act {}", b.act) });
        let mut last: Vec<Div> = vec![];
        if !fine.is_empty() {
            let names = list(&fine.iter().map(|x| x.label.to_lowercase()).collect::<Vec<_>>());
            last.push(self.fold(
                "boss-fine",
                "What's fine",
                Some(format!("{}.", cap(&names)).into()),
                None,
                || {
                    col()
                        .gap(px(S8))
                        .children(fine.iter().map(|x| {
                            let t = sentences(&x.text);
                            row().items_start().gap(px(S16)).child(small(x.label).w(px(160.)).flex_none()).child(fact(t).flex_1())
                        }))
                        .into_any_element()
                },
                me,
            ));
        }
        last.push(super::tabs::action_row(
            "How does the fight go?",
            "The coach knows its attacks and looks at your numbers.",
            quiet("boss-coach", "Ask the coach").on_click(on(store, move |s, cx| {
                s.set_tab(Tab::Coach, cx);
                s.chat_send(q.clone(), cx);
            })),
        ));
        section(format!("Before {}", b.name), Some(about.into()))
            .when(!weak.is_empty(), |d| d.child(col().gap(px(S8)).children(weak.iter().map(|x| note(Tone::Orange, inks(&[(format!("{}  ", x.label), INK), (sentences(&x.text), SOFT)]))))))
            .child(rows(last))
    }

    /// Gems and gear the build uses later, by the level they need.
    fn coming_up(&self, a: &Analysis, me: &Entity<Self>) -> Option<Div> {
        let ups = upcoming(a);
        let lvl = a.level();
        let mut groups: Vec<(String, Vec<&Upcoming>)> = vec![];
        for u in ups.iter().take(40) {
            let key = if u.level <= lvl { "Now".to_string() } else { format!("At level {}", u.level) };
            match groups.last_mut() {
                Some((k, v)) if *k == key => v.push(u),
                _ => groups.push((key, vec![u])),
            }
        }
        if groups.is_empty() {
            return None;
        }
        // the next few levels; a level 90 item is no help at level 37
        let more = groups.len().saturating_sub(4);
        let more = if more > 1 && !self.is_open("all-ups") {
            groups.truncate(3);
            more + 1
        } else {
            0
        };
        Some(section("Coming up in your build", Some("Gems and gear the build uses that you don't have yet.".into())).child(rows(groups.into_iter().map(|(k, items)| {
            // "X — support for Skill" lines are grouped per skill: "Skill   X, Y, Z"
            let mut per_skill: Vec<(String, Vec<String>)> = vec![];
            for u in &items {
                let (what, item) = match u.text.split_once(" — ") {
                    Some((gem, rest)) => match rest.strip_prefix("support for ") {
                        Some(skill) => (format!("Supports for {skill}"), gem.to_string()),
                        None => (cap(rest), gem.to_string()),
                    },
                    None => match u.text.split_once(": ") {
                        Some((what, item)) => (what.to_string(), item.to_string()),
                        None => (cap(u.kind), u.text.clone()),
                    },
                };
                match per_skill.iter_mut().find(|x| x.0 == what) {
                    Some((_, v)) => v.push(item),
                    None => per_skill.push((what, vec![item])),
                }
            }
            // "The build's helmet: Heatshiver" → "Heatshiver (helmet)"
            let short = |u: &Upcoming| match u.text.split_once(": ").filter(|_| u.kind == "item") {
                // the slot only when the name doesn't say it: "Drakeskin Boots", "Heatshiver (helmet)"
                Some((slot, item)) => {
                    let (item, slot) = (item.strip_prefix("Plan ").unwrap_or(item), slot.strip_prefix("The build's ").unwrap_or(slot));
                    let kind = slot.rsplit(' ').next().unwrap_or(slot).trim_end_matches('s');
                    if item.to_lowercase().contains(kind) { item.to_string() } else { format!("{item} ({slot})") }
                }
                None => u.text.split(" — ").next().unwrap_or(&u.text).to_string(),
            };
            let sup = items.iter().filter(|u| u.kind == "support").count();
            let mut about: Vec<String> = items.iter().filter(|u| u.kind != "support").map(|u| short(u)).collect();
            // "Two Breach Rings"
            let mut seen: Vec<(String, usize)> = vec![];
            for x in about.drain(..) {
                match seen.iter_mut().find(|s| s.0 == x) {
                    Some(s) => s.1 += 1,
                    None => seen.push((x, 1)),
                }
            }
            about = seen.into_iter().map(|(x, n)| if n > 1 { format!("{} {x}s", count(n)) } else { x }).collect();
            if sup > 0 {
                about.push(plural(sup, "support gem"));
            } else {
                // the line says it all: nothing to open
                return plain_row().child(body(k).w(px(160.)).flex_none()).child(small(cap(&list(&about))).flex_1());
            }
            let inside = || {
                col()
                    .gap(px(S12))
                    .children(per_skill.into_iter().map(|(what, v)| {
                        div().flex().flex_row().flex_wrap().gap_x(px(S16)).min_w_0().child(small(what).w(px(160.)).flex_none()).child(fact(v.join(", ")).flex_1().min_w(px(240.)))
                    }))
                    .into_any_element()
            };
            self.fold_line(&format!("up-{k}"), k.clone(), small(cap(&list(&about))), inside, me)
        }))).when(more > 0, |d| d.child(row().child(link("all-ups", format!("Show {more} more")).on_click(Self::toggler(me, "all-ups"))))))
    }

    fn deaths(&self, s: &Store, me: &Entity<Self>) -> Div {
        let j = &s.st.journal;
        if j.deaths.is_empty() {
            return section("Deaths", Some("None so far. If it happens, you'll see here what killed you.".into()));
        }
        let d = section("Deaths", None);
        d.child(rows(j.deaths.iter().take(8).enumerate().map(|(i, x)| {
            let place = if x.area.is_empty() { "Somewhere".to_string() } else { x.area.clone() };
            let lvl = format!("Level {}{}, {}", x.level, x.area_level.map(|l| format!(" in a level {l} area")).unwrap_or_default(), ago(x.at));
            self.fold(&format!("death-{i}"), place, Some(lvl.into()), None, || col().gap(px(S8)).children(x.cause.iter().map(|t| fact(sentences(t)))).into_any_element(), me)
        })))
    }
}

/// A boss on the path through maps: beaten or not, where it is, and what opens the way.
fn boss_row(b: &'static crate::boss::Boss, s: &Store, store: &Entity<Store>) -> Stateful<Div> {
    let done = s.is_beaten(b);
    press_row(SharedString::from(format!("path-{}", b.key())))
        .child(tick(done))
        .child(col().gap(px(0.)).flex_1().child(body(b.name.clone()).when(done, |d| d.text_color(c(SOFT)))).child(label(b.area.clone())))
        .child(body(crate::mapwords::takes(b)).flex_none().text_color(c(if done { FAINT } else { SOFT })))
        .on_click(on(store, move |s, cx| s.set_beaten(b, !done, cx)))
}

/// One reward: ticked by you, or by what your character shows.
fn reward_row(r: &'static Reward, s: &Store, store: &Entity<Store>) -> Stateful<Div> {
    let mine = s.st.campaign_done.contains(r.id);
    let seen = !mine && s.analysis.as_ref().map_or(false, |a| crate::journey::inferred(a).iter().any(|x| x.0 == r.id));
    let on_ = mine || seen;
    let id = r.id;
    let row_ = if seen { plain_row().id(SharedString::from(format!("rw-{id}"))) } else { press_row(SharedString::from(format!("rw-{id}"))).on_click(on(store, move |s, cx| s.toggle_reward(id, cx))) };
    row_.child(tick(on_))
        .child(col().gap(px(0.)).flex_1().child(body(r.source.replace(" → ", ", then ")).when(on_, |d| d.text_color(c(SOFT)))).child(label(if seen { format!("{}. Your character shows it.", r.zone) } else { r.zone.to_string() })))
        .child(body(cap(r.text)).flex_none().max_w(px(248.)).text_right().text_color(c(if on_ { FAINT } else { SOFT })))
}

/// Passive points: where they came from, and whether some are still in your pocket.
fn points(s: &Store, a: &Analysis, store: &Entity<Store>) -> Option<Div> {
    // only when there's something to do about them
    let pc = points_check(a, &s.st.act, &s.rewards_done()).filter(|p| p.unspent > 0 || (p.missed_points > 0 && !p.maybe_missed.is_empty()))?;
    let mut nums = vec![
        figure(pc.allocated.to_string(), "used", INK),
        figure(pc.from_level.to_string(), "from levels", INK),
        figure(pc.from_quests_ticked.max(pc.quest_proven).to_string(), "from quests", INK),
    ];
    if pc.unspent > 0 {
        nums.insert(0, figure(pc.unspent.to_string(), "to spend", INK));
    }
    let mut d = section("Passive points", None).child(figures(nums));
    if pc.unspent > 0 {
        d = d.child(row().child(link("pts-tree", "Open the passive tree").on_click(on(store, |s, cx| s.set_tab(Tab::Passives, cx)))));
    }
    if !pc.maybe_missed.is_empty() && pc.missed_points > 0 {
        let from = list(&pc.maybe_missed.iter().map(|r| format!("{} in {}", r.source, r.zone)).collect::<Vec<_>>());
        d = d.child(note(Tone::Orange, format!("Up to {} may be missing from earlier acts: {from}.", plural(pc.missed_points as usize, "point"))));
    }
    Some(d)
}

/// How fast it goes: from the game log and your account updates.
fn pace(s: &Store, a: Option<&Analysis>) -> Option<Div> {
    let now = crate::account::now_ms();
    let who = s.svc.log.status.lock().unwrap().character.clone().or_else(|| s.svc.account.poe().character).unwrap_or_default();
    let j = &s.st.journal;
    let times = crate::extras::act_times(&j.acts, &who, now);
    let xph = crate::extras::xp_per_hour(&j.xp, now, 2 * 3_600_000);
    let lph = j.pace(now, 3 * 3_600_000);
    let gap = a.and_then(|a| super::home::level_gap(s, a));
    let last = j.levels.last().map(|(t, l)| SharedString::from(format!("Level {l} was {}.", ago(*t))));
    if last.is_none() && times.is_empty() && xph.is_none() && lph.is_none() && gap.is_none() {
        return None;
    }
    let nums: Vec<Div> = [
        lph.map(|l| figure(format!("{l:.1}"), "levels an hour", INK)),
        xph.map(|x| figure(fmt_num(Some(x), 0), "experience an hour", INK)),
        s.area_level.map(|al| figure(al.to_string(), "level of this area", INK)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let span = |m: f64| if m >= 60.0 { format!("{} h {:02} min", (m / 60.0).floor(), (m % 60.0).round()) } else { format!("{} min", m.round()) };
    let n = times.len();
    Some(
        section("Pace", last)
            .when(!nums.is_empty(), |d| d.child(figures(nums)))
            .children(gap.map(|(t, tn)| note(tn, sentences(&t))))
            .when(n > 0, |d| {
                d.child(rows(times.iter().enumerate().map(|(i, t)| {
                    let name = if t.act >= 7 { "Endgame".to_string() } else { format!("Act {}", t.act) };
                    let more = t.best_other.as_ref().map(|(o, m)| format!(", {o} took {}", span(*m))).unwrap_or_default();
                    slim_row()
                        .child(body(name).w(px(96.)).flex_none())
                        .child(small(format!("From level {}{more}", t.level_in)).flex_1())
                        .child(body(if i + 1 == n { format!("{} so far", span(t.minutes)) } else { span(t.minutes) }).flex_none().font_features(tabular()))
                })))
            }),
    )
}
