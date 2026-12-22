//! What you'd give up by replacing a unique: each of its mods measured by Path of Building (your character with
//! that one mod removed), the skills it grants, and a plain explanation for mods Path of Building can't put a number on.
use crate::assess::{delta, Delta};
use crate::model::Analysis;

#[derive(Clone, Debug)]
pub struct ModWorth {
    pub text: String,
    /// what the mod gives you now (your stats with it vs without it)
    pub delta: Delta,
    /// Path of Building measured a real difference
    pub measured: bool,
    /// skills that come from this mod
    pub skills: Vec<String>,
    /// what the mod does in the game, in plain words
    pub explain: String,
}

#[derive(Clone, Debug)]
pub struct Loss {
    pub name: String,
    pub skills: Vec<String>,
    pub mods: Vec<ModWorth>,
}

fn measured(d: &Delta) -> bool {
    d.dps_pct.abs() >= 0.5 || d.ehp_pct.abs() >= 0.5 || d.ms_pct.abs() >= 0.5 || d.res.iter().any(|r| r.abs() >= 1.0) || d.life.abs() >= 1.0 || d.es.abs() >= 1.0
}

/// The unique you wear in `slot`, mod by mod. None if it isn't a unique.
pub fn for_slot(a: &Analysis, slot: &str) -> Option<Loss> {
    let um = a.unique_mods.as_ref()?;
    let u = um.slots.get(slot)?;
    let mods = u
        .mods
        .iter()
        .map(|m| {
            let d = delta(&um.base, &m.without);
            ModWorth { measured: measured(&d), delta: d, skills: m.skills.clone(), explain: explain(&m.text).to_string(), text: m.text.clone() }
        })
        .fold(vec![], |mut v: Vec<ModWorth>, m| {
            match v.last_mut().filter(|_| continues(&m.text)) {
                Some(p) => {
                    p.text = format!("{} {}", p.text, m.text);
                    p.explain = explain(&p.text).to_string();
                    p.measured |= m.measured;
                    if m.delta.value.abs() > p.delta.value.abs() {
                        p.delta = m.delta;
                    }
                    p.skills.extend(m.skills);
                }
                None => v.push(m),
            }
            v
        });
    Some(Loss { name: u.name.clone(), skills: u.skills.clone(), mods })
}

/// A line that goes on where the one before it stopped: one mod the game wraps over two lines.
fn continues(line: &str) -> bool {
    line.chars().next().map_or(false, |c| c.is_lowercase())
}
/// Item lines with wrapped mods joined: (kind, text).
pub fn whole_lines(lines: &[crate::model::ModLine]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for l in lines {
        match out.last_mut().filter(|p| p.0 == l.kind && continues(&l.text)) {
            Some(p) => p.1 = format!("{} {}", p.1, l.text),
            None => out.push((l.kind.clone(), l.text.clone())),
        }
    }
    out
}

/// One line for tight spaces: "you'd lose Shadow Illusion (skill) and 2 mods Path of Building can't measure".
pub fn summary(l: &Loss) -> Option<String> {
    let mut parts = vec![];
    if !l.skills.is_empty() {
        parts.push(format!("the skill{} {}", if l.skills.len() > 1 { "s" } else { "" }, l.skills.join(", ")));
    }
    let unmeasured = l.mods.iter().filter(|m| !m.measured && m.skills.is_empty()).count();
    if unmeasured > 0 {
        parts.push(if unmeasured == 1 { "one effect the numbers leave out".to_string() } else { format!("{unmeasured} effects the numbers leave out") });
    }
    (!parts.is_empty()).then(|| format!("Replacing {} loses {}.", l.name, parts.join(" and ")))
}

/// What a mod does, for mods whose effect Path of Building doesn't turn into damage or tankiness.
pub fn explain(text: &str) -> &'static str {
    let t = text.to_lowercase();
    let has = |k: &str| t.contains(k);
    if has("grants skill") {
        "Gives you a skill. It goes away with the item."
    } else if has("light radius") {
        "You see further in the dark. No effect on fights."
    } else if has("rarity") || has("quantity") {
        "Better or more loot drops. No effect on fights."
    } else if has("on kill") || has("when you kill") || has("killing") {
        "Works when you kill something. Helps with packs, but isn't in the numbers."
    } else if has("leech") || has("on hit") || has("per enemy hit") {
        "Heals or refills you as you hit. Keeps you going in long fights."
    } else if has("minion") || has("companion") {
        "Affects your minions or companion."
    } else if has("flask") || has("charm") {
        "Makes your flasks or charms better when you use them."
    } else if has("stun") || has("freeze") || has("ailment") || has("chill") || has("shock") || has("ignite") || has("poison") || has("bleed") {
        "Changes how freezing, burning, stuns and the like work, on you or on enemies."
    } else if has("recently") || has("while ") || has("when ") || has("if you") {
        "Only works in certain situations, so the numbers assume it's off. It can still matter a lot in a fight."
    } else if has("mana") {
        "Mana for your skills. Matters if you run out."
    } else if has("spirit") {
        "Spirit lets you keep more buffs and minions running."
    } else if has("attribute") || has("strength") || has("dexterity") || has("intelligence") {
        "You may need it to wear gear and use gems. Check before you swap."
    } else if has("accuracy") {
        "Helps your attacks hit. Matters more against tougher enemies."
    } else {
        "The app can't measure this one."
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ModLine;
    #[test]
    fn wrapped_mods_are_one_line() {
        let l = |kind: &str, text: &str| ModLine { kind: kind.into(), text: text.into(), ..Default::default() };
        let v = whole_lines(&[l("explicit", "When you Reload, triggers Gemini Surge to alternately"), l("explicit", "gain 6 Cold Surges or 2 Fire Surges"), l("rune", "+5 to Strength")]);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].1, "When you Reload, triggers Gemini Surge to alternately gain 6 Cold Surges or 2 Fire Surges");
    }
}
