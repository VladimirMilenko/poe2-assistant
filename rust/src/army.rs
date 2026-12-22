//! Minions in numbers and words. `pob-bridge/army.lua` works out how many there are and adds their damage up; here is what
//! the app says about it, and what "almost enough spirit for one more" is worth to the planner.
use serde::{Deserialize, Serialize};

use crate::assess::{cap, fmt_num, list};
use crate::model::Stats;

/// One kind of minion that counts for the damage.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Minions {
    pub name: String,
    pub count: f64,
    /// damage per second of one
    pub each: f64,
    /// of the main skill
    pub main: bool,
    /// how the number is known: "spirit" (as many as the spirit pays for), "few" (the fewest there can be), "limit", "one",
    /// "written" (in the character's file)
    pub why: String,
    /// spirit one more of them takes
    pub spirit: Option<f64>,
    pub limit: Option<f64>,
    /// made from corpses
    pub corpses: bool,
    /// the skill group they come from
    pub group: Option<f64>,
}

/// "Skeletal Warrior" → "Skeletal Warriors"
fn many(name: &str) -> String {
    let l = name.to_lowercase();
    if ["s", "x", "ch", "sh"].iter().any(|e| l.ends_with(e)) {
        format!("{name}es")
    } else if l.ends_with('y') && !["ay", "ey", "oy", "uy"].iter().any(|e| l.ends_with(e)) {
        format!("{}ies", &name[..name.len() - 1])
    } else if let Some(m) = name.strip_suffix("man") {
        format!("{m}men")
    } else if let Some(m) = name.strip_suffix("lf") {
        format!("{m}lves")
    } else {
        format!("{name}s")
    }
}
fn counted(n: f64, name: &str) -> String {
    if n == 1.0 { format!("1 {name}") } else { format!("{n:.0} {}", many(name)) }
}
pub fn total(army: &[Minions]) -> f64 {
    army.iter().map(|m| m.count).sum()
}
/// "12 skeletons", "10 Raging Spirits", "17 minions". None without minions that count.
pub fn words(army: &[Minions]) -> Option<String> {
    let n = total(army);
    Some(match army {
        [] => return None,
        _ if army.iter().all(|m| m.name.contains("Skelet")) => counted(n, "skeleton"),
        [one] => counted(n, &one.name),
        _ => counted(n, "minion"),
    })
}
/// "7 skeletons" or "12 minions", for tight places.
pub fn short(army: &[Minions]) -> Option<String> {
    words(army).map(|w| if w.ends_with("skeletons") || w.ends_with("skeleton") { w } else { counted(total(army), "minion") })
}
/// The number rests on an assumption.
pub fn assumed(army: &[Minions]) -> bool {
    army.iter().any(|m| matches!(m.why.as_str(), "spirit" | "few" | "limit"))
}
/// What stands next to a damage number: "from 12 skeletons", "from about 12 skeletons".
pub fn from_words(army: &[Minions]) -> Option<String> {
    words(army).map(|w| format!("from {}{w}", if assumed(army) { "about " } else { "" }))
}
/// The same as a sentence.
pub fn sentence(army: &[Minions]) -> Option<String> {
    from_words(army).map(|w| format!("The damage is {w}."))
}
/// For a skill in a list: ", about 4 of them".
pub fn of_skill(army: &[Minions], group: f64) -> String {
    army.iter().find(|m| m.group == Some(group)).map_or(String::new(), |m| {
        let how = match m.why.as_str() {
            "spirit" => "about ",
            "few" => "at least ",
            "limit" => "up to ",
            _ => "",
        };
        format!(", {how}{:.0} of them", m.count)
    })
}
/// One line per kind: ("4 Skeletal Snipers", what they deal together).
pub fn lines(army: &[Minions]) -> Vec<(String, f64)> {
    army.iter().map(|m| (counted(m.count, &m.name), m.count * m.each)).collect()
}
/// Which minions, and how the app knows how many: two or three short sentences. None when there's nothing to explain.
pub fn explain(army: &[Minions]) -> Option<String> {
    if army.is_empty() {
        return None;
    }
    let all: Vec<String> = army.iter().map(|m| counted(m.count, &m.name)).collect();
    let mut s = vec![format!("This is the damage of {}{}.", list(&all), if total(army) > 1.0 { " together" } else { "" })];
    let of = |why: &str| -> Vec<&Minions> { army.iter().filter(|m| m.why == why).collect() };
    let names = |v: &[&Minions]| list(&v.iter().map(|m| many(&m.name)).collect::<Vec<_>>());
    let (most, few) = (of("spirit"), of("few"));
    match (most.is_empty(), few.is_empty()) {
        (false, true) => s.push("The app can't see how many you summoned, so it counts as many as your spirit allows.".into()),
        (false, false) => s.push(format!("The app can't see how many you summoned, so it gives the spirit you have left to the {}.", names(&most))),
        (true, false) => s.push(format!("The app can't see how many {} you summoned, so it counts the fewest you can have.", names(&few))),
        _ => {}
    }
    let short: Vec<&Minions> = of("limit");
    if !short.is_empty() {
        s.push(format!("{} count as if you keep them all up{}.", cap(&names(&short)), if short.iter().any(|m| m.corpses) { ", which takes corpses" } else { "" }));
    }
    Some(s.join(" "))
}

/// "That makes 6 skeletons instead of 5." when a change adds or costs minions. `before` and `after` are the whole character.
pub fn change(army: &[Minions], after: &Stats, before: &Stats) -> Option<String> {
    let (a, b) = (after.get("MinionCount")?, before.get("MinionCount")?);
    if a == b {
        return None;
    }
    let grown: Vec<Minions> = army.iter().map(|m| Minions { count: if m.main { a - total(army) + m.count } else { m.count }, ..m.clone() }).collect();
    let w = words(&grown).unwrap_or_else(|| counted(a, "minion"));
    let summon = if a > b && army.iter().all(|m| m.why != "limit") { " Raise their number in the skills panel." } else { "" };
    Some(format!("You'd have {w} instead of {b:.0}.{summon}"))
}

/// Spirit left over that isn't enough for one more minion yet still counts for something: the next piece of spirit may complete
/// it. In the measure of `combat::value_of`, on top of it.
pub fn room(after: &Stats, before: &Stats) -> f64 {
    match (after.get("MinionRoom"), before.get("MinionRoom")) {
        (None, None) => 0.0,
        (a, b) => (1.0 + a.unwrap_or(0.0)).ln() - (1.0 + b.unwrap_or(0.0)).ln(),
    }
}

/// Stat lines that matter to minions, for the probes: typical rolls.
pub fn probe_lines() -> [&'static str; 7] {
    [
        "Minions deal 25% increased Damage",
        "+1 to Level of all Minion Skills",
        "+30 to Spirit",
        "Allies in your Presence deal 40% increased Damage",
        "Allies in your Presence have 10% increased Attack Speed",
        "Allies in your Presence have 10% increased Cast Speed",
        "Minions have 30% increased maximum Life",
    ]
}

/// What there is to know about the minions themselves: (weight, title, text) for the plan's insights.
pub fn insights(army: &[Minions], now: &Stats) -> Vec<(f64, String, String)> {
    let mut out = vec![];
    let n = |x: f64| fmt_num(Some(x), if x < 10.0 && x.fract() > 0.05 { 1 } else { 0 });
    // spirit that would pay for more of them
    let (left, dps) = (now.g("SpiritUnreserved"), crate::combat::dps_of(now));
    let room = |m: &Minions| (left / m.spirit.unwrap_or(f64::MAX).max(1.0)).floor() * m.each;
    let best = army.iter().filter(|m| m.why == "few" || m.why == "written").filter(|m| room(m) > 0.0).max_by(|x, y| room(x).total_cmp(&room(y)));
    if let Some(m) = best.filter(|m| dps > 0.0 && room(m) >= dps * 0.05) {
        let k = room(m) / m.each;
        let gain = room(m) / dps * 100.0;
        out.push((0.4 + gain / 100.0, format!("You have {} spirit left over", n(left)), format!("If nothing uses it in the game, it pays for {} more, about {gain:.0}% more damage.", counted(k, &m.name))));
    }
    // on a pinnacle boss nothing takes a hit: only when they fall well before you do
    if let (Some(m), Some(theirs), Some(yours)) = (army.iter().find(|m| m.main && m.why != "limit"), now.get("MinionHits"), now.get("HitsYouSurvive")) {
        if theirs < 2.5 && theirs < yours * 0.6 {
            out.push((0.6, format!("Your {} die quickly", many(&m.name)), format!("In this fight, one survives about {} average hits and you survive {}. Minion life helps, on sceptres, jewels and passives.", n(theirs), n(yours))));
        }
    }
    out
}

/// Self-test: the minion characters in test/fixtures against what was counted before (names and numbers exactly, damage
/// ±3%), and that spirit, a limit and a lost sceptre change the number. `POE2_FIXTURES`: where the files are.
pub fn regress(svc: &crate::service::Services, update: bool) -> usize {
    use serde_json::{json, Value};
    let dir = std::env::var_os("POE2_FIXTURES").map(std::path::PathBuf::from).unwrap_or_else(|| crate::paths::root().join("test").join("fixtures"));
    let file = dir.join("minion-regress.json");
    let update = update || !file.exists();
    let old: Value = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let (mut now, mut fails) = (serde_json::Map::new(), 0);
    let mut fail = |t: String| {
        println!("FAIL minions: {t}");
        fails += 1;
    };
    let pob = &svc.assistant.pob;
    svc.assistant.reset();
    let mut xml: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "xml") && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("minion-"))).collect();
    xml.sort();
    if xml.is_empty() {
        fail(format!("no characters in {}", dir.display()));
    }
    for p in xml {
        let name = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let st: crate::model::PobState = match pob.call("load", json!({ "xml": std::fs::read_to_string(&p).unwrap_or_default() })) {
            Ok(s) => s,
            Err(e) => {
                fail(format!("{name}: {e:#}"));
                continue;
            }
        };
        let (s, army) = (&st.stats, &st.army);
        println!("  {name}: {} at {:.0} damage {}, {:.0} spirit left", st.main_skill.as_deref().unwrap_or("?"), crate::combat::dps_of(s), from_words(army).unwrap_or_else(|| "of its own".into()), s.g("SpiritUnreserved"));
        if let Some(e) = explain(army) {
            println!("    {e}");
        }
        for (_, t, x) in insights(army, s) {
            println!("    ! {t}: {x}");
        }
        let is = json!({ "skill": st.main_skill, "dps": crate::combat::dps_of(s).round(), "army": army.iter().map(|m| format!("{:.0} {} ({})", m.count, m.name, m.why)).collect::<Vec<_>>(), "spiritLeft": s.g("SpiritUnreserved") });
        let was = &old[&name];
        if !update && (is["skill"] != was["skill"] || is["army"] != was["army"] || is["spiritLeft"] != was["spiritLeft"] || (is["dps"].as_f64().unwrap_or(0.0) - was["dps"].as_f64().unwrap_or(f64::NAN)).abs() > was["dps"].as_f64().unwrap_or(0.0) * 0.03 + 0.5 || was.is_null()) {
            fail(format!("{name} was {was}, is {is}"));
        }
        // what changes the number
        let ring = |l: &str| json!({ "items": { "Ring 1": format!("Rarity: RARE\nTest\nIron Ring\n{l}") } });
        let cases = json!([ring("+1 to Strength"), ring("+200 to Spirit"), ring("Temporary Minion Skills have +2 to Limit of Minions summoned"), json!({ "items": { "Weapon 2": "" } })]);
        let got: Vec<Option<Stats>> = pob.call_value("evalPlan", json!({ "cases": cases })).ok().and_then(|v| serde_json::from_value::<crate::model::EvalGroups>(v).ok()).map(|e| e.results).unwrap_or_default();
        let n: Vec<f64> = got.iter().map(|s| s.as_ref().map_or(f64::NAN, |s| s.g("MinionCount"))).collect();
        println!("    now {} minions, with 200 more spirit {}, with +2 to the limit {}, without the sceptre {}", n[0], n[1], n[2], n[3]);
        let has = |why: &str| army.iter().any(|m| m.why == why);
        let up = |i: usize, want: bool| (n[i] > n[0]) == want && (got[i].as_ref().map_or(0.0, crate::combat::dps_of) > got[0].as_ref().map_or(0.0, crate::combat::dps_of) + 0.01) == want;
        if !up(1, has("spirit")) || !up(2, has("limit")) || army.iter().any(|m| m.name == "Skeletal Warrior") && n[3] >= n[0] || army.is_empty() && n.iter().any(|x| *x != 0.0) {
            fail(format!("{name}: the number of minions doesn't follow the character"));
        }
        now.insert(name, is);
    }
    if update {
        let _ = std::fs::write(&file, serde_json::to_string_pretty(&now).unwrap_or_default() + "\n");
        println!("minions: baseline written to {}", file.display());
    } else {
        println!("minions: {}", if fails == 0 { "as before" } else { "FAILED" });
    }
    svc.assistant.reset();
    fails
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(name: &str, count: f64, why: &str) -> Minions {
        Minions { name: name.into(), count, why: why.into(), main: true, ..Default::default() }
    }
    fn st(x: &[(&str, f64)]) -> Stats {
        Stats(x.iter().map(|(k, v)| (k.to_string(), *v)).collect())
    }
    #[test]
    fn names_the_army() {
        assert_eq!(words(&[]), None);
        assert_eq!(words(&[m("Skeletal Warrior", 12.0, "spirit")]).unwrap(), "12 skeletons");
        assert_eq!(words(&[m("Skeletal Warrior", 2.0, "spirit"), m("Skeletal Sniper", 4.0, "spirit")]).unwrap(), "6 skeletons");
        assert_eq!(words(&[m("Raging Spirit", 10.0, "limit")]).unwrap(), "10 Raging Spirits");
        assert_eq!(words(&[m("Infernal Hound", 1.0, "one")]).unwrap(), "1 Infernal Hound");
        assert_eq!(words(&[m("Bone Crawler", 12.0, "limit"), m("Skeletal Sniper", 1.0, "spirit")]).unwrap(), "13 minions");
        assert_eq!(short(&[m("Lost-men Necromancer", 3.0, "spirit")]).unwrap(), "3 minions");
        assert_eq!(short(&[m("Skeletal Warrior", 12.0, "spirit")]).unwrap(), "12 skeletons");
        assert_eq!([many("Wolf"), many("Lost-men Necromancer"), many("Vile Imp"), many("Fairy")], ["Wolves", "Lost-men Necromancers", "Vile Imps", "Fairies"]);
    }
    #[test]
    fn says_when_the_number_is_assumed() {
        assert_eq!(from_words(&[m("Skeletal Warrior", 12.0, "spirit")]).unwrap(), "from about 12 skeletons");
        assert_eq!(from_words(&[m("Skeletal Warrior", 12.0, "written")]).unwrap(), "from 12 skeletons");
        let e = explain(&[m("Skeletal Sniper", 5.0, "spirit"), Minions { corpses: true, ..m("Bone Crawler", 12.0, "limit") }]).unwrap();
        assert_eq!(sentence(&[m("Raging Spirit", 10.0, "limit")]).unwrap(), "The damage is from about 10 Raging Spirits.");
        let two = [Minions { group: Some(2.0), each: 10.0, ..m("Skeletal Sniper", 4.0, "spirit") }];
        assert_eq!((of_skill(&two, 2.0).as_str(), of_skill(&two, 1.0).as_str()), (", about 4 of them", ""));
        assert_eq!(lines(&two), [("4 Skeletal Snipers".to_string(), 40.0)]);
        assert_eq!(e, "This is the damage of 5 Skeletal Snipers and 12 Bone Crawlers together. The app can't see how many you summoned, so it counts as many as your spirit allows. Bone Crawlers count as if you keep them all up, which takes corpses.");
        assert_eq!(explain(&[m("Infernal Hound", 1.0, "one")]).unwrap(), "This is the damage of 1 Infernal Hound.");
    }
    #[test]
    fn names_what_the_leftover_spirit_buys() {
        let warriors = Minions { each: 25.0, spirit: Some(20.0), main: false, ..m("Skeletal Warrior", 2.0, "few") };
        let army = [m("Raised Zombie", 10.0, "limit"), warriors];
        let now = st(&[("CombinedDPS", 400.0), ("SpiritUnreserved", 90.0)]);
        let i = insights(&army, &now);
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].1, "You have 90 spirit left over");
        assert_eq!(i[0].2, "If nothing uses it in the game, it pays for 4 Skeletal Warriors more, about 25% more damage.");
        assert!(insights(&army, &st(&[("CombinedDPS", 400.0), ("SpiritUnreserved", 19.0)])).is_empty());
        assert!(explain(&army).unwrap().contains("how many Skeletal Warriors you summoned, so it counts the fewest you can have. Raised Zombies count as if"));
    }
    #[test]
    fn says_when_minions_die_quickly() {
        let army = [m("Skeletal Sniper", 4.0, "spirit")];
        let i = insights(&army, &st(&[("CombinedDPS", 400.0), ("MinionHits", 1.2), ("HitsYouSurvive", 4.0)]));
        assert_eq!((i.len(), i[0].1.as_str()), (1, "Your Skeletal Snipers die quickly"));
        assert!(insights(&army, &st(&[("CombinedDPS", 400.0), ("MinionHits", 0.3), ("HitsYouSurvive", 0.4)])).is_empty());
    }
    #[test]
    fn says_what_a_change_does_to_the_number() {
        let army = [Minions { spirit: Some(35.0), ..m("Skeletal Sniper", 5.0, "spirit") }];
        let (five, six) = (st(&[("MinionCount", 5.0)]), st(&[("MinionCount", 6.0)]));
        assert_eq!(change(&army, &six, &five).unwrap(), "You'd have 6 skeletons instead of 5. Raise their number in the skills panel.");
        assert_eq!(change(&army, &five, &six).unwrap(), "You'd have 5 skeletons instead of 6.");
        assert_eq!(change(&army, &five, &five), None);
        assert_eq!(change(&army, &st(&[]), &five), None);
    }
    #[test]
    fn leftover_spirit_counts_a_little() {
        let (a, b) = (st(&[("MinionRoom", 0.1)]), st(&[("MinionRoom", 0.02)]));
        assert!(room(&a, &b) > 0.0 && room(&b, &a) < 0.0);
        assert_eq!(room(&st(&[]), &st(&[])), 0.0);
    }
}
