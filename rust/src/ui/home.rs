//! Home: one thought — where you are, where you could be, and the single next thing to do. Everything else is quieter
//! and below it. While the plan (brain.rs) is being worked out, the ranked tips from `build_advice` fill the same layout.
use gpui_kit::component::button::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::tabs::on;
use super::view::{ago, MainView};
use super::*;
use crate::assess::{build_advice, fmt_num, health_checks, Advice, Delta, Tab};
use crate::brain::{BrainPlan, Cost, Step, StepKind};
use crate::combat::{dps_of, ehp_of};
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
    gain: Option<Delta>,
    /// at the end of the row when there's no gain to show: "16%, aim for 75%"
    now: Option<String>,
    /// what it takes, when it isn't free
    takes: Option<String>,
    tab: Tab,
    slot: Option<String>,
    nodes: Vec<i64>,
    /// ways to get the item, and whether there's one in the slot now
    ways: Vec<crate::brain::Way>,
    worn: bool,
}
impl Todo {
    fn from_step(s: &Step, a: &Analysis, ssf: bool) -> Self {
        let on_worn = crate::craftplan::on_worn(s);
        Todo {
            id: s.id.clone(),
            title: sentences(&s.title),
            why: Some(sentences(&s.why)).filter(|w| !w.is_empty()),
            how: s.how.clone(),
            in_order: matches!(s.kind, StepKind::Points | StepKind::Respec | StepKind::Supports | StepKind::Ascend),
            note: s.note.clone(),
            gain: Some(s.gain.clone()),
            now: None,
            takes: match s.cost {
                Cost::Free => None,
                Cost::Gold(g) => Some(format!("Costs {} gold", super::tabs::gold(g))),
                Cost::Later => Some(if s.kind == StepKind::Ascend { "With your next trial" } else { "With your next level-ups" }.into()),
                Cost::Find if on_worn => Some(s.ways.first().and_then(|w| w.price).map_or("Takes currency".into(), |p| format!("Costs {}", crate::prices::about(p)))),
                Cost::Find => Some(match s.kind {
                    StepKind::Gems => "Takes uncut gems, from drops or the vendor",
                    StepKind::Supports => "Takes an uncut support gem",
                    StepKind::Utility => if ssf { "Find one" } else { "Find or buy one" },
                    _ if ssf => "Find or craft one",
                    _ => "Find, craft or buy one",
                }.into()),
            },
            tab: s.tab,
            slot: s.slot.clone(),
            nodes: super::tree::step_nodes(a, s),
            // (a craft on what you wear is described by the step itself)
            ways: s.ways.iter().skip(usize::from(on_worn)).cloned().collect(),
            worn: crate::craftplan::has_item(s),
        }
    }
    fn from_advice(a: &Advice, an: &Analysis) -> Self {
        let slot = a.id.strip_prefix("gear-").or(a.id.strip_prefix("planitem-")).map(String::from);
        let mut how: Vec<String> = a.how.iter().chain(&a.detail).map(|t| sentences(t)).collect();
        let mut why = a.why.as_deref().map(sentences);
        if a.id == "gems" {
            (why, how) = (Some("You already meet the requirements.".into()), all_gems(an));
        }
        let now = (a.id == "res").then(|| format!("{}%, aim for 75%", lowest_res(an).round()));
        Todo { id: a.id.clone(), title: sentences(&a.title), why, how, in_order: false, note: None, gain: a.impact.clone(), now, takes: None, tab: a.tab, slot, nodes: vec![], ways: vec![], worn: false }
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
    /// What to do, line by line.
    fn steps(&self) -> Option<Div> {
        (!self.how.is_empty() || self.note.is_some())
            .then(|| col().gap(px(S12)).when(!self.how.is_empty(), |d| d.child(how_lines(&self.how, self.in_order))).children(self.note.clone().map(|n| small(n).max_w(px(620.)))))
    }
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
    Some(says(&[(format!("{what} would give "), INK), (super::tabs::best_gain(d), GOOD)]))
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
            let too = if g(&p.full) > g(&p.now) * 1.03 { format!(", and {}", line(g, &p.full, other)) } else { String::new() };
            format!("That's with every step below{too}. What helps most for the least trouble comes first.")
        }
        1 => "One change you can make right now.".to_string(),
        k => format!("{} changes you can make right now, in this order.", crate::assess::cap(&count(k))),
    };
    if free > 0 && f(&p.full) > f(goal) * 1.03 {
        note += &format!(" After that, the steps below take you to {}.", n(f(&p.full)));
    }
    if p.steps.len() > 1 {
        note += " Each gain counts on top of the steps before it.";
    }
    (says, note)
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

        let mut out = page();
        if let Some(n) = self.urgent(s, &a) {
            out = out.child(n);
        }
        if let Some(n) = self.outcome_note(s) {
            out = out.child(n);
        }
        // the page's sentence already said what the first tip gives
        let said = plan.is_none() && tips.first().map_or(false, |t| tip_headline(t, &a).is_some());
        let mut first = col().gap(px(S32)).child(head);
        if let Some(t) = now_list.first() {
            first = first.child(
                object()
                    .child(
                        col()
                            .gap(px(S4))
                            .child(title(t.title.clone()))
                            .children(t.gain.as_ref().filter(|_| !said).map(|d| gain(d, false)))
                            .children(t.why.clone().map(|w| body(w).max_w(px(620.)).text_color(c(SOFT)))),
                    )
                    .children(t.steps())
                    .children(self.ways(s, t.slot.as_deref().unwrap_or(""), &t.ways, t.worn, &me))
                    .child(row().pt(px(S4)).gap(px(S16)).child(primary("go-first", t.go_label()).on_click(t.go(&me))).children(t.takes.clone().map(label)))
                    .children(self.say_no(s, &t.id, &me)),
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
                    .children(t.steps())
                    .children(self.ways(self.store.read(cx), t.slot.as_deref().unwrap_or(""), &t.ways, t.worn, me))
                    .child(row().pt(px(S4)).child(quiet(SharedString::from(format!("go-{}", t.id)), t.go_label()).on_click(t.go(me))))
                    .children(self.say_no(self.store.read(cx), &t.id, me)),
            )
        });
        col()
            .gap(px(0.))
            .child(
                press_row(SharedString::from(key.clone()))
                    .child(col().gap(px(0.)).flex_1().child(body(t.title.clone())).children(t.takes.clone().map(label)))
                    .children(t.gain.as_ref().map(|d| gain_end(d, false)))
                    .children(t.now.clone().filter(|_| t.gain.is_none()).map(|n| body(n).flex_none().text_color(c(WARN)).font_features(tabular())))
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
        let failing: Vec<_> = health_checks(a).into_iter().filter(|h| !h.ok && !(h.key == "gems" && gems_planned)).collect();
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
                    .when_some(crate::assess::glossary(h.key), |d, g| d.tooltip(move |_, cx| cx.new(|_| TipView(g.into())).into()))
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
        if let Some((t, tn)) = s.area_level.and_then(|al| crate::extras::level_gap(a.level(), al)) {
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
