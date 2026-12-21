//! Journey (campaign rewards, what's next, journal) and the chat coach.
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::*;
use gpui_kit::prelude::FluentBuilder;
#[allow(unused_imports)]
use gpui_kit::component::{Disableable, Selectable, Sizable};

use super::tabs::on;
use super::view::{ago, MainView};
use super::*;
use crate::assess::{impact_level, list, summary, Tab};
use crate::journey::{act_num, points_check, upcoming, Grant, CAMPAIGN};

impl MainView {
    // ───────── Journey ─────────
    pub fn journey_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.store.read(cx);
        let store = self.store.clone();
        let a = s.analysis.clone().filter(|a| a.you.is_some());
        let mut out = col().gap_6();

        // passive points
        if let Some(pc) = a.as_ref().and_then(|a| points_check(a, &s.st.act, &s.st.campaign_done)) {
            let num = |label: &str, v: String| col().gap_0p5().child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(v)).child(div().text_xs().text_color(c(FAINT)).child(label.to_string()));
            let mut bx = card()
                .gap_4()
                .child(
                    row()
                        .gap_10()
                        .child(num("allocated", pc.allocated.to_string()))
                        .child(num("from levels", pc.from_level.to_string()))
                        .child(num("from quests ticked", pc.from_quests_ticked.to_string()))
                        .when(pc.quest_proven > 0, |r| r.child(num("quest points your tree proves", pc.quest_proven.to_string()))),
                );
            if pc.unspent > 0 {
                bx = bx.child(div().px_3().py_2().rounded(px(R_CTRL)).bg(ca(tone_hex(Tone::Orange), 0.08)).child(row().child(icon(Ico::CircleAlert, 16., tone(Tone::Orange))).child(text(format!("About {} point{} to spend — open the tree in game (P).", pc.unspent, if pc.unspent > 1 { "s" } else { "" })))));
            }
            if !pc.maybe_missed.is_empty() && pc.missed_points > 0 {
                let pts = pc.missed_points;
                bx = bx.child(div().px_3().py_2().rounded(px(R_CTRL)).bg(ca(tone_hex(Tone::Yellow), 0.07)).child(row().items_start().child(icon(Ico::CircleAlert, 16., tone(Tone::Yellow))).child(text(format!(
                    "Up to {pts} point{} may be missed from earlier acts: {}. Tick them below if you did them.",
                    if pts > 1 { "s" } else { "" },
                    list(&pc.maybe_missed.iter().map(|r| format!("{} ({})", r.source, r.zone)).collect::<Vec<_>>())
                )))));
            }
            out = out.child(col().gap_3().child(h2("Passive points")).child(bx));
        }

        // what's next for the build
        if let Some(a) = &a {
            let ups = upcoming(a);
            if !ups.is_empty() {
                let lvl = a.level();
                let mut bx = card().py_1().gap_0();
                let mut groups: Vec<(String, Vec<&crate::journey::Upcoming>)> = vec![];
                for u in ups.iter().take(40) {
                    let key = if u.level <= lvl { "Available now".to_string() } else { format!("At level {}", u.level) };
                    match groups.last_mut() {
                        Some((k, v)) if *k == key => v.push(u),
                        _ => groups.push((key, vec![u])),
                    }
                }
                for (i, (k, items)) in groups.into_iter().enumerate() {
                    let now = i == 0 && k.starts_with("Available");
                    bx = bx.child(
                        row()
                            .items_start()
                            .gap_6()
                            .py_3()
                            .when(i > 0, |r| r.border_t_1().border_color(c(BORDER)))
                            .child(div().w(px(130.)).flex_none().text_sm().font_weight(FontWeight::MEDIUM).text_color(if now { tone(Tone::Green) } else { c(MUTED) }).child(k))
                            .child({
                                // "X — support for Skill" lines are grouped per skill: "Skill   X, Y, Z"
                                let mut per_skill: Vec<(String, Vec<String>)> = vec![];
                                let mut other: Vec<&crate::journey::Upcoming> = vec![];
                                for u in items {
                                    match u.text.split_once(" — support for ") {
                                        Some((gem, skill)) => match per_skill.iter_mut().find(|(k, _)| k == skill) {
                                            Some((_, v)) => v.push(gem.to_string()),
                                            None => per_skill.push((skill.to_string(), vec![gem.to_string()])),
                                        },
                                        None => other.push(u),
                                    }
                                }
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .children(per_skill.into_iter().map(|(skill, gems)| {
                                        row().items_start().gap_3().child(div().w(px(200.)).flex_none().text_sm().text_color(c(TEXT)).child(format!("Supports for {skill}"))).child(div().flex_1().min_w_0().text_sm().text_color(c(MUTED)).child(gems.join(", ")))
                                    }))
                                    .children(other.into_iter().map(|u| {
                                        row().items_start().gap_3().child(div().w(px(200.)).flex_none().text_sm().text_color(c(TEXT)).child(crate::assess::cap(u.kind))).child(div().flex_1().min_w_0().text_sm().text_color(c(MUTED)).child(u.text.clone()))
                                    }))
                            }),
                    );
                }
                let bx = col().gap_3().child(col().gap_1().child(h2("Coming up in your build")).child(muted("Gems the build uses that you don't have yet, and its later stages, by the level they need."))).child(bx);
                out = out.child(bx);
            }
        }

        // campaign checklist
        let cur = act_num(&s.st.act);
        let mut camp = card().gap_1();
        for act in 1..=6u32 {
            let rows: Vec<_> = CAMPAIGN.iter().filter(|r| r.act == act).collect();
            let done = rows.iter().filter(|r| s.st.campaign_done.contains(r.id)).count();
            camp = camp.child(row().when(act > 1, |r| r.pt_4()).pb_1().child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(format!("Act {act}"))).child(div().text_xs().text_color(c(FAINT)).child(format!("{done} of {} done", rows.len()))).when(act == cur, |r| r.child(pill("You're here", Tone::Gold))));
            for r in rows {
                let id = r.id;
                let ticked = s.st.campaign_done.contains(id);
                let missed = !ticked && act < cur;
                camp = camp.child(
                    row()
                        .id(SharedString::from(format!("rw-{id}")))
                        .gap_3()
                        .py_1p5()
                        .px_2()
                        .rounded(px(R_CTRL))
                        .cursor_pointer()
                        .hover(|d| d.bg(c(PANEL2)))
                        .child(div().size(px(16.)).flex_none().rounded(px(4.)).border_1().border_color(if ticked { tone(Tone::Green) } else { c(BORDER_STRONG) }).bg(if ticked { ca(tone_hex(Tone::Green), 0.2) } else { ca(BG, 0.0) }).flex().items_center().justify_center().text_xs().text_color(tone(Tone::Green)).child(if ticked { "✓" } else { "" }))
                        .child(div().w(px(250.)).flex_none().text_sm().text_color(if ticked { c(MUTED) } else { c(TEXT) }).child(r.source))
                        .child(div().w(px(180.)).flex_none().text_xs().text_color(c(FAINT)).child(r.zone))
                        .child(icon(match r.grant {
                            Grant::Points(_) => Ico::Star,
                            Grant::Spirit(_) => Ico::Sparkles,
                            Grant::Other => Ico::Shield,
                        }, 14., match r.grant {
                            Grant::Points(_) => c(GOLD),
                            Grant::Spirit(_) => tone(Tone::Violet),
                            Grant::Other => c(FAINT),
                        }))
                        .child(div().flex_1().text_sm().text_color(match r.grant {
                            Grant::Points(_) => c(GOLD),
                            Grant::Spirit(_) => tone(Tone::Violet),
                            Grant::Other => c(MUTED),
                        }).child(r.text))
                        .when(missed, |d| d.child(div().text_xs().text_color(tone(Tone::Yellow)).child("Missed?")))
                        .on_click(on(&store, move |s, cx| s.toggle_reward(id, cx))),
                );
            }
        }
        out = out.child(col().gap_3().child(col().gap_1().child(h2("Permanent campaign rewards")).child(muted("They last forever and are easy to miss: 24 passive points, 100 spirit and resistances (PoE2 1.0). Tick what you've done."))).child(camp));

        // journal
        let j = &s.st.journal;
        let pace = j.pace(crate::account::now_ms(), 3 * 3_600_000);
        let mut jc = card();
        jc = jc.child(muted(match (pace, j.levels.last()) {
            (Some(p), _) => format!("Levelling pace: about {p:.1} levels per hour (last 3 hours)."),
            (None, Some((t, l))) => format!("Last level-up: {l} ({}).", ago(*t)),
            _ => "Level-ups and deaths from the game log show up here.".into(),
        }));
        if j.deaths.is_empty() {
            jc = jc.child(muted("No deaths recorded. Nice."));
        } else {
            jc = jc.child(div().pt_2().child(eyebrow(format!("Deaths · {}", j.deaths.len()))));
            for d in j.deaths.iter().take(8) {
                jc = jc.child(
                    col()
                        .gap_0()
                        .py_1()
                        .gap_1()
                        .child(row().child(icon(Ico::Skull, 14., tone(Tone::Red))).child(text(format!("{} · level {}{}", if d.area.is_empty() { "?" } else { &d.area }, d.level, d.area_level.map(|l| format!(" · area level {l}")).unwrap_or_default()))).child(div().text_xs().text_color(c(FAINT)).child(ago(d.at))))
                        .child(col().gap_0p5().pl(px(22.)).children(d.cause.iter().map(|c_| div().text_sm().text_color(c(MUTED)).child(c_.clone())))),
                );
            }
        }
        out = out.child(col().gap_3().child(h2("Journal")).child(jc));
        out.into_any_element()
    }

    // ───────── Coach chat ─────────
    pub fn coach_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.store.read(cx);
        let store = self.store.clone();
        if !s.key_present {
            return card()
                .child(title("Ask the coach anything about your character"))
                .child(text("The coach (Claude) answers questions like \"is this ring better than mine?\", \"which support should I drop?\" or \"what should I take next on the tree?\" — and checks its answers by running Path of Building on your character."))
                .child(muted("Add an Anthropic API key in Setup to use it."))
                .child(Button::new("to-setup").label("Open Setup").on_click(on(&store, |s, cx| s.set_tab(Tab::Setup, cx))))
                .into_any_element();
        }
        let mut log = col().gap_2();
        if s.st.coach_chat.is_empty() {
            log = log.child(muted("Try: \"What's my biggest weakness right now?\" · \"Would Ice Bite II be better than what I use?\" · \"Is Heavy Buffer worth the points?\" · paste an item and ask if it's an upgrade."));
        }
        for (i, l) in s.st.coach_chat.iter().enumerate() {
            let me = l.role == "user";
            log = log.child(
                div()
                    .id(("chat", i))
                    .p_3()
                    .rounded_md()
                    .when(me, |d| d.bg(c(PANEL2)).ml(px(80.)))
                    .when(!me, |d| d.bg(c(PANEL)).border_1().border_color(c(BORDER)).mr(px(80.)))
                    .child(div().text_xs().text_color(if me { c(MUTED) } else { c(GOLD) }).child(if me { "You" } else { "Coach" }))
                    .children(l.text.lines().map(|ln| text(ln.to_string()))),
            );
        }
        if s.chat_busy {
            log = log.child(row().child(Spinner::new()).child(muted("Thinking — and testing things in Path of Building…")));
        }
        let input = self.chat_input.clone();
        let send = Button::new("chat-send").primary().label("Ask").loading(s.chat_busy).on_click({
            let store = store.clone();
            move |_, window, cx| {
                let q = input.read(cx).value().to_string();
                input.update(cx, |i, cx| i.set_value("", window, cx));
                store.update(cx, |s, cx| s.chat_send(q, cx));
            }
        });
        // a few one-click questions from what the analysis found
        let mut quick = row().flex_wrap();
        if let Some(a) = s.analysis.as_ref().filter(|a| a.you.is_some()) {
            for ad in crate::assess::build_advice(a).into_iter().take(3) {
                let q = format!("Explain this and how to do it step by step: {}", ad.title);
                let (lvl, _) = impact_level(ad.score);
                quick = quick.child(Button::new(SharedString::from(format!("q-{}", ad.id))).xsmall().ghost().label(format!("{} ({lvl})", ad.title)).on_click(on(&store, move |s, cx| s.chat_send(q.clone(), cx))));
            }
            if let Some((sv, d)) = crate::assess::stat_values(a).into_iter().next() {
                let q = format!("My best stat seems to be \"{}\" ({}). Where and how do I get more of it?", sv.roll_text, summary(&d));
                quick = quick.child(Button::new("q-stat").xsmall().ghost().label("Where do I get my best stat?").on_click(on(&store, move |s, cx| s.chat_send(q.clone(), cx))));
            }
        }
        col()
            .gap_3()
            .child(row().justify_between().child(h2("Ask the coach")).child(Button::new("chat-clear").xsmall().ghost().label("New conversation").on_click(on(&store, |s, cx| s.chat_clear(cx)))))
            .child(muted(format!("Claude ({}) with your full analysis; it measures what-ifs (items, supports, passives) in Path of Building before answering.", crate::ai::model())))
            .child(log)
            .child(quick)
            .child(card().child(Textarea::new(&self.chat_input).h(px(90.))).child(row().justify_end().child(send)))
            .into_any_element()
    }

    // ───────── Setup: saved setups, loot filter, engine updates ─────────
    pub fn profiles_card(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.store.read(cx);
        let store = self.store.clone();
        let input = self.profile_input.clone();
        let mut list_ = row().flex_wrap();
        for p in &s.st.profiles {
            let n = p.name.clone();
            let n2 = p.name.clone();
            let active = s.st.active_profile == p.name;
            list_ = list_.child(
                row()
                    .gap_0()
                    .child(Button::new(SharedString::from(format!("pf-{}", p.name))).small().selected(active).label(format!("{}{}", p.name, if p.use_account { p.character.as_ref().map(|c| format!(" · {c}")).unwrap_or_default() } else { String::new() })).on_click(on(&store, move |s, cx| s.switch_profile(&n, cx))))
                    .child(Button::new(SharedString::from(format!("pfx-{}", p.name))).xsmall().ghost().label("✕").tooltip("Forget this setup").on_click(on(&store, move |s, cx| s.delete_profile(&n2, cx)))),
            );
        }
        card()
            .child(h2("Saved setups"))
            .child(muted("Keep several build + character combinations (an alt, a second build) and switch with one click."))
            .when(!s.st.profiles.is_empty(), |d| d.child(list_))
            .child(row().child(div().w(px(260.)).child(gpui_kit::component::input::Input::new(&self.profile_input))).child(Button::new("pf-save").small().label("Save current setup").on_click({
                let store = store.clone();
                move |_, window, cx| {
                    let n = input.read(cx).value().to_string();
                    input.update(cx, |i, cx| i.set_value("", window, cx));
                    store.update(cx, |s, cx| s.save_profile(n, cx));
                }
            })))
    }

    pub fn filter_card(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.store.read(cx);
        let store = self.store.clone();
        let f = s.st.filter.clone();
        let mut bases = row().flex_wrap().child(muted("Put it on top of:"));
        bases = bases.child(Button::new("fb-none").xsmall().label("nothing (show everything else)").selected(f.base.is_none()).on_click(on(&store, |s, cx| s.set_filter(|f| f.base = None, cx))));
        for name in crate::filter::existing_filters().into_iter().take(12) {
            let n = name.clone();
            bases = bases.child(Button::new(SharedString::from(format!("fb-{name}"))).xsmall().label(name.trim_end_matches(".filter").to_string()).selected(f.base.as_deref() == Some(&name)).on_click(on(&store, move |s, cx| {
                let n = n.clone();
                s.set_filter(move |f| f.base = Some(n), cx)
            })));
        }
        card()
            .child(h2("Loot filter for your build"))
            .child(muted("Highlights rares on your build's best bases, item types you wear, crafting bases, uncut gems, useful runes and levelling currency — on top of the filter you already use. It's rewritten as you level and your build changes."))
            .child(gpui_kit::component::switch::Switch::new("filter-on").checked(f.enabled).label("Keep a build-aware loot filter updated").on_click(on(&store, |s, cx| {
                let v = !s.st.filter.enabled;
                s.set_filter(move |f| f.enabled = v, cx)
            })))
            .when(f.enabled, |d| {
                d.child(bases)
                    .child(gpui_kit::component::switch::Switch::new("filter-hide").checked(f.hide_clutter).label("Also hide plain/magic gear of item types my build never uses").on_click(on(&store, |s, cx| {
                        let v = !s.st.filter.hide_clutter;
                        s.set_filter(move |f| f.hide_clutter = v, cx)
                    })))
                    .child(muted(format!("File: {}\\{} — select \"PoE2 Assistant\" once in the game (Options → Game → Item Filter). After an update, the game picks it up when you reload the filter or change zones.", crate::filter::filter_dir().display(), crate::filter::FILE_NAME)))
                    .children(f.last_written.map(|t| muted(format!("Last written {}", ago(t)))))
                    .children(s.filter_error.clone().map(|e| text(e).text_color(tone(Tone::Red))))
                    .child(Button::new("filter-now").xsmall().label("Write it now").on_click(on(&store, |s, cx| s.refresh_filter(true, cx))))
            })
    }

    pub fn update_row(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.store.read(cx);
        let store = self.store.clone();
        let u = &s.update;
        let status: AnyElement = match (&u.status, u.checking) {
            (_, true) => row().child(Spinner::new()).child(muted("Checking for a Path of Building update…")).into_any_element(),
            (Some(Ok(st)), _) if st.available => row()
                .child(pill("update available", Tone::Blue))
                .child(muted(format!("{} → {}", st.current, st.latest)))
                .child(Button::new("pob-up").small().primary().label("Update now").loading(u.applying).on_click(on(&store, |s, cx| s.apply_update(cx))))
                .into_any_element(),
            (Some(Ok(st)), _) => row().child(dot(Tone::Green)).child(muted(format!("Path of Building is up to date ({})", st.current))).into_any_element(),
            (Some(Err(e)), _) => muted(format!("Update check: {e}")).into_any_element(),
            (None, _) => div().into_any_element(),
        };
        row().child(status).child(Button::new("pob-check").xsmall().ghost().label("Check again").on_click(on(&store, |s, cx| s.check_update(cx))))
    }
}
