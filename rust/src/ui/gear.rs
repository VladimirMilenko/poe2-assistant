//! Gear: which slot to improve first, one calm row per slot that opens to everything the app knows about it, and the
//! two ways to get something better: a shopping list for your budget, and uniques worth getting.
use gpui_kit::component::button::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::store::Store;
use super::home::better;
use super::tabs::{best_gain, on, step_head, trim_num};
use super::view::MainView;
use super::ways::Promise;
use super::*;
use crate::assess::*;
use crate::assess::list;
use crate::brain::{Step, StepKind};
use crate::craftplan::on_worn;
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
/// A unique's mods, each with what it gives you now (Path of Building, one mod removed at a time) or what it does.
pub fn loss_block(l: &crate::uniqueloss::Loss, worn: &[(String, String)]) -> Div {
    let gain_small = |d: &Delta| gain_end(d, true).max_w(px(170.)).text_size(px(T_SMALL)).line_height(px(19.));
    col()
        .gap(px(S8))
        .children(l.skills.iter().map(|s| col().gap(px(0.)).child(small(s.clone())).child(label("A skill from this item. You lose it with the item."))))
        .children(l.mods.iter().filter(|m| m.skills.is_empty()).map(|m| {
            col()
                .gap(px(0.))
                .child(row().items_start().gap(px(S16)).child(small(crate::extras::rolled(&m.text, worn).unwrap_or_else(|| tidy(&m.text))).flex_1()).when(m.measured, |r| r.child(gain_small(&m.delta))))
                .when(!m.measured, |d| d.child(label(m.explain.clone())))
        }))
}

/// Buttons to reach a seller. With your website session: travel to their hideout / have the game send the whisper
/// (the trade site's own buttons). Without: copy the whisper. Always: open the listing on the trade site. `show`: on the way to
/// the seller, where the item lies in their shop is what you need next.
fn seller_actions(store: &Entity<Store>, b: &Buy, id: &str, session: bool, loud: bool, show: impl Fn(&mut App) + 'static) -> Div {
    let who = if b.seller.is_empty() { "the seller".to_string() } else { b.seller.clone() };
    let act = |k: &str, t: &'static str| {
        let key = SharedString::from(format!("{id}-{k}"));
        if loud { primary(key, t) } else { quiet(key, t).h(px(32.)).px(px(S12)) }
    };
    let url = b.seller_url.clone();
    let main = if let Some(p) = crate::travel::Press::of(b).filter(|_| session) {
        let (name, tip) = match p.act {
            crate::travel::Act::Travel if b.again => ("Go anyway", format!("Others want this one too. Travel to {who}'s hideout all the same.")),
            crate::travel::Act::Travel => ("Travel", format!("Travel to {who}'s hideout now. You need to be in the game.")),
            crate::travel::Act::Whisper => ("Whisper", format!("The game sends the message to {who} for you. You need to be in the game.")),
        };
        act("go", name).tooltip(tip).on_click({
            let go = on(store, move |s, cx| s.press_seller(p.clone(), cx));
            move |e, w, cx| {
                show(cx);
                go(e, w, cx)
            }
        })
    } else if b.whisper.is_empty() || !b.in_person {
        // instant buyout: nobody to write to, only the site's own button
        return row().flex_none().child(act("op", "Open").tooltip("Opens it on the trade site. Press Travel to Hideout there. With your trade site session in Setup, one click here takes you to the seller.").on_click(move |_, _, cx| {
            show(cx);
            cx.open_url(&url)
        }));
    } else {
        let whisper = b.whisper.clone();
        act("wh", "Copy message")
            .tooltip(format!("Copies the message to {who}. Paste it in the game's chat. With your trade site session in Setup, one click sends it."))
            .blocked(whisper.is_empty())
            .on_click({
                let copy = on(store, move |s, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(whisper.clone()));
                    s.toast("Copied. Paste it in the game's chat.", Tone::Gray, cx);
                });
                move |e, w, cx| {
                    show(cx);
                    copy(e, w, cx)
                }
            })
    };
    row().flex_none().gap(px(S4)).child(main).child(site_button(format!("{id}-site"), "Open exactly this one on the trade site", url))
}
/// Small icon button that opens a web page.
fn site_button(id: String, tip: &'static str, url: String) -> Button {
    Button::new(SharedString::from(id)).ghost().icon(icon(Ico::ExternalLink, 16., c(SOFT))).cursor_pointer().mr(px(-S8)).tooltip(tip).on_click(move |_, _, cx| cx.open_url(&url))
}

const EARLIER: &str = "Tried on your character as it was then. Search again for the gains now.";
/// Said once above results: what the button next to each one does. Empty when that button says it all.
pub(super) fn how_to_buy(buys: &[Buy], session: bool) -> String {
    let (person, instant) = (buys.iter().any(|b| b.in_person), buys.iter().any(|b| !b.in_person));
    let ended = session && buys.iter().any(|b| b.fee.is_some()) && buys.iter().all(|b| b.hideout_token.is_none());
    if session && !person && !ended {
        return String::new();
    }
    let mut say = vec![];
    if person && !instant {
        say.push("Nothing better turned up for instant buyout, so these are sold in person.");
    }
    if ended {
        // the site shows its buttons to everyone who's signed in
        say.push("Your trade site sign-in has probably ended, so Travel isn't offered. Paste a new one in Setup, Trade in one click.");
    } else if instant && session {
        say.push("Travel takes you to the seller's hideout, where you buy it without waiting for an answer.");
    } else if instant {
        say.push("Instant buyout: open it on the trade site and press Travel to Hideout there. You don't wait for the seller.");
    }
    if person {
        if instant {
            say.push("For what's sold in person:");
        }
        say.push(if session && buys.iter().any(|b| b.in_person && b.whisper_token.is_some()) {
            "Whisper has the game write to the seller, who then invites you."
        } else {
            "Copy the message and paste it in the game's chat. The seller invites you."
        });
    }
    if session && !ended {
        say.push("You need to be in the game.");
    }
    say.join(" ")
}

/// What's on an offer and where it lies, so you know it when you see it, and what it is as it's sold. None: nothing to tell.
fn on_it(b: &Buy) -> Option<Div> {
    let x = &b.exact;
    if x.stats.is_empty() && x.place.is_none() && x.done.is_none() && !b.in_person {
        return None;
    }
    let place = x.place.as_ref().map(|t| small(format!("In the seller's shop: {}.", t.trim_start_matches("in the "))));
    Some(col().gap(px(S8)).children(place).child(col().gap(px(0.)).children(x.stats.iter().map(|t| small(t.clone())))).children(x.done.clone().map(label)).when(b.in_person, |d| d.child(label("Sold in person"))))
}
/// Its details are open or not whatever place it has in the list.
fn offer_key(id: &str, b: &Buy) -> String {
    format!("offer-{}", if b.listing.is_empty() { id } else { &b.listing })
}
/// Opens the details `key`, and leaves them open.
fn shower(me: &Entity<MainView>, key: String) -> impl Fn(&mut App) + 'static {
    let me = me.clone();
    move |cx| {
        me.update(cx, |v, cx| {
            if !v.is_open(&key) {
                v.open(&key);
                cx.notify();
            }
        })
    }
}

/// Upgrades found on trade for one slot, the one to buy first.
fn slot_find_list(s: &Store, f: &crate::shop::SlotFind, slot: &str, offers: Div) -> Div {
    let url = f.url.clone();
    let head = if f.buys.is_empty() {
        format!("Nothing better for sale under {} exalted. The app tried the {} best of {}.", trim_num(f.budget), f.tried, f.total)
    } else {
        format!("{} better than yours, of {} for sale. {}", cap(&count(f.buys.len())), f.total, how_to_buy(&f.buys, s.session_present)).trim_end().to_string()
    };
    col()
        .gap(px(S4))
        .child(row().gap(px(S16)).child(small(head).flex_1()).child(link(SharedString::from(format!("fu-open-{slot}")), "See them all").flex_none().on_click(move |_, _, cx| cx.open_url(&url))))
        .when(f.unpriced > 0, |d| d.child(label(format!("{} left out: priced in another currency, and the app doesn't know its rate.", plural(f.unpriced, "item")))))
        .child(offers)
}

/// What came of looking for something like the guide's item, in words.
fn like_guide_head(f: &crate::shop::SlotFind, session: bool) -> String {
    let g = f.guide.clone().unwrap_or_default();
    let mut say = vec![];
    if f.buys.is_empty() {
        say.push(if g.wanted.is_empty() { "Nobody is selling it right now.".to_string() } else { format!("Nothing like it is for sale under {} exalted right now.", trim_num(f.budget)) });
    } else {
        if !g.wanted.is_empty() {
            say.push(format!("{} like it for sale.", f.total));
        }
        if g.from_level.is_none() && !f.buys.iter().any(|b| b.kind.is_upgrade()) {
            say.push(if g.wanted.is_empty() { "It isn't worth wearing yet." } else { "None of these is worth wearing yet." }.to_string());
        }
        say.push(how_to_buy(&f.buys, session));
    }
    if let Some(n) = g.from_level {
        say.insert(0, format!("You can wear it from level {n}.{}", if f.buys.is_empty() { "" } else { " The numbers are what it would give you as you are now." }));
    }
    say.retain(|t| !t.is_empty());
    say.join(" ")
}

impl MainView {
    /// The item the guide wears in a slot, what's on it, and the search for one like it.
    fn guide_item(&self, s: &Store, a: &Analysis, slot: &str, p: &crate::model::PlanItem, me: &Entity<Self>) -> Div {
        let gives = delta(&p.stats, &p.base);
        let usable = p.item.req.level <= a.you().state.level;
        let name = p.item.display_name();
        let what = if name.strip_prefix("Plan ").unwrap_or(&name) == p.item.base_name { kind_line(&p.item) } else { format!("{name}, {}", kind_line(&p.item)) };
        let own: Vec<Div> = crate::uniqueloss::whole_lines(&p.item.lines).iter().filter(|l| l.0 == "explicit").map(|l| small(tidy(&l.1))).collect();
        let (unique, some) = (p.item.rarity == "UNIQUE", !own.is_empty());
        let mut d = col()
            .gap(px(S12))
            .child(
                col()
                    .gap(px(0.))
                    .child(label(if usable { "The build wears" } else { "The build wears, later on" }))
                    .child(row().items_start().gap(px(S16)).child(body(what).flex_1()).when(usable && gives.value.abs() > 0.01, |r| r.child(gain_end(&gives, true).text_size(px(T_SMALL)).line_height(px(22.)))))
                    .children(own),
            );
        if s.ssf_mode() || !(unique || some && matches!(p.item.rarity.as_str(), "RARE" | "MAGIC")) {
            return d;
        }
        let at = crate::shop::guide_key(slot);
        let busy = s.slot_busy.as_deref() == Some(at.as_str());
        let sl = slot.to_string();
        let (text, tip) = if unique {
            ("Find it on trade".to_string(), "Searches the trade site for this unique, at any price, and shows what it would do for you now.")
        } else {
            (format!("Find one like it under {} exalted", trim_num(s.st.shop_budget.max(1.0))), "Searches the trade site for the same kinds of stats, in amounts you can get at your level, and tries each item on your character.")
        };
        d = d.child(row().child(quiet(SharedString::from(format!("like-{slot}")), text).busy(busy).blocked(s.slot_busy.is_some() && !busy).tooltip(tip).on_click(on(&self.store, move |s, cx| s.find_like_guide(sl.clone(), cx)))));
        if busy {
            return d.child(small("Looking for it and trying it on your character. This takes a few seconds."));
        }
        match s.found(&at) {
            None => d,
            Some(Err(e)) => d.child(note(Tone::Orange, sentences(e))),
            Some(Ok(f)) => {
                let url = f.url.clone();
                let g = f.guide.clone().unwrap_or_default();
                let head = like_guide_head(f, s.session_present);
                let offers = rows(f.buys.iter().take(6).enumerate().map(|(i, b)| {
                    let (id, like) = (format!("like-{slot}-{i}"), b.exact.like.clone().map(small));
                    if i == 0 { self.offer(s, b, &id, like, None, false, me) } else { self.other_offer(s, b, &id, like, None, me) }
                }));
                d.child(
                    col()
                        .gap(px(S4))
                        .child(row().items_start().gap(px(S16)).child(small(head).flex_1()).child(link(SharedString::from(format!("like-open-{slot}")), "See them all").flex_none().on_click(move |_, _, cx| cx.open_url(&url))))
                        .when(!g.wanted.is_empty(), |d| d.child(label(format!("Looked for, at your level: {}.", list(&g.wanted)))))
                        .when(!g.later.is_empty(), |d| d.child(label(format!("Not on items you can wear yet: {}.", list(&g.later)))))
                        .when(f.unpriced > 0, |d| d.child(label(format!("{} left out: priced in another currency, and the app doesn't know its rate.", plural(f.unpriced, "item")))))
                        .child(offers),
                )
            }
        }
    }
    /// The first `n` offers for one slot: the one to buy, with why, then the others on a line each, opening to how they compare to
    /// that one. `loud`: getting the first is the page's main action.
    pub(super) fn offer_rows(&self, s: &Store, buys: &[Buy], n: usize, id: &str, loud: bool, me: &Entity<Self>) -> Div {
        let why = crate::shop::why_best(buys);
        rows(buys.iter().take(n).enumerate().map(|(i, b)| {
            let id = format!("{id}-{i}");
            if i > 0 {
                return self.other_offer(s, b, &id, None, Some(crate::shop::against(&buys[0], b)), me);
            }
            let over = why.as_ref().map(|_| small("Best one to buy").text_color(c(ACCENT)).font_weight(FontWeight::MEDIUM));
            self.offer(s, b, &id, over, why.clone(), loud, me)
        }))
    }
    /// One to buy: what it gives, what goes in it, what that costs together, and the button to get it. `over`: a line above its name.
    fn offer(&self, s: &Store, b: &Buy, id: &str, over: Option<Div>, why: Option<String>, loud: bool, me: &Entity<Self>) -> Div {
        let key = offer_key(id, b);
        let open = self.is_open(&key);
        let known = on_it(b).map(|d| (link(SharedString::from(format!("{id}-more")), if open { "Hide details" } else { "Details" }).on_click(Self::toggler(me, &key)), d));
        let (more, details) = known.unzip();
        // (the details open under the button, so it stays where it was pressed)
        let top = row()
            .gap(px(S16))
            .flex_wrap()
            .gap_y(px(S8))
            .child(
                col()
                    .gap(px(0.))
                    .flex_1()
                    .min_w(px(200.))
                    .children(over)
                    .child(body(b.name.clone()))
                    .child(gain_text(&b.impact))
                    .children(b.exact.fits.filter(|_| !b.exact.tipped).map(|f| label(f.mark())))
                    .children(super::path::of_offer(s, b))
                    .children(why.map(label)),
            )
            .child(row().flex_none().gap(px(S16)).child(body(super::path::cost(s, b)).flex_none().font_features(tabular())).child(seller_actions(&self.store, b, id, s.session_present, loud, shower(me, key.clone()))));
        col().gap(px(0.)).py(px(14.)).child(top).children(more.map(|l| row().child(l))).children(details.filter(|_| open).map(|d| self.reveal(&key, d)))
    }
    /// Any other: a line that opens. `over`: a line above its name; `against`: how it compares to the one to buy.
    fn other_offer(&self, s: &Store, b: &Buy, id: &str, over: Option<Div>, against: Option<String>, me: &Entity<Self>) -> Div {
        let key = offer_key(id, b);
        let open = self.is_open(&key);
        let takes = !b.exact.takes.is_empty();
        let details = || col().gap(px(0.)).pb(px(S16)).children(super::path::of_offer(s, b)).children(against.map(label)).children(on_it(b));
        col()
            .gap(px(0.))
            .child(
                row()
                    .flex_wrap()
                    .gap_x(px(S24))
                    .child(
                        press_row(SharedString::from(format!("{id}-row")))
                            .py(px(S8))
                            .flex_1()
                            .min_w(px(260.))
                            .child(col().gap(px(0.)).flex_1().children(over).child(body(b.name.clone())).child(gain_text(&b.impact)).children(b.exact.fits.filter(|_| !b.exact.tipped).map(|f| label(f.mark()))))
                            .child(col().gap(px(0.)).flex_none().items_end().child(body(super::path::cost(s, b)).font_features(tabular())).when(takes, |d| d.child(label(if b.exact.replaces.is_some() { "new runes included" } else { "runes included" }))))
                            .child(chevron(open))
                            .on_click(Self::toggler(me, &key)),
                    )
                    .child(seller_actions(&self.store, b, id, s.session_present, false, shower(me, key.clone()))),
            )
            .when(open, |d| d.child(self.reveal(&key, details())))
    }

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
        // what a better item adds today. The plan's gains count on top of the steps before them, so only its very first step
        // has a number (and a reason) that holds here
        let first = s.brain.as_ref().and_then(|p| p.steps.first()).filter(|x| x.slot.is_some() && matches!(x.kind, StepKind::Wear | StepKind::Gear));
        let step = |slot: &str| first.filter(|x| x.slot.as_deref() == Some(slot));
        // (what an ideal one gives is only how good the slot is now. What to expect: see `Promise`)
        let ideal = |slot: &str| values.iter().find(|v| v.slot == slot).and_then(|v| v.upgrade.clone());
        let up = |slot: &str| match (step(slot).filter(|x| !on_worn(x)), s.found(slot)) {
            (_, Some(Ok(f))) if !f.buys.is_empty() => Promise::sure(&f.buys[0].delta),
            (Some(x), _) => Promise::of(x),
            (None, Some(Ok(_))) => Promise { nothing: true, ..Default::default() },
            _ => ideal(slot).map_or_else(Promise::default, |d| Promise::up_to(&d)),
        };
        let mut slots: Vec<(&str, Promise)> = SLOTS
            .iter()
            .copied()
            .filter(|sl| you.details.items.contains_key(*sl) || a.items.as_ref().and_then(|i| i.slots.get(*sl)).and_then(|e| e.ideal.as_ref()).is_some())
            .map(|sl| (sl, up(sl)))
            .collect();
        slots.sort_by(|x, y| y.1.value().total_cmp(&x.1.value()));

        // a slot the plan starts with comes first, in the page's sentence and in the list
        if let Some(i) = first.and_then(|f| slots.iter().position(|x| Some(x.0) == f.slot.as_deref() && !x.1.nothing)) {
            let x = slots.remove(i);
            slots.insert(0, x);
        }
        let head = match (first, slots.first()) {
            (Some(st), _) if st.kind == StepKind::Wear || on_worn(st) => step_head(&st.title, &st.gain, &sentences(&st.why)),
            (_, Some((slot, p))) if p.value() > 0.03 => {
                let worn = you.details.items.contains_key(*slot);
                let most = if worn { "Of everything you wear, this is where the most is to gain." } else { "You wear nothing there yet, so this is where the most is to gain." };
                let mut why = step(slot).map(|x| sentences(&x.why)).filter(|w| !w.is_empty()).unwrap_or_else(|| most.into());
                if let Some(o) = &p.odds {
                    why += &format!(" A good one you craft gives that, {o}.");
                }
                let d = p.gain.as_ref().map(best_gain).unwrap_or_default();
                page_head(says(&[(format!("{} would give {}", better(slot, worn), if p.up_to { "up to " } else { "" }), INK), (d, GOOD)]), why)
            }
            _ => page_head(lead("Your gear is in good shape"), "Nothing you could easily find would be much better."),
        };
        let about = format!("Next to each item: what a better one for level {} would add. Open it for the details.", you.state.level);
        let mut out = page()
            .child(
                col()
                    .gap(px(S32))
                    .child(head)
                    .when(!s.ssf_mode(), |d| d.child(self.shop(s, &store, &me))),
            )
            .children(self.better_section(s, &|slot: &str| ideal(slot).map(|d| d.value), &me))
            .child(section("What you wear", Some(about.into())).child(rows(slots.iter().map(|(slot, p)| self.slot_row(s, &a, slot, p, ideal(slot).map(|d| d.value), step(slot), &store, &me)))))
            .child(self.uniques(s, &store));

        // the rest, closed until asked for
        let mut more: Vec<Div> = vec![];
        let sv = stat_values(&a);
        if !sv.is_empty() {
            let best = sv.iter().take(2).map(|x| tidy(&x.0.roll_text)).collect::<Vec<_>>();
            more.push(self.fold("stat-worth", "What each stat is worth", Some(format!("Most: {}.", list(&best)).into()), None, || stat_worth(&sv).into_any_element(), &me));
        }
        more.extend(self.utility(s, &a, &me));
        more.extend(self.swap(s, &a, &me));
        if let Some(p) = a.plan.as_ref().filter(|p| !p.extra.is_empty()) {
            let names: Vec<String> = p.extra.iter().map(|x| x.name.clone()).collect();
            let inside = || rows(p.extra.iter().map(|x| plain_row().child(col().gap(px(0.)).flex_1().child(body(x.name.clone())).children(x.note.clone().map(small))))).into_any_element();
            more.push(self.fold("guide-items", "Also in the guide", Some(list(&names).into()), None, inside, &me));
        }
        if !more.is_empty() {
            out = out.child(section("Details", None).child(rows(more)));
        }
        out.into_any_element()
    }

    /// One slot: what you wear, how good it is (`room`: what an ideal one would add), what a better one gives. Opens to the details.
    fn slot_row(&self, s: &Store, a: &Analysis, slot: &str, gives: &Promise, room: Option<f64>, step: Option<&Step>, store: &Entity<Store>, me: &Entity<Self>) -> Div {
        let cur = a.you().details.items.get(slot);
        let open = self.is_open(slot);
        let (rating, _) = gear_rating(room, cur.is_some());
        let art = cur.and_then(|it| s.art_for(&[it.summary.display_name().as_str(), it.summary.base_name.as_str()]));
        let name = match cur {
            Some(it) => body(it.summary.display_name()),
            None => body("Nothing equipped").text_color(c(SOFT)),
        };
        let sub = match step {
            Some(x) if x.kind == StepKind::Wear => format!("{}, you own a better one", cap(&slot_name(slot))),
            _ if cur.is_some() => format!("{}, {}", cap(&slot_name(slot)), rating.to_lowercase()),
            _ => cap(&slot_name(slot)),
        };
        let sub = if gives.nothing { format!("{sub}. {}", super::ways::NOTHING) } else { sub };
        col()
            .gap(px(0.))
            .relative()
            .children(self.landing(slot))
            .child(
                press_row(SharedString::from(format!("slot-{slot}")))
                    .py(px(10.))
                    .child(art_tile(art, slot_icon(slot), 44.))
                    .child(col().gap(px(0.)).flex_1().child(name).child(label(sub)))
                    .children(Some(gives).filter(|p| p.value() > 0.01).and_then(Promise::end))
                    .child(chevron(open))
                    .on_click(Self::toggler(me, slot)),
            )
            .when(open, |d| d.child(self.reveal(slot, self.slot_details(s, a, slot, step, store, me).pl(px(60.)).pt(px(S8)).pb(px(S32)))))
    }

    /// What's known about a slot: first what to do (what was found, what to look for, the search), then what you wear.
    fn slot_details(&self, s: &Store, a: &Analysis, slot: &str, step: Option<&Step>, store: &Entity<Store>, me: &Entity<Self>) -> Div {
        let you = a.you();
        let cur = you.details.items.get(slot);
        let eng = a.items.as_ref().and_then(|i| i.slots.get(slot));
        let ideal = eng.and_then(|e| e.ideal.as_ref());
        let busy = s.slot_busy.as_deref() == Some(slot);
        let mut d = col().gap(px(S24));

        // what to do, when the plan starts with this slot (the page's sentence says what and why)
        let mine = s.improved().and_then(|i| i.items.iter().find(|b| b.slot == slot));
        if let Some(st) = step {
            // (what to do to it stands below)
            if st.kind == StepKind::Wear || on_worn(st) && mine.is_none() {
                let takes = st.ways.first().filter(|_| on_worn(st)).and_then(|w| super::path::of_way(s, w, slot));
                d = d.child(col().gap(px(S4)).children(takes).children((!st.how.is_empty()).then(|| how_lines(&st.how, false))));
            }
        } else if let Some(st) = s.brain.iter().flat_map(|p| p.steps.iter()).find(|x| x.kind == StepKind::Wear && x.slot.as_deref() == Some(slot)) {
            // a later step: what to wear, without the numbers (they count after the steps before it)
            d = d.child(col().gap(px(S4)).child(body(sentences(&st.title))).children((!st.how.is_empty()).then(|| how_lines(&st.how, false))));
        }
        match s.found(slot) {
            Some(Err(e)) => d = d.child(note(Tone::Orange, sentences(e))),
            Some(Ok(f)) => {
                // buying replaces a unique: the gains leave out its skills and unmeasured effects
                let lost = crate::uniqueloss::for_slot(a, slot).filter(|_| !f.buys.is_empty()).and_then(|l| crate::uniqueloss::summary(&l));
                d = d.child(slot_find_list(s, f, slot, self.offer_rows(s, &f.buys, 6, &format!("fu-{slot}"), false, me))).children(lost.map(|t| note(Tone::Orange, t)));
            }
            None => {}
        }

        if let Some(e) = eng {
            let mut acts = div().flex().flex_row().flex_wrap().items_center().gap_x(px(S24)).gap_y(px(S8));
            if ideal.is_some() && !s.ssf_mode() {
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
            let mut find = col().gap(px(S12));
            if let Some(ideal) = ideal {
                let want: Vec<String> = ideal.affixes.iter().map(|x| tidy(&x.text).replace(" / ", " with ")).collect();
                find = find.child(col().gap(px(0.)).child(label("Look for")).child(body(format!("{}, level {}", ideal.base.n, ideal.base.req_level))).children(want.iter().take(3).map(|t| fact(t.clone()))).when(want.len() > 3, |d| d.child(small(format!("Also good: {}.", list(&want[3..]))).pt(px(S4)))));
            }
            find = find.child(acts);
            if busy {
                find = find.child(small("Trying what's for sale on your character. This takes a few seconds."));
            }
            d = d.child(find);
        }
        if let Some(p) = a.divergence.as_ref().and_then(|d| d.plan_items.get(slot)) {
            d = d.child(self.guide_item(s, a, slot, p, me));
        }

        // ── quietly: what you wear, how to make it better, what the build has ──
        if let Some(it) = cur {
            let loss = crate::uniqueloss::for_slot(a, slot);
            let worn = super::item::worn(s, &it.summary.display_name());
            let lines = if worn.is_empty() { crate::uniqueloss::whole_lines(&it.summary.lines) } else { worn.clone() };
            let of = |k: &str| -> Vec<Div> { lines.iter().filter(|l| l.0 == k).map(|l| small(tidy(&l.1))).collect() };
            let mut wear = col().gap(px(S12));
            // a unique's own mods come with what each is worth
            wear = match &loss {
                Some(l) => wear.child(loss_block(l, &worn)),
                None => {
                    let own = of("explicit");
                    if own.is_empty() { wear } else { wear.child(col().gap(px(0.)).children(own)) }
                }
            };
            for (kind, name) in [("implicit", "Built in"), ("enchant", "Enchanted"), ("rune", "From runes")] {
                let v = of(kind);
                if !v.is_empty() {
                    wear = wear.child(col().gap(px(0.)).child(label(name)).children(v));
                }
            }
            let what = if loss.is_some() { "What each line of it gives you." } else { "What's on it." };
            d = d.child(self.fold(&format!("own-{slot}"), format!("Your {}", it.summary.display_name()), Some(format!("{}. {what}", kind_line(&it.summary)).into()), None, || wear.into_any_element(), me));
        }
        if let Some(b) = mine {
            let new = eng.and_then(|_| slot_values(a).into_iter().find(|v| v.slot == slot)?.upgrade).map(|d| d.value);
            d = d.child(col().gap(px(S4)).child(label("Make yours better")).child(self.better_item(s, b, new)));
        } else if s.improved().is_some() && cur.is_some() {
            let locked = s.improved().map_or(false, |i| i.locked.iter().any(|x| x == slot));
            d = d.child(small(if locked { "It's corrupted or mirrored, so the app doesn't suggest changes to it." } else { "Nothing you could add to it is worth the trouble right now." }));
        } else if let Some(e) = eng {
            let mut tips: Vec<String> = e.craft.iter().chain(e.notes.iter()).map(|t| sentences(t)).collect();
            if !e.runes.is_empty() && !tips.iter().any(|t| t.to_lowercase().contains("best rune")) {
                tips.push(format!("Runes that fit: {}.", list(&e.runes.iter().take(3).map(|r| r.name.clone()).collect::<Vec<_>>())));
            }
            if !tips.is_empty() && cur.is_some() {
                d = d.child(col().gap(px(S4)).child(label("Make yours better")).children(tips.into_iter().map(small)));
            }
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
                s.improve_worn(cx); // (what's worth its price depends on it)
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
            Some(Err(e)) => d.child(note(Tone::Orange, sentences(e))),
            Some(Ok(p)) if p.best.is_empty() => d.child(small(format!("Nothing better under {:.0} exalted in the {} slots searched. A bigger budget may help.", p.budget, p.searched.len()))),
            Some(Ok(p)) => {
                let earlier = (!s.shop_is_current()).then(|| label(EARLIER));
                // one line that says what to buy; the listings open under it
                let spent: f64 = p.pick.iter().map(Buy::total).sum();
                let spent = if p.pick.iter().any(|b| b.exact.extra > 0.0) { format!("{}, runes included", crate::prices::about(spent)) } else { format!("{} exalted", trim_num(spent)) };
                let sum = if p.pick.is_empty() { "Better items found, but none within your budget".to_string() } else { format!("Worth buying: {}, for {}", list(&p.pick.iter().map(|b| slot_name(&b.slot)).collect::<Vec<_>>()), spent) };
                let open = self.is_open("shop");
                let mut results = col().gap(px(0.)).child(press_row("shop-open").child(body(sum).flex_1()).child(chevron(open)).on_click(Self::toggler(me, "shop")));
                if open {
                    let is_pick = |b: &&Buy| p.pick.iter().any(|x| x.slot == b.slot);
                    let slot = |b: &Buy| Some(label(cap(&slot_name(&b.slot))));
                    let picks = rows(p.best.iter().filter(is_pick).enumerate().map(|(i, b)| self.offer(s, b, &format!("sl-p{i}"), slot(b), None, false, me)));
                    let rest: Vec<&Buy> = p.best.iter().filter(|b| !is_pick(b)).collect();
                    let about = Some(how_to_buy(&p.best, s.session_present)).filter(|t| !t.is_empty());
                    let mut l = col().gap(px(S16)).pt(px(S8)).children(about.map(small)).child(picks);
                    if !rest.is_empty() {
                        l = l.child(col().gap(px(S4)).child(label("Also better than what you wear")).child(rows(rest.into_iter().enumerate().map(|(i, b)| self.other_offer(s, b, &format!("sl-r{i}"), slot(b), None, me)))));
                    }
                    if !p.nothing.is_empty() {
                        l = l.child(label(format!("Nothing better under your budget for: {}.", list(&p.nothing.iter().map(|x| slot_name(x)).collect::<Vec<_>>()))));
                    }
                    results = results.child(self.reveal("shop", l));
                }
                d.child(col().gap(px(S4)).child(results).children(earlier))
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
            Some(Err(e)) => d = d.child(note(Tone::Orange, sentences(e))),
            Some(Ok(list)) if list.is_empty() => d = d.child(small("None that you can wear yet beats your gear.")),
            Some(Ok(list)) => {
                d = d.children((!s.uniques_are_current()).then(|| label(EARLIER)));
                d = d.child(rows(list.iter().enumerate().map(|(i, u)| {
                    let price = match &u.price {
                        Some((a, cur)) => crate::trade::price_words(*a, cur),
                        None if u.url.is_some() => "Not for sale".into(),
                        None => String::new(),
                    };
                    let level = if u.req > 0.0 { format!(", level {}", u.req) } else { String::new() };
                    plain_row()
                        .flex_wrap()
                        .gap_y(px(S8))
                        .child(col().gap(px(0.)).flex_1().min_w(px(200.)).child(body(u.name.clone())).child(label(format!("{}, {}{level}", u.base, slot_name(&u.slot)))).child(gain_text(&u.impact)))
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
            return Some(plain_row().child(col().gap(px(0.)).flex_1().child(body(name)).child(small("Connect your account in Setup to see the ones you carry."))));
        };
        let used = u.charms.len();
        let free = u.charm_slots.map_or(0, |n| n.saturating_sub(used));
        let (about, state) = match (free, u.flask_upgrades.len()) {
            (0, 0) => (format!("You carry {} and {}.", plural(u.flasks.len(), "flask"), plural(used, "charm")), None),
            (0, n) => (format!("{} you could replace with a bigger one.", if n == 1 { "One flask".into() } else { format!("{} flasks", cap(&count(n))) }), None),
            (n, _) => ("A charm in an empty slot is free protection.".into(), Some(small(format!("{} empty", plural(n, "slot"))).text_color(c(WARN)))),
        };
        let worn = |e: &crate::extras::Equipped| {
            row()
                .items_start()
                .gap(px(S12))
                .flex_1()
                .min_w(px(280.))
                .child(art_tile(s.art_for(&[e.name.as_str(), e.base.as_str()]), Ico::FlaskConical, 36.))
                .child(col().flex_1().gap(px(0.)).child(fact(e.name.clone())).children(e.gives.clone().map(|t| small(cap(&t)))).children(e.mods.iter().take(3).map(|m| label(m.clone()))))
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
                .child(small(format!("Charms work by themselves when something bad happens to you. Flasks are your quick heal. {slots}")))
                .when(!u.suggest.is_empty(), |d| {
                    d.child(col().gap(px(S8)).child(label("Charms worth carrying")).children(u.suggest.iter().map(|(n, what, why)| col().gap(px(0.)).child(fact(inks(&[(format!("{n}. "), INK), (format!("{}.", cap(why)), SOFT)]))).child(label(what.clone())))))
                })
                .when(!u.flask_upgrades.is_empty(), |d| {
                    d.child(col().gap(px(S8)).child(label("Bigger flasks you can use")).children(u.flask_upgrades.iter().map(|b| fact(inks(&[(format!("{} → ", b.have), SOFT), (format!("{}. ", b.better), INK), (format!("{}.", cap(&b.why)), SOFT)])))))
                })
                .into_any_element()
        };
        Some(self.fold("utility", name, Some(about.into()), state, inside, me))
    }

    /// The second weapon set (switch with X in game).
    fn swap(&self, s: &Store, a: &Analysis, me: &Entity<Self>) -> Option<Div> {
        let sw = crate::extras::swap_set(a);
        if sw.items.is_empty() && sw.plan.is_empty() {
            return None;
        }
        let (about, state) = if sw.items.is_empty() { ("Your second weapon set.".to_string(), Some(small("Empty").text_color(c(WARN)))) } else { (list(&sw.items.iter().map(|x| x.1.clone()).collect::<Vec<_>>()), None) };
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
        Some(self.fold("swap", "Weapon swap", Some(about.into()), state, inside, me))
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
