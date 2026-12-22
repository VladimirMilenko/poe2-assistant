//! Skills: the one change that helps most (better supports, or higher gems), then one row per skill that opens to its
//! supports and how it compares with the build.
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::store::Store;
use super::tabs::{best_gain, counted, step_head};
use super::view::MainView;
use super::*;
use crate::assess::{delta, list, Delta};
use crate::brain::{Step, StepKind};
use crate::model::{Gem, Group, SkillDiff, SupportPlan};

impl MainView {
    pub fn skills_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let me = cx.entity();
        let s = self.store.read(cx);
        let groups: Vec<&Group> = a.you().details.groups.iter().filter(|g| g.gems.iter().any(|x| !x.name.trim().is_empty())).collect();
        let low: Vec<&Gem> = groups.iter().flat_map(|g| g.to_level()).collect();
        let levels = a.gem_level_impact.as_ref().filter(|g| g.error.is_none() && !low.is_empty()).map(|g| delta(&g.after, &g.before));
        let plan = a.divergence.as_ref().and_then(|d| d.support_plan.as_ref());
        // the steps the plan has here lead, with the words and the numbers Home shows
        let steps: Vec<&Step> = s.brain.iter().flat_map(|p| p.steps.iter()).filter(|x| matches!(x.kind, StepKind::Gems | StepKind::Supports)).collect();
        let swap = plan.filter(|p| !p.add.is_empty()).map(|p| (p, delta(&p.after, &p.before))).filter(|x| x.1.value > 0.005);

        // the bigger of the two leads the page
        let v = |d: Option<&Delta>| d.map_or(0.0, |d| d.value);
        let swap_first = v(swap.as_ref().map(|x| &x.1)) >= v(levels.as_ref());
        let head = match (&swap, &levels) {
            (Some((p, d)), _) if swap_first => page_head(says(&[("Better supports would give ".to_string(), INK), (best_gain(d), GOOD)]), format!("On {}, your main skill, with what you can use at your level.", p.skill)),
            (_, Some(d)) if d.value > 0.005 => page_head(says(&[("Higher gems would give ".to_string(), INK), (best_gain(d), GOOD)]), "You already meet the requirements for them."),
            _ if !low.is_empty() => page_head(lead(format!("{} could be higher", if low.len() == 1 { "One gem".into() } else { format!("{} gems", crate::assess::cap(&count(low.len()))) })), "You already meet the requirements."),
            _ => page_head(lead("Your skills are in good shape"), "The best supports for your sockets, and every gem at the level you can use."),
        };
        let gem_rows = || rows(low.iter().map(|x| slim_row().child(body(x.name.clone()).flex_1()).child(body(inks(&[(format!("{} → ", x.level), SOFT), (format!("{}", x.max_level.unwrap_or(x.level)), INK)])).flex_none().font_features(tabular()))));
        const HOW_GEMS: &str = "Use an uncut gem of the higher level on each, from drops or a gem vendor.";
        // (the step's own lines: they also say which gem has to wait, and for what)
        let step_part = |st: &Step| {
            let gems = st.kind == StepKind::Gems;
            col().gap(px(S12)).when(gems, |d| d.child(small(HOW_GEMS))).child(how_lines(&st.how, !gems)).children(st.note.clone().map(small))
        };
        let after = |st: &Step| counted(s.brain.as_deref(), st);
        let swap_card = swap.as_ref().map(|(p, d)| object().child(supports(p, d, !swap_first)));
        let gems = (!low.is_empty()).then(|| {
            let heading = row()
                .items_start()
                .gap(px(S16))
                .child(title(format!("Level up {}", plural(low.len(), "gem"))).flex_1())
                .children(levels.as_ref().filter(|_| swap_first).map(|d| gain_end(d, false).pt(px(4.))));
            col().gap(px(S12)).child(col().gap(px(S4)).child(heading).child(small(HOW_GEMS))).child(gem_rows())
        });
        let mut out = page();
        if let Some(st) = steps.first() {
            out = out.child(col().gap(px(S24)).child(step_head(&st.title, &st.gain, &sentences(&st.why)).children(after(st))).child(step_part(st)));
            for st in &steps[1..] {
                out = out.child(
                    col()
                        .gap(px(S12))
                        .child(col().gap(px(S4)).child(row().items_start().gap(px(S16)).child(title(sentences(&st.title)).flex_1()).child(gain_end(&st.gain, false).pt(px(4.)))).when(!st.why.is_empty(), |d| d.child(small(sentences(&st.why)))).children(after(st)))
                        .child(step_part(st)),
                );
            }
        } else {
            let mut first = col().gap(px(S32)).child(head);
            first = if swap_first { first.children(swap_card) } else { first };
            out = out.child(first.children(gems));
            if !swap_first {
                if let Some((p, d)) = &swap {
                    out = out.child(supports(p, d, true));
                }
            }
        }

        // every skill you use: the main one first, the ones that come from items last
        let diff = |g: &Group| a.divergence.as_ref().and_then(|d| d.skills.iter().find(|x| x.skill == lead_gem(g).name));
        let mut order = groups.clone();
        order.sort_by_key(|g| (!g.main, g.from_item));
        let off = a.divergence.as_ref().map(|d| d.off_plan_skills.clone()).unwrap_or_default();
        out = out.child(section("Your skills", None).child(rows(order.iter().enumerate().map(|(i, g)| self.skill_row(s, i, g, diff(g), off.contains(&lead_gem(g).name), &me)))));

        // what the build has and you don't
        if let Some(d) = &a.divergence {
            let missing: Vec<&SkillDiff> = d.skills.iter().filter(|x| !x.have).collect();
            if !missing.is_empty() {
                out = out.child(section("The build also uses", Some("Add them as you get the gems and enough spirit. Some are meant for later.".into())).child(rows(missing.iter().map(|x| {
                    let with: Vec<String> = x.missing_supports.iter().cloned().chain(x.later_supports.iter().map(|l| format!("{} (level {})", l.name, l.level))).collect();
                    plain_row().child(art_tile(s.art_for(&[x.skill.as_str()]), Ico::Sparkles, 44.)).child(col().gap(px(0.)).flex_1().child(body(x.skill.clone())).when(!with.is_empty(), |d| d.child(label(format!("With {}", list(&with))))))
                }))));
            }
        }

        let mut more: Vec<Div> = vec![];
        if let Some(p) = plan.filter(|p| !p.values.is_empty()) {
            more.push(self.fold("sup-worth", "What each support adds", Some(format!("On {}, one at a time.", p.skill).into()), None, || support_worth(p).into_any_element(), &me));
        }
        if let Some(p) = plan.filter(|p| !p.later.is_empty()) {
            let names = p.later.iter().map(|x| format!("{} at level {}", x.name, x.level)).collect::<Vec<_>>();
            more.push(plain_row().child(col().gap(px(0.)).flex_1().child(body("Supports for later")).child(small(list(&names)))));
        }
        if !more.is_empty() {
            out = out.child(section("Details", None).child(rows(more)));
        }
        out.into_any_element()
    }

    /// One skill. Opens to its supports and what the build does with it.
    fn skill_row(&self, s: &Store, i: usize, g: &Group, diff: Option<&SkillDiff>, off_plan: bool, me: &Entity<Self>) -> Div {
        let gem = lead_gem(g);
        let key = format!("skill-{i}-{}", gem.name);
        let open = self.is_open(&key);
        let with: Vec<&Gem> = g.gems.iter().filter(|x| x.support && !x.name.trim().is_empty()).collect();
        let free = diff.and_then(|d| d.slots.map(|n| n.saturating_sub(d.used))).unwrap_or(0);
        let mut sub = format!("Level {}", gem.level);
        if g.main {
            sub += ", your main skill";
        }
        if g.from_item {
            sub += ", from an item";
        }
        sub += &s.analysis.as_ref().map_or(String::new(), |a| crate::army::of_skill(&a.you().state.army, g.index as f64));
        let end = match (free, with.len()) {
            (0, 0) => small("No supports").text_color(c(FAINT)),
            // each name stays whole
            (0, _) => div().flex().flex_row().flex_wrap().justify_end().gap_x(px(S12)).children(with.iter().map(|x| small(x.name.clone()).flex_none())),
            (n, _) => small(format!("{} empty", plural(n, "support socket"))).text_color(c(WARN)),
        };
        let details = || {
            let line = |what: &str, text: String| div().flex().flex_row().flex_wrap().gap_x(px(S16)).min_w_0().child(small(what.to_string()).w(px(184.)).flex_none()).child(fact(text).flex_1().min_w(px(240.)));
            let mut d = col().gap(px(S16));
            if !with.is_empty() {
                d = d.child(div().flex().flex_row().flex_wrap().gap_x(px(S24)).gap_y(px(S8)).min_w_0().children(with.iter().map(|x| row().child(art_tile(s.art_for(&[x.name.as_str()]), Ico::Hexagon, 24.)).child(fact(x.name.clone())))));
            }
            let mut l = col().gap(px(S8));
            if let Some((u, n)) = diff.and_then(|d| d.slots.map(|n| (d.used, n))) {
                l = l.child(line("Support sockets", format!("{u} of {n} used")));
            }
            match diff {
                Some(sk) => {
                    if !sk.tier_upgrades.is_empty() {
                        l = l.child(line("Can be upgraded", list(&sk.tier_upgrades.iter().map(|t| format!("{} to {}", t.from, t.to)).collect::<Vec<_>>())));
                    }
                    if !sk.missing_supports.is_empty() {
                        l = l.child(line("The build also puts on it", list(&sk.missing_supports)));
                    }
                    if !sk.extra_supports.is_empty() {
                        l = l.child(line("Yours, not in the build", list(&sk.extra_supports)));
                    }
                    if !sk.later_supports.is_empty() {
                        l = l.child(line("Later", list(&sk.later_supports.iter().map(|x| format!("{} at level {}", x.name, x.level)).collect::<Vec<_>>())));
                    }
                }
                None if off_plan => l = l.child(fact("The build doesn't use this skill. Fine while levelling.")),
                None if g.from_item => l = l.child(fact("Comes with something you wear, and goes away with it.")),
                None => {}
            }
            d.child(l)
        };
        col()
            .gap(px(0.))
            .child(
                press_row(SharedString::from(key.clone()))
                    .py(px(10.))
                    .child(art_tile(s.art_for(&[gem.name.as_str()]), Ico::Sparkles, 44.))
                    .child(col().gap(px(0.)).flex_1().child(body(gem.name.clone())).child(label(sub)))
                    .child(end.flex_none().max_w(px(280.)))
                    .child(chevron(open))
                    .on_click(Self::toggler(me, &key)),
            )
            .when(open, |d| d.child(self.reveal(&key, details().pl(px(60.)).pt(px(S8)).pb(px(S24)))))
    }
}

/// The gem a group is about: its first skill gem.
fn lead_gem(g: &Group) -> &Gem {
    g.gems.iter().find(|x| !x.support && !x.name.trim().is_empty()).or(g.gems.iter().find(|x| !x.name.trim().is_empty())).unwrap_or(&g.gems[0])
}

/// What to change on the main skill, line by line.
fn supports(p: &SupportPlan, d: &Delta, with_gain: bool) -> Div {
    let mut steps: Vec<String> = p
        .add
        .iter()
        .enumerate()
        .map(|(i, x)| match p.remove.get(i) {
            Some(r) => format!("Replace {r} with {x}"),
            None => format!("Add {x}"),
        })
        .collect();
    steps.extend(p.remove.iter().skip(p.add.len()).map(|r| format!("Take out {r}")));
    let sockets = format!("You have {} on it{}.", plural(p.slots, "support socket"), if p.sockets_known { "" } else { ", as far as the app can tell" });
    col()
        .gap(px(S16))
        .child(row().items_start().gap(px(S16)).child(title(format!("Change the supports on {}", p.skill)).flex_1()).when(with_gain, |r| r.child(gain_end(d, false).pt(px(4.)))))
        .child(how_lines(&steps, true))
        .child(small(sockets))
}

/// Every support that fits, by what it adds to the main skill.
fn support_worth(p: &SupportPlan) -> Div {
    let mut v: Vec<(&String, f64)> = p.values.iter().map(|x| (x.0, *x.1)).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top = v.iter().map(|x| x.1).fold(0.0_f64, f64::max).max(1e-9);
    rows(v.into_iter().map(|(n, x)| {
        let worn = p.current.contains(n);
        slim_row()
            .child(body(inks(&[(n.clone(), INK), (if worn { "  in use".into() } else { String::new() }, FAINT)])).flex_1())
            .child(progress((x.max(0.0) / top) as f32, 96.))
            .child(body(if x > 0.0005 { format!("+{:.1}%", x * 100.0) } else { "nothing".into() }).w(px(72.)).flex_none().text_right().font_features(tabular()).text_color(c(if x > 0.0005 { INK } else { FAINT })))
    }))
}
