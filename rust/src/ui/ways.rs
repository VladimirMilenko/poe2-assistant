//! What a step of the plan promises, and for a gear step the ways to get it: the best one as the step's button, the others
//! behind a line. Buying asks the trade site only when you press the button (its requests are few, and shared with your browser).
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::gear::how_to_buy;
use super::tabs::{on, trim_num};
use super::view::{ago_words, MainView};
use super::*;
use crate::assess::{list, Delta, Tone};
use crate::brain::{Step, Way, WayKind};
pub use crate::craftplan::looks_for_rare;
use crate::craftplan::{chance_words, odds_and_price, only_craft};
use crate::shop::SlotFind;

/// There's a way to get the item that you can start on: making one, or buying (unless nothing was for sale).
pub fn can_start(ways: &[Way]) -> bool {
    ways.iter().any(|w| w.kind != WayKind::CraftWorn && w.gain.is_some())
}

pub const NOTHING: &str = "Nothing better for sale right now";
const LOOK: &str = "Look for one to buy";
const GUESS: &str = "The odds are estimates, because the game doesn't tell how often each stat comes up. The gain is what a good result typically gives.";

/// What the player is told a step gives. For a rare that depends on the best way there is to get one.
#[derive(Clone, Debug, Default)]
pub struct Promise {
    pub gain: Option<Delta>,
    /// nobody knows yet what turns up: this is the most to hope for
    pub up_to: bool,
    /// "roughly 1 in 8 times"
    pub odds: Option<String>,
    /// the trade site had nothing better, and there's no other way
    pub nothing: bool,
}
impl Promise {
    pub fn sure(d: &Delta) -> Promise {
        Promise { gain: Some(d.clone()), ..Default::default() }
    }
    pub fn up_to(d: &Delta) -> Promise {
        Promise { up_to: true, ..Promise::sure(d) }
    }
    pub fn of(s: &Step) -> Promise {
        if !looks_for_rare(s) {
            return Promise::sure(&s.gain);
        }
        match s.ways.iter().find(|w| w.kind != WayKind::CraftWorn) {
            Some(w) if w.kind == WayKind::CraftNew => Promise { gain: w.gain.clone(), odds: w.chance.map(chance_words), ..Default::default() },
            // the trade site was asked (`craftplan::with_offer`)
            Some(w) if w.gain.is_none() => Promise { nothing: true, ..Default::default() },
            Some(w) if !w.estimate => Promise { gain: w.gain.clone(), ..Default::default() },
            _ => Promise::up_to(&s.gain),
        }
    }
    pub fn value(&self) -> f64 {
        self.gain.as_ref().map_or(0.0, |d| d.value)
    }
    /// Under the title of the main thing.
    pub fn main(&self) -> Div {
        let soft = |t: String| body(t).text_color(c(SOFT));
        match &self.gain {
            Some(d) => div().flex().flex_row().flex_wrap().gap_x(px(5.)).min_w_0().child(gain_led(d, if self.up_to { "Up to " } else { "" }, true)).children(self.odds.clone().map(soft)),
            None => div().when(self.nothing, |d| d.child(soft(NOTHING.into()))),
        }
    }
    /// At the end of a row.
    pub fn end(&self) -> Option<Div> {
        let d = self.gain.as_ref()?;
        let line = gain_led(d, if self.up_to { "up to " } else { "" }, false);
        Some(col().gap(px(0.)).flex_none().items_end().child(line).children(self.odds.clone().map(label)))
    }
}

/// "Adds 1–4 to 48–70 Lightning Damage" → "lightning damage": which stat it is, without how much of it.
fn stat_names(line: &str) -> Vec<String> {
    static ROLL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:Adds )?[+−-]?[\d.–-]+%?(?: to [\d.–-]+%?)? (?:(?:increased|to|of) )?(.+)$").unwrap());
    // two stats on one line: "+27–38 to Evasion Rating and 21–26% increased Evasion Rating"
    let mut parts: Vec<String> = vec![];
    for p in line.split(" and ") {
        match parts.last_mut().filter(|_| !p.starts_with(|c: char| c.is_ascii_digit() || c == '+')) {
            Some(x) => *x += &format!(" and {p}"),
            None => parts.push(p.into()),
        }
    }
    let name = |p: &String| {
        let ally = p.strip_prefix("Allies in your Presence have ").or(p.strip_prefix("Allies in your Presence deal "));
        let p = ally.unwrap_or(p);
        let what = ROLL.captures(p).map_or(p, |m| m.get(1).unwrap().as_str());
        let what = what.trim_end_matches(" to Attacks").replace("Damage is taken", "Damage taken").replace("Level of all", "levels for all").to_lowercase();
        if ally.is_some() { format!("{what} for your allies") } else { what }
    };
    parts.iter().map(name).collect()
}
/// "Look for a Bombard Crossbow with these, most useful first:" (or "The best stats it can have, …", for one to make) and the stats
/// after it, as one sentence. Returns the lines to
/// show, and the exact stats that were left out of them.
pub fn shorter(how: &[String]) -> (Vec<String>, Vec<String>) {
    let look = |h: &String| match h.split_once(", most useful first")?.0 {
        "The best stats it can have" => Some("Good stats on it:".to_string()),
        h => h.strip_suffix(" with these").filter(|h| h.starts_with("Look for ")).map(|h| format!("{h} with")),
    };
    let Some((at, what)) = how.iter().enumerate().find_map(|(i, h)| Some((i, look(h)?))) else { return (how.to_vec(), vec![]) };
    let end = how[at + 1..].iter().position(|h| h.starts_with("Take ") || h.starts_with("When you have it")).map_or(how.len(), |n| at + 1 + n);
    let stats = &how[at + 1..end];
    let mut names: Vec<String> = vec![];
    for n in stats.iter().filter(|s| !s.starts_with("Also good")).flat_map(|s| stat_names(s)) {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    let line = format!("{what} {}.", list(&names));
    (how[..at].iter().cloned().chain([line]).chain(how[end..].iter().cloned()).collect(), stats.to_vec())
}

/// What a way uses, in a word or two: "Runes", "Orb of Alchemy".
pub(super) fn short_way(w: &Way) -> String {
    let t = w.title.as_str();
    if t.contains(" Rune") {
        return "Runes".into();
    }
    if t.starts_with("Raise the quality") {
        return "Quality".into();
    }
    let what = t.split_once(" with ").map(|x| x.1).or_else(|| Some(t.strip_prefix("Use ")?.split_once(" on your ")?.0)).unwrap_or(t);
    crate::assess::cap(what.strip_prefix("an ").or(what.strip_prefix("a ")).unwrap_or(what))
}
/// "Runes +20% damage. Exalted Orb +4% tankiness, roughly 1 in 3 times."
fn in_short(ways: &[&Way]) -> String {
    let one = |w: &&Way| {
        if w.kind == WayKind::Buy {
            return "The trade site.".to_string();
        }
        let gain = w.gain.as_ref().map(|d| {
            let lost = crate::assess::phrases(d, false).1.into_iter().next().map(|t| format!(" {}", minus_sign(&t))).unwrap_or_default();
            format!(" {}{lost}", super::tabs::best_gain(d))
        });
        let gain = gain.unwrap_or_default();
        format!("{}{gain}{}.", short_way(w), w.chance.map(|p| format!(", {}", chance_words(p))).unwrap_or_default())
    };
    ways.iter().map(one).collect::<Vec<_>>().join(" ")
}
/// The line under a step for a rare: how you could come by one.
pub fn how_to_get(s: &Step) -> String {
    let has = |k: WayKind| s.ways.iter().any(|w| w.kind == k && w.gain.is_some());
    let best = s.ways.iter().find(|w| w.kind != WayKind::CraftWorn);
    match best.filter(|w| w.kind == WayKind::Buy && !w.estimate).and_then(|w| w.price) {
        Some(ex) => format!("For sale for {} exalted", trim_num(ex)),
        None if best.map_or(false, |w| w.gain.is_none()) => NOTHING.into(),
        None => match (has(WayKind::CraftNew), has(WayKind::Buy)) {
            (true, _) if only_craft(s) => "Takes currency",
            (true, true) => "Craft or buy one",
            (false, true) => "Buy one, or find it",
            (true, false) => "Craft one, or find it",
            (false, false) => "From drops or vendors",
        }
        .into(),
    }
}

/// The parts of a gear step under its own lines.
#[derive(Default)]
pub struct Ways {
    /// what the best way is, and what was found for sale
    pub about: Vec<AnyElement>,
    /// the step's buttons
    pub acts: Vec<AnyElement>,
    /// what a button opened
    pub opened: Option<AnyElement>,
    /// the other ways, each group behind a line
    pub rest: Vec<Div>,
}
/// The step the ways are for.
#[derive(Clone, Copy)]
pub struct For<'a> {
    /// the step's id
    pub id: &'a str,
    pub slot: &'a str,
    /// there's something in the slot now
    pub worn: bool,
    /// it's the page's main card: the best way gets the page's one main button
    pub loud: bool,
}
impl For<'_> {
    fn button(&self, key: &str, text: &'static str, best: bool) -> Button {
        let key = SharedString::from(format!("{key}-{}", self.id));
        if self.loud && best { primary(key, text) } else { quiet(key, text) }
    }
}

impl MainView {
    pub fn ways(&self, s: &Store, x: For, ways: &[Way], me: &Entity<Self>) -> Ways {
        let mut out = Ways::default();
        let (mut get, yours): (Vec<&Way>, Vec<&Way>) = ways.iter().partition(|w| w.kind != WayKind::CraftWorn);
        let busy = s.slot_busy.as_deref() == Some(x.slot);
        let found = s.found(x.slot).filter(|_| !busy);
        // buying: up here when it's the best way, and also once the trade site was asked
        let first = get.first().map_or(false, |w| w.kind == WayKind::Buy);
        let buy = get.iter().position(|w| w.kind == WayKind::Buy).filter(|_| first || busy || found.is_some()).map(|i| get.remove(i)).is_some();
        // making one, when that's the best way
        let make = (!first && !get.is_empty()).then(|| get.remove(0));
        if let Some(w) = make {
            let key = format!("how-{}", x.id);
            let open = self.is_open(&key);
            out.about.push(body(format!("{}.", w.title)).into_any_element());
            out.acts.push(x.button("make", if open { "Hide how" } else { "Show me how" }, !open).on_click(Self::toggler(me, &key)).into_any_element());
            // (opened, the row of pictures says it)
            out.acts.extend(w.price.filter(|_| !open || w.takes.is_empty()).map(|p| label(format!("Costs {} a try, plus the item", crate::prices::about(p))).into_any_element()));
            out.opened = open.then(|| self.reveal(&key, col().gap(px(S8)).children(super::path::of_way(s, w, x.slot)).child(how_lines(&w.how, true)).child(label(GUESS).max_w(px(620.)))));
        }
        if buy {
            self.buying(s, x, found, busy, make.is_none(), &mut out, me);
        }
        let each = |v: &[&Way]| {
            let guess = v.iter().any(|w| w.chance.is_some());
            col().gap(px(S4)).child(rows(v.iter().map(|w| self.way(s, x, w, me)))).when(guess, |d| d.child(label(GUESS).max_w(px(620.)))).into_any_element()
        };
        if !get.is_empty() {
            let name = if get.len() == 1 { "Another way".to_string() } else { format!("{} other ways", crate::assess::cap(&count(get.len()))) };
            out.rest.push(self.fold(&format!("ways-{}", x.id), name, Some(in_short(&get).into()), None, || each(&get), me));
        }
        if !yours.is_empty() {
            let name = if x.id.starts_with("craft-") { "Also makes it better" } else if found.map_or(false, |f| f.as_ref().map_or(false, |f| !f.buys.is_empty())) { "Or make yours better" } else { "Until you find one: make yours better" };
            out.rest.push(self.fold(&format!("yours-{}", x.id), name, Some(in_short(&yours).into()), None, || each(&yours), me));
        }
        out
    }

    /// One of the other ways: opens to what to do.
    fn way(&self, s: &Store, x: For, w: &Way, me: &Entity<Self>) -> Div {
        if w.kind == WayKind::Buy {
            let about = format!("For up to {} exalted. The app tries what's for sale on your character.", trim_num(s.st.shop_budget.max(1.0)));
            return plain_row().flex_wrap().gap_y(px(S8)).child(col().gap(px(0.)).flex_1().min_w(px(200.)).child(body(w.title.clone())).child(small(about))).child(self.look(s, x.slot, x.button("buy", LOOK, false)));
        }
        let inside = || col().gap(px(S8)).children(super::path::of_way(s, w, x.slot)).child(how_lines(&w.how, w.kind == WayKind::CraftNew)).into_any_element();
        let key = format!("way-{}-{}", x.id, w.title);
        // (opened, the row of pictures says what it costs)
        let price = w.price.filter(|_| !self.is_open(&key) || w.takes.is_empty());
        self.fold(&key, w.title.clone(), Some(odds_and_price(&Way { price, ..w.clone() }, x.worn).into()), w.gain.as_ref().map(|g| gain_end(g, false).max_w(px(170.))), inside, me)
    }

    /// `b` asks the trade site for this slot.
    fn look(&self, s: &Store, slot: &str, b: Button) -> Button {
        let sl = slot.to_string();
        let busy = s.slot_busy.as_deref() == Some(slot);
        b.busy(busy)
            .blocked(s.slot_busy.is_some() && !busy)
            .tooltip("Asks the trade site once, for this slot only, and tries what's for sale on your character. You can change the limit on the Gear page.")
            .on_click(on(&self.store, move |s, cx| s.find_slot_upgrades(sl.clone(), cx)))
    }

    /// Buying: the button to look, then the best thing for sale and what it does for you. `best`: there's no better way.
    fn buying(&self, s: &Store, x: For, found: Option<&Result<SlotFind, String>>, busy: bool, best: bool, out: &mut Ways, me: &Entity<Self>) {
        let again = || self.look(s, x.slot, link(SharedString::from(format!("again-{}", x.id)), "Look again")).into_any_element();
        let f = match found {
            None => {
                let about = if busy { "Trying what's for sale on your character. This takes a few seconds.".to_string() } else { format!("Up to {} exalted", trim_num(s.st.shop_budget.max(1.0))) };
                out.acts.push(self.look(s, x.slot, x.button("buy", LOOK, best)).into_any_element());
                out.acts.push(label(about).into_any_element());
                return;
            }
            Some(Err(e)) => {
                out.about.push(note(Tone::Orange, sentences(e)).into_any_element());
                out.acts.push(self.look(s, x.slot, x.button("buy", "Look again", best)).into_any_element());
                return;
            }
            Some(Ok(f)) => f,
        };
        let when = f.at.map(|t| t.elapsed().as_secs()).filter(|t| *t >= 120).map(|t| format!(" Looked {}.", ago_words(t))).unwrap_or_default();
        let url = f.url.clone();
        let all = link(SharedString::from(format!("all-{}", x.id)), "See them all").tooltip("The same search on the trade site").on_click(move |_, _, cx| cx.open_url(&url)).into_any_element();
        if f.buys.is_empty() {
            // (when that was the only way, the line under the title says there's nothing)
            let none = if best { "" } else { "Nothing better is for sale right now. " };
            out.about.push(small(format!("{none}The app tried the {} best of {} for sale, for up to {} exalted.{when}", f.tried, f.total, trim_num(f.budget))).max_w(px(620.)).into_any_element());
            out.acts.extend([again(), all]);
            return;
        }
        let more = format!("buys-{}", x.id);
        let open = self.is_open(&more);
        let others = f.buys.len().min(6) - 1;
        let shown = if open { others + 1 } else { 1 };
        let offers = self.offer_rows(s, &f.buys, shown, &format!("fu-{}", x.id), x.loud && best, me);
        let left_out = (open && f.unpriced > 0).then(|| label(format!("{} left out: priced in another currency, and the app doesn't know its rate.", plural(f.unpriced, "item"))));
        let about = Some(format!("{}{when}", how_to_buy(&f.buys, s.session_present)).trim().to_string()).filter(|t| !t.is_empty());
        out.about.push(col().gap(px(0.)).child(offers).children(about.map(|t| label(t).max_w(px(620.)))).children(left_out).into_any_element());
        out.acts.extend((others > 0).then(|| link(SharedString::from(format!("more-{}", x.id)), if open { "Show less".into() } else { format!("Show {others} more") }).on_click(Self::toggler(me, &more)).into_any_element()));
        out.acts.extend([again(), all]);
    }
}

#[cfg(test)]
mod tests {
    use super::{can_start, how_to_get, in_short, shorter, stat_names, Promise, NOTHING};
    use crate::assess::Delta;
    use crate::brain::{Step, StepKind, Way, WayKind};
    use crate::assess::Tab;
    use crate::brain::Cost;

    fn way(kind: WayKind, pct: Option<f64>, chance: Option<f64>, title: &str) -> Way {
        Way { kind, title: title.into(), how: vec![], chance, estimate: true, gain: pct.map(|p| Delta { value: p / 100.0, dps_pct: p, ..Default::default() }), price: None, takes: vec![], on: String::new() }
    }
    fn step(title: &str, ways: Vec<Way>) -> Step {
        Step { id: "gear-Belt".into(), kind: StepKind::Gear, cost: Cost::Find, title: title.into(), why: String::new(), how: vec![], note: None, gain: Delta { value: 0.7, dps_pct: 96.0, ..Default::default() }, after: Default::default(), nodes: vec![], slot: Some("Belt".into()), tab: Tab::Gear, ways }
    }
    #[test]
    fn the_gain_is_that_of_the_best_way() {
        let said = |s: &Step| {
            let p = Promise::of(s);
            (p.gain.map(|d| d.dps_pct), p.up_to, p.odds, p.nothing)
        };
        let better = |ways: &[&Way]| step("Find a better belt", ways.iter().map(|w| (*w).clone()).collect());
        let buy = way(WayKind::Buy, Some(96.0), None, crate::craftplan::BUY);
        let sold = Way { estimate: false, price: Some(6.0), ..way(WayKind::Buy, Some(64.0), None, crate::craftplan::BUY) };
        let none = way(WayKind::Buy, None, None, crate::craftplan::BUY);
        let orb = way(WayKind::CraftWorn, Some(4.0), Some(0.3), "Use an Exalted Orb on your Strap");
        let make = way(WayKind::CraftNew, Some(7.0), Some(0.125), "Craft one with an Orb of Alchemy");
        // not looked yet, or only drops: the most to hope for
        for (ways, from) in [(vec![&buy, &make], "Craft or buy one"), (vec![&orb, &buy], "Buy one, or find it"), (vec![&orb], "From drops or vendors"), (vec![], "From drops or vendors")] {
            assert_eq!(said(&better(&ways)), (Some(96.0), true, None, false));
            assert_eq!(how_to_get(&better(&ways)), from);
        }
        let s = better(&[&make, &orb]);
        assert_eq!((said(&s), how_to_get(&s)), ((Some(7.0), false, Some("roughly 1 in 8 times".into()), false), "Craft one, or find it".into()));
        // you can't get one: it's made or nothing, and making it isn't certain
        let s = Step { id: "make-Belt".into(), ..step("Craft a better belt", vec![make.clone(), orb.clone()]) };
        assert_eq!((said(&s), how_to_get(&s)), ((Some(7.0), false, Some("roughly 1 in 8 times".into()), false), "Takes currency".into()));
        let s = better(&[&sold, &make]);
        assert_eq!((said(&s), how_to_get(&s)), ((Some(64.0), false, None, false), "For sale for 6 exalted".into()));
        let s = better(&[&orb, &none]);
        assert_eq!((said(&s), how_to_get(&s)), ((None, false, None, true), NOTHING.into()));
        assert!(!can_start(&s.ways) && can_start(&[make.clone()]) && can_start(&[buy]));
        // the build's own unique is what it is
        assert_eq!(said(&step("Get Goldrim, your build's helmet", vec![])), (Some(96.0), false, None, false));
        let worse = Way { gain: Some(Delta { value: 0.3, dps_pct: -14.0, ehp_pct: 57.0, ..Default::default() }), ..make.clone() };
        assert_eq!(in_short(&[&worse]).replace('\u{a0}', " "), "Orb of Alchemy +57% tankiness −14% damage, roughly 1 in 8 times.");
        assert_eq!(in_short(&[&orb, &make]).replace('\u{a0}', " "), "Exalted Orb +4% damage, roughly 1 in 3 times. Orb of Alchemy +7% damage, roughly 1 in 8 times.");
    }
    #[test]
    fn what_to_look_for_fits_in_a_sentence() {
        let l = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let how = l(&["Look for a Bombard Crossbow with these, most useful first:", "Adds 1–4 to 48–70 Lightning Damage", "85–109% increased Physical Damage", "Adds 17–25 to 27–39 Fire Damage", "17–19% increased Attack Speed", "Take off Test Rattle: this weapon needs both hands"]);
        let (short, exact) = shorter(&how);
        assert_eq!(short, l(&["Look for a Bombard Crossbow with lightning damage, physical damage, fire damage and attack speed.", "Take off Test Rattle: this weapon needs both hands"]));
        assert_eq!(exact, how[1..5].to_vec());
        let how = l(&["Take the jewel socket", "Look for a Sapphire with these, most useful first:", "6% of Damage is taken from Mana before Life", "8–12% increased Elemental Damage", "Also good: 8–12% increased Cold Damage"]);
        assert_eq!(shorter(&how).0, l(&["Take the jewel socket", "Look for a Sapphire with damage taken from mana before life and elemental damage."]));
        // one point away, and its jewel comes first
        let how = l(&["Look for a Sapphire with these, most useful first:", "6% of Damage is taken from Mana before Life", "8–12% increased Elemental Damage", "When you have it, take the jewel socket and put it in"]);
        assert_eq!(shorter(&how), (l(&["Look for a Sapphire with damage taken from mana before life and elemental damage.", "When you have it, take the jewel socket and put it in"]), how[1..3].to_vec()));
        let how = l(&["The best stats it can have, most useful first:", "17–19% increased Attack Speed", "+30–39 to maximum Life"]);
        assert_eq!(shorter(&how), (l(&["Good stats on it: attack speed and maximum life."]), how[1..].to_vec()));
        for (line, name) in [
            ("+27–38 to Evasion Rating and 21–26% increased Evasion Rating", "evasion rating|evasion rating"),
            ("Adds 9–11 to 14–17 Fire damage to Attacks", "fire damage"),
            ("12–18% increased Damage with Hits against Rare and Unique Enemies", "damage with hits against rare and unique enemies"),
            ("+1 to Level of all Minion Skills", "levels for all minion skills"),
            ("Allies in your Presence have 11–13% increased Attack Speed", "attack speed for your allies"),
            ("20% reduced Attribute Requirements", "reduced attribute requirements"),
        ] {
            assert_eq!(stat_names(line).join("|"), name);
        }
        assert_eq!(shorter(&l(&["Replace a with b"])), (l(&["Replace a with b"]), vec![]));
    }
}
