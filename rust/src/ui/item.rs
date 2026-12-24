//! Check an item: one large answer (wear it, keep it, leave it), the numbers that justify it, everything else on demand.
//! The same answer is drawn small for the card over the game (`card_item`, `card_waystone`).
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::store::{Bulk, BulkRow, Check, Store};
use super::tabs::{action_row, on, switch_row};
use super::view::MainView;
use super::*;
use crate::assess::*;
use crate::assess::list;
use crate::trade::price_words;
use crate::waystone::{ModRisk, WayReport};

/// "Sell it to a vendor…" / "Salvage it…": part of the answer, not a crafting tip.
fn is_vendor_line(l: &str) -> bool {
    l.starts_with("Sell") || l.starts_with("Salvage")
}

/// The lines of a worn item as they were rolled, when your account is connected.
pub fn worn(s: &Store, name: &str) -> Vec<(String, String)> {
    if s.st.use_account { crate::extras::worn_lines(name).unwrap_or_default() } else { vec![] }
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
    // what would finish it, and what that costs, is shown under this in pictures
    let pictured = ch.finish.as_ref().and_then(|f| f.item.as_ref()).map_or(false, |f| !f.takes.is_empty());
    if ch.flask.is_none() && v.kind == VerdictKind::KeepForLater && v.blocked.is_none() && v.once.is_some() && pictured {
        return a("Finish it first", INK, format!("Better than {than} with this done:"), true);
    }
    if let Some(f) = &ch.flask {
        return match f.kind {
            Some(VerdictKind::Upgrade) => a("Use it", GOOD, f.line.clone(), true),
            Some(VerdictKind::KeepForLater) => a("Keep it", INK, f.line.clone(), true),
            Some(VerdictKind::Sidegrade) => a("About the same", INK, f.line.clone(), true),
            Some(_) => a("Leave it", SOFT, f.line.clone(), false),
            None => a("Your call", INK, f.line.clone(), true),
        };
    }
    // someone else's item, copied from the trade site
    if let Some(p) = crate::extras::asking_price(&ch.raw) {
        return match v.kind {
            VerdictKind::BigUpgrade | VerdictKind::Upgrade => a("An upgrade", GOOD, format!("Better than {than}. It costs {p}."), true),
            VerdictKind::KeepForLater if v.blocked.is_some() => a("Not yet", INK, format!("Better than {than}, but {}. It costs {p}.", v.blocked.unwrap_or_default()), true),
            VerdictKind::KeepForLater if v.once.is_some() => a("Finish it first", INK, format!("Better than {than} with {}. It costs {p}.", v.once.clone().unwrap_or_default()), true),
            VerdictKind::KeepForLater if v.waits => a("Not yet", INK, format!("Better than {than}, but it takes resistance you need in maps. It costs {p}."), true),
            VerdictKind::KeepForLater => a("Not yet", INK, format!("Better than {than}, but you need level {}. It costs {p}.", v.req_level), true),
            VerdictKind::Sidegrade => a("Don't buy it", SOFT, format!("No real difference from {than}, and it costs {p}."), false),
            VerdictKind::CantUse => a("Don't buy it", SOFT, format!("It can't go in your {slot} slot."), false),
            VerdictKind::Downgrade => a("Don't buy it", SOFT, format!("Worse than {than}, and it costs {p}."), false),
        };
    }
    match v.kind {
        VerdictKind::BigUpgrade | VerdictKind::Upgrade => {
            let line = match &worn {
                None => format!("Nothing in your {slot} slot yet."),
                Some(w) if v.delta.value >= 0.25 => format!("Much better than {w}."),
                Some(w) => format!("Better than {w}."),
            };
            return a("Wear it", GOOD, line, true);
        }
        VerdictKind::KeepForLater if v.blocked.is_some() => return a("Not yet", INK, format!("Better than {than}, but {}.", v.blocked.unwrap_or_default()), true),
        VerdictKind::KeepForLater if v.once.is_some() => return a("Finish it first", INK, format!("Better than {than} with {}.", v.once.clone().unwrap_or_default()), true),
        VerdictKind::KeepForLater if v.waits => return a("Not yet", INK, format!("Better than {than}, but it takes resistance you need in maps."), true),
        VerdictKind::KeepForLater => return a("Keep it", INK, format!("Better than {than}, but you need level {}. It's checked again when you get there.", v.req_level), true),
        VerdictKind::Sidegrade => return a("About the same", INK, format!("No real difference from {than}. Wear the one you like."), true),
        _ => {}
    }
    let worse = if v.kind == VerdictKind::CantUse { format!("It can't go in your {slot} slot.") } else { format!("Worse than {than}.") };
    let price = ch.price.as_ref().and_then(|p| p.as_ref().ok());
    if let Some(p) = price {
        // (without a rate for what they ask: the 3rd-cheapest is a fairer price than the cheapest, often a typo or bait)
        let one = p.prices.get(2.min(p.prices.len().saturating_sub(1)));
        let asks = p.about().filter(|_| p.range.map_or(false, |r| r.1 >= 1.0)).or_else(|| one.filter(|_| p.range.is_none()).filter(|(n, c)| crate::trade::worth_trading(*n, c)).map(|(n, c)| format!("about {}", price_words(*n, c))));
        if let Some(asks) = asks {
            return a("Sell it", INK, format!("{worse} Others ask {asks} for one like it."), false);
        }
    }
    if let Some(tip) = ch.craft.iter().find(|c| !is_vendor_line(c)) {
        return a("Craft on it", INK, tip.clone(), false);
    }
    let tail = if s.ssf_mode() {
        "Salvage it for quality currency, or sell it for gold.".to_string()
    } else if price.is_none() && can_price(ch, s) {
        // (more in "What it sells for")
        if ch.sale.could_sell() { "But others may pay for it.".into() } else { "It may still be worth something to another build.".to_string() }
    } else {
        ch.craft.first().map(|l| sentences(l)).unwrap_or_else(|| "Sell it to a vendor for gold.".into())
    };
    a("Leave it", SOFT, format!("{worse} {tail}"), false)
}
/// The answer of a past check, inside a line of text.
fn short_answer(k: Option<VerdictKind>, slot: &str, raw: &str) -> &'static str {
    let flask = slot.starts_with("Flask") || slot.starts_with("Charm");
    let listed = !flask && crate::extras::asking_price(raw).is_some();
    match k {
        Some(VerdictKind::BigUpgrade | VerdictKind::Upgrade) if listed => "An upgrade",
        Some(VerdictKind::KeepForLater) if listed => "Not yet",
        Some(VerdictKind::Sidegrade | VerdictKind::Downgrade) if listed => "Don't buy it",
        // (checked before the app could compare them)
        Some(VerdictKind::CantUse) | None if flask => "Your call",
        Some(VerdictKind::BigUpgrade | VerdictKind::Upgrade) if flask => "Use it",
        Some(VerdictKind::BigUpgrade | VerdictKind::Upgrade) => "Wear it",
        Some(VerdictKind::KeepForLater) => "Keep it for later",
        Some(VerdictKind::Sidegrade) => "About the same",
        Some(VerdictKind::Downgrade) => "Leave it",
        Some(VerdictKind::CantUse) | None => "Doesn't fit",
    }
}
/// "mana flask", also for the ones checked when the app put every flask in the first slot.
fn slot_of(name: &str, slot: &str) -> String {
    if name.contains("Mana Flask") { slot_name("Flask 2") } else { slot_name(slot) }
}
/// "Today", "Yesterday", "4 days ago"
fn day(ms: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(t) = Local.timestamp_millis_opt(ms).single() else { return "Before".into() };
    match (Local::now().date_naive() - t.date_naive()).num_days() {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        n => format!("{n} days ago"),
    }
}
fn can_price(ch: &Check, s: &Store) -> bool {
    !s.ssf_mode() && matches!(ch.compare.item.rarity.as_str(), "RARE" | "UNIQUE")
}
/// The two or three numbers that decide it: (value, what, is it a gain).
fn numbers(ch: &Check, d: &Delta) -> Vec<(String, String, bool)> {
    let pct = |v: f64| format!("{}{:.0}%", if v > 0.0 { "+" } else { "−" }, v.abs().round());
    if let Some(f) = &ch.flask {
        return f.changes.iter().map(|(p, what)| (pct(*p), what.clone(), *p > 0.0)).collect();
    }
    // next to a big change, a percent or two is noise
    let top = d.dps_pct.abs().max(d.ehp_pct.abs());
    let least = if top >= 10.0 { CRUMB } else { 1.0 };
    let mut v: Vec<(f64, String)> = [(d.dps_pct, "damage"), (d.ehp_pct, "tankiness"), (d.ms_pct, "movement speed")].into_iter().filter(|x| x.0.abs() >= least).map(|(x, what)| (x, what.to_string())).collect();
    // (as in `phrases`)
    v.extend(d.fight.iter().filter(|f| f.1 >= 1.0 && d.dps_pct < 1.0 && d.ehp_pct < 1.0).map(|f| (f.1, format!("{} hit you survive", f.0))));
    let mut res: Vec<(f64, String)> = d.res.iter().copied().zip(["fire resistance", "cold resistance", "lightning resistance", "chaos resistance"].map(String::from)).filter(|x| x.0.abs() >= 3.0).collect();
    res.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    v.extend(res);
    v.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    // (what is better about it is one of the three, however small)
    if let Some(i) = v.iter().position(|x| x.0 > 0.0).filter(|i| *i > 2) {
        v.swap(2, i);
    }
    v.truncate(3);
    v.into_iter().map(|(x, what)| (pct(x), what, x > 0.0)).collect()
}
/// What to know before you act on the answer: requirements, and what goes away with a unique you wear.
fn cautions(ch: &Check, v: &DropVerdict, s: &Store, wear: bool) -> Vec<String> {
    let mut out: Vec<String> = v.reasons.iter().filter_map(|r| r.strip_prefix("Careful: ")).map(cap).collect();
    out.extend(ch.flask.iter().filter(|_| wear).flat_map(|f| f.notes.clone()));
    let need = ch.compare.item.req.level;
    if need > s.analysis.as_ref().map_or(0.0, |a| a.level()) && !matches!(v.kind, VerdictKind::KeepForLater | VerdictKind::CantUse) {
        out.insert(0, format!("You need level {need} for it."));
    }
    if wear {
        // more damage chosen: resistances are no reason to wait
        let caps = s.analysis.as_ref().and_then(|a| a.maps).map_or(false, |m| m.caps);
        let after = ch.compare.results.iter().find(|r| r.slot == v.slot).filter(|_| caps);
        out.extend(after.and_then(|r| crate::mapwords::drops_line(&crate::maps::drops(&r.stats, &ch.compare.base))));
        out.extend(s.analysis.as_ref().and_then(|a| crate::uniqueloss::for_slot(a, &v.slot)).and_then(|l| crate::uniqueloss::summary(&l)));
    }
    out
}

// ───────── over the game ─────────

/// The answer on the card over the game: read in half a second.
pub fn card_item(ch: &Check, s: &Store) -> Div {
    let Some(v) = &ch.verdict else { return col().child(body("This item can't be compared.")) };
    let a = answer(ch, v, s);
    let nums = numbers(ch, &v.delta);
    col()
        .gap(px(S8))
        .child(hero(a.word, T_HERO_SMALL, a.ink).ml(px(-2.)))
        .when(!nums.is_empty(), |d| {
            d.child(div().flex().flex_row().flex_wrap().gap_x(px(S16)).min_w_0().text_size(px(17.)).line_height(px(24.)).font_features(tabular()).children(nums.into_iter().map(|(n, what, up)| div().flex_none().text_color(c(if up { GOOD } else { SOFT })).child(format!("{n} {what}")))))
        })
        .child(small(a.line))
        .children(super::path::of_check(s, ch).filter(|_| v.once.is_some()))
        .children(cautions(ch, v, s, a.wear).into_iter().map(|t| caution(Tone::Orange, fact(t))))
}
/// No answer: which item, and why.
pub fn card_failed(f: &super::store::Failed) -> Div {
    col().gap(px(S8)).child(title(f.head)).child(small(sentences(&f.text)))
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
    pub fn item_tab(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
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
        let nothing = matches!(shown, Shown::Nothing) || s.check_failed.is_some();
        let top = if s.bulk_busy {
            page_head(lead("Trying them on"), "Each item is tried on your character, one by one. This takes a few seconds.")
        } else if let Some(f) = &s.check_failed {
            if f.head.contains("read") {
                page_head(lead(format!("Couldn't read {}", f.name)), sentences(&f.text))
            } else {
                page_head(lead(f.head), format!("{}. {}", f.name.trim_end_matches('.'), sentences(&f.text)))
            }
        } else if s.checking && nothing {
            col().gap(px(S16)).child(lead("One moment")).child(working("Trying it on your character."))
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
        let typing = self.item_input.focus_handle(cx).is_focused(window);
        let paste = |main: bool| {
            let (input, st2) = (self.item_input.clone(), store.clone());
            let b = if main { primary("check", "Check") } else { quiet("check", "Check") };
            pad(
                &self.item_input,
                124.,
                typing,
                row().child(b.busy(busy).on_click(move |_, _, cx| {
                    let t = input.read(cx).value().to_string();
                    st2.update(cx, |s, cx| s.check_pasted(t, cx));
                })),
            )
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
            ways.push(self.fold("paste", "Paste an item", Some("Or several at once, to rank them.".into()), None, || paste(false).into_any_element(), &me).into_any_element());
        }
        if s.st.use_account {
            ways.push(action_row("Your backpack", "Everything your character carried at the last update.", quiet("scan-bag", "Check it all").blocked(s.bulk_busy).on_click(on(&store, |s, cx| s.scan_backpack(cx)))).into_any_element());
        }
        let kept = s.kept().len();
        if kept > 0 {
            let why = if s.st.history.iter().any(|h| h.waits) { "not right for you yet" } else { "you couldn't wear yet" };
            ways.push(action_row("Kept for later", format!("{} {why}.", plural(kept, "item")), quiet("recheck-kept", "Check again").blocked(s.bulk_busy).on_click(on(&store, |s, cx| s.recheck_all_kept(cx)))).into_any_element());
        }
        let ways = rows(ways);
        let mut out = page();
        out = if nothing {
            out.child(col().gap(px(S32)).child(top).child(paste(true)).child(ways))
        } else {
            out.child(top).child(section("Check something else", None).child(ways))
        };

        // what's on the page isn't "before"
        let now = s.check.as_ref().filter(|_| !nothing).map(|ch| ch.raw.as_str());
        let before: Vec<_> = s.st.history.iter().filter(|h| Some(h.raw.as_str()) != now).collect();
        if !before.is_empty() {
            let n = if self.is_open("all-checks") { before.len() } else { 6 };
            // the day is said once, above its items
            let mut days: Vec<(String, Vec<Stateful<Div>>)> = vec![];
            for (i, e) in before.iter().take(n).enumerate() {
                let raw = e.raw.clone();
                let r = item_row(s, ("hist", i).into(), &e.name, &e.slot, cap(&slot_of(&e.name, &e.slot)), Some(short_answer(VerdictKind::from_code(&e.verdict), &e.slot, &e.raw)), &e.impact).on_click(on(&store, move |s, cx| s.check_item(raw.clone(), false, cx)));
                let d = day(e.at);
                match days.last_mut() {
                    Some((k, v)) if *k == d => v.push(r),
                    _ => days.push((d, vec![r])),
                }
            }
            let past = col().gap(px(S24)).children(days.into_iter().map(|(d, v)| col().gap(px(S4)).child(label(d)).child(rows(v))));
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
        let nums = numbers(ch, &v.delta);
        let shown = nums.len();
        // selling is the next thing to do with an item you leave (not with one somebody else sells)
        let listed = crate::extras::asking_price(&ch.raw).is_some();
        let sell = !listed && !a.wear && ch.price.is_none() && !ch.price_busy && can_price(ch, s);
        let fits = ch.fits.and_then(|f| match (f, v.kind) {
            (_, VerdictKind::CantUse) | (crate::fits::Fit::Kind, VerdictKind::Downgrade) => None,
            // (the one you wear)
            (crate::fits::Fit::Same, _) if s.analysis.as_ref().and_then(|a| a.you().details.items.get(&v.slot)).map_or(false, |w| w.summary.display_name() == name) => None,
            (crate::fits::Fit::Same, k) if !k.is_upgrade() && !listed => Some("Your final build wears this one, so keep it for later."),
            _ => Some(f.mark()),
        });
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
                            .child(body(a.line).max_w(px(620.)).text_color(c(SOFT)))
                            .children(fits.map(small)),
                    )
                    .children(art.map(|p| art_tile(Some(p), slot_icon(&v.slot), 96.))),
            )
            .children(super::path::of_check(s, ch).filter(|_| v.once.is_some()))
            .when(!nums.is_empty(), |d| d.child(figures(nums.into_iter().map(|(n, what, up)| figure(n, what, if up { GOOD } else { SOFT })))))
            .when(!warn.is_empty(), |d| d.child(col().gap(px(S8)).children(warn.into_iter().map(|t| note(Tone::Orange, t)))))
            .when(sell, |d| d.child(row().child(primary("price", "See what it sells for").on_click(on(store, |s, cx| s.price_check(cx))))));

        // ── everything else, on demand ──
        let mut more: Vec<Div> = vec![];
        let slim = |d: Div| d.text_size(px(T_SMALL)).line_height(px(19.));
        let mut rest: Vec<Div> = vec![];
        // everything it changes, if that's more than the figures above say
        let (good, bad) = phrases(&v.delta, true);
        if good.len() + bad.len() > shown {
            rest.push(slim(gain_or(&v.delta, true, "")));
        }
        let of = |x: f64| format!("{:.0}%", (x * 100.0).clamp(0.0, 999.0));
        if let Some(p) = v.vs_plan.filter(|p| *p >= 0.01) {
            rest.push(fact(format!("{} of the way to the item your build wears there.", of(p))));
        }
        // with its sockets filled (the figures above say it when that's what decides)
        if let Some(f) = ch.finish.as_ref().filter(|_| v.once.is_none()) {
            let mut lines: Vec<Div> = vec![];
            let mut line = |what: String, x: &crate::craftplan::Finished| {
                lines.push(row().flex_wrap().gap_x(px(S12)).gap_y(px(0.)).child(fact(format!("{what} {}:", list(&x.with)))).child(slim(gain_or(&crate::assess::delta(&x.stats, &ch.compare.base), true, "no real change"))));
            };
            // (in pictures, with what they cost; in words when there's nothing to buy)
            let pictured = super::path::of_check(s, ch);
            f.item.iter().filter(|_| pictured.is_none()).for_each(|x| line("With".into(), x));
            f.worn.iter().for_each(|x| line("What you wear, with".into(), x));
            if let (Some(p), Some(x)) = (pictured, f.item.as_ref()) {
                let gives = slim(gain_or(&crate::assess::delta(&x.stats, &ch.compare.base), true, "no real change"));
                rest.push(col().gap(px(0.)).child(p).child(row().flex_wrap().gap_x(px(S12)).gap_y(px(0.)).child(fact("With that done:")).child(gives)));
            }
            rest.extend(lines);
        }
        for (slot, alt) in &v.alternatives {
            rest.push(row().flex_wrap().gap_x(px(S12)).gap_y(px(0.)).child(fact(format!("As your {} instead:", slot_name(slot)))).child(slim(gain_or(alt, true, "no real change"))));
        }
        match (typical(v, s), rest.is_empty()) {
            (about, false) => more.push(self.fold("item-more", "How good it is", Some(about.unwrap_or_else(|| "Everything it changes.".into()).into()), None, || col().gap(px(S8)).children(rest).into_any_element(), me)),
            (Some(about), true) => more.push(plain_row().child(col().gap(px(0.)).flex_1().child(body("How good it is")).child(small(about)))),
            _ => {}
        }
        if let Some(l) = s.analysis.as_ref().and_then(|x| crate::uniqueloss::for_slot(x, &v.slot)) {
            more.push(self.fold("item-loss", "What you wear now", Some(format!("What each line of {} gives you.", l.name).into()), None, || super::gear::loss_block(&l, &worn(s, &l.name)).into_any_element(), me));
        }
        let craft: Vec<String> = ch.craft.iter().filter(|l| !is_vendor_line(l)).cloned().collect();
        if !craft.is_empty() && a.word != "Craft on it" {
            more.push(self.fold("item-craft", "Make it better", None, Some(small(plural(craft.len(), "idea"))), || col().gap(px(S8)).children(craft.into_iter().map(fact)).into_any_element(), me));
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
            .when(!fine.is_empty(), |d| d.child(self.fold("way-fine", "Everything else on it", Some(format!("{} that won't trouble you.", cap(&count(fine.len()))).into()), None, || col().gap(px(S12)).children(fine.into_iter().map(line)).into_any_element(), me)))
    }

    /// Several items at once: what to wear, what to keep, and the rest.
    fn many_answer(&self, b: &Bulk, s: &Store, store: &Entity<Store>, me: &Entity<Self>) -> Div {
        // (best first: of several for one slot you wear one, so the others don't count)
        let (mut wear, mut also, mut keep, mut sell, mut leave): (Vec<(usize, &BulkRow)>, Vec<_>, Vec<_>, Vec<_>, Vec<_>) = Default::default();
        for x in b.rows.iter().enumerate() {
            match x.1.kind {
                Some(k) if k.is_upgrade() && wear.iter().any(|w| w.1.slot == x.1.slot) => also.push(x),
                Some(k) if k.is_upgrade() => wear.push(x),
                Some(VerdictKind::KeepForLater) => keep.push(x),
                _ if x.1.sells && crate::extras::asking_price(&x.1.raw).is_none() => sell.push(x),
                _ => leave.push(x),
            }
        }
        let from = match b.source.as_str() {
            "backpack" => "in your backpack",
            "kept" => "you kept",
            _ => "you pasted",
        };
        // mostly copied from the trade site: nothing here is yours to wear or keep
        let price = |r: &BulkRow| crate::extras::asking_price(&r.raw);
        let theirs = b.rows.iter().filter(|r| price(r).is_some()).count() * 2 > b.rows.len();
        let head = match (wear.len(), keep.len()) {
            (0, 0) => lead("Nothing better than what you wear"),
            (0, n) if theirs => lead(format!("{} better, but not yet", cap(&count(n)))),
            (n, _) if theirs => lead(format!("{} better than what you wear", cap(&count(n)))),
            (0, n) => lead(format!("{} to keep for later", cap(&count(n)))),
            (n, _) => lead(format!("{} worth {}", cap(&count(n)), if wear.iter().any(|x| x.1.slot.starts_with("Flask")) { "using" } else { "wearing" })),
        };
        let mut about = format!("Of the {} {from}.", plural(b.rows.len(), "item"));
        if b.failed > 0 {
            about += &format!(" {} more couldn't be read.", cap(&count(b.failed)));
        }
        let listed = |v: Vec<(usize, &BulkRow)>| {
            rows(v.into_iter().map(|(i, r)| {
                let raw = r.raw.clone();
                let sub = format!("{}{}{}", if r.slot.is_empty() { "Not something you wear".into() } else { cap(&slot_of(&r.name, &r.slot)) }, if r.req_level > 0.0 { format!(", level {}", r.req_level) } else { String::new() }, price(r).map(|p| format!(", costs {p}")).unwrap_or_default());
                item_row(s, ("bulk", i).into(), &r.name, &r.slot, sub, None, &r.impact).on_click(on(store, move |s, cx| s.check_item(raw.clone(), false, cx)))
            }))
        };
        let (n_wear, n_leave) = (wear.len(), leave.len());
        col()
            .gap(px(S32))
            .child(page_head(head, about))
            .when(n_wear > 0, |d| d.child(listed(wear)))
            .when(!also.is_empty(), |d| d.child(section("Also better", Some("For the same places. The ones above give more.".into())).child(listed(also))))
            .when(!keep.is_empty(), |d| if n_wear == 0 { d.child(listed(keep)) } else { d.child(section(if theirs { "Better, but not yet" } else { "Keep for later" }, None).child(listed(keep))) })
            .when(!sell.is_empty(), |d| d.child(section("Others may pay for these", Some("They have stats close to the best there is. Open one to see what it sells for.".into())).child(listed(sell))))
            .when(n_leave > 0, |d| d.child(self.fold("bulk-rest", "Leave the rest", None, Some(small(plural(n_leave, "item"))), || listed(leave).into_any_element(), me)))
            .child(row().child(link("bulk-x", "Clear this list").on_click(on(store, |s, cx| {
                s.bulk = None;
                cx.notify();
            }))))
    }
}

/// "A typical rare at your level would give +92% damage, this one −30%."
fn typical(v: &DropVerdict, s: &Store) -> Option<String> {
    let up = slot_values(s.analysis.as_deref()?).into_iter().find(|x| x.slot == v.slot)?.upgrade?;
    let (what, a, b) = if up.dps_pct.abs() >= up.ehp_pct.abs() { ("damage", up.dps_pct, v.delta.dps_pct) } else { ("tankiness", up.ehp_pct, v.delta.ehp_pct) };
    if a.abs() < 1.0 {
        return None;
    }
    let n = |x: f64| if x.abs() < 0.5 { "nothing".into() } else { format!("{}{:.0}%", if x > 0.0 { "+" } else { "−" }, x.abs()) };
    Some(format!("A typical rare at your level would give {} {what}, this one {}.", n(a), n(b)))
}

/// One item in a list: picture, name, a quiet line; at the right the answer and what it changes.
fn item_row(s: &Store, id: ElementId, name: &str, slot: &str, sub: String, word: Option<&'static str>, impact: &str) -> Stateful<Div> {
    let parts = change_parts(impact);
    press_row(id)
        .py(px(10.))
        .child(art_tile(s.art_for(&[name]), slot_icon(slot), 44.))
        .child(col().gap(px(0.)).flex_1().child(body(name.to_string())).child(label(sub)))
        .map(|d| match word {
            Some(w) => d.child(col().gap(px(0.)).flex_none().max_w(px(220.)).items_end().child(body(w)).when(!parts.is_empty(), |d| d.child(gain_text(impact).justify_end().text_color(c(SOFT))))),
            None => d.when(!parts.is_empty(), |d| d.child(gain_text(impact).flex_none().max_w(px(220.)).justify_end().text_size(px(T_BODY)).line_height(px(22.)))),
        })
}

/// What similar items sell for.
fn price_row(ch: &Check, s: &Store, store: &Entity<Store>) -> Option<Div> {
    let listed = crate::extras::asking_price(&ch.raw).is_some();
    let name = if listed { "Is that a fair price?" } else { "What it sells for" };
    let look = |t: &'static str| quiet("price", t).on_click(on(store, |s, cx| s.price_check(cx)));
    Some(match (&ch.price, ch.price_busy) {
        (_, true) => action_row(name, "Looking at similar items on the trade site…", quiet("price", "Look it up").busy(true)),
        (Some(Ok(p)), _) => {
            let url = p.url.clone();
            // (the site stops counting there)
            let of = if p.total >= 10_000 { "over 10,000".into() } else if p.total == 1 { "one".to_string() } else { super::tabs::gold(p.total as f64) };
            let about = match p.about() {
                _ if p.prices.is_empty() => format!("Nobody sells one {} right now.", p.basis),
                Some(x) => format!("{}. That's what others ask for one {}{}.", cap(&x), p.basis, if p.total < 4 { format!(", but there's only {of} for sale") } else { format!(", {of} for sale") }),
                None => format!("Cheapest of {of} {}: {}.", p.basis, list(&p.prices.iter().take(5).map(|(a, cur)| price_words(*a, cur)).collect::<Vec<_>>())),
            };
            action_row(name, about, quiet("trade-open", "See them").on_click(move |_, _, cx| cx.open_url(&url)))
        }
        (Some(Err(e)), _) => action_row(name, sentences(e), look("Try again")),
        (None, _) if can_price(ch, s) || (!s.ssf_mode() && ch.compare.item.rarity == "MAGIC") => action_row(name, ch.sale.words().unwrap_or_else(|| "Finds what similar items cost on the trade site.".into()), look("Look it up")),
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
