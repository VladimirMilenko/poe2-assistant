//! "Make what you wear better": for every item you wear what to do to it, what that takes, and what it gives (improve.rs).
use gpui_kit::*;

use super::path::Start;
use super::view::MainView;
use super::*;
use crate::assess::{cap, list, slot_name};
use super::store::Store;
use crate::brain::Way;
use crate::craftplan::odds_and_price;
use crate::improve::Better;

/// A new one would give this much more than the improved one, and improving isn't small change.
fn stopgap(b: &Better, new: Option<f64>, budget: f64) -> bool {
    new.map_or(false, |v| v > 0.15 && v > 2.0 * b.gain.value) && (b.cost.more || b.cost.known > 0.25 * budget.max(1.0))
}
/// "+20% damage and +43% tankiness"
fn together_gives(d: &crate::assess::Delta) -> String {
    let (good, bad) = crate::assess::phrases(d, true);
    let v: Vec<String> = good.into_iter().chain(bad).collect();
    if v.is_empty() { "a little".into() } else { list(&v) }
}
/// "Runes and quality", or what the luck takes.
fn uses(b: &Better) -> String {
    let mut v: Vec<String> = vec![];
    for w in &b.plan.sure {
        let t = super::ways::short_way(w);
        if !v.contains(&t) {
            v.push(if v.is_empty() { t } else { t.to_lowercase() });
        }
    }
    match &b.plan.luck {
        Some(w) if v.is_empty() => format!("{}, {}", super::ways::short_way(w), w.chance.map(crate::craftplan::chance_words).unwrap_or_default()),
        _ => list(&v),
    }
}
/// What to do, then what it does, in one breath.
fn to_do(w: &Way) -> Div {
    col().gap(px(0.)).child(body(format!("{}.", w.title))).child(small(w.how.join(" ")).max_w(px(620.)))
}
/// Everything that goes into it, as one row: two steps may take the same orb.
fn together(ways: &[Way]) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = vec![];
    for (n, k) in ways.iter().flat_map(|w| &w.takes) {
        match out.iter_mut().find(|x| x.0 == *n) {
            Some(x) => x.1 += k,
            None => out.push((n.clone(), *k)),
        }
    }
    out
}

impl MainView {
    /// What to do to one item. `new`: what a new one may give.
    pub(super) fn better_item(&self, s: &Store, b: &Better, new: Option<f64>) -> Div {
        let p = &b.plan;
        let art = s.art_for(&[&b.name]);
        let start = Start { name: String::new(), about: "you have it".into(), art, slot: b.slot.clone(), price: Some(0.0), plus: Some("") };
        let mut d = col().gap(px(S12)).children(super::path::path(s, start, &together(&p.sure), None)).children(p.sure.iter().map(to_do));
        if let Some(w) = &p.luck {
            d = d.child(
                col()
                    .gap(px(0.))
                    .child(label(if p.sure.is_empty() { "It takes luck" } else { "After that, if you feel lucky" }))
                    .child(to_do(w))
                    .child(small(odds_and_price(w, true)))
                    .children(w.gain.as_ref().map(|g| small(format!("A typical good one gives {}.", crate::assess::summary(g)))))
                    .child(label("The odds are estimates, because the game doesn't tell how often each stat comes up.").max_w(px(620.))),
            );
        }
        if !p.dear.is_empty() {
            let each: Vec<String> = p.dear.iter().map(|w| format!("{} ({}{})", super::ways::short_way(w).to_lowercase(), w.gain.as_ref().map(crate::assess::summary).unwrap_or_default(), w.price.map(|x| format!(" for {}", crate::prices::about(x))).unwrap_or_default())).collect();
            d = d.child(label(format!("Not worth its price: {}.", list(&each))).max_w(px(620.)));
        }
        if stopgap(b, new, s.st.shop_budget) && !p.sure.is_empty() {
            d = d.child(label("A new one could give far more, and what you put in this one stays in it. So do this only if you'll wear it for a while.").max_w(px(620.)));
        }
        d
    }

    /// All of them, the most worthwhile first. `new`: what a new item may give in a slot. None: there's nothing to say yet.
    pub(super) fn better_section(&self, s: &Store, new: &dyn Fn(&str) -> Option<f64>, me: &Entity<Self>) -> Option<Div> {
        let i = match s.improved() {
            Some(i) => i,
            None if s.improve_busy => return Some(section("Make what you wear better", None).child(small("Trying runes and orbs on everything you wear."))),
            None => return None,
        };
        let sure = i.items.iter().any(|b| !b.plan.sure.is_empty());
        let mut about = if sure {
            let cost = i.cost.words().map(|c| format!(" for {c}")).unwrap_or_default();
            format!("All the sure things together give {}{cost}. Each one counts on top of those above it.", together_gives(&i.gain))
        } else if i.items.is_empty() {
            "There's nothing worth adding to it right now.".into()
        } else {
            "Nothing sure is left to do. What's here takes luck.".to_string()
        };
        if !i.locked.is_empty() {
            about += &format!(" Left out, because corrupted or mirrored: {}.", list(&i.locked.iter().map(|x| slot_name(x)).collect::<Vec<_>>()));
        }
        let row_of = |b: &Better| {
            let key = format!("better-{}", b.slot);
            let open = self.is_open(&key);
            let gain = (!b.plan.sure.is_empty()).then(|| col().gap(px(0.)).flex_none().items_end().child(gain_end(&b.gain, false)).children(b.cost.words().map(label)));
            let head = press_row(SharedString::from(format!("better-row-{}", b.slot)))
                .py(px(10.))
                .child(art_tile(s.art_for(&[&b.name]), slot_icon(&b.slot), 44.))
                .child(col().gap(px(0.)).flex_1().child(body(b.name.clone())).child(label(format!("{}. {}", cap(&slot_name(&b.slot)), cap(&uses(b))))))
                .children(gain)
                .child(chevron(open))
                .on_click(Self::toggler(me, &key));
            let mut d = col().gap(px(0.)).child(head);
            if open {
                d = d.child(self.reveal(&key, self.better_item(s, b, new(&b.slot)).pl(px(60.)).pt(px(S8)).pb(px(S24))));
            }
            d
        };
        let (sure, luck): (Vec<&Better>, Vec<&Better>) = i.items.iter().partition(|b| !b.plan.sure.is_empty());
        let mut all: Vec<Div> = sure.into_iter().map(row_of).collect();
        // (what only takes luck is one line, until asked for)
        if !luck.is_empty() {
            let names = list(&luck.iter().map(|b| slot_name(&b.slot)).collect::<Vec<_>>());
            all.push(self.fold("better-luck", "If you feel lucky", Some(format!("One more stat at random on your {names}.").into()), None, || rows(luck.iter().map(|b| row_of(b))).into_any_element(), me));
        }
        Some(section("Make what you wear better", Some(about.into())).child(rows(all)))
    }
}

#[cfg(test)]
mod tests {
    use super::together;
    use crate::brain::{Way, WayKind};
    #[test]
    fn parts_are_counted_once() {
        let way = |t: &[(&str, f64)]| Way { kind: WayKind::CraftWorn, title: String::new(), how: vec![], chance: None, estimate: false, gain: None, price: None, takes: t.iter().map(|(n, k)| (n.to_string(), *k)).collect(), on: String::new() };
        let t = together(&[way(&[("Artificer's Orb", 1.0), ("Iron Rune", 1.0)]), way(&[("Iron Rune", 1.0), ("Scrap", 5.0)])]);
        assert_eq!(t, [("Artificer's Orb".to_string(), 1.0), ("Iron Rune".to_string(), 2.0), ("Scrap".to_string(), 5.0)]);
    }
}
