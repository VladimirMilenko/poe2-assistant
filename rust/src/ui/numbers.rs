//! Your numbers: a plain table next to the finished build's ("Stats"), and what they become in a real fight ("Combat").
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::store::Store;
use super::view::MainView;
use super::*;
use crate::assess::{cap, delta, fmt_num, list, tidy, Delta};
use crate::combat::{dps_of, ehp_of};
use crate::model::{Capabilities, Situation, Stats};

impl MainView {
    pub fn stats_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let s = self.store.read(cx);
        let you = &a.you().state.stats;
        let build = a.plan.as_ref().map(|p| &p.state.stats);
        let army = &a.you().state.army;
        let n = |x: f64| fmt_num(Some(x), 0);
        let head = page_head(
            says(&[(n(dps_of(you)), INK), (" damage, ".into(), SOFT), (n(ehp_of(you)), INK), (" tankiness".into(), SOFT)]),
            format!(
                "{}{}{}",
                if s.fighting_boss() { "Against a boss." } else { "While clearing packs." },
                if build.is_some() { " On the right: the build when it's finished." } else { "" },
                crate::army::explain(army).map_or(String::new(), |t| format!(" {t}")),
            ),
        );
        let plain = |s: &Stats, k: &str| fmt_num(s.get(k), 0);
        let pct = |s: &Stats, k: &str| s.get(k).map(|v| minus_sign(&format!("{v:.0}%"))).unwrap_or("–".into());
        let line = |what: &str, y: String, b: Option<String>, bad: bool| {
            slim_row()
                .child(body(what.to_string()).flex_1().text_color(c(SOFT)))
                .child(body(y).w(px(112.)).flex_none().text_right().font_features(tabular()).when(bad, |d| d.text_color(c(WARN))))
                .children(b.map(|b| body(b).w(px(112.)).flex_none().text_right().font_features(tabular()).text_color(c(FAINT))))
        };
        let table = |heading: &str, v: Vec<Div>| {
            let cols = row().gap(px(S16)).flex_none().child(label("You").w(px(112.)).text_right()).when(build.is_some(), |r| r.child(label("The build").w(px(112.)).text_right()));
            col().gap(px(S4)).child(row().items_end().gap(px(S16)).child(title(heading.to_string()).flex_1()).when(build.is_some(), |r| r.child(cols))).child(rows(v))
        };
        let of = |keys: &[(&str, &str)], f: &dyn Fn(&Stats, &str) -> String, bad: &dyn Fn(&str) -> bool| -> Vec<Div> { keys.iter().map(|(l, k)| line(l, f(you, k), build.map(|b| f(b, k)), bad(k))).collect() };
        let speed = |s: &Stats| s.get("EffectiveMovementSpeedMod").map(|m| minus_sign(&format!("{:+.0}%", (m - 1.0) * 100.0))).unwrap_or("–".into());

        let mut offence = vec![line("Damage per second", n(dps_of(you)), build.map(|b| n(dps_of(b))), false)];
        if army.len() > 1 {
            offence.extend(crate::army::lines(army).into_iter().map(|(who, d)| line(&who, n(d), build.map(|_| String::new()), false)));
        }
        if army.is_empty() {
            offence.extend(of(&[("Hit chance", "HitChance"), ("Critical hit chance", "CritChance")], &pct, &|_| false));
        }
        offence.push(line("Movement speed", speed(you), build.map(speed), false));
        let mut defence = vec![line("Tankiness", n(ehp_of(you)), build.map(|b| n(ehp_of(b))), false)];
        defence.extend(of(&[("Life", "Life"), ("Energy shield", "EnergyShield"), ("Armour", "Armour"), ("Evasion", "Evasion")], &plain, &|_| false));
        defence.extend(of(&[("Block chance", "BlockChance")], &pct, &|_| false));
        let resist = of(
            &[("Fire", "FireResist"), ("Cold", "ColdResist"), ("Lightning", "LightningResist"), ("Chaos", "ChaosResist")],
            &pct,
            &|k| k != "ChaosResist" && you.g(k) < 75.0,
        );
        let need = |k: &str| match k {
            "Str" => "ReqStr",
            "Dex" => "ReqDex",
            _ => "ReqInt",
        };
        let attrs = of(&[("Strength", "Str"), ("Dexterity", "Dex"), ("Intelligence", "Int")], &plain, &|k| you.g(need(k)) > you.g(k));
        let mut pools = of(&[("Mana", "Mana")], &plain, &|_| false);
        // a guide without its spirit gear works out to "0, 127 short": that says nothing about the build
        let spirit = |k: &str| build.map(|b| if b.g("Spirit") > 0.0 && b.g("SpiritUnreserved") >= 0.0 { plain(b, k) } else { "–".into() });
        pools.push(line("Spirit", plain(you, "Spirit"), spirit("Spirit"), false));
        pools.push(line("Spirit left over", plain(you, "SpiritUnreserved"), spirit("SpiritUnreserved"), you.g("SpiritUnreserved") < 0.0));
        page()
            .child(head)
            .child(table("Attacking", offence))
            .child(table("Staying alive", defence))
            .child(table("Resistances", resist))
            .child(table("Mana and spirit", pools))
            .child(table("Attributes", attrs))
            .child(small(format!("Tankiness is how much damage it takes to kill you, with armour, evasion, block and resistances counted. Elemental resistances stop at 75%{}.", if a.maps.is_some() { "" } else { ", and later acts lower them" })).max_w(px(620.)))
            .into_any_element()
    }

    pub fn combat_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let me = cx.entity();
        let store = self.store.clone();
        let s = store.read(cx);
        let Some(cb) = &a.combat else { return empty("Nothing to show yet", "Your main skill has no damage to work with.").into_any_element() };
        let n = |x: f64| fmt_num(Some(x), 0);
        let boss = s.fighting_boss();
        let st2 = store.clone();
        let pick = segmented("fight", &[(false, "Clearing packs"), (true, "Fighting a boss")], &boss, move |b, _, cx| st2.update(cx, |s, cx| s.set_combat_mode(if *b { "boss" } else { "clear" }, cx)));
        let head = col()
            .gap(px(S24))
            .child(page_head(
                says(&[(n(dps_of(&cb.clear)), INK), (" damage on packs, ".into(), SOFT), (n(dps_of(&cb.boss)), INK), (" on a boss".into(), SOFT)]),
                crate::army::sentence(&a.you().state.army).map_or(String::new(), |t| format!("{t} ")) + "Pick a fight. Every number in the app follows it.",
            ))
            .child(row().child(pick));

        let nums = [
            Some(figure(n(ehp_of(&cb.clear)), "tankiness in packs", INK)),
            Some(figure(n(ehp_of(&cb.boss)), "tankiness against a boss", INK)),
            cb.profile.ailments.get("HitChance").map(|h| figure(format!("{h:.0}%"), if a.you().state.army.is_empty() { "of your attacks hit" } else { "of your minions' attacks hit" }, if h < 90.0 { WARN } else { INK })),
        ];
        let skill = section(cb.profile.skill.clone().unwrap_or_else(|| "Your main skill".into()), None)
            .child(body(what_it_does(&cb.capabilities)).max_w(px(620.)).text_color(c(SOFT)))
            .child(figures(nums.into_iter().flatten()).pt(px(S12)));

        // conditions: the ones that change something for you, the rest on demand
        let worth = |x: &Situation| -> Option<Delta> { x.flipped.as_ref().map(|f| if x.on { delta(&cb.base, f) } else { delta(f, &cb.base) }).filter(|d| d.dps_pct.abs() >= 0.5 || d.ehp_pct.abs() >= 0.5) };
        let (mut on_, mut quiet_): (Vec<_>, Vec<_>) = cb.situations.iter().map(|x| (x, worth(x))).partition(|x| x.1.is_some() || x.0.overridden);
        on_.sort_by(|x, y| (y.0.on, y.1.as_ref().map_or(0.0, |d| d.value)).partial_cmp(&(x.0.on, x.1.as_ref().map_or(0.0, |d| d.value))).unwrap_or(std::cmp::Ordering::Equal));
        quiet_.sort_by_key(|x| !x.0.on);
        let sit = |(x, d): (&Situation, Option<Delta>)| situation_row(x, d, &store);
        let mut more: Vec<Div> = vec![];
        if !quiet_.is_empty() {
            let k = quiet_.len();
            more.push(self.fold("sit-rest", "Other conditions", Some(format!("{} that change nothing for you.", cap(&count(k))).into()), None, || rows(quiet_.into_iter().map(sit)).into_any_element(), &me));
        }
        let mut probes: Vec<(String, Delta)> = cb.probes.iter().map(|p| (p.line.clone(), delta(&p.stats, &cb.probe_base))).collect();
        probes.sort_by(|a, b| b.1.value.total_cmp(&a.1.value));
        if !probes.is_empty() {
            let best = tidy(&probes[0].0);
            let inside = || rows(probes.into_iter().take(14).map(|(l, d)| slim_row().child(body(tidy(&l)).flex_1()).child(gain_or(&d, true, "nothing").flex_none().max_w(px(236.)).justify_end()))).into_any_element();
            more.push(self.fold("probes", "What a stat would add", Some(format!("Most: {best}.").into()), None, inside, &me));
        }
        page()
            .child(head)
            .child(skill)
            .child(section("During the fight", Some("Turn on what applies. What your skills do is already on. The number is what it adds.".into())).child(rows(on_.into_iter().map(sit))))
            .when(!more.is_empty(), |d| d.child(section("Details", None).child(rows(more))))
            .into_any_element()
    }
}

/// "31% fire, 30% lightning and 12% physical damage. It chills, freezes and shocks."
fn what_it_does(k: &Capabilities) -> String {
    let mut sh: Vec<(&String, &f64)> = k.shares.iter().filter(|x| *x.1 > 0.01).collect();
    sh.sort_by(|a, b| b.1.total_cmp(a.1));
    let parts: Vec<String> = sh.iter().map(|(n, v)| format!("{:.0}% {}", **v * 100.0, n.to_lowercase())).collect();
    let does: Vec<String> = [
        (k.chill, "chills"),
        (k.freeze, "freezes"),
        (k.shock, "shocks"),
        (k.electrocute, "electrocutes"),
        (k.ignite, "ignites"),
        (k.armour_break, "breaks armour"),
        (k.poison, "poisons"),
        (k.bleed, "causes bleeding"),
    ]
    .into_iter()
    .filter(|x| x.0)
    .map(|x| x.1.to_string())
    .collect();
    let mut t = if parts.is_empty() { String::new() } else { format!("{} damage.", list(&parts)) };
    if !does.is_empty() {
        t += &format!(" It {}.", list(&does));
    }
    t.trim().to_string()
}

/// "Is the enemy Frozen?" → "The enemy is frozen".
fn plain_label(t: &str) -> String {
    let t = t.trim().trim_end_matches('?');
    let low = |x: &str| x.split(' ').map(|w| if w.chars().filter(|c| c.is_uppercase()).count() == 1 && w.len() > 1 { w.to_lowercase() } else { w.to_string() }).collect::<Vec<_>>().join(" ");
    if let Some(r) = t.strip_prefix("Is the enemy ").or(t.strip_prefix("Enemy is ")) {
        return format!("The enemy is {}", low(r));
    }
    if let Some(r) = t.strip_prefix("Are you ") {
        return format!("You are {}", low(r));
    }
    // "Have your totems hit recently" → "Your totems have hit recently"
    if let Some((who, did)) = t.strip_prefix("Have your ").and_then(|r| r.split_once(' ')) {
        return format!("Your {} have {}", low(who), low(did));
    }
    if let Some(r) = t.strip_prefix("Have you ") {
        return format!("You have {}", low(r));
    }
    // "Do your minions have Onslaught" → "Your minions have onslaught"
    if let Some(r) = t.strip_prefix("Do you") {
        return format!("You{}", low(r));
    }
    // "Are your Minions always on Full Life" → "Your minions are always on full life"
    if let Some((who, how)) = t.strip_prefix("Are your ").and_then(|r| r.split_once(' ')) {
        return format!("Your {} are {}", low(who), low(how));
    }
    if let Some(r) = t.strip_prefix("Does the enemy have ") {
        return format!("The enemy has {}", low(r));
    }
    cap(&low(t))
}

/// One condition: on or off, and what it being true gives you.
fn situation_row(x: &Situation, d: Option<Delta>, store: &Entity<Store>) -> Stateful<Div> {
    let (var, auto, on) = (x.var.clone(), x.auto, x.on);
    let about = match (x.overridden, x.your_build) {
        (true, _) => Some("Changed by you"),
        (_, true) => Some("Your skills do this"),
        _ => None,
    };
    super::tabs::switch_row_with(format!("sit-{}", x.var), plain_label(&x.label), about.map(Into::into), d.map(|d| gain_end(&d, false)), x.on, store, move |s, cx| s.toggle_situation(&var, !on, auto, cx))
}

#[cfg(test)]
mod tests {
    use super::plain_label;
    #[test]
    fn questions_become_statements() {
        for (q, s) in [
            ("Do your minions have Unholy Might?", "Your minions have unholy might"),
            ("Do your Minions use Power Charges?", "Your minions use power charges"),
            ("Do you have Onslaught?", "You have onslaught"),
            ("Do you use Power Charges?", "You use power charges"),
            ("Are your Minions always on Full Life?", "Your minions are always on full life"),
            ("Have your Totems Hit Recently?", "Your totems have hit recently"),
            ("Are you Leeching?", "You are leeching"),
            ("Is the enemy Frozen?", "The enemy is frozen"),
        ] {
            assert_eq!(plain_label(q), s);
        }
    }
}
