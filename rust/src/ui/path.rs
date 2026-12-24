//! What it takes to get an item done, as pictures in a row: the item, then every rune and orb that goes on it, then what that costs
//! together. "Doom Bolt for 6 exalted + 2 × Greater Storm Rune + Artificer's Orb = about 9 exalted".
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::tabs::trim_num;
use super::*;
use crate::brain::{Way, WayKind};
use crate::prices::{about, Prices};
use crate::shop::Buy;

/// Where it starts: an item for sale, the one you wear, or a white one.
pub struct Start {
    /// empty when the line above already says which item it is
    pub name: String,
    /// under the name: what the seller asks, or where you have it from
    pub about: String,
    pub art: Option<std::path::PathBuf>,
    pub slot: String,
    /// what it costs, in Exalted Orbs. None: nobody knows
    pub price: Option<f64>,
    /// said after the sum. None: what it costs together stands next to it already
    pub plus: Option<&'static str>,
}

/// All of it together. None when the price of a part isn't known: half a sum would be a wrong one.
fn sum(start: Option<f64>, takes: &[(String, f64)], prices: Option<&Prices>) -> Option<f64> {
    takes.iter().try_fold(start?, |t, (n, k)| Some(t + prices?.of(n)? * k))
}
/// "2 × Greater Storm Rune". How many it takes for quality is only known roughly.
fn part_name(name: &str, n: f64) -> String {
    let rough = crate::craftplan::QUALITY.contains(&name) && n > 1.0;
    if n == 1.0 { name.to_string() } else { format!("{}{} × {name}", if rough { "About " } else { "" }, trim_num(n)) }
}

fn tile(art: Option<std::path::PathBuf>, glyph: Ico, name: String, under: String) -> Div {
    row().flex_none().gap(px(S8)).child(art_tile(art, glyph, 40.)).child(if name.is_empty() { small(under).max_w(px(170.)) } else { col().gap(px(0.)).max_w(px(170.)).child(small(name).text_color(c(INK))).child(label(under)) })
}
fn sign(t: &'static str) -> Div {
    body(t).flex_none().text_color(c(FAINT))
}

/// None: there's nothing to add to it. `replaces`: said under it when what it has goes.
pub fn path(s: &Store, start: Start, takes: &[(String, f64)], replaces: Option<String>) -> Option<Div> {
    if takes.is_empty() {
        return None;
    }
    let prices = s.prices();
    let total = sum(start.price, takes, prices.as_deref());
    let parts = takes.iter().map(|(n, k)| {
        let costs = prices.as_ref().and_then(|p| p.of(n)).map_or("price unknown".into(), |p| about(p * k));
        let glyph = if n.contains("Rune") { Ico::Diamond } else { Ico::CircleDot };
        // (its sign stays with it when the row wraps)
        row().flex_none().gap(px(S12)).child(sign("+")).child(tile(s.art_for(&[n]), glyph, part_name(n, *k), costs))
    });
    let pictures = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .min_w_0()
            .gap_x(px(S12))
            .gap_y(px(S8))
            .py(px(S8))
            .child(tile(start.art, slot_icon(&start.slot), start.name, start.about))
            .children(parts)
            .when_some(total.zip(start.plus), |d, (t, plus)| d.child(row().flex_none().gap(px(S12)).child(sign("=")).child(small(format!("{}{plus}", about(t))).text_color(c(INK)).font_weight(FontWeight::MEDIUM))));
    Some(col().gap(px(0.)).child(pictures).children(replaces.map(|t| small(t).pb(px(S8)))))
}

/// An offer with what has to go in it. Goes under its name, next to `cost`.
pub fn of_offer(s: &Store, b: &Buy) -> Option<Div> {
    let art = b.exact.icon.as_deref().and_then(crate::art::cached);
    path(s, Start { name: String::new(), about: b.price_words(), art, slot: b.slot.clone(), price: Some(b.price), plus: None }, &b.exact.takes, b.exact.replaces.clone())
}
/// What you pay for an offer in all: what the seller asks, and what has to go in it.
pub fn cost(s: &Store, b: &Buy) -> String {
    cost_words(b, s.prices().as_deref())
}
fn cost_words(b: &Buy, prices: Option<&Prices>) -> String {
    if b.exact.takes.is_empty() {
        return b.price_words();
    }
    match sum(Some(b.price), &b.exact.takes, prices) {
        Some(t) => about(t),
        None => format!("over {}", crate::trade::price_words(b.price, "exalted")),
    }
}
/// A craft on what you wear, or on a white item. Goes under its title, which names the item you wear.
pub fn of_way(s: &Store, w: &Way, slot: &str) -> Option<Div> {
    let new = w.kind == WayKind::CraftNew;
    let art = s.art_for(&[&w.on]);
    let (name, about) = if new { (format!("White {}", w.on), "you find or buy it".into()) } else { (String::new(), "you have it".into()) };
    path(s, Start { name, about, art, slot: slot.into(), price: Some(0.0), plus: Some(if new { " a try, plus the item" } else { "" }) }, &w.takes, None)
}
/// A checked item with what would finish it. Goes where its name has been said.
pub fn of_check(s: &Store, ch: &super::store::Check) -> Option<Div> {
    let (it, f) = (&ch.compare.item, ch.finish.as_ref()?.item.as_ref()?);
    let name = it.display_name();
    let art = s.art_for(&[&name, &it.base_name]);
    let slot = ch.verdict.as_ref().map(|v| v.slot.clone()).unwrap_or_default();
    let (about, price) = match crate::extras::asking_price(&ch.raw) {
        Some(p) => {
            let ex = p.split_once(' ').and_then(|(n, c)| Some(n.parse::<f64>().ok()? * if c == "exalted" { 1.0 } else { s.prices()?.of(c)? }));
            (p, ex)
        }
        None => ("you have it".into(), Some(0.0)),
    };
    path(s, Start { name: String::new(), about, art, slot, price, plus: Some("") }, &f.takes, crate::craftplan::replaces(&f.lost))
}

#[cfg(test)]
mod tests {
    use super::{cost_words, part_name, sum, Prices};
    #[test]
    fn adds_up() {
        let p = Prices { ex: [("storm rune".to_string(), 1.5), ("artificer's orb".to_string(), 0.5)].into(), ..Default::default() };
        let t = |v: &[(&str, f64)]| v.iter().map(|(n, k)| (n.to_string(), *k)).collect::<Vec<_>>();
        let two = t(&[("Artificer's Orb", 2.0), ("Storm Rune", 2.0)]);
        assert_eq!(sum(Some(6.0), &two, Some(&p)), Some(10.0));
        // a part without a price, or an item without one: no sum
        assert_eq!((sum(Some(6.0), &t(&[("Storm Rune", 1.0), ("Odd Rune", 1.0)]), Some(&p)), sum(None, &two, Some(&p)), sum(Some(6.0), &two, None)), (None, None, None));
        let mut b = crate::shop::made_up("Belt", 6.0, 0.1);
        assert_eq!(cost_words(&b, Some(&p)), "6 exalted");
        b.exact.takes = two.clone();
        assert_eq!([cost_words(&b, Some(&p)), cost_words(&b, None)], ["about 10 exalted", "over 6 exalted"]);
        assert_eq!([part_name("Storm Rune", 1.0), part_name("Storm Rune", 2.0), part_name("Armourer's Scrap", 5.0)], ["Storm Rune", "2 × Storm Rune", "About 5 × Armourer's Scrap"]);
    }
}
