//! Tab contents of the main window.
use gpui_kit::component::button::*;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::*;
use gpui_kit::prelude::FluentBuilder;
#[allow(unused_imports)]
use gpui_kit::component::{Disableable, Selectable, Sizable};

use super::store::Store;
use super::view::{ago, MainView};
use super::*;
use crate::assess::*;
use crate::assess::list;
use crate::combat::{dps_of, ehp_of};
use crate::engine::SLOTS;
use crate::model::{Analysis, ItemSummary, Stats};

/// Click handler that runs a store action.
pub fn on<E: ?Sized>(store: &Entity<Store>, f: impl Fn(&mut Store, &mut Context<Store>) + 'static) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, _, cx| store.update(cx, |s, cx| f(s, cx))
}

pub fn rarity_hex(r: &str) -> u32 {
    match r {
        "UNIQUE" => 0xc5763a,
        "RARE" => 0xd8c86a,
        "MAGIC" => 0x8f8fff,
        _ => TEXT,
    }
}
/// Effect of a change as quiet coloured text: "+26% tankiness · +19% fire resistance · −11% lightning resistance".
fn impact_pills(d: &Delta) -> Div {
    let (good, bad) = phrases(d, true);
    let parts: Vec<(String, Tone)> = good.into_iter().map(|g| (g, Tone::Green)).chain(bad.into_iter().map(|b| (b, Tone::Red))).collect();
    let n = parts.len();
    let mut r = div().flex().flex_row().flex_wrap().items_center().gap_x_1p5().gap_y_0p5();
    for (i, (t, tn)) in parts.into_iter().enumerate() {
        r = r.child(div().min_w_0().text_sm().font_weight(FontWeight::MEDIUM).text_color(tone(tn)).child(t));
        if i + 1 < n {
            r = r.child(div().text_sm().text_color(c(FAINT)).child("·"));
        }
    }
    r
}
/// A unique's mods, each with what it gives you now (Path of Building, one mod removed at a time) or what it does.
fn loss_block(l: &crate::uniqueloss::Loss, heading: String) -> Div {
    let mut rows = col().gap_1p5();
    for s in &l.skills {
        rows = rows.child(
            row()
                .items_start()
                .gap_2()
                .child(icon(Ico::Sparkles, 13., tone(Tone::Orange)))
                .child(div().flex_1().min_w_0().text_sm().text_color(c(TEXT)).child(format!("{s} — a skill from this item; you lose it with the item"))),
        );
    }
    for m in l.mods.iter().filter(|m| m.skills.is_empty()) {
        let right = if m.measured {
            impact_pills(&m.delta).flex_none().into_any_element()
        } else {
            div().text_xs().text_color(c(FAINT)).child("not in the numbers").flex_none().into_any_element()
        };
        rows = rows.child(
            col()
                .gap_0p5()
                .child(row().items_start().justify_between().gap_3().child(div().flex_1().min_w_0().text_sm().text_color(c(MUTED)).child(m.text.clone())).child(right))
                .when(!m.measured, |c_| c_.child(div().min_w_0().text_xs().text_color(c(FAINT)).child(m.explain.clone()))),
        );
    }
    col().gap_2().px_3().py_2().rounded(px(R_CTRL)).bg(c(PANEL2)).child(eyebrow(heading)).child(rows)
}

fn empty_state(msg: &str, store: &Entity<Store>) -> AnyElement {
    card()
        .items_start()
        .child(title(msg.to_string()))
        .child(Button::new("go-setup").cursor_pointer().primary().label("Open Setup").on_click(on(store, |s, cx| s.set_tab(Tab::Setup, cx))))
        .into_any_element()
}

impl MainView {
    /// Shared "nothing to show yet" handling. Returns the analysis with a character, or a placeholder element.
    fn need_analysis(&self, cx: &mut Context<Self>) -> Result<std::sync::Arc<Analysis>, AnyElement> {
        let s = self.store.read(cx);
        match &s.analysis {
            Some(a) if a.you.is_some() => Ok(a.clone()),
            _ if s.busy => Err(card().child(row().child(Spinner::new()).child(text("Path of Building is calculating your character…"))).into_any_element()),
            _ if s.error.is_some() => Err(card()
                .child(title("Something went wrong"))
                .child(text(s.error.clone().unwrap_or_default()))
                .child(Button::new("retry").cursor_pointer().label("Try again").on_click(on(&self.store, |s, cx| s.analyze(cx))))
                .into_any_element()),
            _ => Err(empty_state("Tell the assistant about your character first.", &self.store)),
        }
    }

    // ───────── Home ─────────
    pub fn home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.store.read(cx);
        if !s.st.configured() {
            return card()
                .gap_3()
                .child(h2("Welcome!"))
                .child(text("This assistant compares your character with the build you're following and tells you, in plain words, what to do next: which items to wear, which supports to use, which passives to take — and whether a new drop is worth equipping."))
                .child(col().child(text("1. Load the build you're following (a .build file from the in-game planner, or a Path of Building code / link)."))
                    .child(text("2. Connect your PoE account so it can follow your character automatically — or paste a PoB code."))
                    .child(text("3. Play. Press Ctrl+C on an item in game to see if it's an upgrade (in this window and in the overlay).")))
                .child(Button::new("start").cursor_pointer().primary().label("Start setup").on_click(on(&self.store, |s, cx| s.set_tab(Tab::Setup, cx))))
                .into_any_element();
        }
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let s = self.store.read(cx);
        let store = self.store.clone();
        let health = health_checks(&a);
        let advice = build_advice(&a);
        let ratings = ratings(&a);

        // journey alerts: unspent passive points, a recent death
        let mut alerts = col().gap_2();
        if let Some(pc) = crate::journey::points_check(&a, &s.st.act, &s.rewards_done()).filter(|p| p.unspent > 0) {
            alerts = alerts.child(accent_card(Tone::Orange).child(row().justify_between().child(row().gap_3().child(icon(Ico::CircleAlert, 18., tone(Tone::Orange))).child(title("You probably have passive points to spend")).child(pill(format!("{} point{}", pc.unspent, if pc.unspent > 1 { "s" } else { "" }), Tone::Orange))).child(Button::new("al-pts").cursor_pointer().xsmall().ghost().label("Passive tree →").on_click(on(&store, |s, cx| s.set_tab(Tab::Passives, cx))))));
        }
        if let Some((t, tn)) = s.area_level.and_then(|al| crate::extras::level_gap(a.level(), al)) {
            alerts = alerts.child(accent_card(tn).child(row().gap_3().child(icon(Ico::Gauge, 18., tone(tn))).child(div().flex_1().min_w_0().text_sm().text_color(c(TEXT)).child(t))));
        }
        if let Some(Ok(u)) = s.update.status.as_ref().filter(|u| matches!(u, Ok(x) if x.available)) {
            alerts = alerts.child(accent_card(Tone::Blue).child(row().justify_between().child(row().gap_3().child(icon(Ico::Download, 18., tone(Tone::Blue))).child(col().gap_0p5().child(title("Path of Building has an update")).child(muted(format!("Usually game data after a patch ({} → {}). Updating recalculates everything.", u.current, u.latest))))).child(Button::new("al-pob").cursor_pointer().small().primary().label("Update & recalculate").loading(s.update.applying).on_click(on(&store, |s, cx| s.apply_update(cx))))));
        }
        if let Some(r) = &s.app_update {
            alerts = alerts.child(accent_card(Tone::Blue).child(row().justify_between().child(row().gap_3().child(icon(Ico::Download, 18., tone(Tone::Blue))).child(title(format!("PoE2 Assistant {} is available", r.version)))).child(Button::new("al-app").cursor_pointer().small().label("Update and restart").loading(s.app_update_busy).on_click(on(&store, |s, cx| s.apply_app_update(cx))))));
        }
        if let Some(d) = s.st.journal.deaths.first().filter(|d| crate::account::now_ms() - d.at < 30 * 60_000) {
            alerts = alerts.child(
                accent_card(Tone::Red)
                    .child(row().gap_3().child(icon(Ico::Skull, 18., tone(Tone::Red))).child(title(format!("You died{} {}", if d.area.is_empty() { "" } else { " in" }, d.area))).child(muted(ago(d.at))))
                    .child(col().gap_1().pl(px(30.)).children(d.cause.iter().map(|c_| text(c_.clone()).text_color(c(MUTED))))),
            );
        }
        // headline numbers
        let y = a.you.as_ref().unwrap();
        let st_ = &y.state.stats;
        let res = ["FireResist", "ColdResist", "LightningResist"].iter().map(|k| st_.get(*k).unwrap_or(0.0)).fold(f64::MAX, f64::min);
        let dps = dps_of(st_);
        let speed = st_.get("Speed").filter(|v| *v > 0.0).map(|v| (format!("{v:.2} uses per second"), Tone::Gray));
        let metrics = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_3()
            .child(metric("Damage per second", fmt_num(Some(dps), 0), speed, Ico::Swords, Tone::Gold))
            .child(metric("Life", fmt_num(st_.get("Life"), 0), st_.get("EnergyShield").filter(|e| *e >= 1.0).map(|e| (format!("+ {:.0} energy shield", e), Tone::Blue)), Ico::Heart, Tone::Red))
            .child(metric("Tankiness", fmt_num(Some(ehp_of(st_)), 0), Some(("effective hit points".into(), Tone::Gray)), Ico::Shield, Tone::Blue))
            .child(metric("Lowest resistance", format!("{:.0}%", res), Some(if res >= 75.0 { ("capped".into(), Tone::Green) } else { (format!("{:.0}% below cap", 75.0 - res), Tone::Orange) }), Ico::Flame, Tone::Orange));

        let n_checks = health.len();
        let mut health_row = card().p_0().gap_0();
        for (i, h) in health.into_iter().enumerate() {
            let tab = h.tab;
            health_row = health_row.child(
                div()
                    .id(SharedString::from(format!("h-{}", h.key)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .cursor_pointer()
                    .when(i + 1 < n_checks, |d| d.border_b_1().border_color(c(BORDER)))
                    .when(i == 0, |d| d.rounded_t(px(R_CARD)))
                    .when(i + 1 == n_checks, |d| d.rounded_b(px(R_CARD)))
                    .hover(|d| d.bg(c(PANEL2)))
                    .child(icon(if h.ok { Ico::CircleCheck } else { Ico::CircleAlert }, 16., tone(if h.ok { Tone::Green } else { Tone::Orange })))
                    .child(div().w(px(170.)).flex_none().text_sm().font_weight(FontWeight::MEDIUM).text_color(c(TEXT)).child(h.label))
                    .child(div().flex_1().min_w_0().text_sm().text_color(c(MUTED)).child(h.text))
                    .child(div().flex_none().text_xs().text_color(c(FAINT)).child(tab.label()))
                    .child(icon(Ico::ArrowRight, 14., c(FAINT)))
                    .when_some(glossary(h.key), |d, g| d.tooltip(move |_, cx| cx.new(|_| TipView(g.into())).into()))
                    .on_click(on(&store, move |s, cx| s.set_tab(tab, cx))),
            );
        }

        let mut todo = col().gap_3();
        if advice.is_empty() {
            todo = todo.child(card().child(row().child(icon(Ico::CircleCheck, 18., tone(Tone::Green))).child(text("Nothing urgent — your character is in good shape for now. Keep playing!"))));
        }
        for (i, ad) in advice.iter().take(10).enumerate() {
            let (lvl, tn) = impact_level(ad.score);
            let tab = ad.tab;
            todo = todo.child(
                card().flex_row().items_start().gap_4()
                    .child(div().size(px(28.)).flex_none().rounded_full().bg(ca(GOLD, 0.12)).flex().items_center().justify_center().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(GOLD)).child(format!("{}", i + 1)))
                    .child(col().flex_1().min_w_0().gap_2()
                        .child(
                            row()
                                .justify_between()
                                .items_start()
                                .child(title(ad.title.clone()).flex_1().min_w_0())
                                .child(row().flex_none().child(pill(lvl, tn)).child(Button::new(SharedString::from(format!("adv-{}", ad.id))).cursor_pointer().xsmall().ghost().label(tab.label()).icon(Ico::ArrowRight).on_click(on(&store, move |s, cx| s.set_tab(tab, cx))))),
                        )
                        .children(ad.why.clone().map(|w| muted(w)))
                        .children(ad.how.clone().map(|h| div().px_3().py_2().rounded(px(R_CTRL)).bg(c(PANEL2)).child(row().items_start().child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(c(GOLD)).flex_none().child("How")).child(text(h)))))
                        .children(ad.detail.clone().map(|d| div().min_w_0().text_xs().text_color(c(FAINT)).child(d)))
                        .children(ad.impact.as_ref().map(|d| row().flex_wrap().child(div().text_xs().text_color(c(FAINT)).child("Path of Building:")).child(impact_pills(d)).children(ad.impact_note.clone().map(|n| div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("({n})"))))))),
            );
        }

        let gear = div().flex().flex_row().flex_wrap().gap_3().children(ratings.into_iter().map(|(slot, l, t)| {
            let it = y.details.items.get(slot.as_str());
            let art = it.and_then(|it| s.art_for(&[it.summary.display_name().as_str(), it.summary.base_name.as_str()]));
            row()
                .w(px(250.))
                .gap_3()
                .child(art_tile(art, slot_icon(&slot), 36.))
                .child(col().gap_0().min_w_0().child(div().min_w_0().text_sm().text_color(c(TEXT)).child(cap(&slot_name(&slot)))).child(div().min_w_0().text_xs().text_color(tone(t)).child(l)))
        }));

        let coach: AnyElement = match (&s.coach, s.coach_busy, s.key_present) {
            (_, true, _) => row().child(Spinner::new()).child(muted("The coach is thinking…")).into_any_element(),
            (Some(Ok(co)), _, _) => col()
                .child(title(co.headline.clone()))
                .children(co.priorities.iter().map(|p| {
                    let tn = match p.urgency.as_str() {
                        "now" => Tone::Red,
                        "soon" => Tone::Yellow,
                        _ => Tone::Gray,
                    };
                    col().gap_1().child(row().child(pill(p.urgency.clone(), tn)).child(pill(p.area.clone(), Tone::Blue)).child(title(p.action.clone()))).child(muted(p.why.clone()))
                }))
                .children((!co.where_you_diverge.is_empty()).then(|| col().gap_1().child(title("Where you differ from the build")).children(co.where_you_diverge.iter().map(|x| text(format!("• {x}"))))))
                .children(co.warnings.iter().map(|w| row().child(pill("!", Tone::Orange)).child(text(w.clone()))))
                .into_any_element(),
            (Some(Err(e)), _, _) => text(format!("Coach error: {e}")).text_color(tone(Tone::Red)).into_any_element(),
            (None, _, true) => Button::new("coach").cursor_pointer().label("Ask the AI coach for a game plan").on_click(on(&store, |s, cx| s.ask_coach(cx))).into_any_element(),
            (None, _, false) => muted("Optional: add an Anthropic API key in Setup and an AI coach (Claude) will turn all of this into a short game plan.").into_any_element(),
        };

        col()
            .gap_6()
            .child(alerts)
            .child(metrics)
            .child(col().gap_3().child(eyebrow("Quick checks")).child(health_row))
            .child(col().gap_3().child(col().gap_1().child(h2("What to do next")).child(muted("Ordered by how much it helps — every number is calculated by Path of Building on your character."))).child(todo))
            .child(card().child(eyebrow("Your gear at a glance")).child(gear))
            .child(card().child(row().justify_between().child(title("AI coach")).when(s.coach.is_some(), |r| r.child(Button::new("coach2").cursor_pointer().xsmall().ghost().label("Ask again").on_click(on(&store, |s, cx| s.ask_coach(cx)))))).child(coach))
            .into_any_element()
    }

    // ───────── Check an item ─────────
    pub fn item_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.store.read(cx);
        let store = self.store.clone();
        let input = self.item_input.clone();
        let check_btn = Button::new("check").cursor_pointer().primary().label("Check").loading(s.checking || s.bulk_busy).on_click({
            let store = store.clone();
            move |_, _, cx| {
                let t = input.read(cx).value().to_string();
                store.update(cx, |s, cx| s.check_pasted(t, cx));
            }
        });
        let kept = s.st.history.iter().filter(|h| h.verdict == "KEEP FOR LATER").count();
        let mut extra_btns = row().gap_2();
        if s.st.use_account {
            extra_btns = extra_btns.child(Button::new("scan-bag").cursor_pointer().small().outline().icon(Ico::Backpack).label("Scan my backpack").disabled(s.bulk_busy).when(s.bulk_busy, |b| b.cursor_not_allowed()).tooltip("Checks every item in your character's backpack (from your last account sync)").on_click(on(&store, |s, cx| s.scan_backpack(cx))));
        }
        if kept > 0 {
            extra_btns = extra_btns.child(Button::new("recheck-kept").cursor_pointer().small().ghost().icon(Ico::RefreshCw).label(format!("Re-check {kept} kept item{}", if kept > 1 { "s" } else { "" })).disabled(s.bulk_busy).when(s.bulk_busy, |b| b.cursor_not_allowed()).on_click(on(&store, |s, cx| s.recheck_all_kept(cx))));
        }
        let watch = Switch::new("watch").cursor_pointer().checked(s.st.watch).label("Check items I copy in game (Ctrl+C) automatically").on_click(on(&store, |s, cx| {
            let v = !s.st.watch;
            s.set_watch(v, cx)
        }));

        let mut out = col().gap_4().child(
            card()
                .child(title("Is this item better than what I wear?"))
                .child(muted("Hover the item in game and press Ctrl+C. With the switch on, it's checked by itself (Ctrl+Shift+X re-checks the clipboard). Paste several items to rank them all."))
                .child(Textarea::new(&self.item_input).h(px(150.)))
                .child(row().flex_wrap().gap_y_2().justify_between().child(watch).child(row().flex_none().flex_wrap().gap_2().child(extra_btns.flex_none()).child(check_btn))),
        );
        if s.bulk_busy {
            out = out.child(card().child(row().child(Spinner::new()).child(muted("Checking the items one by one in Path of Building…"))));
        }
        if let Some(b) = &s.bulk {
            out = out.child(bulk_card(b, s, &store));
        }
        if let Some(e) = &s.check_error {
            out = out.child(card().child(text(e.clone()).text_color(tone(Tone::Red))));
        }
        if let Some(ch) = &s.check {
            out = out.child(verdict_card(ch, s, &store, true));
        }
        if let Some((w, _, _)) = &s.way {
            out = out.child(waystone_card(w, true));
        }
        if !s.st.history.is_empty() {
            let mut h = card().child(title("Recently checked"));
            for (i, e) in s.st.history.iter().enumerate().take(15) {
                let raw = e.raw.clone();
                let kind = VerdictKind::from_code(&e.verdict);
                let tn = kind.map(|k| k.text("", 0.0).1).unwrap_or(Tone::Gray);
                h = h.child(
                    row()
                        .id(("hist", i))
                        .justify_between()
                        .py_1()
                        .cursor_pointer()
                        .hover(|d| d.bg(c(PANEL2)))
                        .child(row().child(pill(e.verdict.clone(), tn)).child(div().min_w_0().text_sm().text_color(c(rarity_hex(&e.rarity))).child(e.name.clone())).child(muted(slot_name(&e.slot))))
                        .child(row().child(muted(e.impact.clone())).child(muted(ago(e.at))))
                        .on_click(on(&store, move |s, cx| s.check_item(raw.clone(), false, cx))),
                );
            }
            out = out.child(h);
        }
        out.into_any_element()
    }

    // ───────── Combat ─────────
    pub fn combat_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let s = self.store.read(cx);
        let store = self.store.clone();
        let Some(cb) = &a.combat else { return muted("No combat data.").into_any_element() };
        let mode = s.st.combat_mode.clone();
        let modes = row()
            .child(Button::new("m-clear").cursor_pointer().label("Clearing packs").selected(mode != "boss").on_click(on(&store, |s, cx| s.set_combat_mode("clear", cx))))
            .child(Button::new("m-boss").cursor_pointer().label("Fighting a boss").selected(mode == "boss").on_click(on(&store, |s, cx| s.set_combat_mode("boss", cx))));
        let caps = &cb.capabilities;
        let mut shares: Vec<(&String, &f64)> = caps.shares.iter().filter(|x| *x.1 > 0.01).collect();
        shares.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap());
        let what = row()
            .flex_wrap()
            .children(shares.iter().map(|(k, v)| pill(format!("{} {:.0}%", cap(k), *v * 100.0), Tone::Blue)))
            .children(
                [
                    (caps.chill, "Chills"),
                    (caps.freeze, "Freezes"),
                    (caps.shock, "Shocks"),
                    (caps.electrocute, "Electrocutes"),
                    (caps.ignite, "Ignites"),
                    (caps.armour_break, "Breaks armour"),
                    (caps.poison, "Poisons"),
                    (caps.bleed, "Causes bleeding"),
                ]
                .into_iter()
                .filter(|x| x.0)
                .map(|x| pill(x.1, Tone::Violet)),
            );
        let mut sits = col().gap_1();
        for si in &cb.situations {
            let var = si.var.clone();
            let auto = si.auto;
            let on_ = si.on;
            let effect = si.flipped.as_ref().map(|f| delta(f, &cb.base)).filter(|d| d.dps_pct.abs() >= 0.5 || d.ehp_pct.abs() >= 0.5);
            sits = sits.child(
                row()
                    .justify_between()
                    .py_1()
                    .child(
                        row()
                            .child(Switch::new(SharedString::from(format!("sit-{}", si.var))).cursor_pointer().checked(si.on).on_click(on(&store, move |s, cx| s.toggle_situation(&var, !on_, auto, cx))))
                            .child(text(si.label.clone()))
                            .when(si.your_build, |r| r.child(pill("your build does this", Tone::Teal)))
                            .when(si.overridden, |r| r.child(pill("changed by you", Tone::Yellow))),
                    )
                    .children(effect.map(|d| muted(format!("if {}: {}", if si.on { "not" } else { "it were" }, impact_text(&d))))),
            );
        }
        let mut probes: Vec<(String, Delta)> = cb.probes.iter().map(|p| (p.line.clone(), delta(&p.stats, &cb.probe_base))).collect();
        probes.sort_by(|a, b| b.1.value.partial_cmp(&a.1.value).unwrap());
        let probe_list = col().gap_1().children(probes.into_iter().take(14).map(|(l, d)| {
            row().justify_between().child(text(tidy(&l))).child(impact_pills(&d))
        }));
        let ail = &cb.profile.ailments;
        col()
            .gap_4()
            .child(card().child(row().justify_between().child(title("What kind of fight?")).child(modes)).child(muted("All damage and tankiness numbers in the app use this. Clearing assumes normal monsters; bosses have more life, resist ailments and hit harder.")))
            .child(card().child(title(format!("Your main skill: {}", cb.profile.skill.clone().unwrap_or("?".into())))).child(what).children(ail.get("HitChance").map(|h| muted(format!("Hit chance {:.0}%", h)))))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_3()
                    .child(metric("Damage · clearing", fmt_num(Some(dps_of(&cb.clear)), 0), Some(("normal monsters".into(), Tone::Gray)), Ico::Swords, Tone::Gold))
                    .child(metric("Damage · boss", fmt_num(Some(dps_of(&cb.boss)), 0), Some((format!("{:.0}% of clearing", dps_of(&cb.boss) / dps_of(&cb.clear).max(1.0) * 100.0), Tone::Gray)), Ico::Crosshair, Tone::Red))
                    .child(metric("Tankiness · clearing", fmt_num(Some(ehp_of(&cb.clear)), 0), Some(("effective hit points".into(), Tone::Gray)), Ico::Shield, Tone::Blue))
                    .child(metric("Tankiness · boss", fmt_num(Some(ehp_of(&cb.boss)), 0), Some(("against boss hits".into(), Tone::Gray)), Ico::Shield, Tone::Violet)),
            )
            .child(card().child(title("Conditions")).child(muted("What's true in the fight. Ones your build causes are switched on automatically — flip them to see what they're worth.")).child(sits))
            .child(card().child(title("What each stat would give you")).child(muted("Path of Building adds one roll of each stat to your character and measures the change.")).child(probe_list))
            .into_any_element()
    }

    // ───────── Gear ─────────
    pub fn gear_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let you = a.you();
        let shop = self.shop_card(cx);
        let uniq = self.uniques_card(cx);
        let values = slot_values(&a);
        let s = self.store.read(cx);
        let store = self.store.clone();
        let trade_busy = s.trade_busy.clone();
        let slot_finds = s.slot_finds.clone();
        let slot_busy = s.slot_busy.clone();
        let shop_budget = s.st.shop_budget.max(1.0);
        let ssf = s.ssf_mode();
        let slot_art: std::collections::HashMap<&str, Option<std::path::PathBuf>> = SLOTS
            .iter()
            .map(|sl| (*sl, you.details.items.get(*sl).and_then(|it| s.art_for(&[it.summary.display_name().as_str(), it.summary.base_name.as_str()]))))
            .collect();
        let sv = stat_values(&a);
        let mut weights = card()
            .child(h2("What each stat is worth to you"))
            .child(muted(format!("One good roll at level {} of each stat, measured on your character by Path of Building. Higher up = prefer it when choosing between items.", you.state.level)));
        let top = sv.iter().map(|x| x.1.value).fold(0.0_f64, f64::max).max(1e-9);
        let mut list_ = col().gap_0();
        for (i, (v, d)) in sv.iter().filter(|x| x.1.value > 0.001).take(10).enumerate() {
            let slots: Vec<String> = v.slots.iter().map(|x| slot_name(x)).collect();
            list_ = list_.child(
                row()
                    .gap_4()
                    .py_2p5()
                    .when(i > 0, |r| r.border_t_1().border_color(c(BORDER)))
                    .child(col().gap_0p5().flex_1().min_w_0().child(text(v.roll_text.clone())).when(!slots.is_empty(), |c_| c_.child(div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("Rolls on {}", list(&slots))))))
                    .child(value_bar((d.value / top) as f32, 140.))
                    .child(div().w(px(170.)).flex().justify_end().text_sm().font_weight(FontWeight::MEDIUM).text_color(tone(Tone::Green)).child(phrases(d, true).0.join(", "))),
            );
        }
        weights = weights.child(list_);
        let out = col().gap_4().child(shop).child(uniq);
        let mut out = out.child(col().gap_1().child(h2("Your slots")).child(muted(format!(
            "\"Look for\" is what a normal rare at level {} would roll for your build, measured by Path of Building.",
            you.state.level
        ))));
        for slot in SLOTS {
            let cur = you.details.items.get(slot);
            let sv = values.iter().find(|v| v.slot == slot);
            let eng = a.items.as_ref().and_then(|i| i.slots.get(slot));
            let plan_item = a.divergence.as_ref().and_then(|d| d.plan_items.get(slot));
            if cur.is_none() && eng.and_then(|e| e.ideal.as_ref()).is_none() {
                continue;
            }
            let (rl, rt) = gear_rating(sv.and_then(|v| v.upgrade.as_ref().map(|u| u.value)), cur.is_some());
            let expanded = self.expanded.contains(slot);
            let slot_s = slot.to_string();

            // header: slot, rating, and the one number that matters
            let upgrade = sv.and_then(|v| v.upgrade.clone()).filter(|u| u.value > 0.01);
            let mut cardx = card().gap_4().child(
                col()
                    .gap_1()
                    .child(row().gap_3().child(art_tile(slot_art.get(slot).cloned().flatten(), slot_icon(slot), 40.)).child(div().min_w_0().text_base().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(cap(&slot_name(slot)))).child(pill(rl, rt)))
                    .children(upgrade.map(|u| row().items_start().pl(px(52.)).child(div().flex_none().text_sm().text_color(c(FAINT)).child("A good rare would give")).child(impact_pills(&u).flex_1().min_w_0()))),
            );

            // two columns: what you wear | what to look for
            let wearing = col()
                .flex_1().min_w_0()
                .min_w_0()
                .gap_2()
                .child(eyebrow("You wear"))
                .child(match cur {
                    Some(it) => col()
                        .gap_1()
                        .id(SharedString::from(format!("cur-{slot}")))
                        .cursor_pointer()
                        .child(item_line(&it.summary))
                        .child(div().min_w_0().text_xs().text_color(c(FAINT)).child(if expanded { "Hide mods" } else { "Show mods" }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.expanded.remove(&slot_s) {
                                this.expanded.insert(slot_s.clone());
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                    None => div().text_sm().text_color(c(FAINT)).child("Nothing equipped").into_any_element(),
                })
                .when(expanded, |c_| match cur {
                    Some(it) => c_.child(col().gap_1().children(it.summary.lines.iter().map(|l| {
                        div().min_w_0().text_sm().text_color(if l.kind == "explicit" { c(MUTED) } else { c(FAINT) }).child(if l.kind == "explicit" { l.text.clone() } else { format!("{} ({})", l.text, l.kind) })
                    }))),
                    None => c_,
                })
                .children(crate::uniqueloss::for_slot(&a, slot).map(|l| loss_block(&l, "What its unique mods give you".into())));
            let look_for = eng.and_then(|e| e.ideal.as_ref()).map(|ideal| {
                col()
                    .flex_1().min_w_0()
                    .min_w_0()
                    .gap_2()
                    .child(eyebrow("Look for"))
                    .child(row().child(div().min_w_0().text_sm().font_weight(FontWeight::MEDIUM).text_color(tone(Tone::Yellow)).child(ideal.base.n.clone())).child(div().text_xs().text_color(c(FAINT)).child(format!("level {}", ideal.base.req_level))))
                    .child(col().gap_1().children(ideal.affixes.iter().map(|x| {
                        row().gap_3().child(div().w(px(46.)).flex_none().text_xs().text_color(c(FAINT)).child(if x.ty == "Prefix" || x.affix == "P" { "Prefix" } else { "Suffix" })).child(div().min_w_0().text_sm().text_color(c(MUTED)).child(tidy(&x.text)))
                    })))
            });
            cardx = cardx.child(row().items_start().gap_8().child(wearing).children(look_for));

            // how to improve: plain bullet list
            if let Some(e) = eng {
                let tips: Vec<String> = e.craft.iter().chain(e.notes.iter()).cloned().collect();
                if !tips.is_empty() || !e.runes.is_empty() {
                    let bullet = |t: String| row().items_start().gap_2().child(div().mt(px(8.)).size(px(4.)).rounded_full().bg(c(FAINT)).flex_none()).child(div().flex_1().min_w_0().text_sm().text_color(c(MUTED)).child(t));
                    let runes_mentioned = tips.iter().any(|t| t.to_lowercase().contains("rune"));
                    cardx = cardx.child(
                        col()
                            .gap_1p5()
                            .pt_3()
                            .border_t_1()
                            .border_color(c(BORDER))
                            .child(eyebrow("Improve it"))
                            .children(tips.into_iter().map(bullet))
                            .when(!e.runes.is_empty() && !runes_mentioned, |c_| c_.child(bullet(format!("Runes that fit: {}", list(&e.runes.iter().take(3).map(|r| format!("{} ({})", r.name, r.text)).collect::<Vec<_>>()))))),
                    );
                }
                // actions
                let mut actions = row().gap_2();
                if e.ideal.is_some() && !ssf {
                    let sl = slot.to_string();
                    let sl2 = slot.to_string();
                    let busy_here = slot_busy.as_deref() == Some(slot);
                    actions = actions
                        .child(
                            Button::new(SharedString::from(format!("find-{slot}"))).cursor_pointer()
                                .small()
                                .outline()
                                .icon(Ico::ShoppingCart)
                                .label(if busy_here { "Searching…".to_string() } else { format!("Find upgrades ≤ {} ex", trim_num(shop_budget)) })
                                .tooltip("Searches the trade site for this slot and tries each listing on your character with Path of Building — no browser needed. Budget: the Shopping list's.")
                                .loading(busy_here)
                                .disabled(slot_busy.is_some()).when(slot_busy.is_some(), |b| b.cursor_not_allowed())
                                .on_click(on(&store, move |s, cx| s.find_slot_upgrades(sl2.clone(), cx))),
                        )
                        .child(
                            Button::new(SharedString::from(format!("trade-{slot}"))).cursor_pointer()
                                .small()
                                .ghost()
                                .icon(Ico::ExternalLink)
                                .label("Open trade site")
                                .tooltip("Opens the trade site in your browser, ranked by what each stat is worth to your build (weighted search — needs you logged in on the site)")
                                .loading(trade_busy.as_deref() == Some(slot))
                                .on_click(on(&store, move |s, cx| s.open_trade(sl.clone(), cx))),
                        );
                }
                if !e.regex.is_empty() {
                    let rx = e.regex.clone();
                    actions = actions.child(
                        Button::new(SharedString::from(format!("cp-{slot}"))).cursor_pointer()
                            .small()
                            .ghost()
                            .label("Copy vendor search")
                            .tooltip(format!("Paste into a vendor's search box to highlight matches: {}", e.regex))
                            .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(rx.clone()))),
                    );
                }
                cardx = cardx.child(actions);
                if slot_busy.as_deref() == Some(slot) {
                    cardx = cardx.child(row().gap_2().child(Spinner::new().small()).child(muted("Searching the trade site and trying each listing on your character…")));
                }
                match slot_finds.get(slot) {
                    Some(Err(e)) => cardx = cardx.child(div().min_w_0().text_sm().text_color(tone(Tone::Orange)).child(e.clone())),
                    Some(Ok(f)) => {
                        // buying replaces a unique: the gains above leave out its skills and unmeasured effects
                        if let Some(line) = crate::uniqueloss::for_slot(&a, slot).filter(|_| !f.buys.is_empty()).and_then(|l| crate::uniqueloss::summary(&l)) {
                            cardx = cardx.child(row().items_start().gap_2().child(icon(Ico::CircleAlert, 14., tone(Tone::Orange))).child(div().flex_1().min_w_0().text_sm().text_color(tone(Tone::Orange)).child(line)));
                        }
                        cardx = cardx.child(slot_find_list(f, slot, &store, s.session_present))
                    }
                    None => {}
                }
            }
            if let Some(p) = plan_item {
                let d = delta(&p.stats, &p.base);
                let usable = p.item.req.level <= you.state.level;
                cardx = cardx.child(
                    row()
                        .flex_wrap()
                        .px_3()
                        .py_2()
                        .rounded(px(R_CTRL))
                        .bg(c(PANEL2))
                        .child(div().text_xs().text_color(c(FAINT)).child("The build uses"))
                        .child(item_line(&p.item))
                        .child(div().text_xs().text_color(c(FAINT)).child(if usable { format!("level {}", p.item.req.level) } else { format!("for later · level {}", p.item.req.level) }))
                        .when(usable && d.value.abs() > 0.01, |r| r.child(impact_pills(&d))),
                );
            }
            out = out.child(cardx);
        }
        if !sv.is_empty() {
            out = out.child(div().pt_4().child(weights));
        }
        if let Some(p) = &a.plan {
            if !p.extra.is_empty() {
                out = out.child(card().child(title("Other items the guide mentions")).children(p.extra.iter().map(|x| row().child(div().min_w_0().text_sm().text_color(c(rarity_hex(&x.rarity))).child(x.name.clone())).children(x.note.clone().map(muted)))));
            }
        }
        out = out.child(self.utility_card(&a, cx)).child(self.swap_card(&a, cx));
        out.into_any_element()
    }

    /// Charms and flasks: what you run, the charm slots you have, charms against what threatens you, bigger flasks.
    /// Shopping list: what to buy on trade with your budget, ranked by gain per Exalted Orb.
    fn shop_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.store.read(cx);
        let store = self.store.clone();
        if s.ssf_mode() {
            return div().into_any_element();
        }
        let budget = s.st.shop_budget;
        let mut chips = row().gap_1();
        for b in [5.0, 10.0, 25.0, 50.0, 100.0] {
            let sel = (budget - b).abs() < 0.01;
            chips = chips.child(
                Button::new(SharedString::from(format!("budget-{b}"))).cursor_pointer()
                    .xsmall()
                    .when(sel, |x| x.primary())
                    .when(!sel, |x| x.ghost())
                    .label(format!("{b:.0}"))
                    .on_click(on(&store, move |s, cx| {
                        s.st.shop_budget = b;
                        s.save(cx);
                    })),
            );
        }
        let mut cardx = card()
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .gap_3()
                    .child(row().gap_3().child(icon(Ico::Coins, 18., c(GOLD))).child(col().gap_0p5().child(h2("Shopping list")).child(muted("Upgrades listed on trade now, tried on your character — best gain per Exalted Orb first."))))
                    .child(
                        row()
                            .gap_2()
                            .child(div().text_xs().text_color(c(FAINT)).child("Budget"))
                            .child(chips)
                            .child(div().text_xs().text_color(c(FAINT)).child("Exalted"))
                            .child(Button::new("shop-go").cursor_pointer().small().primary().icon(Ico::ShoppingCart).label(if s.shop_busy { "Searching…" } else { "Find buys" }).disabled(s.shop_busy).when(s.shop_busy, |b| b.cursor_not_allowed()).on_click(on(&store, |s, cx| s.find_buys(cx)))),
                    ),
            );
        if s.shop_busy {
            cardx = cardx.child(row().gap_2().child(Spinner::new().small()).child(muted("Searching the trade site slot by slot and testing listings with Path of Building — about a minute.")));
        }
        match &s.shop {
            Some(Err(e)) => cardx = cardx.child(div().min_w_0().text_sm().text_color(tone(Tone::Orange)).child(e.clone())),
            Some(Ok(p)) => {
                if p.best.is_empty() {
                    cardx = cardx.child(muted(format!("No upgrades under {:.0} Exalted in the {} slots searched. Try a bigger budget.", p.budget, p.searched.len())));
                } else {
                    let spent: f64 = p.pick.iter().map(|b| b.price).sum();
                    cardx = cardx.child(
                        div()
                            .text_sm()
                            .text_color(c(TEXT))
                            .child(format!("With {:.0} Exalted: buy {} for {} Exalted in total.", p.budget, list(&p.pick.iter().map(|b| slot_name(&b.slot)).collect::<Vec<_>>()), trim_num(spent))),
                    );
                    let mut rows = col().gap_0();
                    for (i, b) in p.best.iter().enumerate() {
                        let picked = p.pick.iter().any(|x| x.slot == b.slot);
                        rows = rows.child(
                            row()
                                .gap_3()
                                .py_2p5()
                                .when(i > 0, |r| r.border_t_1().border_color(c(BORDER)))
                                .child(div().w(px(18.)).flex_none().child(if picked { icon(Ico::CircleCheck, 15., tone(Tone::Green)).into_any_element() } else { div().into_any_element() }))
                                .child(div().w(px(96.)).flex_none().text_xs().text_color(c(FAINT)).child(cap(&slot_name(&b.slot))))
                                .child(col().gap_0p5().flex_1().min_w_0().child(div().min_w_0().text_sm().font_weight(FontWeight::MEDIUM).text_color(c(TEXT)).child(b.name.clone())).child(div().min_w_0().text_xs().text_color(tone(Tone::Green)).child(b.impact.clone())))
                                .child(div().flex_none().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(GOLD)).child(format!("{} ex", trim_num(b.price))))
                                .child(seller_actions(&store, b, &format!("sl-{i}"), s.session_present)),
                        );
                    }
                    cardx = cardx.child(rows);
                }
                if !p.nothing.is_empty() {
                    cardx = cardx.child(div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("Nothing better under budget for: {}.", list(&p.nothing.iter().map(|x| slot_name(x)).collect::<Vec<_>>()))));
                }
            }
            None => {}
        }
        cardx.into_any_element()
    }

    /// Uniques you can wear now that beat what you have, best first, with trade prices.
    fn uniques_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.store.read(cx);
        let store = self.store.clone();
        let ssf = s.ssf_mode();
        let mut cardx = card().child(
            row()
                .justify_between()
                .gap_3()
                .child(row().gap_3().child(icon(Ico::Crown, 18., tone(Tone::Orange))).child(col().gap_0p5().child(h2("Uniques worth getting")).child(muted(if ssf { "Every unique you can wear now, tried on your character — the ones to look out for." } else { "Every unique you can wear now, tried on your character — the upgrades, with their typical price (poe.ninja)." }))))
                .child(Button::new("uniq-go").cursor_pointer().small().outline().icon(Ico::Crown).label(if s.uniques_busy { "Trying uniques…" } else { "Find uniques" }).disabled(s.uniques_busy).when(s.uniques_busy, |b| b.cursor_not_allowed()).on_click(on(&store, |s, cx| s.find_uniques(cx)))),
        );
        if s.uniques_busy {
            cardx = cardx.child(row().gap_2().child(Spinner::new().small()).child(muted("Path of Building is trying each unique in your gear…")));
        }
        match &s.uniques {
            Some(Err(e)) => cardx = cardx.child(div().min_w_0().text_sm().text_color(tone(Tone::Orange)).child(e.clone())),
            Some(Ok(list)) if list.is_empty() => cardx = cardx.child(muted("No unique you can wear yet beats your gear.")),
            Some(Ok(list)) => {
                let mut rows = col().gap_0();
                for (i, u) in list.iter().enumerate() {
                    let url = u.url.clone();
                    rows = rows.child(
                        row()
                            .gap_3()
                            .py_2p5()
                            .when(i > 0, |r| r.border_t_1().border_color(c(BORDER)))
                            .child(div().w(px(96.)).flex_none().text_xs().text_color(c(FAINT)).child(cap(&slot_name(&u.slot))))
                            .child(col().gap_0p5().flex_1().min_w_0().child(row().child(div().min_w_0().text_sm().font_weight(FontWeight::MEDIUM).text_color(tone(Tone::Orange)).child(u.name.clone())).child(div().min_w_0().text_xs().text_color(c(FAINT)).child(if u.req > 0.0 { format!("{} · level {}", u.base, u.req) } else { format!("{} · any level", u.base) }))).child(div().min_w_0().text_xs().text_color(tone(Tone::Green)).child(u.impact.clone())))
                            .when(!ssf, |r| {
                                r.child(div().flex_none().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(GOLD)).child(match &u.price {
                                    Some((a, cur)) => format!("≈ {} {}", trim_num(*a), crate::trade::currency_name(cur)),
                                    None if u.url.is_some() => "not listed".into(),
                                    None => String::new(),
                                }))
                            })
                            .when_some(url, |r, url| r.child(Button::new(SharedString::from(format!("ut-{i}"))).cursor_pointer().xsmall().ghost().icon(Ico::ExternalLink).tooltip("Open on the trade site").on_click(move |_, _, cx| cx.open_url(&url)))),
                    );
                }
                cardx = cardx.child(rows);
            }
            None => {}
        }
        cardx.into_any_element()
    }

    fn utility_card(&self, a: &Analysis, cx: &mut Context<Self>) -> AnyElement {
        let s = self.store.read(cx);
        let Some(misc) = s.misc.clone() else {
            return div().into_any_element();
        };
        let Some(u) = crate::extras::utility_advice(a, &misc, s.rewards_done().contains("a2-relics") as usize) else {
            return card().child(h2("Charms and flasks")).child(muted("Connect your PoE account (Setup) to see the charms and flasks you have equipped.")).into_any_element();
        };
        let tile = |e: &crate::extras::Equipped| {
            row()
                .items_start()
                .gap_3()
                .w(px(340.))
                .child(art_tile(s.art_for(&[e.name.as_str(), e.base.as_str()]), Ico::FlaskConical, 34.))
                .child(col().flex_1().min_w_0().gap_0p5().child(div().min_w_0().text_sm().text_color(c(TEXT)).child(e.name.clone())).children(e.mods.iter().take(3).map(|m| div().min_w_0().text_xs().text_color(c(MUTED)).child(m.clone()))))
        };
        let used = u.charms.len();
        let slots_txt = match (u.charm_slots, u.belt_slots) {
            (Some(n), Some(b)) if n > b => format!("{used} of {n} charm slots used ({b} from your belt, {} from the campaign)", n - b),
            (Some(n), _) => format!("{used} of {n} charm slot{} used (your belt)", if n == 1 { "" } else { "s" }),
            _ => format!("{used} charm{} equipped", if used == 1 { "" } else { "s" }),
        };
        let mut d = card()
            .child(col().gap_0p5().child(h2("Charms and flasks")).child(muted("Charms fire by themselves when something bad happens to you; flasks are your emergency heal.")))
            .child(div().flex().flex_row().flex_wrap().gap_4().children(u.flasks.iter().map(tile)).children(u.charms.iter().map(tile)))
            .child(row().child(icon(Ico::Hexagon, 14., c(FAINT))).child(muted(slots_txt)));
        if u.charm_slots.map_or(false, |n| used < n) {
            d = d.child(row().child(icon(Ico::CircleAlert, 14., tone(Tone::Orange))).child(text(format!("{} empty charm slot{} — a charm there is free protection.", u.charm_slots.unwrap() - used, if u.charm_slots.unwrap() - used == 1 { "" } else { "s" }))));
        }
        if !u.suggest.is_empty() {
            d = d.child(col().gap_2().pt_2().border_t_1().border_color(c(BORDER)).child(eyebrow("Charms worth running")).children(u.suggest.iter().map(|(n, what, why)| {
                row().items_start().gap_3().child(div().w(px(150.)).flex_none().text_sm().text_color(c(TEXT)).child(n.clone())).child(col().flex_1().min_w_0().gap_0p5().child(div().min_w_0().text_sm().text_color(c(MUTED)).child(crate::assess::cap(why))).child(div().min_w_0().text_xs().text_color(c(FAINT)).child(what.clone())))
            })));
        }
        if !u.flask_upgrades.is_empty() {
            d = d.child(col().gap_2().pt_2().border_t_1().border_color(c(BORDER)).child(eyebrow("Bigger flasks you can use")).children(u.flask_upgrades.iter().map(|(have, better, why)| {
                row().gap_2().child(div().min_w_0().text_sm().text_color(c(MUTED)).child(have.clone())).child(icon(Ico::ArrowRight, 13., c(FAINT))).child(div().min_w_0().text_sm().text_color(tone(Tone::Green)).child(better.clone())).child(muted(format!("— {why}")))
            })));
        }
        d.into_any_element()
    }

    /// The second weapon set (switch with X in game).
    fn swap_card(&self, a: &Analysis, cx: &mut Context<Self>) -> AnyElement {
        let s = self.store.read(cx);
        let sw = crate::extras::swap_set(a);
        if sw.items.is_empty() && sw.plan.is_empty() {
            return div().into_any_element();
        }
        let mut d = card().child(col().gap_0p5().child(h2("Weapon swap")).child(muted("Your second weapon set — skills set to use it switch to it automatically.")));
        if sw.items.is_empty() {
            d = d.child(row().child(icon(Ico::CircleAlert, 14., tone(Tone::Orange))).child(text("Your second weapon set is empty.")));
        }
        for (slot, name, base) in &sw.items {
            d = d.child(row().gap_3().child(art_tile(s.art_for(&[name.as_str(), base.as_str()]), Ico::ArrowLeftRight, 34.)).child(col().gap_0p5().child(div().min_w_0().text_sm().text_color(c(TEXT)).child(name.clone())).child(div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("{slot} · {base}")))));
        }
        if !sw.plan.is_empty() {
            d = d.child(col().gap_1().pt_2().border_t_1().border_color(c(BORDER)).child(eyebrow("The build's swap set")).children(sw.plan.iter().map(|(slot, name)| row().child(div().w(px(90.)).text_xs().text_color(c(FAINT)).child(slot.clone())).child(text(name.clone())))));
        }
        d.into_any_element()
    }

    // ───────── Skills ─────────
    pub fn skills_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let you = a.you();
        let mut out = col().gap_6();

        // 1. Your skills — one row per skill: gem + level on the left, its supports as plain text on the right.
        let sockets: std::collections::HashMap<&str, (usize, usize)> =
            a.divergence.as_ref().map(|d| d.skills.iter().filter_map(|s| s.slots.map(|n| (s.skill.as_str(), (s.used, n)))).collect()).unwrap_or_default();
        let st_ = self.store.read(cx);
        let gem_art = |n: &str| st_.art_for(&[n]);
        let groups: Vec<_> = you.details.groups.iter().filter(|g| g.gems.iter().any(|x| !x.name.trim().is_empty())).collect();
        let mut rows = col().gap_0();
        for (i, g) in groups.iter().enumerate() {
            let active = g.gems.iter().find(|x| !x.support && !x.name.trim().is_empty()).or(g.gems.iter().find(|x| !x.name.trim().is_empty())).unwrap();
            let supports: Vec<&crate::model::Gem> = g.gems.iter().filter(|x| x.support).collect();
            let sock = sockets.get(active.name.as_str()).copied();
            rows = rows.child(
                row()
                    .items_start()
                    .gap_6()
                    .py_3()
                    .when(i > 0, |r| r.border_t_1().border_color(c(BORDER)))
                    .child(art_tile(gem_art(&active.name), Ico::Sparkles, 40.))
                    .child(
                        col()
                            .gap_0p5()
                            .w(px(200.))
                            .flex_none()
                            .child(row().child(div().min_w_0().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(active.name.clone())).when(g.main, |r| r.child(pill("Main", Tone::Gold))))
                            .child(
                                row()
                                    .gap_1p5()
                                    .child(div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("Level {}", active.level)))
                                    .when(active.can_level(), |r| r.child(div().min_w_0().text_xs().text_color(tone(Tone::Yellow)).child(format!("→ {} available", active.max_level.unwrap_or(active.level)))))
                                    .when(g.from_item, |r| r.child(div().text_xs().text_color(c(FAINT)).child("· from an item"))),
                            ),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .children(if supports.is_empty() {
                                vec![div().text_sm().text_color(c(FAINT)).child("No supports")]
                            } else {
                                supports
                                    .iter()
                                    .map(|x| row().gap_2().child(art_tile(gem_art(&x.name), Ico::Hexagon, 22.)).child(div().min_w_0().text_sm().text_color(c(MUTED)).child(x.name.clone())))
                                    .collect()
                            })
                            .children(sock.map(|(u, n)| div().text_xs().text_color(if u < n { tone(Tone::Orange) } else { c(FAINT) }).child(format!("{u} of {n} sockets used")))),
                    ),
            );
        }
        out = out.child(col().gap_3().child(h2("Your skills")).child(card().py_1().child(rows)));

        // 2. Supports for the main skill — current vs recommended, one clear result line, then the ranking.
        if let Some(sp) = a.divergence.as_ref().and_then(|d| d.support_plan.as_ref()) {
            let d = delta(&sp.after, &sp.before);
            let changed = !sp.add.is_empty();
            let mut vals: Vec<(&String, &f64)> = sp.values.iter().collect();
            vals.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap());
            let list_col = |label: &str, items: &[String], mark: &dyn Fn(&String) -> Option<(&'static str, Tone)>| {
                col().flex_1().min_w_0().gap_1p5().child(eyebrow(label.to_string())).children(items.iter().map(|x| {
                    let m = mark(x);
                    row()
                        .gap_2()
                        .child(div().w(px(14.)).text_sm().font_weight(FontWeight::SEMIBOLD).text_color(m.map(|m| tone(m.1)).unwrap_or(c(FAINT))).child(m.map(|m| m.0).unwrap_or("·")))
                        .child(div().min_w_0().text_sm().text_color(if m.is_some() { c(TEXT) } else { c(MUTED) }).child(x.clone()))
                }))
            };
            let top = vals.iter().map(|x| *x.1).fold(0.0_f64, f64::max).max(1e-9);
            let ranking = col().gap_2().children(vals.into_iter().map(move |(n, v)| {
                let v = *v;
                row()
                    .gap_4()
                    .child(div().flex_1().min_w_0().text_sm().text_color(c(TEXT)).child(n.clone()))
                    .child(value_bar((v.max(0.0) / top) as f32, 180.))
                    .child(div().w(px(64.)).flex().justify_end().text_sm().text_color(if v > 0.0005 { tone(Tone::Green) } else { c(FAINT) }).child(format!("{:+.1}%", v * 100.0)))
            }));
            out = out.child(
                col().gap_3().child(row().justify_between().child(h2(format!("Supports for {}", sp.skill))).child(muted(format!("{} support socket{}{}", sp.slots, if sp.slots == 1 { "" } else { "s" }, if sp.sockets_known { "" } else { " (estimated)" })))).child(
                    card()
                        .gap_5()
                        .child(
                            row()
                                .items_start()
                                .gap_8()
                                .child(list_col("You use", &sp.current, &|x| sp.remove.contains(x).then_some(("−", Tone::Red))))
                                .child(list_col("Best for your sockets", &sp.recommended, &|x| sp.add.contains(x).then_some(("+", Tone::Green)))),
                        )
                        .child(if changed {
                            div().px_3().py_2().rounded(px(R_CTRL)).bg(ca(tone_hex(Tone::Green), 0.08)).child(row().child(icon(Ico::TrendingUp, 16., tone(Tone::Green))).child(text("Swapping gives")).child(impact_pills(&d))).into_any_element()
                        } else {
                            row().child(icon(Ico::CircleCheck, 16., tone(Tone::Green))).child(text("Your supports are already the best fit for your sockets.")).into_any_element()
                        })
                        .child(div().h(px(1.)).bg(c(BORDER)))
                        .child(col().gap_3().child(eyebrow("What each support adds to this skill")).child(ranking))
                        .when(!sp.later.is_empty(), |c_| c_.child(div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("Unlocks later: {}", list(&sp.later.iter().map(|x| format!("{} (level {})", x.name, x.level)).collect::<Vec<_>>()))))),
                ),
            );
        }

        // 3. Gems to level — a tidy two-column list and one impact line.
        if let Some(g) = a.gem_level_impact.as_ref().filter(|g| g.error.is_none()) {
            let d = delta(&g.after, &g.before);
            let under: Vec<(String, u32, u32)> = you.details.groups.iter().flat_map(|g| g.gems.iter()).filter(|x| x.can_level()).map(|x| (x.name.clone(), x.level as u32, x.max_level.unwrap_or(x.level) as u32)).collect();
            if !under.is_empty() {
                let mut grid = div().flex().flex_row().flex_wrap().gap_x_8().gap_y_2();
                for (n, from, to) in under {
                    grid = grid.child(row().w(px(300.)).justify_between().child(div().min_w_0().text_sm().text_color(c(TEXT)).child(n)).child(div().min_w_0().text_sm().text_color(c(MUTED)).child(format!("{from} → {to}"))));
                }
                out = out.child(
                    col().gap_3().child(h2("Gems you can level up")).child(
                        card()
                            .child(muted("Level them at a gem vendor or with uncut gems — they're held back by your character level or currency only."))
                            .child(grid)
                            .child(row().pt_1().child(div().text_xs().text_color(c(FAINT)).child("Main skill at its max level:")).child(impact_pills(&d))),
                    ),
                );
            }
        }

        // 4. Compared with the build — plain sentences, colour only on what needs doing.
        if let Some(dv) = &a.divergence {
            let mut rows = col().gap_0();
            for (i, sk) in dv.skills.iter().enumerate() {
                let line = |label: &str, value: String, tn: Option<Tone>| {
                    row().items_start().gap_3().child(div().w(px(200.)).flex_none().text_xs().text_color(c(FAINT)).pt(px(2.)).child(label.to_string())).child(div().flex_1().min_w_0().text_sm().text_color(tn.map(tone).unwrap_or(c(MUTED))).child(value))
                };
                let mut r = col()
                    .gap_1p5()
                    .py_3()
                    .when(i > 0, |r| r.border_t_1().border_color(c(BORDER)))
                    .child(
                        row()
                            .child(div().min_w_0().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(sk.skill.clone()))
                            .when(sk.in_plan_main, |r| r.child(pill("Build's main skill", Tone::Gold)))
                            .child(div().min_w_0().text_xs().text_color(if sk.have { tone(Tone::Green) } else { tone(Tone::Orange) }).child(if sk.have { "You have it" } else { "Not yet" })),
                    );
                if !sk.tier_upgrades.is_empty() {
                    r = r.child(line("Upgrade to", list(&sk.tier_upgrades.iter().map(|t| format!("{} → {}", t.from, t.to)).collect::<Vec<_>>()), Some(Tone::Green)));
                }
                if !sk.missing_supports.is_empty() {
                    r = r.child(line("Build supports you don't use", list(&sk.missing_supports), Some(Tone::Yellow)));
                }
                if !sk.extra_supports.is_empty() {
                    r = r.child(line("Yours, not in the build", list(&sk.extra_supports), None));
                }
                if !sk.later_supports.is_empty() {
                    r = r.child(line("Comes later", list(&sk.later_supports.iter().map(|x| format!("{} (lv {})", x.name, x.level)).collect::<Vec<_>>()), None));
                }
                rows = rows.child(r);
            }
            let mut c_ = card().py_1().child(rows);
            if !dv.off_plan_skills.is_empty() {
                c_ = c_.child(div().min_w_0().py_3().border_t_1().border_color(c(BORDER)).text_sm().text_color(c(MUTED)).child(format!("You also use (not in the build): {}", list(&dv.off_plan_skills))));
            }
            out = out.child(col().gap_3().child(h2("Compared with the build")).child(c_));
        }
        out.into_any_element()
    }

    // ───────── Passive tree ─────────
    pub fn passives(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let s = self.store.read(cx);
        let mut side = col().gap_3().w(px(340.)).flex_none();
        let tree_view = self.tree_view.clone();
        let nart = |id: i64| s.tree_art.get(&id).map(|x| x.0.clone());
        if let Some(dv) = &a.divergence {
            let mut nexts: Vec<(&crate::model::MissingNode, Delta)> = dv
                .missing_nodes
                .iter()
                .filter(|n| n.path_stats.is_some() && n.path_len.unwrap_or(0.0) > 0.0 && n.node.ascendancy.is_none())
                .map(|n| (n, delta(n.path_stats.as_ref().unwrap(), &dv.base)))
                .collect();
            nexts.sort_by(|x, y| (y.1.value / y.0.path_len.unwrap()).partial_cmp(&(x.1.value / x.0.path_len.unwrap())).unwrap());
            let mut wins = card().child(title("Next wins")).child(muted("Build notables you can reach soonest, best value per point first."));
            for (n, d) in nexts.iter().take(8) {
                let id = n.node.id;
                let tv = tree_view.clone();
                wins = wins.child(
                    col()
                        .id(("win", id as usize))
                        .gap_0()
                        .p_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|d| d.bg(c(PANEL2)))
                        .child(row().items_start().gap_3().child(art_tile(nart(id), Ico::Star, 34.)).child(col().flex_1().min_w_0().gap_0p5().child(row().justify_between().child(text(n.node.name.clone())).child(div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("{} pts", n.path_len.unwrap())))).child(div().min_w_0().text_xs().text_color(tone(Tone::Green)).child(impact_text(d)))))
                        .on_click(move |_, _, cx| tv.update(cx, |t, cx| t.focus(id, cx))),
                );
            }
            side = side.child(wins);
            let (branches, connectors) = refund_plan(&a);
            if !branches.is_empty() || !connectors.is_empty() {
                let mut rf = card().child(title("Off-build passives")).child(muted("Not in the build. Refund the cheap ones and spend the points on the build."));
                for b in &branches {
                    let id = b.id;
                    let tv = tree_view.clone();
                    let cheap = b.loss.value < 0.01;
                    rf = rf.child(
                        col()
                            .id(("ref", id as usize))
                            .gap_0()
                            .p_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|d| d.bg(c(PANEL2)))
                            .child(row().items_start().gap_3().child(art_tile(nart(id), Ico::Star, 34.)).child(col().flex_1().min_w_0().gap_0p5().child(row().justify_between().child(text(b.name.clone())).child(div().min_w_0().text_xs().text_color(if cheap { tone(Tone::Red) } else { tone(Tone::Yellow) }).child(if cheap { "Refund" } else { "Keep for now" }))).child(div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("{} point{} · losing it: {}", b.points, if b.points > 1 { "s" } else { "" }, impact_text(&b.loss))))))
                            .on_click(move |_, _, cx| tv.update(cx, |t, cx| t.focus(id, cx))),
                    );
                }
                for c_ in &connectors {
                    rf = rf.child(muted(format!("{} — path to {}", c_.name, list(&c_.keeps))));
                }
                side = side.child(rf);
            }
            if let Some(rp) = s.misc.as_ref().and_then(|m| crate::extras::respec_plan(&a, m)) {
                let mut card_ = card()
                    .child(title("Respec plan"))
                    .child(muted(format!("Refund these in the passive tree, cheapest loss first — {} gold per point at your level.", gold(rp.gold_per_point))));
                let mut total = 0.0;
                for (i, st) in rp.steps.iter().enumerate() {
                    total += st.gold;
                    let id = st.id;
                    let tv = tree_view.clone();
                    card_ = card_.child(
                        row()
                            .id(("rsp", id as usize))
                            .items_start()
                            .gap_3()
                            .p_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|d| d.bg(c(PANEL2)))
                            .child(div().size(px(20.)).flex_none().rounded_full().bg(c(PANEL2)).flex().items_center().justify_center().text_xs().text_color(c(MUTED)).child(format!("{}", i + 1)))
                            .child(col().flex_1().min_w_0().gap_0p5().child(text(st.name.clone())).child(div().text_xs().text_color(c(FAINT)).child(format!(
                                "{} point{}{} · {} gold · {} so far",
                                st.points,
                                if st.points == 1 { "" } else { "s" },
                                if st.ascendancy_points > 0 { format!(" + {} ascendancy", st.ascendancy_points) } else { String::new() },
                                gold(st.gold),
                                gold(total)
                            ))))
                            .on_click(move |_, _, cx| tv.update(cx, |t, cx| t.focus(id, cx))),
                    );
                }
                card_ = card_.child(row().pt_1().border_t_1().border_color(c(BORDER)).justify_between().child(text(format!("{} points back", rp.points))).child(div().text_sm().text_color(c(GOLD)).child(format!("{} gold", gold(rp.gold)))));
                if !rp.spend.is_empty() {
                    card_ = card_.child(eyebrow("Then spend them on")).children(rp.spend.iter().map(|w| row().justify_between().child(text(w.name.clone())).child(div().min_w_0().text_xs().text_color(tone(Tone::Green)).child(format!("{} pts · {}", w.points, impact_text(&w.gain))))));
                }
                side = side.child(card_);
            }
        } else if let Some(nb) = &a.nearby {
            let mut list_ = card().child(title("Best notables nearby")).child(muted("No target build — these are the strongest notables close to your tree."));
            let mut v: Vec<_> = nb.notables.iter().map(|n| (n, delta(&n.path_stats, &nb.base))).collect();
            v.sort_by(|x, y| (y.1.value / y.0.path_len.max(1.0)).partial_cmp(&(x.1.value / x.0.path_len.max(1.0))).unwrap());
            for (n, d) in v.into_iter().take(10) {
                let id = n.id;
                let tv = tree_view.clone();
                list_ = list_.child(
                    col()
                        .id(("nb", id as usize))
                        .gap_0()
                        .p_1()
                        .cursor_pointer()
                        .hover(|d| d.bg(c(PANEL2)))
                        .child(row().items_start().gap_3().child(art_tile(nart(id), Ico::Star, 34.)).child(col().flex_1().min_w_0().gap_0p5().child(row().justify_between().child(text(n.name.clone())).child(div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("{} pts", n.path_len)))).child(div().min_w_0().text_xs().text_color(tone(Tone::Green)).child(impact_text(&d)))))
                        .on_click(move |_, _, cx| tv.update(cx, |t, cx| t.focus(id, cx))),
                );
            }
            side = side.child(list_);
        }
        let legend = row()
            .flex_wrap()
            .child(row().gap_1().child(dot(Tone::Gold)).child(muted("yours")))
            .child(row().gap_1().child(dot(Tone::Blue)).child(muted("build, not taken")))
            .child(row().gap_1().child(dot(Tone::Green)).child(muted("next wins")))
            .child(row().gap_1().child(dot(Tone::Red)).child(muted("off-build")));
        let tree: AnyElement = if s.tree.is_some() {
            self.tree_view.clone().into_any_element()
        } else {
            row().child(Spinner::new()).child(muted("Loading the passive tree…")).into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_row()
            .gap_3()
            .child(col().flex_1().min_w_0().h_full().child(legend).child(div().flex_1().min_w_0().min_h_0().rounded_md().border_1().border_color(c(BORDER)).overflow_hidden().child(tree)))
            .child(div().id("side").h_full().overflow_y_scroll().child(side))
            .into_any_element()
    }

    // ───────── Stats ─────────
    pub fn stats_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let you = &a.you().state.stats;
        let plan = a.plan.as_ref().map(|p| &p.state.stats);
        let rows: Vec<(&str, String, Option<String>)> = {
            let f = |s: &Stats, k: &str, d: usize| fmt_num(s.get(k), d);
            let pct = |s: &Stats, k: &str| s.get(k).map(|v| format!("{v:.0}%")).unwrap_or("–".into());
            let mut v: Vec<(&str, String, Option<String>)> = vec![
                ("Damage per second", fmt_num(Some(dps_of(you)), 0), plan.map(|p| fmt_num(Some(dps_of(p)), 0))),
                ("Effective HP", fmt_num(Some(ehp_of(you)), 0), plan.map(|p| fmt_num(Some(ehp_of(p)), 0))),
            ];
            for (label, k) in [("Life", "Life"), ("Energy shield", "EnergyShield"), ("Mana", "Mana"), ("Spirit", "Spirit"), ("Spirit left over", "SpiritUnreserved"), ("Armour", "Armour"), ("Evasion", "Evasion"), ("Strength", "Str"), ("Dexterity", "Dex"), ("Intelligence", "Int")] {
                v.push((label, f(you, k, 0), plan.map(|p| f(p, k, 0))));
            }
            for (label, k) in [("Fire resistance", "FireResist"), ("Cold resistance", "ColdResist"), ("Lightning resistance", "LightningResist"), ("Chaos resistance", "ChaosResist"), ("Block chance", "BlockChance"), ("Crit chance", "CritChance"), ("Hit chance", "HitChance")] {
                v.push((label, pct(you, k), plan.map(|p| pct(p, k))));
            }
            v.push(("Movement speed", you.get("EffectiveMovementSpeedMod").map(|m| format!("{:+.0}%", (m - 1.0) * 100.0)).unwrap_or("–".into()), plan.and_then(|p| p.get("EffectiveMovementSpeedMod")).map(|m| format!("{:+.0}%", (m - 1.0) * 100.0))));
            v
        };
        let mut t = card().gap_0().child(row().py_1().border_b_1().border_color(c(BORDER)).child(div().w(px(240.)).child(muted("Stat"))).child(div().w(px(160.)).child(muted("You"))).when(plan.is_some(), |r| r.child(div().w(px(160.)).child(muted("Build (endgame)")))));
        for (l, y, p) in rows {
            t = t.child(row().py_1().border_b_1().border_color(ca(BORDER, 0.5)).child(div().w(px(240.)).child(text(l))).child(div().w(px(160.)).child(title(y))).children(p.map(|p| div().w(px(160.)).child(muted(p)))));
        }
        col().gap_3().child(muted("Calculated by Path of Building in the current fight setting (Combat tab) and act's resistance penalty.")).child(t).into_any_element()
    }

    // ───────── Setup ─────────
    pub fn setup_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.store.read(cx);
        let store = self.store.clone();
        let poe = s.svc.account.poe();
        let connected = poe.refresh_token.is_some();

        // 1. target build
        let plan_input = self.plan_input.clone();
        let plan_card = card()
            .child(h2("1. The build you're following"))
            .child(if s.st.plan_text.is_empty() {
                muted("No build loaded. Without one, you still get gear, gem and passive advice for your own character.").into_any_element()
            } else {
                row()
                    .child(dot(Tone::Green))
                    .child(text(s.analysis.as_ref().and_then(|a| a.plan.as_ref()).map(|p| p.name.clone()).unwrap_or_else(|| if s.st.plan_label.is_empty() { "Build loaded".into() } else { s.st.plan_label.clone() })))
                    .child(Button::new("plan-clear").cursor_pointer().xsmall().ghost().label("Remove").on_click(on(&store, |s, cx| s.set_plan_text(String::new(), String::new(), cx))))
                    .into_any_element()
            })
            .child(row().child(Button::new("plan-file").cursor_pointer().primary().label("Load a .build file…").on_click(on(&store, |s, cx| s.load_build_file(cx)))).child(muted("from the in-game build planner (Documents\\My Games\\Path of Exile 2\\BuildPlanner)")))
            .child(Textarea::new(&self.plan_input).h(px(80.)))
            .child(row().child(Button::new("plan-apply").cursor_pointer().label("Use this code / link").loading(s.plan_busy).on_click({
                let store = store.clone();
                move |_, window, cx| {
                    let t = plan_input.read(cx).value().to_string();
                    plan_input.update(cx, |i, cx| i.set_value("", window, cx));
                    store.update(cx, |s, cx| s.set_plan_text(t, "Path of Building code".into(), cx));
                }
            })));

        // 2. your character
        let mut acc = col().gap_2();
        if connected {
            acc = acc.child(row().child(dot(Tone::Green)).child(text("PoE account connected")).child(Button::new("logout").cursor_pointer().xsmall().ghost().label("Disconnect").on_click(on(&store, |s, cx| s.logout(cx)))));
            if s.chars.is_empty() {
                acc = acc.child(Button::new("chars").cursor_pointer().small().label(if s.chars_busy { "Loading characters…" } else { "Show my characters" }).loading(s.chars_busy).on_click(on(&store, |s, cx| s.load_characters(cx))));
            } else {
                let mut grid = div().flex().flex_row().flex_wrap().gap_2();
                for ch in s.chars.iter().take(24) {
                    let name = ch.name.clone();
                    let selected = poe.character.as_deref() == Some(&ch.name) && s.st.use_account;
                    grid = grid.child(
                        Button::new(SharedString::from(format!("ch-{}", ch.name))).cursor_pointer()
                            .small()
                            .selected(selected)
                            .label(format!("{} · {} {} · {}", ch.name, ch.class, ch.level, ch.league))
                            .on_click(on(&store, move |s, cx| s.pick_character(name.clone(), cx))),
                    );
                }
                acc = acc.child(muted("Pick the character you're playing:")).child(grid);
            }
            if s.st.use_account {
                acc = acc
                    .child(
                        Switch::new("autosync").cursor_pointer()
                            .checked(poe.auto_sync)
                            .label("Update by itself (on level-up, zone changes and every few minutes)")
                            .on_click(on(&store, |s, cx| {
                                let v = !s.svc.account.poe().auto_sync;
                                s.svc.account.set_poe(serde_json::json!({ "autoSync": v }));
                                cx.notify();
                            })),
                    )
                    .children(poe.last_sync.map(|t| muted(format!("Last update {}", ago(t)))))
                    .children(poe.last_error.clone().map(|e| text(e).text_color(tone(Tone::Red))))
                    .children(s.svc.account.blocked_until().map(|t| muted(format!("GGG rate limit — next update possible in {} s", (t - crate::account::now_ms()) / 1000))));
            }
        } else {
            acc = acc
                .child(row().child(Button::new("login").cursor_pointer().primary().label("Connect my PoE account").on_click(on(&store, |s, cx| s.login(cx)))).child(muted("Same login Path of Building uses. Read-only; the token stays on this PC.")))
                .when(s.svc.account.login_pending(), |d| d.child(muted("Waiting for the browser…")));
        }
        let char_input = self.char_input.clone();
        let level_input = self.level_input.clone();
        let mut acts = row().child(muted("Act:"));
        for (v, l) in [("1", "1"), ("2", "2"), ("3", "3"), ("4", "4"), ("5", "5"), ("6", "6"), ("endgame", "Maps")] {
            acts = acts.child(Button::new(SharedString::from(format!("act-{v}"))).cursor_pointer().xsmall().label(l).selected(s.st.act == v).on_click(on(&store, move |s, cx| {
                s.st.act = v.into();
                s.save(cx);
                s.analyze(cx);
            })));
        }
        let char_card = card()
            .child(h2("2. Your character"))
            .child(acc)
            .child(div().h(px(1.)).bg(c(BORDER)))
            .child(muted(if connected { "…or paste a PoB code instead:" } else { "No account? Paste your character's PoB code:" }))
            .child(Textarea::new(&self.char_input).h(px(70.)))
            .child(
                row()
                    .child(Button::new("char-apply").cursor_pointer().small().label("Use this code").on_click({
                        let store = store.clone();
                        move |_, _, cx| {
                            let t = char_input.read(cx).value().to_string();
                            store.update(cx, |s, cx| {
                                s.st.char_text = t;
                                s.st.use_account = false;
                                s.save(cx);
                                s.analyze(cx);
                            });
                        }
                    }))
                    .when(s.st.use_account && !s.st.char_text.is_empty(), |r| r.child(muted("(the account is used while a character is picked)"))),
            )
            .child(acts.child(muted("— later acts lower your resistances")))
            .when(!s.st.use_account, |d| {
                d.child(row().child(muted("Level:")).child(div().w(px(80.)).child(Input::new(&self.level_input))).child(Button::new("lvl").cursor_pointer().xsmall().label("Set").on_click({
                    let store = store.clone();
                    move |_, _, cx| {
                        let v: f64 = level_input.read(cx).value().trim().parse().unwrap_or(1.0);
                        store.update(cx, |s, cx| {
                            s.st.level = v.clamp(1.0, 100.0);
                            s.save(cx);
                            s.analyze(cx);
                        });
                    }
                })))
            })
            .when(!s.st.gear.is_empty(), |d| {
                d.child(row().child(muted(format!("{} pasted item(s) are worn on top of your character.", s.st.gear.len()))).child(Button::new("gear-clear").cursor_pointer().xsmall().ghost().label("Clear").on_click(on(&store, |s, cx| {
                    s.st.gear.clear();
                    s.save(cx);
                    s.analyze(cx);
                }))))
            });

        // 3. optional
        let key_input = self.key_input.clone();
        let log_input = self.log_input.clone();
        let log = s.svc.log.status.lock().unwrap().clone();
        let pob = &s.svc.pob;
        let extras = card()
            .child(h2("3. Optional"))
            .child(title("AI coach (Claude)"))
            .child(muted(format!("Uses your own Anthropic API key ({}). Everything else works without it.", crate::ai::model())))
            .child(
                row()
                    .child(if s.key_present { pill("key saved", Tone::Green) } else { pill("no key", Tone::Gray) })
                    .child(div().w(px(320.)).child(Input::new(&self.key_input)))
                    .child(Button::new("key").cursor_pointer().small().label("Save key").on_click({
                        let store = store.clone();
                        move |_, window, cx| {
                            let k = key_input.read(cx).value().to_string();
                            key_input.update(cx, |i, cx| i.set_value("", window, cx));
                            store.update(cx, |s, cx| s.set_api_key(k, cx));
                        }
                    }))
                    .when(s.key_present, |r| r.child(Button::new("key-rm").cursor_pointer().xsmall().ghost().label("Remove").on_click(on(&store, |s, cx| s.set_api_key(String::new(), cx))))),
            )
            .child(title("Trade site session (one-click whisper and travel)"))
            .child(muted("Lets the app use the trade site's own Whisper and Travel to Hideout buttons, so a found upgrade is one click away. In your browser, open pathofexile.com while logged in → F12 → Application (Chrome/Edge) or Storage (Firefox) → Cookies → www.pathofexile.com → copy the value of POESESSID. It's your login: it stays in config.local.json on this PC and is only sent to pathofexile.com. Logging out on the website ends it."))
            .child({
                let session_input = self.session_input.clone();
                row()
                    .child(if s.session_present { pill("session saved", Tone::Green) } else { pill("not set", Tone::Gray) })
                    .child(div().w(px(320.)).child(Input::new(&self.session_input)))
                    .child(Button::new("sess").cursor_pointer().small().label("Save session").on_click({
                        let store = store.clone();
                        move |_, window, cx| {
                            let v = session_input.read(cx).value().to_string();
                            session_input.update(cx, |i, cx| i.set_value("", window, cx));
                            store.update(cx, |s, cx| s.set_trade_session(v, cx));
                        }
                    }))
                    .when(s.session_present, |r| r.child(Button::new("sess-rm").cursor_pointer().xsmall().ghost().label("Remove").on_click(on(&store, |s, cx| s.set_trade_session(String::new(), cx)))))
            })
            .child(title("Game log"))
            .child(match &log.file {
                Some(f) if log.watching => row().child(dot(Tone::Green)).child(muted(format!("Following {}", f.display()))).into_any_element(),
                _ => row().child(dot(Tone::Orange)).child(muted("Looking for the game's log… (start the game once if it's not found)")).into_any_element(),
            })
            .child(row().child(div().w(px(420.)).child(Input::new(&self.log_input))).child(Button::new("log").cursor_pointer().small().label("Use this file").on_click({
                let store = store.clone();
                move |_, _, cx| {
                    let p = log_input.read(cx).value().to_string();
                    store.update(cx, |s, cx| {
                        s.svc.set_log_path(p.trim());
                        cx.notify();
                    });
                }
            })))
            .child(title("Engine & data"))
            .child(muted(format!(
                "Path of Building {} {}{}",
                crate::paths::pob_version().unwrap_or("?".into()),
                if pob.running() { "· running" } else { "· not running" },
                pob.boot_ms.lock().unwrap().map(|m| format!(" · started in {:.1} s", m as f64 / 1000.0)).unwrap_or_default()
            )))
            .children(pob.last_error.lock().unwrap().clone().map(|e| text(e).text_color(tone(Tone::Red))))
            .child(row().child(muted(if s.data_ready { "Item data loaded." } else { "Item data not loaded yet." })).child(Button::new("data").cursor_pointer().xsmall().label("Rebuild item data from PoB").loading(s.data_busy).on_click(on(&store, |s, cx| s.rebuild_data(cx)))))
            .child(muted("Hotkeys: Ctrl+Shift+Space shows/hides the overlay · Ctrl+Shift+X checks the item on the clipboard."));

        let extras = extras.child(self.update_row(cx));
        let profiles = self.profiles_card(cx);
        let filter = self.filter_card(cx);
        let app = self.app_card(cx);
        col().gap_4().child(plan_card).child(char_card).child(filter).child(profiles).child(extras).child(app).into_any_element()
    }
}

/// "Rare Two-Stone Ring (req 30)"
pub fn item_line(it: &ItemSummary) -> Div {
    row().child(div().min_w_0().text_sm().text_color(c(rarity_hex(&it.rarity))).child(it.display_name())).when(it.base_name != it.display_name() && !it.base_name.is_empty(), |r| r.child(muted(it.base_name.clone())))
}

/// Ranked results of a batch check.
fn bulk_card(b: &super::store::Bulk, s: &Store, store: &Entity<Store>) -> Div {
    let src = match b.source.as_str() {
        "backpack" => "Your backpack",
        "kept" => "Items you kept for later",
        _ => "Pasted items",
    };
    let ups = b.rows.iter().filter(|r| r.kind.map_or(false, |k| k.is_upgrade())).count();
    let mut d = card()
        .gap_0()
        .child(row().justify_between().pb_2().child(col().gap_0p5().child(h2(src)).child(muted(format!("{} item{} checked · {} upgrade{}{}", b.rows.len(), if b.rows.len() == 1 { "" } else { "s" }, ups, if ups == 1 { "" } else { "s" }, if b.failed > 0 { format!(" · {} couldn't be read", b.failed) } else { String::new() })))).child(Button::new("bulk-x").cursor_pointer().xsmall().ghost().label("Clear").on_click(on(store, |s, cx| {
            s.bulk = None;
            cx.notify();
        }))));
    for (i, r) in b.rows.iter().enumerate() {
        let raw = r.raw.clone();
        let (label, tn) = match r.kind {
            Some(k) => (k.code().to_string(), k.text("", 0.0).1),
            None => ("?".into(), Tone::Gray),
        };
        d = d.child(
            row()
                .id(("bulk", i))
                .gap_3()
                .py_2()
                .px_1()
                .border_t_1()
                .border_color(c(BORDER))
                .cursor_pointer()
                .hover(|d| d.bg(c(PANEL2)))
                .child(art_tile(s.art_for(&[r.name.as_str()]), slot_icon(&r.slot), 30.))
                .child(div().w(px(130.)).flex_none().child(pill(label, tn)))
                .child(col().flex_1().min_w_0().gap_0p5().child(div().min_w_0().text_sm().text_color(c(rarity_hex(&r.rarity))).child(r.name.clone())).child(div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("{}{}", if r.slot.is_empty() { String::new() } else { slot_name(&r.slot) }, if r.req_level > 0.0 { format!(" · level {}", r.req_level) } else { String::new() }))))
                .child(div().w(px(330.)).flex_none().text_xs().text_color(if r.value > 0.0 { tone(Tone::Green) } else { c(MUTED) }).child(r.impact.clone()))
                .on_click(on(store, move |s, cx| s.check_item(raw.clone(), false, cx))),
        );
    }
    d
}

/// "Sell it to a vendor…" / "Salvage it…" — shown under "What to do with it" instead of under Crafting.
fn is_vendor_line(l: &str) -> bool {
    l.starts_with("Sell") || l.starts_with("Salvage")
}

/// What to do with a checked item: equip, keep, sell, craft on it or vendor it.
fn decision(ch: &super::store::Check, v: &DropVerdict, ssf: bool) -> (String, Tone, Ico, String) {
    let rarity = ch.compare.item.rarity.as_str();
    let price = ch.price.as_ref().and_then(|p| p.as_ref().ok());
    // the 3rd-cheapest listing is a fairer price than the cheapest (often a typo or bait)
    let typical = price.and_then(|p| p.prices.get(2.min(p.prices.len().saturating_sub(1))).cloned());
    match v.kind {
        VerdictKind::BigUpgrade | VerdictKind::Upgrade => return ("Equip it".into(), Tone::Green, Ico::Shield, "It makes your character stronger right now.".into()),
        VerdictKind::KeepForLater => return (format!("Stash it until level {}", v.req_level), Tone::Blue, Ico::Clock, "The assistant re-checks it when you reach that level.".into()),
        _ => {}
    }
    if let Some((amt, cur)) = &typical {
        if crate::trade::worth_trading(*amt, cur) {
            return ("Sell it on trade".into(), Tone::Gold, Ico::ShoppingCart, format!("Similar items list for about {} {}.", trim_num(*amt), crate::trade::currency_name(cur)));
        }
    }
    let craft_tip = ch.craft.iter().find(|c| !is_vendor_line(c));
    if let Some(t) = craft_tip {
        return ("Craft on it".into(), Tone::Violet, Ico::Hammer, t.clone());
    }
    if ssf {
        return ("Salvage or vendor it".into(), Tone::Gray, Ico::Coins, "Solo self-found: salvage it for quality currency, or sell it for gold.".into());
    }
    if price.is_none() && matches!(rarity, "RARE" | "UNIQUE") {
        return ("Not for you — price check it before vendoring".into(), Tone::Yellow, Ico::ShoppingCart, "Rares and uniques sometimes sell well to other builds.".into());
    }
    let tail = ch.craft.first().cloned().unwrap_or_else(|| "Sell it to a vendor for gold.".into());
    ("Vendor it".into(), Tone::Gray, Ico::Coins, tail)
}
/// 12345 → "12,345"
pub fn gold(x: f64) -> String {
    let n = x.round() as i64;
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 { format!("-{out}") } else { out }
}
fn trim_num(x: f64) -> String {
    if x.fract() == 0.0 { format!("{x:.0}") } else { format!("{x:.1}") }
}

/// Verdict for a checked item (main window; the overlay has a compact version).
/// Waystone check: verdict, rewards, and each mod rated against your character.
pub fn waystone_card(w: &crate::waystone::WayReport, full: bool) -> Div {
    let tn = w.tone;
    let mut d = accent_card(tn)
        .child(
            row()
                .gap_4()
                .child(art_tile(None, Ico::Map, if full { 52. } else { 40. }))
                .child(
                    col()
                        .flex_1().min_w_0()
                        .min_w_0()
                        .gap_1()
                        .child(div().min_w_0().text_lg().font_weight(FontWeight::SEMIBOLD).text_color(tone(tn)).child(w.verdict.clone()))
                        .child(row().flex_wrap().child(div().min_w_0().text_sm().text_color(tone(Tone::Yellow)).child(w.way.name.clone())).when_some(w.way.tier, |r, t| r.child(pill(format!("Tier {t}"), Tone::Gray))).when(w.way.corrupted, |r| r.child(pill("Corrupted", Tone::Red)))),
                ),
        )
        .child(div().min_w_0().text_sm().text_color(c(TEXT)).child(w.summary.clone()));
    if !w.way.rewards.is_empty() {
        d = d.child(row().flex_wrap().gap_1().children(w.way.rewards.iter().map(|(k, v)| pill(format!("{k} {v}"), Tone::Teal))));
    }
    let shown: Vec<&crate::waystone::ModRisk> = w.risks.iter().filter(|r| full || !matches!(r.tone, Tone::Gray | Tone::Green)).collect();
    if !shown.is_empty() {
        d = d.child(col().gap_2().pt_2().border_t_1().border_color(c(BORDER)).when(full, |c_| c_.child(eyebrow("Mods, for you"))).children(shown.into_iter().map(|r| {
            row()
                .items_start()
                .gap_2()
                .child(div().mt(px(5.)).child(dot(r.tone)))
                .child(col().gap_0p5().flex_1().min_w_0().child(div().min_w_0().text_sm().text_color(c(TEXT)).child(r.text.clone())).child(div().min_w_0().text_xs().text_color(c(MUTED)).child(r.why.clone())))
        })));
    } else if w.way.mods.is_empty() {
        d = d.child(muted("No mods — a plain run."));
    }
    d
}

pub fn verdict_card(ch: &super::store::Check, s: &Store, store: &Entity<Store>, full: bool) -> Div {
    let Some(v) = &ch.verdict else { return card().child(text("Couldn't compare this item.")) };
    let (t, tn, arrow) = v.kind.text(&slot_name(&v.slot), v.req_level);
    let (good, bad) = phrases(&v.delta, true);
    let _ = (good, bad);
    let mut d = accent_card(tn)
        .child(
            row()
                .gap_4()
                .child(art_tile(s.art_for(&[ch.compare.item.display_name().as_str(), ch.compare.item.base_name.as_str()]), slot_icon(&v.slot), if full { 52. } else { 40. }))
                .child(
                    col()
                        .flex_1().min_w_0()
                        .min_w_0()
                        .gap_1()
                        .child(row().items_start().child(div().flex_none().text_lg().text_color(tone(tn)).child(arrow)).child(div().flex_1().min_w_0().text_lg().font_weight(FontWeight::SEMIBOLD).text_color(tone(tn)).child(t)))
                        .child(row().flex_wrap().child(item_line(&ch.compare.item).flex_wrap()).child(div().min_w_0().text_xs().text_color(c(FAINT)).child(format!("for your {}", slot_name(&v.slot))))),
                ),
        )
        .child(impact_pills(&v.delta))
        .children(v.reasons.iter().map(|r| muted(r.clone()).min_w_0()));
    // replacing a unique: what goes with it (skills, effects the numbers above don't include)
    let loss = s.analysis.as_ref().and_then(|a| crate::uniqueloss::for_slot(a, &v.slot));
    if let Some(l) = &loss {
        if full {
            d = d.child(loss_block(l, format!("You'd lose {}'s mods", l.name)));
        } else if let Some(line) = crate::uniqueloss::summary(l) {
            d = d.child(row().items_start().gap_2().child(icon(Ico::CircleAlert, 14., tone(Tone::Orange))).child(div().flex_1().min_w_0().text_sm().text_color(tone(Tone::Orange)).child(line)));
        }
    }
    d = d
        .when(ch.craft.iter().any(|l| !full || !is_vendor_line(l)), |d| {
            d.child(col().gap_1().pt_2().border_t_1().border_color(c(BORDER)).child(eyebrow("Crafting")).children(ch.craft.iter().filter(|l| !full || !is_vendor_line(l)).map(|r| row().items_start().gap_2().child(icon(Ico::Hammer, 13., c(FAINT))).child(div().flex_1().min_w_0().text_sm().text_color(c(MUTED)).child(r.clone())))))
        });
    if !full {
        // overlay: just the decision, one line
        let (dt, dtn, dico, _) = decision(ch, v, s.ssf_mode());
        return d.child(row().gap_2().pt_1().border_t_1().border_color(c(BORDER)).child(icon(dico, 14., tone(dtn))).child(div().flex_1().min_w_0().text_sm().font_weight(FontWeight::MEDIUM).text_color(tone(dtn)).child(dt)));
    }
    if let Some(r) = v.vs_realistic {
        d = d.child(muted(format!("About {:.0}% as good as a typical rare for your level in that slot.", (r * 100.0).clamp(0.0, 999.0))));
    }
    if let Some(p) = v.vs_plan {
        d = d.child(muted(format!("Gets you {:.0}% of the way to the build's item.", (p * 100.0).clamp(0.0, 999.0))));
    }
    for (slot, alt) in &v.alternatives {
        d = d.child(row().child(muted(format!("In your {} instead:", slot_name(slot)))).child(muted(impact_text(alt))));
    }
    // what to do with it
    let (dt, dtn, dico, dwhy) = decision(ch, v, s.ssf_mode());
    let price: AnyElement = match (&ch.price, ch.price_busy) {
        (_, true) => row().child(Spinner::new()).child(muted("Looking up prices on the trade site…")).into_any_element(),
        (Some(Ok(p)), _) => {
            let url = p.url.clone();
            let listed = if p.prices.is_empty() {
                "nothing listed".to_string()
            } else {
                p.prices.iter().take(5).map(|(a, cur)| format!("{} {}", trim_num(*a), crate::trade::currency_name(cur))).collect::<Vec<_>>().join(" · ")
            };
            col()
                .gap_1()
                .child(row().child(div().min_w_0().text_sm().text_color(c(TEXT)).child(format!("{} listed", p.total))).child(muted(format!("— {}", p.basis))))
                .child(row().child(muted(format!("Cheapest: {listed}"))).child(Button::new("trade-open").cursor_pointer().xsmall().ghost().icon(Ico::ExternalLink).label("Open on trade").on_click(move |_, _, cx| cx.open_url(&url))))
                .into_any_element()
        }
        (Some(Err(e)), _) => row().child(muted(e.clone())).child(Button::new("price-retry").cursor_pointer().xsmall().ghost().label("Try again").on_click(on(store, |s, cx| s.price_check(cx)))).into_any_element(),
        (None, _) if !s.ssf_mode() && matches!(ch.compare.item.rarity.as_str(), "RARE" | "UNIQUE" | "MAGIC") => row().child(Button::new("price").cursor_pointer().small().outline().icon(Ico::ShoppingCart).label("Price check").tooltip("Search the trade site for similar items (2 requests)").on_click(on(store, |s, cx| s.price_check(cx)))).into_any_element(),
        _ => div().into_any_element(),
    };
    d = d.child(
        col()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(c(BORDER))
            .child(eyebrow("What to do with it"))
            .child(row().gap_3().items_start().child(icon(dico, 18., tone(dtn))).child(col().flex_1().min_w_0().gap_0p5().child(div().min_w_0().text_base().font_weight(FontWeight::SEMIBOLD).text_color(tone(dtn)).child(dt)).child(muted(dwhy))))
            .child(price),
    );
    let ai: AnyElement = match (&ch.ai, ch.ai_busy) {
        (_, true) => row().child(Spinner::new()).child(muted("Asking the coach…")).into_any_element(),
        (Some(Ok(o)), _) => col()
            .gap_1()
            .p_2()
            .rounded_md()
            .bg(c(PANEL2))
            .child(row().child(pill(o.verdict.replace('_', " "), Tone::Violet)).child(muted(format!("{} confidence", o.confidence))))
            .child(text(o.summary.clone()))
            .children(o.pros.iter().map(|p| text(format!("+ {p}"))))
            .children(o.cons.iter().map(|p| text(format!("− {p}"))))
            .into_any_element(),
        (Some(Err(e)), _) => text(e.clone()).text_color(tone(Tone::Red)).into_any_element(),
        (None, _) if s.key_present => Button::new("ai-item").cursor_pointer().small().ghost().label("Ask the AI coach about it").on_click(on(store, |s, cx| s.ask_item_ai(cx))).into_any_element(),
        _ => div().into_any_element(),
    };
    d.child(ai)
}

pub struct TipView(pub SharedString);
impl Render for TipView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().max_w(px(320.)).p_2().rounded_md().bg(c(PANEL2)).border_1().border_color(c(BORDER)).text_xs().text_color(c(TEXT)).child(self.0.clone())
    }
}

/// Buttons to reach a seller. With your website session: travel to their hideout / have the game send the whisper
/// (the trade site's own buttons). Without: copy the whisper. Always: open the listing on the trade site.
fn seller_actions(store: &Entity<Store>, b: &crate::shop::Buy, id: &str, session: bool) -> Div {
    let mut r = row().flex_none().gap_1();
    let who = if b.seller.is_empty() { "the seller".to_string() } else { b.seller.clone() };
    if let Some(t) = b.hideout_token.clone().filter(|_| session) {
        r = r.child(Button::new(SharedString::from(format!("{id}-go"))).cursor_pointer().xsmall().primary().icon(Ico::DoorOpen).label("Travel").tooltip(format!("Travel to {who}'s hideout now (you need to be in game)")).on_click(on(store, move |s, cx| s.use_trade_token(t.clone(), true, cx))));
    } else if let Some(t) = b.whisper_token.clone().filter(|_| session) {
        r = r.child(Button::new(SharedString::from(format!("{id}-ws"))).cursor_pointer().xsmall().primary().icon(Ico::Send).label("Whisper").tooltip(format!("The game sends the whisper to {who} for you (you need to be in game)")).on_click(on(store, move |s, cx| s.use_trade_token(t.clone(), false, cx))));
    } else {
        let whisper = b.whisper.clone();
        r = r.child(
            Button::new(SharedString::from(format!("{id}-wh")))
                .cursor_pointer()
                .xsmall()
                .outline()
                .icon(Ico::ClipboardCopy)
                .label("Copy whisper")
                .tooltip(format!("Copy the message to {who} — paste it in the game chat. Add your trade site session in Setup to send it (or travel) in one click."))
                .disabled(whisper.is_empty())
                .when(whisper.is_empty(), |b| b.cursor_not_allowed())
                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(whisper.clone()))),
        );
    }
    let url = b.seller_url.clone();
    r.child(Button::new(SharedString::from(format!("{id}-site"))).cursor_pointer().xsmall().ghost().icon(Ico::ExternalLink).tooltip("Open this listing on the trade site").on_click(move |_, _, cx| cx.open_url(&url)))
}

/// Upgrades found on trade for one slot: biggest gain first, with price and a whisper button.
fn slot_find_list(f: &crate::shop::SlotFind, slot: &str, store: &Entity<Store>, session: bool) -> AnyElement {
    let url = f.url.clone();
    let head = row()
        .flex_wrap()
        .justify_between()
        .child(div().min_w_0().text_xs().text_color(c(FAINT)).child(if f.buys.is_empty() {
            format!("No upgrades among the {} best-rolled of {} listed under {} Exalted.", f.tried, f.total, trim_num(f.budget))
        } else {
            format!("{} upgrade{} among the {} best-rolled of {} listed under {} Exalted — biggest gain first.", f.buys.len(), if f.buys.len() == 1 { "" } else { "s" }, f.tried, f.total, trim_num(f.budget))
        }))
        .child(
            Button::new(SharedString::from(format!("fu-open-{slot}"))).cursor_pointer()
                .xsmall()
                .ghost()
                .icon(Ico::ExternalLink)
                .label("See on site")
                .on_click(move |_, _, cx| cx.open_url(&url)),
        );
    let mut rows = col().gap_0();
    for (i, b) in f.buys.iter().take(6).enumerate() {
        rows = rows.child(
            row()
                .gap_3()
                .py_2()
                .when(i > 0, |r| r.border_t_1().border_color(c(BORDER)))
                .child(col().gap_0p5().flex_1().min_w_0().child(div().min_w_0().text_sm().font_weight(FontWeight::MEDIUM).text_color(c(TEXT)).child(b.name.clone())).child(div().min_w_0().text_xs().text_color(tone(Tone::Green)).child(b.impact.clone())))
                .child(div().flex_none().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(GOLD)).child(format!("{} ex", trim_num(b.price))))
                .child(seller_actions(store, b, &format!("fu-{slot}-{i}"), session)),
        );
    }
    col().gap_2().px_3().py_2().rounded(px(R_CTRL)).bg(c(PANEL2)).child(head).child(rows).into_any_element()
}
