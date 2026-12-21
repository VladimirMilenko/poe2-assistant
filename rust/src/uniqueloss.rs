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
        .collect();
    Some(Loss { name: u.name.clone(), skills: u.skills.clone(), mods })
}

/// One line for tight spaces: "you'd lose Shadow Illusion (skill) and 2 mods Path of Building can't measure".
pub fn summary(l: &Loss) -> Option<String> {
    let mut parts = vec![];
    if !l.skills.is_empty() {
        parts.push(format!("the skill{} {}", if l.skills.len() > 1 { "s" } else { "" }, l.skills.join(", ")));
    }
    let unmeasured = l.mods.iter().filter(|m| !m.measured && m.skills.is_empty()).count();
    if unmeasured > 0 {
        parts.push(format!("{unmeasured} effect{} not in the numbers", if unmeasured > 1 { "s" } else { "" }));
    }
    (!parts.is_empty()).then(|| format!("Replacing {} loses {}.", l.name, parts.join(" and ")))
}

/// What a mod does, for mods whose effect Path of Building doesn't turn into damage or tankiness.
pub fn explain(text: &str) -> &'static str {
    let t = text.to_lowercase();
    let has = |k: &str| t.contains(k);
    if has("grants skill") {
        "Gives you a skill — it goes away with the item."
    } else if has("light radius") {
        "You see further in the dark. No effect on fights."
    } else if has("rarity") || has("quantity") {
        "Better or more loot drops. No effect on fights."
    } else if has("on kill") || has("when you kill") || has("killing") {
        "Triggers when you kill something — helps while clearing packs, not counted in the numbers."
    } else if has("leech") || has("on hit") || has("per enemy hit") {
        "Heals or refills you as you hit enemies — keeps you going in long fights."
    } else if has("minion") || has("companion") {
        "Affects your minions or companion."
    } else if has("flask") || has("charm") {
        "Changes your flasks or charms — more healing or longer effects when you use them."
    } else if has("stun") || has("freeze") || has("ailment") || has("chill") || has("shock") || has("ignite") || has("poison") || has("bleed") {
        "Changes how ailments and stuns work — on you or on enemies."
    } else if has("recently") || has("while ") || has("when ") || has("if you") {
        "Only works in certain situations, so the numbers assume it's off. It can still matter a lot in a fight."
    } else if has("mana") {
        "Mana for your skills — matters if you run out."
    } else if has("spirit") {
        "Spirit lets you keep more buffs and minions running."
    } else if has("attribute") || has("strength") || has("dexterity") || has("intelligence") {
        "Attributes you may need to wear gear and use gems — check the requirements before swapping."
    } else if has("accuracy") {
        "Helps your attacks hit — matters more against tougher enemies."
    } else {
        "Path of Building doesn't put a number on this for your character."
    }
}
