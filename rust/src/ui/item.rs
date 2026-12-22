//! Check an item: one large answer (wear it, keep it, leave it), the numbers that justify it, everything else on demand.
//! The same answer is drawn small for the card over the game (`card_item`, `card_waystone`).
use gpui_kit::component::input::Textarea;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::store::{Bulk, BulkRow, Check, Store};
use super::tabs::{action_row, on, switch_row, trim_num};
use super::view::{ago, MainView};
use super::*;
use crate::assess::*;
use crate::assess::list;
use crate::waystone::{ModRisk, WayReport};

/// "Sell it to a vendor…" / "Salvage it…": part of the answer, not a crafting tip.
fn is_vendor_line(l: &str) -> bool {
    l.starts_with("Sell") || l.starts_with("Salvage")
}

/// What to do with a checked item.
struct Answer {
    word: &'static str,
    ink: u32,
    line: String,
    /// it goes on your character, now or later (so what it replaces matters)
    wear: bool,
}
fn answer(ch: &Check, v: &DropVerdict, s: &Store) -> Answer {
    let slot = slot_name(&v.slot);
    let worn = s.analysis.as_ref().and_then(|a| a.you.as_ref()).and_then(|y| y.details.items.get(&v.slot)).map(|i| i.summary.display_name());
    let than = worn.clone().unwrap_or_else(|| format!("your {slot}"));
    let a = |word, ink, line: String, wear| Answer { word, ink, line, wear };
    match v.kind {
        VerdictKind::BigUpgrade | VerdictKind::Upgrade => {
            let line = match (&worn, v.kind) {
                (None, _) => format!("Nothing in your {slot} slot yet."),
                (Some(w), VerdictKind::BigUpgrade) => format!("Much better than {w}."),
                (Some(w), _) => format!("Better than {w}."),
            };
            return a("Wear it", GOOD, line, true);
        }
        VerdictKind::KeepForLater => return a("Keep it", INK, format!("Better than {than}, but you need level {}. It's checked again when you get there.", v.req_level), true),
        VerdictKind::Sidegrade => return a("About the same", INK, format!("No real difference from {than}. Wear the one you like."), true),
        _ => {}
    }
    let worse = if v.kind == VerdictKind::CantUse { format!("It can't go in your {slot} slot.") } else { format!("Worse than {than}.") };
    let price = ch.price.as_ref().and_then(|p| p.as_ref().ok());
    // the 3rd-cheapest listing is a fairer price than the cheapest (often a typo or bait)
    if let Some((amt, cur)) = price.and_then(|p| p.prices.get(2.min(p.prices.len().saturating_sub(1)))) {
        if crate::trade::worth_trading(*amt, cur) {
            return a("Sell it", INK, format!("{worse} Others ask about {} for one like it.", money(*amt, cur)), false);
        }
    }
    if let Some(tip) = ch.craft.iter().find(|c| !is_vendor_line(c)) {
        return a("Craft on it", INK, tip.clone(), false);
    }
    let tail = if s.ssf_mode() {
        "Salvage it for quality currency, or sell it for gold.".to_string()
    } else if price.is_none() && can_price(ch, s) {
        "It may still be worth something to another build.".into()
    } else {
        ch.craft.first().map(|l| sentences(l)).unwrap_or_else(|| "Sell it to a vendor for gold.".into())
    };
    a("Leave it", SOFT, format!("{worse} {tail}"), false)
}
/// The answer of a past check, inside a line of text.
fn short_answer(k: Option<VerdictKind>) -> &'static str {
    match k {
        Some(VerdictKind::BigUpgrade | VerdictKind::Upgrade) => "wear it",
        Some(VerdictKind::KeepForLater) => "keep it for later",
        Some(VerdictKind::Sidegrade) => "about the same",
        Some(VerdictKind::Downgrade) => "leave it",
        Some(VerdictKind::CantUse) | None => "doesn't fit",
    }
}
fn can_price(ch: &Check, s: &Store) -> bool {
    !s.ssf_mode() && matches!(ch.compare.item.rarity.as_str(), "RARE" | "UNIQUE")
}
/// "5 Exalted Orbs"
fn money(amt: f64, cur: &str) -> String {
    let name = crate::trade::currency_name(cur);
    format!("{} {name}{}", trim_num(amt), if amt != 1.0 && name.ends_with("Orb") { "s" } else { "" })
}

/// The two or three numbers that decide it: (value, what, is it a gain).
fn numbers(d: &Delta) -> Vec<(String, &'static str, bool)> {
    let pct = |v: f64| format!("{}{:.0}%", if v > 0.0 { "+" } else { "−" }, v.abs().round());
    // next to a big change, a percent or two is noise
    let top = d.dps_pct.abs().max(d.ehp_pct.abs());
    let least = if top >= 10.0 { 2.5 } else { 1.0 };
    let mut v: Vec<(f64, &'static str)> = [(d.dps_pct, "damage"), (d.ehp_pct, "tankiness"), (d.ms_pct, "movement speed")].into_iter().filter(|x| x.0.abs() >= least).collect();
    let mut res: Vec<(f64, &'static str)> = d.res.iter().copied().zip(["fire resistance", "cold resistance", "lightning resistance", "chaos resistance"]).filter(|x| x.0.abs() >= 3.0).collect();
    res.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    v.extend(res);
    v.truncate(3);
    v.into_iter().map(|(x, what)| (pct(x), what, x > 0.0)).collect()
}
/// What to know before you act on the answer: requirements, and what goes away with a unique you wear.
fn cautions(ch: &Check, v: &DropVerdict, s: &Store, wear: bool) -> Vec<String> {
    let mut out: Vec<String> = v.reasons.iter().filter_map(|r| r.strip_prefix("Careful: ")).map(cap).collect();
    let need = ch.compare.item.req.level;
    if need > s.analysis.as_ref().map_or(0.0, |a| a.level()) && !matches!(v.kind, VerdictKind::KeepForLater | VerdictKind::CantUse) {
        out.insert(0, format!("You need level {need} for it."));
    }
    if wear {
        out.extend(s.analysis.as_ref().and_then(|a| crate::uniqueloss::for_slot(a, &v.slot)).and_then(|l| crate::uniqueloss::summary(&l)));
    }
    out
}

// ───────── over the game ─────────

/// The answer on the card over the game: read in half a second.
pub fn card_item(ch: &Check, s: &Store) -> Div {
    let Some(v) = &ch.verdict else { return col().child(body("This item can't be compared.")) };
    let a = answer(ch, v, s);
    let nums = numbers(&v.delta);
    col()
        .gap(px(S8))
        .child(hero(a.word, T_HERO_SMALL, a.ink).ml(px(-2.)))
        .when(!nums.is_empty(), |d| {
            d.child(div().flex().flex_row().flex_wrap().gap_x(px(S16)).min_w_0().text_size(px(17.)).line_height(px(24.)).font_features(tabular()).children(nums.into_iter().map(|(n, what, up)| div().flex_none().text_color(c(if up { GOOD } else { SOFT })).child(format!("{n} {what}")))))
        })
        .child(small(a.line))
        .children(cautions(ch, v, s, a.wear).into_iter().map(|t| caution(Tone::Orange, fact(t))))
}
pub fn card_waystone(w: &WayReport) -> Div {
    let risky: Vec<_> = w.risks.iter().filter(|r| matches!(r.tone, Tone::Red | Tone::Orange)).collect();
    col()
        .gap(px(S8))
        .child(hero(w.verdict.clone(), T_HERO_SMALL, way_ink(w)).ml(px(-2.)))
        .child(small(sentences(&w.summary)))
        .children(risky.into_iter().map(|r| caution(r.tone, col().gap(px(0.)).child(fact(r.text.clone())).child(small(sentences(&r.why))))))
}
fn way_ink(w: &WayReport) -> u32 {
    match w.tone {
        Tone::Red => BAD,
        Tone::Orange => WARN,
        _ => GOOD,
    }
}

// ───────── the page ─────────

/// The newest result.
enum Shown<'a> {
    Nothing,
    Item(&'a Check),
    Waystone(&'a WayReport),
    Many(&'a Bulk),
}

impl MainView {
    pub fn item_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        let store = self.store.clone();
        let s = store.read(cx);
        let single = match (&s.way, &s.check) {
            (Some((w, at, _)), _) => Some((*at, Shown::Waystone(w))),
            (_, Some(ch)) => Some((ch.at, Shown::Item(ch))),
            _ => None,
        };
        let shown = match (single, &s.bulk) {
            (Some((at, x)), Some(b)) if at >= b.at => x,
            (_, Some(b)) => Shown::Many(b),
            (Some((_, x)), None) => x,
            (None, None) => Shown::Nothing,
        };
        let nothing = matches!(shown, Shown::Nothing);
        let top = if s.bulk_busy {
            page_head(lead("Trying them on"), "Each item is tried on your character, one by one. This takes a few seconds.")
        } else if let Some(e) = &s.check_error {
            page_head(lead("That item couldn't be read"), sentences(e))
        } else {
            match shown {
                Shown::Item(ch) => self.item_answer(ch, s, &store, &me),
                Shown::Waystone(w) => self.waystone_answer(w, &me),
                Shown::Many(b) => self.many_answer(b, s, &store, &me),
                Shown::Nothing => page_head(lead("Is it better than what you wear?"), "Press Ctrl+C on an item in the game and paste it here. One, or many at once."),
            }
        };
        // an answer steps back while the next item is worked out
        let top = top.when(s.checking && !nothing, |d| d.opacity(0.35));

        let busy = s.checking || s.bulk_busy;
        let paste = |main: bool| {
            let (input, st2) = (self.item_input.clone(), store.clone());
            let b = if main { primary("check", "Check") } else { quiet("check", "Check") };
            col().gap(px(S16)).child(Textarea::new(&self.item_input).h(px(148.))).child(row().child(b.busy(busy).on_click(move |_, _, cx| {
                let t = input.read(cx).value().to_string();
                st2.update(cx, |s, cx| s.check_pasted(t, cx));
            })))
        };
        let mut ways: Vec<AnyElement> = vec![];
        ways.push(
            switch_row("watch", "Check what I copy in the game", Some("Press Ctrl+C on any item and the answer shows over the game.".into()), s.st.watch, &store, |s, cx| {
                let v = !s.st.watch;
                s.set_watch(v, cx)
            })
            .into_any_element(),
        );
        if !nothing {
            ways.push(self.fold("paste", "Paste an item", small("Or several at once, to rank them"), || paste(false).into_any_element(), &me).into_any_element());
        }
        if s.st.use_account {
            ways.push(action_row("Your backpack", "Everything your character carried at the last update.", quiet("scan-bag", "Check it all").blocked(s.bulk_busy).on_click(on(&store, |s, cx| s.scan_backpack(cx)))).into_any_element());
        }
        let kept = s.st.history.iter().filter(|h| h.verdict == VerdictKind::KeepForLater.code()).count();
        if kept > 0 {
            ways.push(action_row("Kept for later", format!("{} you couldn't wear yet.", plural(kept, "item")), quiet("recheck-kept", "Check again").blocked(s.bulk_busy).on_click(on(&store, |s, cx| s.recheck_all_kept(cx)))).into_any_element());
        }
        let ways = rows(ways);
        let mut out = page();
        out = if nothing {
            out.child(col().gap(px(S32)).child(top).child(object().child(paste(true))).child(ways))
        } else {
            out.child(top).child(section("Check something else", None).child(ways))
        };

        // what's on the page isn't "before"
        let now = s.check.as_ref().filter(|_| !nothing).map(|ch| ch.raw.as_str());
        let before: Vec<_> = s.st.history.iter().filter(|h| Some(h.raw.as_str()) != now).collect();
        if !before.is_empty() {
            let n = if self.is_open("all-checks") { before.len() } else { 6 };
            let past = rows(before.iter().take(n).enumerate().map(|(i, e)| {
                let raw = e.raw.clone();
                let sub = format!("{}, {}, {}", cap(&slot_name(&e.slot)), short_answer(VerdictKind::from_code(&e.verdict)), ago(e.at));
                item_row(s, ("hist", i).into(), &e.name, &e.slot, sub, &e.impact).on_click(on(&store, move |s, cx| s.check_item(raw.clone(), false, cx)))
            }));
            let more = before.len().saturating_sub(n);
            out = out.child(section("Checked before", None).child(past).when(more > 0, |d| d.child(row().child(link("all-checks", format!("Show {more} more")).on_click(Self::toggler(&me, "all-checks"))))));
        }
        out.into_any_element()
    }

    /// What was checked, the answer, why, and the numbers.
    fn item_answer(&self, ch: &Check, s: &Store, store: &Entity<Store>, me: &Entity<Self>) -> Div {
        let it = &ch.compare.item;
        let name = it.display_name();
        let Some(v) = &ch.verdict else { return page_head(lead("This item can't be compared"), name) };
        let a = answer(ch, v, s);
        let base = if it.base_name.is_empty() || it.base_name == name { String::new() } else { format!("{}, ", it.base_name) };
        let art = s.art_for(&[name.as_str(), it.base_name.as_str()]);
        let warn = cautions(ch, v, s, a.wear);
        let nums = numbers(&v.delta);
        // selling is the next thing to do with an item you leave
        let sell = !a.wear && ch.price.is_none() && !ch.price_busy && can_price(ch, s);
        let first = col()
            .gap(px(S24))
            .child(
                row()
                    .items_start()
                    .gap(px(S24))
                    .child(
                        col()
                            .flex_1()
                            .gap(px(S8))
                            .child(body(inks(&[(format!("{name}  "), INK), (format!("{base}{}", slot_name(&v.slot)), FAINT)])))
                            .child(hero(a.word, T_HERO, a.ink).ml(px(-3.)))
                            .child(body(a.line).max_w(px(620.)).text_color(c(SOFT))),
                    )
                    .children(art.map(|p| art_tile(Some(p), slot_icon(&v.slot), 96.))),
            )
            .when(!nums.is_empty(), |d| d.child(figures(nums.into_iter().map(|(n, what, up)| figure(n, what, if up { GOOD } else { SOFT })))))
            .when(!warn.is_empty(), |d| d.child(col().gap(px(S8)).children(warn.into_iter().map(|t| note(Tone::Orange, t)))))
            .when(sell, |d| d.child(row().child(primary("price", "See what it sells for").on_click(on(store, |s, cx| s.price_check(cx))))));

        // ── everything else, on demand ──
        let mut more: Vec<Div> = vec![];
        let slim = |d: Div| d.text_size(px(T_SMALL)).line_height(px(19.));
        let mut rest: Vec<Div> = vec![];
        let (good, bad) = phrases(&v.delta, true);
        if good.len() + bad.len() > 0 {
            rest.push(slim(gain(&v.delta, true)));
        }
        let of = |x: f64| format!("{:.0}%", (x * 100.0).clamp(0.0, 999.0));
        if let Some(p) = v.vs_plan.filter(|p| *p >= 0.01) {
            rest.push(fact(format!("{} of the way to the item your build wears there.", of(p))));
        }
        for (slot, alt) in &v.alternatives {
            rest.push(row().flex_wrap().gap_x(px(S12)).gap_y(px(0.)).child(fact(format!("As your {} instead:", slot_name(slot)))).child(slim(gain_or(alt, true, "no real change"))));
        }
        if !rest.is_empty() {
            let about = v.vs_realistic.map(|r| format!("{} as good as a typical rare at your level", of(r))).unwrap_or_else(|| "Everything it changes".into());
            more.push(self.fold("item-more", "How good it is", small(about), || col().gap(px(S8)).children(rest).into_any_element(), me));
        }
        if let Some(l) = s.analysis.as_ref().and_then(|x| crate::uniqueloss::for_slot(x, &v.slot)) {
            more.push(self.fold("item-loss", "What you wear now", small(format!("What each line of {} gives you", l.name)), || super::gear::loss_block(&l).into_any_element(), me));
        }
        let craft: Vec<String> = ch.craft.iter().filter(|l| !is_vendor_line(l)).cloned().collect();
        if !craft.is_empty() && a.word != "Craft on it" {
            more.push(self.fold("item-craft", "Make it better", small(plural(craft.len(), "idea")), || col().gap(px(S8)).children(craft.into_iter().map(fact)).into_any_element(), me));
        }
        if !sell {
            more.extend(price_row(ch, s, store));
        }
        more.extend(opinion(ch, s, store));
        let out = col().gap(px(S32)).child(first).when(!more.is_empty(), |d| d.child(rows(more)));
        // a new answer fades in, once
        if ch.at.elapsed() < REVEAL * 2 {
            return div().min_w_0().child(out.with_animation("new-answer", Animation::new(REVEAL).with_easing(ease_out_quint()), |d, t| d.opacity(t)));
        }
        out
    }

    fn waystone_answer(&self, w: &WayReport, me: &Entity<Self>) -> Div {
        let about = match (w.way.tier, w.way.corrupted) {
            (Some(t), true) => format!("tier {t}, corrupted"),
            (Some(t), false) => format!("tier {t}"),
            (None, true) => "corrupted".into(),
            _ => String::new(),
        };
        let line = |r: &ModRisk| note(r.tone, col().gap(px(0.)).child(body(r.text.clone())).child(small(sentences(&r.why))));
        let (risky, fine): (Vec<_>, Vec<_>) = w.risks.iter().partition(|r| matches!(r.tone, Tone::Red | Tone::Orange | Tone::Yellow));
        col()
            .gap(px(S32))
            .child(
                col()
                    .gap(px(S8))
                    .child(body(inks(&[(format!("{}  ", w.way.name), INK), (about, FAINT)])))
                    .child(hero(w.verdict.clone(), T_HERO, way_ink(w)).ml(px(-3.)))
                    .child(body(sentences(&w.summary)).max_w(px(620.)).text_color(c(SOFT))),
            )
            .when(!w.way.rewards.is_empty(), |d| d.child(figures(w.way.rewards.iter().map(|(k, v)| figure(v.clone(), k.to_lowercase(), INK)))))
            .when(!risky.is_empty(), |d| d.child(section("What to look out for", None).child(col().gap(px(S12)).children(risky.into_iter().map(line)))))
            .when(w.way.mods.is_empty(), |d| d.child(small("No modifiers. A plain run.")))
            .when(!fine.is_empty(), |d| d.child(self.fold("way-fine", "Everything else on it", small(format!("{} that won't trouble you", cap(&count(fine.len())))), || col().gap(px(S12)).children(fine.into_iter().map(line)).into_any_element(), me)))
    }

    /// Several items at once: what to wear, what to keep, and the rest.
    fn many_answer(&self, b: &Bulk, s: &Store, store: &Entity<Store>, me: &Entity<Self>) -> Div {
        let (mut wear, mut keep, mut leave) = (vec![], vec![], vec![]);
        for x in b.rows.iter().enumerate() {
            match x.1.kind {
                Some(k) if k.is_upgrade() => wear.push(x),
                Some(VerdictKind::KeepForLater) => keep.push(x),
                _ => leave.push(x),
            }
        }
        let from = match b.source.as_str() {
            "backpack" => "in your backpack",
            "kept" => "you kept",
            _ => "you pasted",
        };
        let head = match (wear.len(), keep.len()) {
            (0, 0) => lead("Nothing better than what you wear"),
            (0, n) => lead(format!("{} to keep for later", cap(&count(n)))),
            (n, _) => lead(format!("{} worth wearing", cap(&count(n)))),
        };
        let mut about = format!("Of the {} {from}.", plural(b.rows.len(), "item"));
        if b.failed > 0 {
            about += &format!(" {} more couldn't be read.", cap(&count(b.failed)));
        }
        let listed = |v: Vec<(usize, &BulkRow)>| {
            rows(v.into_iter().map(|(i, r)| {
                let raw = r.raw.clone();
                let sub = format!("{}{}", if r.slot.is_empty() { "Not something you wear".into() } else { cap(&slot_name(&r.slot)) }, if r.req_level > 0.0 { format!(", level {}", r.req_level) } else { String::new() });
                item_row(s, ("bulk", i).into(), &r.name, &r.slot, sub, &r.impact).on_click(on(store, move |s, cx| s.check_item(raw.clone(), false, cx)))
            }))
        };
        let (n_wear, n_leave) = (wear.len(), leave.len());
        col()
            .gap(px(S32))
            .child(page_head(head, about))
            .when(n_wear > 0, |d| d.child(listed(wear)))
            .when(!keep.is_empty(), |d| if n_wear == 0 { d.child(listed(keep)) } else { d.child(section("Keep for later", None).child(listed(keep))) })
            .when(n_leave > 0, |d| d.child(self.fold("bulk-rest", "Leave the rest", small(plural(n_leave, "item")), || listed(leave).into_any_element(), me)))
            .child(row().child(link("bulk-x", "Clear this list").on_click(on(store, |s, cx| {
                s.bulk = None;
                cx.notify();
            }))))
    }
}

/// One item in a list: picture, name, a quiet line, what it changes.
fn item_row(s: &Store, id: ElementId, name: &str, slot: &str, sub: String, impact: &str) -> Stateful<Div> {
    let impact = if impact == "no real change" { "" } else { impact };
    press_row(id)
        .py(px(10.))
        .child(art_tile(s.art_for(&[name]), slot_icon(slot), 44.))
        .child(col().gap(px(0.)).flex_1().child(body(name.to_string())).child(label(sub)))
        .when(!impact.is_empty(), |d| d.child(gain_text(impact).flex_none().max_w(px(220.)).justify_end().text_size(px(T_BODY)).line_height(px(22.))))
}

/// What similar items sell for.
fn price_row(ch: &Check, s: &Store, store: &Entity<Store>) -> Option<Div> {
    let name = "What it sells for";
    let look = |t: &'static str| quiet("price", t).on_click(on(store, |s, cx| s.price_check(cx)));
    Some(match (&ch.price, ch.price_busy) {
        (_, true) => action_row(name, "Looking at similar items on the trade site…", quiet("price", "Look it up").busy(true)),
        (Some(Ok(p)), _) => {
            let url = p.url.clone();
            let about = if p.prices.is_empty() {
                format!("Nobody sells one like it right now ({}).", p.basis)
            } else {
                format!("Cheapest of {} like it ({}): {}.", p.total, p.basis, list(&p.prices.iter().take(5).map(|(a, cur)| money(*a, cur)).collect::<Vec<_>>()))
            };
            action_row(name, about, quiet("trade-open", "See them").on_click(move |_, _, cx| cx.open_url(&url)))
        }
        (Some(Err(e)), _) => action_row(name, sentences(e), look("Try again")),
        (None, _) if can_price(ch, s) || (!s.ssf_mode() && ch.compare.item.rarity == "MAGIC") => action_row(name, "Finds similar items on the trade site.", look("Look it up")),
        _ => return None,
    })
}

/// The AI coach's view of the item.
fn opinion(ch: &Check, s: &Store, store: &Entity<Store>) -> Option<Div> {
    let name = "A second opinion";
    let ask = |t: &'static str| quiet("ai-item", t).busy(ch.ai_busy).on_click(on(store, |s, cx| s.ask_item_ai(cx)));
    Some(match &ch.ai {
        _ if ch.ai_busy => action_row(name, "Reading the item…", ask("Ask the coach")),
        Some(Ok(o)) => {
            let says = match o.verdict.as_str() {
                "equip_now" => "Wear it.",
                "equip_when_requirements_met" => "Wear it as soon as you can.",
                "keep_for_later" => "Keep it.",
                "sidegrade" => "About the same.",
                "skip" => "Leave it.",
                _ => "",
            };
            col()
                .gap(px(S8))
                .py(px(S16))
                .child(body(inks(&[(format!("{name}  "), INK), (format!("{} confidence", o.confidence), FAINT)])))
                .child(small(inks(&[(format!("{says} "), INK), (o.summary.clone(), SOFT)])))
                .children(o.pros.iter().map(|p| caution(Tone::Green, fact(p.clone()))))
                .children(o.cons.iter().map(|p| caution(Tone::Gray, fact(p.clone()))))
        }
        Some(Err(e)) => action_row(name, sentences(e), ask("Try again")),
        None if s.key_present => action_row(name, "The coach reads the item with your whole character in mind.", ask("Ask the coach")),
        None => return None,
    })
}
