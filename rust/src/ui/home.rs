//! Home: one thought — where you are, where you could be, and the single next thing to do. Everything else is quieter
//! and below it. While the plan (brain.rs) is being worked out, the ranked tips from `build_advice` fill the same layout.
use gpui_kit::component::button::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::boss::MapChoice;
use super::tabs::on;
use super::view::{ago, MainView};
use super::ways::{can_start, how_to_get, looks_for_rare, shorter, For, Promise};
use super::*;
use crate::assess::{build_advice, fmt_num, health_checks, Advice, Tab};
use crate::brain::{BrainPlan, Cost, Step, StepKind};
use crate::combat::{dps_of, ehp_of};
use crate::maps::Choice;
use crate::model::Analysis;

/// One thing to do, from the plan or from the tips.
struct Todo {
    id: String,
    title: String,
    why: Option<String>,
    how: Vec<String>,
    /// the lines of `how` only work in this order
    in_order: bool,
    /// something to know that isn't an instruction
    note: Option<String>,
    /// what it gives
    gives: Option<Promise>,
    /// at the end of the row when there's no gain to show: "16%, aim for 75%"
    now: Option<String>,
    /// what it takes, when it isn't free
    takes: Option<String>,
    tab: Tab,
    slot: Option<String>,
    nodes: Vec<i64>,
    /// ways to get the item, and whether there's one in the slot now
    ways: Vec<crate::brain::Way>,
    /// the craft this step itself is about
    craft: Option<crate::brain::Way>,
    worn: bool,
    /// it asks for a rare that isn't there yet
    rare: bool,
}
impl Todo {
    fn from_step(s: &Step, a: &Analysis, ssf: bool) -> Self {
        let on_worn = crate::craftplan::on_worn(s);
        let rare = looks_for_rare(s);
        let mut note = s.note.clone().unwrap_or_default();
        // something else instead of a unique: the numbers don't show all of what goes with it
        if let Some(l) = s.slot.as_deref().filter(|_| s.kind == StepKind::Gear && !on_worn).and_then(|sl| crate::uniqueloss::for_slot(a, sl)) {
            let n = l.mods.iter().filter(|m| !m.measured && m.skills.is_empty()).count();
            let of = if note.contains(&l.name) { "of its effects".to_string() } else { format!("of the effects of {}", l.name) };
            if n > 0 {
                note += &format!(" {} {of} {} in the numbers.", crate::assess::cap(&count(n)), if n == 1 { "isn't" } else { "aren't" });
            }
        }
        if rare && !can_start(&s.ways) && !note.contains("watch for it") {
            note += " Watch for one in drops and at vendors.";
        }
        Todo {
            id: s.id.clone(),
            title: sentences(&s.title),
            why: Some(sentences(&s.why)).filter(|w| !w.is_empty()),
            how: s.how.clone(),
            in_order: matches!(s.kind, StepKind::Points | StepKind::Respec | StepKind::Supports | StepKind::Ascend),
            note: Some(note.trim().to_string()).filter(|n| !n.is_empty()),
            gives: Some(Promise::of(s)),
            now: None,
            takes: match s.cost {
                Cost::Free => None,
                Cost::Gold(g) => Some(format!("Costs {} gold", super::tabs::gold(g))),
                Cost::Later => Some(if s.kind == StepKind::Ascend { "With your next trial" } else { "With your next level-ups" }.into()),
                Cost::Find if on_worn => Some(s.ways.first().and_then(|w| w.price).map_or("Takes currency".into(), |p| format!("Costs {}", crate::prices::about(p)))),
                Cost::Find => Some(match s.kind {
                    StepKind::Gems => "Takes uncut gems, from drops or the vendor".into(),
                    StepKind::Supports => match s.how.iter().filter(|h| h.contains("You don't have it yet") || h.contains("you need a second one")).count() {
                        n if n > 1 => format!("Takes {} uncut support gems", count(n)),
                        _ => "Takes an uncut support gem".into(),
                    },
                    _ if rare => how_to_get(s),
                    _ if ssf => "Find one".into(),
                    _ => "Find or buy one".into(),
                }),
            },
            tab: s.tab,
            slot: s.slot.clone(),
            nodes: super::tree::step_nodes(a, s),
            // (a craft on what you wear is described by the step itself)
            ways: s.ways.iter().skip(usize::from(on_worn)).cloned().collect(),
            craft: s.ways.first().filter(|_| on_worn).cloned(),
            worn: crate::craftplan::has_item(s),
            rare,
        }
    }
    /// Opened, a row of pictures shows what it takes, with the cost.
    fn pictured(&self) -> bool {
        self.craft.as_ref().map_or(false, |w| !w.takes.is_empty())
    }
    fn from_advice(a: &Advice, an: &Analysis) -> Self {
        let slot = a.id.strip_prefix("gear-").or(a.id.strip_prefix("planitem-")).map(String::from);
        let mut how: Vec<String> = a.how.iter().chain(&a.detail).map(|t| sentences(t)).collect();
        let mut why = a.why.as_deref().map(sentences);
        if a.id == "gems" {
            (why, how) = (Some("You already meet the requirements.".into()), all_gems(an));
        }
        let now = (a.id == "res").then(|| format!("{}%, aim for 75%", lowest_res(an).round()));
        let gives = a.impact.as_ref().map(|d| tip_promise(&a.id, d));
        Todo { id: a.id.clone(), title: sentences(&a.title), why, how, in_order: false, note: None, gives, now, takes: None, tab: a.tab, slot, nodes: vec![], ways: vec![], craft: None, worn: false, rare: false }
    }
    /// "Show me on the tree"
    fn go_label(&self) -> &'static str {
        match self.tab {
            Tab::Passives => "Show on the tree",
            Tab::Gear if self.slot.is_some() => "Show the slot",
            Tab::Gear => "Go to gear",
            Tab::Skills => "Go to skills",
            Tab::Setup => "Open setup",
            Tab::Stats | Tab::Combat => "See your numbers",
            _ => "Open",
        }
    }
    /// Go to the page where it's done, with the slot opened or the passives lit up.
    fn go(&self, me: &Entity<MainView>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let (me, tab, slot, nodes) = (me.clone(), self.tab, self.slot.clone(), self.nodes.clone());
        move |_, _, cx| {
            let (slot, nodes) = (slot.clone(), nodes.clone());
            me.update(cx, |this, cx| {
                if tab == Tab::Passives && !nodes.is_empty() {
                    this.tree_view.update(cx, |t, cx| t.show(nodes, cx));
                }
                this.go_to(tab, slot.as_deref(), cx);
            })
        }
    }
}
/// A tip about a slot is about an ideal rare for it.
pub(super) fn tip_promise(id: &str, d: &crate::assess::Delta) -> Promise {
    if id.starts_with("gear-") { Promise::up_to(d) } else { Promise::sure(d) }
}
/// Every gem that can be higher, for the tips shown before there's a plan: "Herald of Ice 5 → 10".
fn all_gems(a: &Analysis) -> Vec<String> {
    a.you().details.groups.iter().flat_map(|g| g.to_level()).map(|x| format!("{} {} → {}", x.name, x.level, x.max_level.unwrap_or(x.level))).collect()
}
fn lowest_res(a: &Analysis) -> f64 {
    let st = &a.you().state.stats;
    ["FireResist", "ColdResist", "LightningResist"].iter().map(|k| st.g(k)).fold(f64::MAX, f64::min)
}
/// The page's sentence before there's a plan: what the best tip would give.
fn tip_headline(t: &Advice, a: &Analysis) -> Option<Div> {
    let d = t.impact.as_ref().filter(|d| d.value > 0.005)?;
    let what = match t.id.as_str() {
        "gems" => "Higher gems".into(),
        "supports" => "Better supports".into(),
        "passives-next" => "Your next passive points".into(),
        id => {
            let slot = id.strip_prefix("gear-").or(id.strip_prefix("planitem-"))?;
            better(slot, a.you().details.items.contains_key(slot))
        }
    };
    let up_to = if tip_promise(&t.id, d).up_to { "up to " } else { "" };
    Some(says(&[(format!("{what} would give {up_to}"), INK), (super::tabs::best_gain(d), GOOD)]))
}
/// "A better weapon", "Better boots"; with nothing worn there: "A body armour", "Boots", "A ring"
pub fn better(slot: &str, worn: bool) -> String {
    let name = crate::assess::slot_name(slot);
    match (worn, slot.contains("Gloves") || slot.contains("Boots")) {
        (true, true) => format!("Better {name}"),
        (true, false) => format!("A better {name}"),
        (false, true) => crate::assess::cap(&name),
        (false, false) => crate::assess::cap(&crate::assess::article(if name.ends_with(" ring") { "ring" } else { &name })),
    }
}

/// The page's sentence and the line under it.
fn headline(p: &BrainPlan) -> (Vec<(String, u32)>, String) {
    if let Some(h) = crate::mapwords::headline(p) {
        return (h.was.map(|w| (w, SOFT)).into_iter().chain([(h.says, INK)]).collect(), h.note);
    }
    let (says, note) = plain_headline(p);
    match &p.boss {
        Some(f) => super::boss::headline(p, f, says, note),
        None => (says, note),
    }
}
fn plain_headline(p: &BrainPlan) -> (Vec<(String, u32)>, String) {
    let n = |x: f64| fmt_num(Some(x), 0);
    let free = p.steps.iter().filter(|s| s.cost == Cost::Free).count();
    if p.steps.is_empty() {
        return (vec![("You're in good shape".into(), INK)], "Nothing beats what you have right now. This page looks again when you level up or your gear changes.".into());
    }
    let line = |f: fn(&crate::model::Stats) -> f64, to: &crate::model::Stats, what: &str| format!("{what} goes from {} to {}", n(f(&p.now)), n(f(to)));
    // (a free step may do something that isn't in the numbers)
    let shows = free > 0 && (dps_of(&p.free) > dps_of(&p.now) * 1.005 || ehp_of(&p.free) > ehp_of(&p.now) * 1.005);
    let (goal, how) = if shows { (&p.free, ", for free") } else { (&p.full, "") };
    let ratio = |f: fn(&crate::model::Stats) -> f64| f(goal) / f(&p.now).max(1.0);
    // damage or tankiness: with free steps, what they do most; otherwise what the first step is about
    let damage = if shows { ratio(dps_of) >= ratio(ehp_of) } else { p.steps[0].gain.dps_pct >= p.steps[0].gain.ehp_pct && ratio(dps_of) > 1.0 };
    let (f, what): (fn(&crate::model::Stats) -> f64, &str) = if damage { (dps_of, "damage") } else { (ehp_of, "tankiness") };
    let says = vec![(format!("{} → ", n(f(&p.now))), SOFT), (format!("{} {what}{how}", n(f(goal))), INK)];
    let mut note = match free {
        0 => {
            let (g, other) = if damage { (ehp_of as fn(&crate::model::Stats) -> f64, "tankiness") } else { (dps_of as fn(&crate::model::Stats) -> f64, "damage") };
            let too = if g(&p.full) > g(&p.now) * 1.03 { format!(" {}.", crate::assess::cap(&line(g, &p.full, other))) } else { String::new() };
            // (a rare to look for counts as a very good one)
            let all = if p.steps.iter().any(looks_for_rare) { "at most, if every step works out" } else { "with every step below" };
            format!("That's {all}.{too} What helps most for the least trouble comes first.")
        }
        1 => "One change you can make right now.".to_string(),
        k => format!("{} changes you can make right now, in this order.", crate::assess::cap(&count(k))),
    };
    if free > 0 && f(&p.full) > f(goal) * 1.03 {
        note += &format!(" After that, the steps below can take you to {}.", n(f(&p.full)));
    }
    if p.steps.len() > 1 {
        note += " Each gain counts on top of the steps before it.";
    }
    (says, note)
}

/// After the choice between resistances and damage moved the page, for how long it takes no clicks.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(400);

fn map_choice(s: &Store) -> Option<MapChoice> {
    #[cfg(feature = "shots")]
    if let Some(c) = super::shots::choice() {
        return Some(c);
    }
    s.map_choice()
}
/// What you chose, and the way back.
fn way_taken(w: &MapChoice, store: &Entity<Store>) -> Div {
    row().flex_wrap().gap_y(px(0.)).child(small(crate::mapwords::choice_made(w.used(), w.both.as_ref()))).child(Button::new("way-change").text().child(fact("Change")).cursor_pointer().h(px(22.)).on_click(on(store, |s, cx| s.reopen_choice(cx))))
}
/// Your level against the area's, in the campaign. (A map's level is what its waystone says, and hideouts have none.)
pub(super) fn level_gap(s: &Store, a: &Analysis) -> Option<(String, crate::assess::Tone)> {
    let level = s.area_level?;
    s.area_code.as_deref().filter(|c| crate::road::in_campaign(c, level))?;
    crate::extras::level_gap(a.level(), level)
}

impl MainView {
    pub fn home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        let store = self.store.clone();
        if !store.read(cx).st.configured() {
            let step = |i: &str, t: &str, d: &str| plain_row().items_start().gap(px(S12)).child(body(i.to_string()).w(px(12.)).flex_none().text_color(c(FAINT))).child(col().flex_1().gap(px(2.)).child(body(t.to_string())).child(small(d.to_string())));
            return page()
                .child(empty("Know what to do next", "What to wear, which gems to use, where the next points go, and whether that drop is any good. Worked out on your own character."))
                .child(rows([
                    step("1", "Connect your character", "Link your account and it keeps itself up to date. A Path of Building code works too."),
                    step("2", "Load a build, if you follow one", "A .build file from the game's planner, or a build link or code."),
                    step("3", "Play", "Press Ctrl+C on an item in the game to see if it's an upgrade."),
                ]))
                .child(row().child(primary("start", "Set up").on_click(on(&store, |s, cx| s.set_tab(Tab::Setup, cx)))))
                .into_any_element();
        }
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let s = store.read(cx);
        let plan = s.brain.clone();
        let tips = build_advice(&a);

        // the thought, and the list behind it
        let no = crate::decline::No::new(s.declined());
        let tips: Vec<Advice> = if plan.is_some() { tips } else { tips.into_iter().filter(|t| !no.tip(&t.id)).collect() };
        let (head, now_list, later) = match &plan {
            Some(p) => {
                let (says_, note) = super::learn::other_headline(s, p).unwrap_or_else(|| {
                    let (says_, mut note) = headline(p);
                    if let Some(s) = crate::army::sentence(&a.you().state.army).filter(|_| says_.iter().any(|x| x.0.contains("damage"))) {
                        note = format!("{note} {s}");
                    }
                    (says_, note)
                });
                let (free, later): (Vec<&Step>, Vec<&Step>) = p.steps.iter().partition(|s| s.cost == Cost::Free);
                let (free, later) = if free.is_empty() { (later, vec![]) } else { (free, later) };
                (page_head(says(&says_), note), free.into_iter().map(|x| Todo::from_step(x, &a, s.ssf_mode())).collect::<Vec<_>>(), later.into_iter().map(|x| Todo::from_step(x, &a, s.ssf_mode())).collect::<Vec<_>>())
            }
            None => {
                let note = if s.brain_busy { "The best order for you is being worked out. Until then, what helps most is at the top." } else { "What helps most is at the top." };
                let head = match tips.first() {
                    Some(t) => tip_headline(t, &a).unwrap_or_else(|| lead("Here's what helps most")),
                    None => lead("You're in good shape"),
                };
                (page_head(head, note), tips.iter().map(|t| Todo::from_advice(t, &a)).collect(), vec![])
            }
        };

        // the choice comes in, or folds, above everything else to click: a click meant for what was there a moment ago hits nothing
        let since = self.way_shown.1;
        let mut out = page().capture_any_mouse_down(move |_, _, cx| {
            if since.elapsed() < SETTLE {
                cx.stop_propagation();
            }
        });
        if let Some(n) = self.urgent(s, &a) {
            out = out.child(n);
        }
        if let Some(n) = self.outcome_note(s) {
            out = out.child(n);
        }
        // the page's sentence already said what the first tip gives
        let said = plan.is_none() && tips.first().map_or(false, |t| tip_headline(t, &a).is_some());
        let way = map_choice(s);
        // (the numbers of the rows may move the page as well)
        let open = way.as_ref().map(|w| (w.open, w.both.is_some()));
        let new = open.map(|o| o.0) != self.way_shown.0.map(|o| o.0);
        if open != self.way_shown.0 {
            self.way_shown = (open, std::time::Instant::now());
        }
        let mut first = col().gap(px(S32));
        first = match &way {
            Some(w) if w.open => first.child(head).child(self.ways_to_plan(w, new, &store)),
            // one more line under the page's sentence
            Some(w) => first.child(col().gap(px(S12)).child(head).child(way_taken(w, &store))),
            None => first.child(head),
        };
        if let Some(t) = now_list.first() {
            first = first.child(
                object()
                    .child(
                        col()
                            .gap(px(S4))
                            .child(title(t.title.clone()))
                            .children(t.gives.as_ref().filter(|_| !said).map(Promise::main))
                            .children(t.why.clone().map(|w| body(w).max_w(px(620.)).text_color(c(SOFT)))),
                    )
                    .child(self.todo_body(s, t, true, &me)),
            );
        }
        let rest: Vec<&Todo> = now_list.iter().skip(1).collect();
        let shown = if self.is_open("all-steps") { rest.len() } else { rest.len().min(6) };
        first = first.when(!rest.is_empty(), |d| {
            d.child(
                col()
                    .gap(px(0.))
                    .child(rows(rest.iter().take(shown).map(|t| self.todo_row(t, &me, cx))))
                    .when(shown < rest.len(), |d| d.child(row().child(link("all-steps", format!("Show {} more", rest.len() - shown)).on_click(Self::toggler(&me, "all-steps"))))),
            )
        });
        out = out.child(first);
        if !later.is_empty() {
            out = out.child(section("After that", Some("These take gems, gold, level-ups or an item you don't have yet.".into())).child(rows(later.iter().map(|t| self.todo_row(t, &me, cx)))));
        }

        if let Some(d) = self.next_boss(s, &a, &store) {
            out = out.child(d);
        }
        out = out.child(self.standing(&a, plan.as_deref().filter(|_| !s.replanning), &store));

        // tips the plan doesn't measure
        if plan.is_some() {
            let covered = ["gems", "supports", "passives-next", "passives-off", "res", "spirit"];
            let other: Vec<Todo> = tips.iter().filter(|t| !covered.contains(&t.id.as_str()) && !["gear-", "planitem-", "attr-"].iter().any(|p| t.id.starts_with(p))).map(|t| Todo::from_advice(t, &a)).collect();
            if !other.is_empty() {
                let n = if self.is_open("all-tips") { other.len() } else { 3 };
                out = out.child(section("Also worth knowing", None).child(rows(other.iter().take(n).map(|t| self.todo_row(t, &me, cx)))).when(n < other.len(), |d| {
                    d.child(row().child(link("all-tips", format!("Show {} more", other.len() - n)).on_click(Self::toggler(&me, "all-tips"))))
                }));
            }
        }
        if let Some(u) = self.updates(s) {
            out = out.child(u);
        }
        out.children(self.turned_down(s, &me)).into_any_element()
    }

    /// Resistances first, or more damage: where each leads, and which one the plan follows.
    fn ways_to_plan(&self, w: &MapChoice, new: bool, store: &Entity<Store>) -> AnyElement {
        use crate::mapwords::{choice_name, choice_note, choice_title};
        let way = |c: Choice| {
            press_row(SharedString::from(choice_name(c)))
                .child(col().gap(px(2.)).flex_1().child(body(choice_name(c))).child(small(w.line(c)).max_w(px(620.)).font_features(tabular())))
                .child(pick(c == w.used()))
                .on_click(on(store, move |s, cx| s.choose_way(c, cx)))
        };
        let note = w.both.as_ref().map(choice_note);
        let block = col().gap(px(S4)).child(title(choice_title(w.both.as_ref()))).child(rows([Choice::Resistances, Choice::Damage].map(way))).children(note.map(label));
        let block = div().relative().children(self.keep_still(Tab::Home).filter(|_| new)).child(block);
        block.with_animation("ways-to-plan", Animation::new(REVEAL).with_easing(ease_out_quint()), |d, t| d.opacity(t)).into_any_element()
    }

    /// A step without its name: what to do, the button for the best way to do it, how to say no, and other ways behind a line.
    /// `loud`: it's the page's main card.
    fn todo_body(&self, s: &Store, t: &Todo, loud: bool, me: &Entity<Self>) -> Div {
        let (mut how, exact) = shorter(&t.how);
        // found one: what to look for is only in the exact stats now
        if !exact.is_empty() && t.slot.as_deref().and_then(|x| s.found(x)).map_or(false, |f| f.as_ref().map_or(false, |f| !f.buys.is_empty())) {
            how.retain(|h| !h.starts_with("Look for "));
        }
        let ways = self.ways(s, For { id: &t.id, slot: t.slot.as_deref().unwrap_or(""), worn: t.worn, loud }, &t.ways, me);
        let mut acts = ways.acts;
        // nothing to start on from here: the page where it's done
        if !t.rare || !can_start(&t.ways) {
            let key = SharedString::from(format!("go-{}", t.id));
            let go = if loud { primary(key, t.go_label()) } else { quiet(key, t.go_label()) };
            acts.insert(0, go.on_click(t.go(me)).into_any_element());
        }
        if loud && !t.rare {
            acts.extend(t.takes.clone().filter(|_| !t.pictured()).map(|x| label(x).into_any_element()));
        }
        let (no, choices) = self.say_no(s, &t.id, me).unzip();
        let mut lines: Vec<Div> = vec![];
        if !exact.is_empty() {
            lines.push(self.fold(&format!("stats-{}", t.id), "The exact stats", Some("The most useful first.".into()), None, || how_lines(&exact, false).into_any_element(), me));
        }
        lines.extend(ways.rest);
        let what = (!how.is_empty() || t.note.is_some()).then(|| col().when(!how.is_empty(), |d| d.child(how_lines(&how, t.in_order))).children(t.note.clone().map(|n| small(n).max_w(px(620.)))));
        col()
            .gap(px(S16))
            .children(t.craft.as_ref().and_then(|w| super::path::of_way(s, w, t.slot.as_deref().unwrap_or(""))))
            .children(what)
            .children(ways.about)
            .child(row().flex_wrap().justify_between().gap_x(px(S24)).child(row().flex_wrap().gap_x(px(S16)).gap_y(px(S4)).children(acts)).children(no))
            .children(ways.opened)
            .children(choices.flatten())
            .when(!lines.is_empty(), |d| d.child(rows(lines).mb(px(-S12)))) // (the last row brings its own space)
    }

    /// A later step: its name and what it adds; opens to the why and how.
    fn todo_row(&self, t: &Todo, me: &Entity<Self>, cx: &App) -> Div {
        let key = format!("step-{}", t.id);
        let open = self.is_open(&key);
        let more = open.then(|| {
            self.reveal(
                &key,
                col()
                    .gap(px(S12))
                    .pt(px(S8))
                    .pb(px(S24))
                    .children(t.why.clone().map(|w| body(w).text_color(c(SOFT))))
                    .child(self.todo_body(self.store.read(cx), t, false, me)),
            )
        });
        col()
            .gap(px(0.))
            .child(
                press_row(SharedString::from(key.clone()))
                    .child(col().gap(px(0.)).flex_1().child(body(t.title.clone())).children(t.takes.clone().filter(|_| !open || !t.pictured()).map(label)))
                    .children(t.gives.as_ref().and_then(Promise::end))
                    .children(t.now.clone().filter(|_| t.gives.is_none()).map(|n| body(n).flex_none().text_color(c(WARN)).font_features(tabular())))
                    .child(chevron(open))
                    .on_click(Self::toggler(me, &key)),
            )
            .children(more)
    }

    /// Your numbers, what holds you back, and only the checks that fail.
    fn standing(&self, a: &crate::model::Analysis, plan: Option<&BrainPlan>, store: &Entity<Store>) -> Div {
        let st = &a.you().state.stats;
        let res = lowest_res(a);
        // the page's sentence already says the damage (see `headline`)
        let said = plan.map_or(false, |p| headline(p).0.iter().any(|x| x.0.contains("damage")));
        let n = |x: f64| fmt_num(Some(x), 0);
        let nums = [
            (!said).then(|| figure(n(dps_of(st)), crate::army::from_words(&a.you().state.army).map_or("damage per second".to_string(), |w| format!("damage per second {w}")), INK)),
            Some(figure(n(st.get("Life").unwrap_or(0.0)), "life", INK)),
            st.get("EnergyShield").filter(|e| *e >= 1.0).map(|e| figure(n(e), "energy shield", INK)),
            Some(figure(n(ehp_of(st)), "tankiness", INK)),
            Some(figure(format!("{res:.0}%"), "lowest resistance", if res >= 75.0 { INK } else { WARN })),
        ];
        let gems_planned = plan.map_or(false, |p| p.steps.iter().any(|x| x.kind == StepKind::Gems));
        // the page's sentence is about the resistances already
        let res_said = plan.and_then(crate::mapwords::headline).is_some() && !crate::maps::gaps(st).is_empty();
        let failing: Vec<_> = health_checks(a).into_iter().filter(|h| !h.ok && !(h.key == "gems" && gems_planned) && !(h.key == "res" && res_said)).collect();
        // what the plan found out, each linked to where it's fixed; a check that says the same isn't repeated
        let about = |key: &str, t: &str| {
            let t = t.to_lowercase();
            match key {
                "res" => t.contains("resistance"),
                "spirit" => t.contains("spirit"),
                "attr" => t.contains("strength") || t.contains("dexterity") || t.contains("intelligence"),
                "ms" => t.contains("movement"),
                _ => false,
            }
        };
        let found = plan.map(|p| p.insights.as_slice()).unwrap_or_default();
        let mut lines: Vec<Stateful<Div>> = found
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let text = col().gap(px(2.)).flex_1().child(body(sentences(&x.title))).child(small(sentences(&x.text)).max_w(px(620.)));
                match failing.iter().find(|h| about(h.key, &format!("{} {}", x.title, x.text))) {
                    Some(h) => {
                        let tab = h.tab;
                        press_row(("insight", i)).child(text).child(arrow()).on_click(on(store, move |s, cx| s.set_tab(tab, cx)))
                    }
                    None => plain_row().id(("insight", i)).child(text),
                }
            })
            .collect();
        lines.extend(failing
            .iter()
            .filter(|h| !found.iter().any(|x| about(h.key, &format!("{} {}", x.title, x.text))))
            .map(|h| {
                let tab = h.tab;
                press_row(SharedString::from(format!("h-{}", h.key)))
                    .child(col().gap(px(2.)).flex_1().child(body(h.label)).child(small(sentences(&h.text)).text_color(c(WARN))))
                    .child(arrow())
                    .when_some(crate::assess::glossary(h.key, a.maps.is_some()), |d, g| d.tooltip(move |_, cx| cx.new(|_| TipView(g.into())).into()))
                    .on_click(on(store, move |s, cx| s.set_tab(tab, cx)))
            }));
        section("Where you stand", None)
            .gap(px(S24))
            .child(figures(nums.into_iter().flatten()))
            .when(!lines.is_empty(), |d| d.child(rows(lines)))
    }

    /// Something that just happened, above everything: a death, or an area too hard for you.
    fn urgent(&self, s: &Store, a: &crate::model::Analysis) -> Option<Div> {
        let mut lines = vec![];
        // the numbers below are from before something broke
        if let Some(e) = s.error.as_ref() {
            lines.push(row().items_start().gap(px(S16)).child(note(crate::assess::Tone::Red, format!("The numbers here are old: the last update didn't work. {}", sentences(e))).flex_1()).child(link("al-retry", "Try again").h(px(22.)).on_click(on(&self.store, |s, cx| s.analyze(cx)))));
        }
        if let Some(d) = s.st.journal.deaths.first().filter(|d| crate::account::now_ms() - d.at < 30 * 60_000) {
            let place = if d.area.is_empty() { String::new() } else { format!(" in {}", d.area) };
            lines.push(note(crate::assess::Tone::Red, inks(&[(format!("You died{place} {}. ", ago(d.at)), INK), (d.cause.join(" "), SOFT)])));
        }
        if let Some((t, tn)) = level_gap(s, a) {
            lines.push(note(tn, sentences(&t)));
        }
        // the plan has its own step for unspent points
        let planned = s.brain.as_ref().map_or(false, |p| p.steps.iter().any(|x| x.kind == StepKind::Points));
        if let Some(pc) = crate::journey::points_check(a, &s.st.act, &s.rewards_done()).filter(|p| p.unspent > 0 && !planned) {
            let t = format!("You probably have {} passive point{} to spend.", count(pc.unspent as usize), if pc.unspent > 1 { "s" } else { "" });
            lines.push(row().items_start().gap(px(S16)).child(note(crate::assess::Tone::Orange, t).flex_1()).child(link("al-pts", "Passive tree").h(px(22.)).on_click(on(&self.store, |s, cx| s.set_tab(Tab::Passives, cx)))));
        }
        (!lines.is_empty()).then(|| col().gap(px(S12)).children(lines))
    }

    /// New versions, one quiet line each.
    fn updates(&self, s: &Store) -> Option<Div> {
        let mut lines = vec![];
        let line = |t: String, d: &'static str, b: Button| plain_row().child(col().gap(px(0.)).flex_1().child(body(t)).child(label(d))).child(b);
        if matches!(&s.update.status, Some(Ok(u)) if u.available) {
            lines.push(line("New game data is available".into(), "Usually after a patch. Takes about a minute, then everything is recalculated.", quiet("al-pob", "Update").busy(s.update.applying).on_click(on(&self.store, |s, cx| s.apply_update(cx)))));
        }
        if let Some(r) = &s.app_update {
            lines.push(line(format!("PoE2 Assistant {} is available", r.version), "Restarts the app. Your settings stay.", quiet("al-app", "Update").busy(s.app_update_busy).on_click(on(&self.store, |s, cx| s.apply_app_update(cx)))));
        }
        (!lines.is_empty()).then(|| section("Updates", None).child(rows(lines)))
    }
}
