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

/// One thing to do, from the plan or from the tips.
struct Todo {
    id: String,
    title: String,
    why: Option<String>,
    how: Vec<String>,
    gain: Option<Delta>,
    /// what it takes, when it isn't free
    takes: Option<String>,
    tab: Tab,
    slot: Option<String>,
    nodes: Vec<i64>,
}
impl Todo {
    fn from_step(s: &Step) -> Self {
        Todo {
            id: s.id.clone(),
            title: s.title.clone(),
            why: Some(s.why.clone()).filter(|w| !w.is_empty()),
            how: s.how.clone(),
            gain: Some(s.gain.clone()),
            takes: match s.cost {
                Cost::Free => None,
                Cost::Gold(g) => Some(format!("Costs {} gold", super::tabs::gold(g))),
                Cost::Find => Some("Find, craft or buy one".into()),
            },
            tab: s.tab,
            slot: s.slot.clone(),
            nodes: s.nodes.clone(),
        }
    }
    fn from_advice(a: &Advice) -> Self {
        let slot = a.id.strip_prefix("gear-").or(a.id.strip_prefix("planitem-")).map(String::from);
        let mut how: Vec<String> = a.how.iter().cloned().collect();
        how.extend(a.detail.clone());
        Todo { id: a.id.clone(), title: a.title.clone(), why: a.why.clone(), how, gain: a.impact.clone(), takes: None, tab: a.tab, slot, nodes: vec![] }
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
                if let Some(s) = slot {
                    this.open(&s);
                }
                if tab == Tab::Passives && !nodes.is_empty() {
                    this.tree_view.update(cx, |t, cx| t.show(nodes, cx));
                }
                this.store.update(cx, |s, cx| s.set_tab(tab, cx));
            })
        }
    }
    /// What to do, line by line.
    fn steps(&self) -> Option<Div> {
        let n = self.how.len();
        (n > 0).then(|| {
            col().gap(px(S4)).children(self.how.iter().enumerate().map(|(i, h)| {
                row().items_start().gap(px(S12)).when(n > 1, |r| r.child(body(format!("{}", i + 1)).w(px(12.)).flex_none().text_color(c(FAINT)).font_features(tabular()))).child(body(h.clone()).flex_1())
            }))
        })
    }
}

/// "four", "12"
fn count(n: usize) -> String {
    ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"].get(n).map(|s| s.to_string()).unwrap_or_else(|| n.to_string())
}

/// The page's sentence and the line under it.
fn headline(p: &BrainPlan) -> (Vec<(String, u32)>, String) {
    let n = |x: f64| fmt_num(Some(x), 0);
    let free = p.steps.iter().filter(|s| s.cost == Cost::Free).count();
    if p.steps.is_empty() {
        return (vec![("You're in good shape".into(), INK)], "Nothing beats what you have right now. This page looks again when you level up or your gear changes.".into());
    }
    let (goal, how) = if free > 0 { (&p.free, ", for free") } else { (&p.full, "") };
    let ratio = |f: fn(&crate::model::Stats) -> f64| f(goal) / f(&p.now).max(1.0);
    let (f, what): (fn(&crate::model::Stats) -> f64, &str) = if ratio(dps_of) >= ratio(ehp_of) { (dps_of, "damage") } else { (ehp_of, "tankiness") };
    let says = vec![(format!("{} → ", n(f(&p.now))), SOFT), (format!("{} {what}{how}", n(f(goal))), INK)];
    let mut note = match free {
        0 => "Everything free is done. Better gear comes next.".to_string(),
        1 => "One change you can make right now.".to_string(),
        k => format!("{} changes you can make right now, in this order.", crate::assess::cap(&count(k))),
    };
    if free > 0 && f(&p.full) > f(goal) * 1.03 {
        note += &format!(" After that, better gear takes you to {}.", n(f(&p.full)));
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
                .child(empty("Know what to do next", "Your character, compared with the build you follow: what to wear, which gems to use, where the next points go, and whether that drop is any good."))
                .child(rows([
                    step("1", "Load your build", "A .build file from the game's planner, or a build link or code."),
                    step("2", "Connect your character", "Link your account and it keeps itself up to date. A Path of Building code works too."),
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
        let you = &a.you().state.stats;
        let plan = s.brain.clone();
        let tips = build_advice(&a);

        // the thought, and the list behind it
        let (head, now_list, later) = match &plan {
            Some(p) => {
                let (says_, note) = headline(p);
                let (free, later): (Vec<&Step>, Vec<&Step>) = p.steps.iter().partition(|s| s.cost == Cost::Free);
                let (free, later) = if free.is_empty() { (later, vec![]) } else { (free, later) };
                (page_head(says(&says_), note), free.into_iter().map(Todo::from_step).collect::<Vec<_>>(), later.into_iter().map(Todo::from_step).collect::<Vec<_>>())
            }
            None => {
                let note = if s.brain_busy { "Working out the best order for you. Until then, what helps most is at the top." } else { "What helps most is at the top." };
                (page_head(says(&[(format!("{} damage", fmt_num(Some(dps_of(you)), 0)), INK), (" right now".into(), SOFT)]), note), tips.iter().map(Todo::from_advice).collect(), vec![])
            }
        };

        let mut out = page();
        if let Some(n) = self.urgent(s, &a) {
            out = out.child(n);
        }
        let mut first = col().gap(px(S32)).child(head);
        if let Some(t) = now_list.first() {
            first = first.child(
                object()
                    .child(
                        col()
                            .gap(px(S4))
                            .child(row().items_start().gap(px(S24)).child(title(t.title.clone()).flex_1()).children(t.gain.as_ref().map(|d| gain_end(d, false).pt(px(4.)).mr(px(S32)))))
                            .children(t.why.clone().map(|w| body(w).text_color(c(SOFT)))),
                    )
                    .children(t.steps())
                    .child(row().pt(px(S4)).gap(px(S16)).child(primary("go-first", t.go_label()).on_click(t.go(&me))).children(t.takes.clone().map(label))),
            );
        }
        let rest: Vec<&Todo> = now_list.iter().skip(1).collect();
        let shown = if self.is_open("all-steps") { rest.len() } else { rest.len().min(6) };
        first = first.when(!rest.is_empty(), |d| {
            d.child(
                col()
                    .gap(px(0.))
                    .child(rows(rest.iter().take(shown).map(|t| self.todo_row(t, &me))))
                    .when(shown < rest.len(), |d| d.child(row().child(link("all-steps", format!("Show {} more", rest.len() - shown)).on_click(Self::toggler(&me, "all-steps"))))),
            )
        });
        out = out.child(first);
        if !later.is_empty() {
            out = out.child(section("After that", Some("These cost gold, or need an item you don't have yet.".into())).child(rows(later.iter().map(|t| self.todo_row(t, &me)))));
        }

        out = out.child(self.standing(&a, plan.as_deref(), &store));

        // tips the plan doesn't measure
        if plan.is_some() {
            let covered = ["gems", "supports", "passives-next", "passives-off", "res", "spirit"];
            let other: Vec<Todo> = tips.iter().filter(|t| !covered.contains(&t.id.as_str()) && !["gear-", "planitem-", "attr-"].iter().any(|p| t.id.starts_with(p))).map(Todo::from_advice).collect();
            if !other.is_empty() {
                let n = if self.is_open("all-tips") { other.len() } else { 3 };
                out = out.child(section("Also worth knowing", None).child(rows(other.iter().take(n).map(|t| self.todo_row(t, &me)))).when(n < other.len(), |d| {
                    d.child(row().child(link("all-tips", format!("Show {} more", other.len() - n)).on_click(Self::toggler(&me, "all-tips"))))
                }));
            }
        }
        if let Some(u) = self.updates(s) {
            out = out.child(u);
        }
        out.into_any_element()
    }

    /// A later step: its name and what it adds; opens to the why and how.
    fn todo_row(&self, t: &Todo, me: &Entity<Self>) -> Div {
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
                    .child(row().pt(px(S4)).child(quiet(SharedString::from(format!("go-{}", t.id)), t.go_label()).on_click(t.go(me)))),
            )
        });
        col()
            .gap(px(0.))
            .child(
                press_row(SharedString::from(key.clone()))
                    .child(col().gap(px(0.)).flex_1().child(body(t.title.clone())).children(t.takes.clone().map(label)))
                    .children(t.gain.as_ref().map(|d| gain_end(d, false)))
                    .child(chevron(open))
                    .on_click(Self::toggler(me, &key)),
            )
            .children(more)
    }

    /// Your numbers, what holds you back, and only the checks that fail.
    fn standing(&self, a: &crate::model::Analysis, plan: Option<&BrainPlan>, store: &Entity<Store>) -> Div {
        let st = &a.you().state.stats;
        let res = ["FireResist", "ColdResist", "LightningResist"].iter().map(|k| st.get(*k).unwrap_or(0.0)).fold(f64::MAX, f64::min);
        let n = |x: f64| fmt_num(Some(x), 0);
        let nums = [
            Some(figure(n(dps_of(st)), "damage per second", INK)),
            Some(figure(n(st.get("Life").unwrap_or(0.0)), "life", INK)),
            st.get("EnergyShield").filter(|e| *e >= 1.0).map(|e| figure(n(e), "energy shield", INK)),
            Some(figure(n(ehp_of(st)), "tankiness", INK)),
            Some(figure(format!("{res:.0}%"), "lowest resistance", if res >= 75.0 { INK } else { WARN })),
        ];
        let gems_planned = plan.map_or(false, |p| p.steps.iter().any(|x| x.kind == StepKind::Gems));
        let wrong: Vec<Stateful<Div>> = health_checks(a)
            .into_iter()
            .filter(|h| !h.ok && !(h.key == "gems" && gems_planned))
            .map(|h| {
                let tab = h.tab;
                press_row(SharedString::from(format!("h-{}", h.key)))
                    .child(note(crate::assess::Tone::Orange, inks(&[(format!("{}  ", h.label), INK), (h.text, SOFT)])).flex_1())
                    .child(arrow())
                    .when_some(crate::assess::glossary(h.key), |d, g| d.tooltip(move |_, cx| cx.new(|_| TipView(g.into())).into()))
                    .on_click(on(store, move |s, cx| s.set_tab(tab, cx)))
            })
            .collect();
        section("Where you stand", None)
            .gap(px(S24))
            .child(figures(nums.into_iter().flatten()))
            .children(plan.filter(|p| !p.insights.is_empty()).map(|p| {
                col().gap(px(S16)).children(p.insights.iter().map(|i| {
                    let end = if i.title.ends_with(['.', '!', '?']) { " " } else { ". " };
                    body(inks(&[(format!("{}{end}", i.title), INK), (i.text.clone(), SOFT)])).max_w(px(620.))
                }))
            }))
            .when(!wrong.is_empty(), |d| d.child(rows(wrong)))
    }

    /// Something that just happened, above everything: a death, or an area too hard for you.
    fn urgent(&self, s: &Store, a: &crate::model::Analysis) -> Option<Div> {
        let mut lines = vec![];
        if let Some(d) = s.st.journal.deaths.first().filter(|d| crate::account::now_ms() - d.at < 30 * 60_000) {
            let place = if d.area.is_empty() { String::new() } else { format!(" in {}", d.area) };
            lines.push(note(crate::assess::Tone::Red, inks(&[(format!("You died{place} {}. ", ago(d.at)), INK), (d.cause.join(" "), SOFT)])));
        }
        if let Some((t, tn)) = s.area_level.and_then(|al| crate::extras::level_gap(a.level(), al)) {
            lines.push(note(tn, t));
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

    /// The AI coach's game plan (on the coach's page).
    pub fn game_plan(&self, s: &Store) -> Option<Div> {
        if !s.key_present || s.analysis.as_ref().map_or(true, |a| a.you.is_none()) {
            return None;
        }
        let ask = |t: &'static str| quiet("coach-plan", t).busy(s.coach_busy).on_click(on(&self.store, |s, cx| s.ask_coach(cx)));
        Some(match &s.coach {
            Some(Ok(co)) if !s.coach_busy => section(co.headline.clone(), None)
                .child(rows(co.priorities.iter().map(|p| plain_row().items_start().child(label(crate::assess::cap(&p.urgency)).w(px(72.)).flex_none().pt(px(2.))).child(col().gap(px(2.)).flex_1().child(body(p.action.clone())).child(small(p.why.clone()))))))
                .when(!co.where_you_diverge.is_empty(), |d| d.child(col().gap(px(S4)).pt(px(S12)).child(label("Where you differ from the build")).children(co.where_you_diverge.iter().map(|x| body(x.clone())))))
                .children(co.warnings.iter().map(|w| note(crate::assess::Tone::Orange, w.clone())))
                .child(row().child(ask("Ask again"))),
            Some(Err(e)) if !s.coach_busy => col().child(note(crate::assess::Tone::Red, format!("The coach couldn't answer: {e}"))).child(row().child(ask("Try again"))),
            _ => row().gap(px(S16)).child(ask("Write me a game plan")).child(small(if s.coach_busy { "Reading your character…" } else { "A short plan in plain words, from everything the app knows about you." }).flex_1()),
        })
    }
}
