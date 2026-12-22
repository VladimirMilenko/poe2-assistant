//! Gear: which slot to improve first, one calm row per slot that opens to everything the app knows about it, and the
//! two ways to get something better: a shopping list for your budget, and uniques worth getting.
use gpui_kit::component::button::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::store::Store;
use super::tabs::{on, trim_num};
use super::view::MainView;
use super::*;
use crate::assess::*;
use crate::assess::list;
use crate::engine::SLOTS;
use crate::model::{Analysis, ItemSummary};
use crate::shop::Buy;

/// "Unique Dyad Crossbow, level 33": what kind of item it is.
fn kind_line(it: &ItemSummary) -> String {
    let rarity = match it.rarity.as_str() {
        "UNIQUE" => "Unique ",
        "RARE" => "Rare ",
        "MAGIC" => "Magic ",
        _ => "",
    };
    let base = if it.base_name.is_empty() { it.display_name() } else { it.base_name.clone() };
    format!("{rarity}{base}{}", if it.req.level > 0.0 { format!(", level {}", it.req.level) } else { String::new() })
}
/// Two columns that become one when there's no room.
fn columns() -> Div {
    div().flex().flex_row().flex_wrap().items_start().gap_x(px(S32)).gap_y(px(S24)).min_w_0()
}
/// One side of the comparison: a label, the item, its lines.
fn column(what: &'static str, item: String) -> Div {
    col().flex_1().min_w(px(280.)).gap(px(6.)).child(col().gap(px(0.)).pb(px(2.)).child(label(what)).child(body(item)))
}
/// A fact in the details of something: readable, small.
fn fact(t: impl IntoElement) -> Div {
    small(t).text_color(c(INK))
}
fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// A unique's mods, each with what it gives you now (Path of Building, one mod removed at a time) or what it does.
pub fn loss_block(l: &crate::uniqueloss::Loss) -> Div {
    let gain_small = |d: &Delta| gain_end(d, true).max_w(px(170.)).text_size(px(T_SMALL)).line_height(px(19.));
    col()
        .gap(px(S8))
        .children(l.skills.iter().map(|s| col().gap(px(0.)).child(fact(s.clone())).child(label("A skill from this item. You lose it with the item."))))
        .children(l.mods.iter().filter(|m| m.skills.is_empty()).map(|m| {
            col()
                .gap(px(0.))
                .child(row().items_start().gap(px(S16)).child(fact(tidy(&m.text)).flex_1()).when(m.measured, |r| r.child(gain_small(&m.delta))))
                .when(!m.measured, |d| d.child(label(m.explain.clone())))
        }))
}

/// Buttons to reach a seller. With your website session: travel to their hideout / have the game send the whisper
/// (the trade site's own buttons). Without: copy the whisper. Always: open the listing on the trade site.
fn seller_actions(store: &Entity<Store>, b: &Buy, id: &str, session: bool) -> Div {
    let who = if b.seller.is_empty() { "the seller".to_string() } else { b.seller.clone() };
    let act = |k: &str, t: &'static str| quiet(SharedString::from(format!("{id}-{k}")), t).h(px(32.)).px(px(S12));
    let main = if let Some(t) = b.hideout_token.clone().filter(|_| session) {
        act("go", "Travel").tooltip(format!("Travel to {who}'s hideout now. You need to be in the game.")).on_click(on(store, move |s, cx| s.use_trade_token(t.clone(), true, cx)))
    } else if let Some(t) = b.whisper_token.clone().filter(|_| session) {
        act("ws", "Whisper").tooltip(format!("The game sends the message to {who} for you. You need to be in the game.")).on_click(on(store, move |s, cx| s.use_trade_token(t.clone(), false, cx)))
    } else {
        let whisper = b.whisper.clone();
        act("wh", "Copy message")
            .tooltip(format!("Copies the message to {who}. Paste it in the game's chat. With your trade site session in Setup, one click sends it."))
            .blocked(whisper.is_empty())
            .on_click(on(store, move |s, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(whisper.clone()));
                s.toast("Copied. Paste it in the game's chat.", Tone::Gray, cx);
            }))
    };
    let url = b.seller_url.clone();
    row().flex_none().gap(px(S4)).child(main).child(site_button(format!("{id}-site"), "Open this listing on the trade site", url))
}
/// Small icon button that opens a web page.
fn site_button(id: String, tip: &'static str, url: String) -> Button {
    Button::new(SharedString::from(id)).ghost().icon(icon(Ico::ExternalLink, 16., c(SOFT))).cursor_pointer().mr(px(-S8)).tooltip(tip).on_click(move |_, _, cx| cx.open_url(&url))
}

/// Something for sale: name, what it does for you, price, how to get it.
fn buy_row(store: &Entity<Store>, b: &Buy, id: &str, session: bool, with_slot: bool) -> Div {
    plain_row()
        .flex_wrap()
        .gap_y(px(S8))
        .child(col().gap(px(0.)).flex_1().min_w(px(200.)).child(body(b.name.clone())).when(with_slot, |d| d.child(label(cap(&slot_name(&b.slot))))).child(gain_text(&b.impact)))
        .child(row().flex_none().gap(px(S16)).child(body(format!("{} ex", trim_num(b.price))).flex_none().font_features(tabular())).child(seller_actions(store, b, id, session)))
}

/// Upgrades found on trade for one slot: biggest gain first.
fn slot_find_list(f: &crate::shop::SlotFind, slot: &str, store: &Entity<Store>, session: bool) -> Div {
    let url = f.url.clone();
    let head = if f.buys.is_empty() {
        format!("Nothing better among the {} best of {} listed under {} exalted.", f.tried, f.total, trim_num(f.budget))
    } else {
        format!("{} better among the {} best of {} listed under {} exalted.", f.buys.len(), f.tried, f.total, trim_num(f.budget))
    };
    col()
        .gap(px(S4))
        .child(row().gap(px(S16)).child(small(head).flex_1()).child(link(SharedString::from(format!("fu-open-{slot}")), "See them all").flex_none().on_click(move |_, _, cx| cx.open_url(&url))))
        .child(rows(f.buys.iter().take(6).enumerate().map(|(i, b)| buy_row(store, b, &format!("fu-{slot}-{i}"), session, false))))
}

impl MainView {
    pub fn gear_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let me = cx.entity();
        let store = self.store.clone();
        let s = store.read(cx);
        let you = a.you();

        // slots that matter: worn, or with a suggestion; the most to gain first
        let values = slot_values(&a);
        let up = |slot: &str| values.iter().find(|v| v.slot == slot).and_then(|v| v.upgrade.clone());
        let mut slots: Vec<(&str, Option<Delta>)> = SLOTS
            .iter()
            .copied()
            .filter(|sl| you.details.items.contains_key(*sl) || a.items.as_ref().and_then(|i| i.slots.get(*sl)).and_then(|e| e.ideal.as_ref()).is_some())
            .map(|sl| (sl, up(sl)))
            .collect();
        slots.sort_by(|x, y| y.1.as_ref().map_or(0.0, |d| d.value).total_cmp(&x.1.as_ref().map_or(0.0, |d| d.value)));

        let head = match slots.first() {
            Some((slot, Some(d))) if d.value > 0.03 => {
                let what = phrases(d, true).0.into_iter().next().unwrap_or_else(|| "a lot".into());
                let better = if slot.contains("Gloves") || slot.contains("Boots") { "Better" } else { "A better" };
                says(&[(format!("{better} {} would give ", slot_name(slot)), INK), (what, GOOD)])
            }
            _ => lead("Your gear is in good shape"),
        };
        let mut out = page()
            .child(
                col()
                    .gap(px(S32))
                    .child(page_head(head, format!("Next to each item: what a good rare at level {} would add. Open one for the details.", you.state.level)))
                    .when(!s.ssf_mode(), |d| d.child(self.shop(s, &store, &me)))
                    .child(rows(slots.iter().map(|(slot, d)| self.slot_row(s, &a, slot, d.as_ref(), &store, &me)))),
            )
            .child(self.uniques(s, &store));

        // the rest, closed until asked for
        let mut more: Vec<Div> = vec![];
        let sv = stat_values(&a);
        if !sv.is_empty() {
            let best = sv.iter().take(2).map(|x| tidy(&x.0.roll_text)).collect::<Vec<_>>();
            more.push(self.fold("stat-worth", "What each stat is worth", small(format!("Most: {}", list(&best))), || stat_worth(&sv).into_any_element(), &me));
        }
        more.extend(self.utility(s, &a, &me));
        more.extend(self.swap(s, &a, &me));
        if let Some(p) = a.plan.as_ref().filter(|p| !p.extra.is_empty()) {
            let names: Vec<String> = p.extra.iter().map(|x| x.name.clone()).collect();
            let inside = || rows(p.extra.iter().map(|x| plain_row().child(col().gap(px(0.)).flex_1().child(body(x.name.clone())).children(x.note.clone().map(small))))).into_any_element();
            more.push(self.fold("guide-items", "Also in the guide", small(list(&names)), inside, &me));
        }
        if !more.is_empty() {
            out = out.child(section("Details", None).child(rows(more)));
        }
        out.into_any_element()
    }

    /// One slot: what you wear, how good it is, what a better one gives. Opens to the details.
    fn slot_row(&self, s: &Store, a: &Analysis, slot: &str, upgrade: Option<&Delta>, store: &Entity<Store>, me: &Entity<Self>) -> Div {
        let cur = a.you().details.items.get(slot);
        let open = self.is_open(slot);
        let (rating, _) = gear_rating(upgrade.map(|u| u.value), cur.is_some());
        let art = cur.and_then(|it| s.art_for(&[it.summary.display_name().as_str(), it.summary.base_name.as_str()]));
        let name = match cur {
            Some(it) => body(it.summary.display_name()),
            None => body("Nothing equipped").text_color(c(SOFT)),
        };
        let sub = if cur.is_some() { format!("{}, {}", cap(&slot_name(slot)), rating.to_lowercase()) } else { cap(&slot_name(slot)) };
        col()
            .gap(px(0.))
            .child(
                press_row(SharedString::from(format!("slot-{slot}")))
                    .py(px(10.))
                    .child(art_tile(art, slot_icon(slot), 44.))
                    .child(col().gap(px(0.)).flex_1().child(name).child(label(sub)))
                    .children(upgrade.filter(|u| u.value > 0.01).map(|u| gain_end(u, false)))
                    .child(chevron(open))
                    .on_click(Self::toggler(me, slot)),
            )
            .when(open, |d| d.child(self.reveal(slot, self.slot_details(s, a, slot, store).pl(px(60.)).pt(px(S8)).pb(px(S32)))))
    }

    fn slot_details(&self, s: &Store, a: &Analysis, slot: &str, store: &Entity<Store>) -> Div {
        let you = a.you();
        let cur = you.details.items.get(slot);
        let eng = a.items.as_ref().and_then(|i| i.slots.get(slot));
        let mut cols = columns();
        if let Some(it) = cur {
            let loss = crate::uniqueloss::for_slot(a, slot);
            // a unique's own mods come with what each is worth; its other lines (runes, implicits) are plain
            let left = column("You wear", kind_line(&it.summary)).children(loss.as_ref().map(loss_block)).children(it.summary.lines.iter().filter(|l| loss.is_none() || l.kind != "explicit").map(|l| {
                if l.kind == "explicit" { fact(l.text.clone()) } else { label(format!("{} ({})", l.text, l.kind)) }
            }));
            cols = cols.child(left);
        }
        if let Some(ideal) = eng.and_then(|e| e.ideal.as_ref()) {
            cols = cols.child(column("Look for", format!("{}, level {}", ideal.base.n, ideal.base.req_level)).children(ideal.affixes.iter().map(|x| fact(tidy(&x.text)))));
        }
        let mut d = col().gap(px(S24)).child(cols);
        if let Some(p) = a.divergence.as_ref().and_then(|d| d.plan_items.get(slot)) {
            let gives = delta(&p.stats, &p.base);
            let usable = p.item.req.level <= you.state.level;
            let name = p.item.display_name();
            let what = if name.strip_prefix("Plan ").unwrap_or(&name) == p.item.base_name { kind_line(&p.item) } else { format!("{name}, {}", kind_line(&p.item)) };
            d = d.child(
                col()
                    .gap(px(0.))
                    .child(label(if usable { "The build wears" } else { "The build wears, later on" }))
                    .child(row().items_start().gap(px(S16)).child(body(what).flex_1()).when(usable && gives.value.abs() > 0.01, |r| r.child(gain_end(&gives, true).text_size(px(T_SMALL)).line_height(px(19.))))),
            );
        }
        let Some(e) = eng else { return d };
        let mut tips: Vec<String> = e.craft.iter().chain(e.notes.iter()).cloned().collect();
        if !e.runes.is_empty() && !tips.iter().any(|t| t.to_lowercase().contains("rune")) {
            tips.push(format!("Runes that fit: {}", list(&e.runes.iter().take(3).map(|r| format!("{} ({})", r.name, r.text)).collect::<Vec<_>>())));
        }
        if !tips.is_empty() {
            d = d.child(col().gap(px(6.)).child(label("Make yours better")).children(tips.into_iter().map(fact)));
        }

        let busy = s.slot_busy.as_deref() == Some(slot);
        let mut acts = div().flex().flex_row().flex_wrap().items_center().gap_x(px(S24)).gap_y(px(S8));
        if e.ideal.is_some() && !s.ssf_mode() {
            let (s1, s2) = (slot.to_string(), slot.to_string());
            acts = acts
                .child(
                    quiet(SharedString::from(format!("find-{slot}")), format!("Find one under {} exalted", trim_num(s.st.shop_budget.max(1.0))))
                        .busy(busy)
                        .blocked(s.slot_busy.is_some() && !busy)
                        .tooltip("Searches the trade site for this slot and tries each listing on your character. The budget is set under \"Find what to buy\".")
                        .on_click(on(store, move |s, cx| s.find_slot_upgrades(s1.clone(), cx))),
                )
                .child(
                    link(SharedString::from(format!("trade-{slot}")), "Open trade site")
                        .busy(s.trade_busy.as_deref() == Some(slot))
                        .tooltip("The same search in your browser, best for your character first. You need to be logged in there.")
                        .on_click(on(store, move |s, cx| s.open_trade(s2.clone(), cx))),
                );
        }
        if !e.regex.is_empty() {
            let rx = e.regex.clone();
            acts = acts.child(link(SharedString::from(format!("cp-{slot}")), "Copy vendor search").tooltip(format!("Paste it in a vendor's search box to light up matching items: {}", e.regex)).on_click(on(store, move |s, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(rx.clone()));
                s.toast("Copied. Paste it in the vendor's search box.", Tone::Gray, cx);
            })));
        }
        d = d.child(acts);
        if busy {
            d = d.child(small("Searching the trade site and trying each listing on your character…"));
        }
        match s.slot_finds.get(slot) {
            Some(Err(e)) => d = d.child(note(Tone::Orange, e.clone())),
            Some(Ok(f)) => {
                // buying replaces a unique: the gains leave out its skills and unmeasured effects
                let lost = crate::uniqueloss::for_slot(a, slot).filter(|_| !f.buys.is_empty()).and_then(|l| crate::uniqueloss::summary(&l));
                d = d.children(lost.map(|t| note(Tone::Orange, t))).child(slot_find_list(f, slot, store, s.session_present));
            }
            None => {}
        }
        d
    }

    /// Shopping list: what to buy on trade within a budget, ranked by gain per Exalted Orb.
    fn shop(&self, s: &Store, store: &Entity<Store>, me: &Entity<Self>) -> Div {
        let st2 = store.clone();
        let budget = segmented("budget", &[(5, "5"), (10, "10"), (25, "25"), (50, "50"), (100, "100")], &(s.st.shop_budget.round() as i64), move |b: &i64, _, cx| {
            let b = *b as f64;
            st2.update(cx, |s, cx| {
                s.st.shop_budget = b;
                s.save(cx);
            })
        });
        let (st3, me2) = (store.clone(), me.clone());
        let go = primary("shop-go", if s.shop_busy { "Searching…" } else { "Search" }).busy(s.shop_busy).on_click(move |_, _, cx| {
            me2.update(cx, |this, _| this.open("shop"));
            st3.update(cx, |s, cx| s.find_buys(cx));
        });
        let d = object()
            .child(col().gap(px(S4)).child(title("Find what to buy")).child(body("Tries what's for sale right now on your character, and picks the most improvement for your money.").text_color(c(SOFT))))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(S24))
                    .gap_y(px(S12))
                    .child(go)
                    .child(row().gap(px(S12)).flex_none().child(label("Up to")).child(budget).child(label("exalted"))),
            );
        if s.shop_busy {
            return d.child(plain_row().child(body("Going through your slots. This takes about a minute.").text_color(c(SOFT))));
        }
        match &s.shop {
            None => d,
            Some(Err(e)) => d.child(note(Tone::Orange, e.clone())),
            Some(Ok(p)) if p.best.is_empty() => d.child(small(format!("Nothing better under {:.0} exalted in the {} slots searched. A bigger budget may help.", p.budget, p.searched.len()))),
            Some(Ok(p)) => {
                // one line that says what to buy; the listings open under it
                let spent: f64 = p.pick.iter().map(|b| b.price).sum();
                let sum = if p.pick.is_empty() { "Better items found, but none within your budget".to_string() } else { format!("Worth buying: {}, for {} exalted", list(&p.pick.iter().map(|b| slot_name(&b.slot)).collect::<Vec<_>>()), trim_num(spent)) };
                let open = self.is_open("shop");
                let mut results = col().gap(px(0.)).child(press_row("shop-open").child(body(sum).flex_1()).child(chevron(open)).on_click(Self::toggler(me, "shop")));
                if open {
                    let is_pick = |b: &&Buy| p.pick.iter().any(|x| x.slot == b.slot);
                    let listed = |v: Vec<&Buy>, k: &str| rows(v.into_iter().enumerate().map(|(i, b)| buy_row(store, b, &format!("sl-{k}{i}"), s.session_present, true)));
                    let rest: Vec<&Buy> = p.best.iter().filter(|b| !is_pick(b)).collect();
                    let mut l = col().gap(px(S16)).child(listed(p.best.iter().filter(is_pick).collect(), "p"));
                    if !rest.is_empty() {
                        l = l.child(col().gap(px(S4)).child(label("Also better than what you wear")).child(listed(rest, "r")));
                    }
                    if !p.nothing.is_empty() {
                        l = l.child(label(format!("Nothing better under your budget for: {}.", list(&p.nothing.iter().map(|x| slot_name(x)).collect::<Vec<_>>()))));
                    }
                    results = results.child(self.reveal("shop", l));
                }
                d.child(results)
            }
        }
    }

    /// Uniques you can wear now that beat what you have, best first, with trade prices.
    fn uniques(&self, s: &Store, store: &Entity<Store>) -> Div {
        let ssf = s.ssf_mode();
        let about = if ssf { "Tries every unique you can wear on your character, so you know which ones to keep." } else { "Tries every unique you can wear on your character, with what they usually cost." };
        let mut d = col().gap(px(S12)).child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_x(px(S24))
                .gap_y(px(S12))
                .child(col().gap(px(S4)).flex_1().min_w(px(280.)).child(title("Uniques worth getting")).child(small(about)))
                .child(quiet("uniq-go", if s.uniques_busy { "Trying them on…" } else { "Find uniques" }).busy(s.uniques_busy).on_click(on(store, |s, cx| s.find_uniques(cx)))),
        );
        match &s.uniques {
            Some(Err(e)) => d = d.child(note(Tone::Orange, e.clone())),
            Some(Ok(list)) if list.is_empty() => d = d.child(small("None that you can wear yet beats your gear.")),
            Some(Ok(list)) => {
                d = d.child(rows(list.iter().enumerate().map(|(i, u)| {
                    let price = match &u.price {
                        Some((a, cur)) => {
                            let name = crate::trade::currency_name(cur);
                            format!("{} {name}{}", trim_num(*a), if *a != 1.0 && name.ends_with("Orb") { "s" } else { "" })
                        }
                        None if u.url.is_some() => "Not for sale".into(),
                        None => String::new(),
                    };
                    let level = if u.req > 0.0 { format!(", level {}", u.req) } else { String::new() };
                    plain_row()
                        .flex_wrap()
                        .gap_y(px(S8))
                        .child(col().gap(px(0.)).flex_1().min_w(px(200.)).child(body(u.name.clone())).child(label(format!("{}: {}{level}", cap(&slot_name(&u.slot)), u.base))).child(gain_text(&u.impact)))
                        .when(!ssf, |r| r.child(body(price).flex_none().when(u.price.is_none(), |d| d.text_color(c(FAINT))).font_features(tabular())))
                        .when_some(u.url.clone(), |r, url| r.child(site_button(format!("ut-{i}"), "Open on the trade site", url)))
                })))
            }
            None => {}
        }
        d
    }

    /// Charms and flasks: what you run, empty charm slots, charms against what threatens you, bigger flasks.
    fn utility(&self, s: &Store, a: &Analysis, me: &Entity<Self>) -> Option<Div> {
        let misc = s.misc.clone()?;
        let name = "Charms and flasks";
        let Some(u) = crate::extras::utility_advice(a, &misc, s.rewards_done().contains("a2-relics") as usize) else {
            return Some(plain_row().child(body(name).w(px(200.)).flex_none()).child(small("Link your account in Setup to see the ones you carry.").flex_1()));
        };
        let used = u.charms.len();
        let free = u.charm_slots.map_or(0, |n| n.saturating_sub(used));
        let about = match (free, u.flask_upgrades.len()) {
            (0, 0) => small(format!("{} and {}", plural(u.flasks.len(), "flask"), plural(used, "charm"))),
            (0, n) => small(format!("{} you could replace with a bigger one", plural(n, "flask"))),
            (n, _) => small(format!("{} empty. A charm there is free protection.", plural(n, "charm slot"))).text_color(c(WARN)),
        };
        let worn = |e: &crate::extras::Equipped| {
            row()
                .items_start()
                .gap(px(S12))
                .flex_1()
                .min_w(px(280.))
                .child(art_tile(s.art_for(&[e.name.as_str(), e.base.as_str()]), Ico::FlaskConical, 36.))
                .child(col().flex_1().gap(px(0.)).child(fact(e.name.clone())).children(e.mods.iter().take(3).map(|m| label(m.clone()))))
        };
        let inside = || {
            let slots = match (u.charm_slots, u.belt_slots) {
                (Some(n), Some(b)) if n > b => format!("{used} of {n} charm slots used. {b} from your belt, {} from the campaign.", n - b),
                (Some(n), _) => format!("{used} of {} used, from your belt.", plural(n, "charm slot")),
                _ => format!("{} equipped.", plural(used, "charm")),
            };
            col()
                .gap(px(S24))
                .child(columns().children(u.flasks.iter().chain(u.charms.iter()).map(worn)))
                .child(small(format!("Charms fire by themselves when something bad happens to you; flasks are your emergency heal. {slots}")))
                .when(!u.suggest.is_empty(), |d| {
                    d.child(col().gap(px(S8)).child(label("Charms worth carrying")).children(u.suggest.iter().map(|(n, what, why)| col().gap(px(0.)).child(fact(inks(&[(format!("{n}. "), INK), (format!("{}.", cap(why)), SOFT)]))).child(label(what.clone())))))
                })
                .when(!u.flask_upgrades.is_empty(), |d| {
                    d.child(col().gap(px(S8)).child(label("Bigger flasks you can use")).children(u.flask_upgrades.iter().map(|(have, better, why)| fact(inks(&[(format!("{have} → "), SOFT), (format!("{better}. "), INK), (format!("{}.", cap(why)), SOFT)])))))
                })
                .into_any_element()
        };
        Some(self.fold("utility", name, about, inside, me))
    }

    /// The second weapon set (switch with X in game).
    fn swap(&self, s: &Store, a: &Analysis, me: &Entity<Self>) -> Option<Div> {
        let sw = crate::extras::swap_set(a);
        if sw.items.is_empty() && sw.plan.is_empty() {
            return None;
        }
        let about = if sw.items.is_empty() { small("Your second weapon set is empty.").text_color(c(WARN)) } else { small(list(&sw.items.iter().map(|x| x.1.clone()).collect::<Vec<_>>())) };
        let inside = || {
            col()
                .gap(px(S24))
                .child(small("Your second weapon set. Skills that use it switch to it by themselves."))
                .when(!sw.items.is_empty(), |d| {
                    d.child(columns().children(sw.items.iter().map(|(slot, name, base)| {
                        row().items_start().gap(px(S12)).flex_1().min_w(px(280.)).child(art_tile(s.art_for(&[name.as_str(), base.as_str()]), Ico::ArrowLeftRight, 36.)).child(col().flex_1().gap(px(0.)).child(fact(name.clone())).child(label(format!("{slot}: {base}"))))
                    })))
                })
                .when(!sw.plan.is_empty(), |d| d.child(col().gap(px(S4)).child(label("The build's second set")).children(sw.plan.iter().map(|(slot, name)| fact(inks(&[(format!("{slot}:  "), FAINT), (name.clone(), INK)]))))))
                .into_any_element()
        };
        Some(self.fold("swap", "Weapon swap", about, inside, me))
    }
}

/// One good roll of each stat at your level, by what it gives you.
fn stat_worth(sv: &[(crate::model::StatValue, Delta)]) -> Div {
    let top = sv.iter().map(|x| x.1.value).fold(0.0_f64, f64::max).max(1e-9);
    col().gap(px(S8)).child(small("One good roll of each at your level, tried on your character. Prefer the ones at the top when you choose between items.")).child(rows(sv.iter().filter(|x| x.1.value > 0.001).take(10).map(|(v, d)| {
        let slots: Vec<String> = v.slots.iter().map(|x| slot_name(x)).collect();
        plain_row()
            .child(col().gap(px(0.)).flex_1().child(body(tidy(&v.roll_text))).when(!slots.is_empty(), |c_| c_.child(label(cap(&list(&slots))))))
            .child(progress((d.value / top) as f32, 96.))
            .child(gain_end(d, true).w(px(176.)))
    })))
}
