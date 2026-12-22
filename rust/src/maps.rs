//! Maps: what they ask of you, and what that means for the plan. Resistances to 75% come first, then the hits you survive, then the
//! usual balance of damage and tankiness. Unless you'd rather have the damage: closing resistances can cost half of it, so that's
//! your choice (`Choice`), and the app shows where each way leads (`Outcomes`).
//!
//! Resistances are exact. How hard the monsters of an area hit is an estimate from Path of Building's monster table: how much more
//! rares and bosses do isn't known, so nothing here may be said about a boss.
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};

use crate::brain::BrainPlan;
use crate::model::Stats;

/// What maps want of fire, cold and lightning resistance.
pub const CAP: f64 = 75.0;
/// Points missing before it's worth a headline or a warning. (The plan itself counts every point.)
pub const CLEAR: f64 = 5.0;

// ───────── the player's choice ─────────

/// What matters more to the player where resistances cost damage. Saved in `road::Trail`; none = not chosen yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    Resistances,
    Damage,
}
impl Choice {
    pub fn other(self) -> Choice {
        match self {
            Choice::Resistances => Choice::Damage,
            Choice::Damage => Choice::Resistances,
        }
    }
}

/// The plan is for maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Maps {
    /// area level to be ready for. Nothing is worked out with it when `caps` is off, and an analysis that is used again may have
    /// an older one then: pages ask `road::aim_level`
    pub level: u32,
    /// resistances first. Off: exactly the plan the character would get without this field
    pub caps: bool,
}
impl Maps {
    /// Resistances come first until the player says otherwise.
    pub fn new(level: u32, choice: Option<Choice>) -> Maps {
        Maps { level, caps: choice != Some(Choice::Damage) }
    }
    pub fn choice(self) -> Choice {
        if self.caps { Choice::Resistances } else { Choice::Damage }
    }
}
/// How a request says it (`Request::key`): without the level where it changes nothing, so the next place on the path doesn't
/// calculate the same again.
pub fn in_request<S: Serializer>(m: &Option<Maps>, s: S) -> Result<S::Ok, S::Error> {
    let mut o = s.serialize_map(None)?;
    if let Some(m) = m {
        o.serialize_entry("caps", &m.caps)?;
        if m.caps {
            o.serialize_entry("level", &m.level)?;
        }
    }
    o.end()
}

/// Where one way leads: the character after its whole plan.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// fire, cold, lightning
    pub resist: [f64; 3],
    /// what each of them can reach (`limits`): 75, or less when the character's own limit is lower
    pub limit: [f64; 3],
    /// `dps_of`, in the fight mode the plan was made in, as everywhere on Home
    pub damage: f64,
    /// `ehp_of`
    pub tanky: f64,
    /// the plan has rares to find, and their gain is that of very good ones
    pub finds: bool,
}
impl Outcome {
    pub fn of(_p: &BrainPlan) -> Outcome {
        Outcome::default()
    }
}
/// Both ways, for the same character.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcomes {
    pub resistances: Outcome,
    pub damage: Outcome,
}
impl Outcomes {
    pub fn get(&self, c: Choice) -> &Outcome {
        match c {
            Choice::Resistances => &self.resistances,
            Choice::Damage => &self.damage,
        }
    }
    /// Is there something to decide? A resistance is short by `CLEAR` or more now, and the ways end apart: more damage gives at least
    /// 10% more damage, resistances first at least 5 points more resistance in total. `now`: the character as it is.
    pub fn matter(&self, _now: &Stats) -> bool {
        false
    }
}

// ───────── how you stand ─────────

/// A resistance that is short.
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    /// "fire" | "cold" | "lightning"
    pub element: &'static str,
    pub has: f64,
    /// 75, or the character's own limit when that's lower
    pub limit: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Ready {
    /// by `CLEAR` or more, the lowest first
    Short(Vec<Gap>),
    /// The biggest hit you survive of your weakest type ("physical") is little against what monsters there do.
    Frail { ty: &'static str, hit: f64 },
    Thin { ty: &'static str, hit: f64 },
    Fine,
}
/// For ordinary monsters of an area of this level, never for a boss. None: the stats have no hits.
pub fn ready(_s: &Stats, _level: u32) -> Option<Ready> {
    None
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    Good,
    Careful,
    Risky,
}
/// How risky a map of this level is. `through`: the highest level you came through alive (0 = none seen), which only makes it
/// friendlier.
pub fn risk(_s: &Stats, _level: u32, _through: u32) -> Option<Risk> {
    None
}
/// What fire, cold and lightning resistance can reach: 75, or your own limit when that's lower.
pub fn limits(_s: &Stats) -> [f64; 3] {
    [CAP; 3]
}
/// Every point missing: fire, cold, lightning.
pub fn short(_s: &Stats) -> [f64; 3] {
    [0.0; 3]
}
/// The ones short by `CLEAR` or more, the lowest first.
pub fn gaps(_s: &Stats) -> Vec<Gap> {
    vec![]
}
/// Resistances at their limit now that a change takes below it, as they'd be then, the lowest first.
pub fn drops(_after: &Stats, _before: &Stats) -> Vec<Gap> {
    vec![]
}
/// The plan goes for resistances, some are short by `CLEAR` or more now, and none is after it.
pub fn closes(_p: &BrainPlan) -> bool {
    false
}
/// How many times the life monsters have in an area of level `to`, against `from`.
pub fn more_life(_from: u32, _to: u32) -> f64 {
    1.0
}

// ───────── what it does to the value of a change ─────────

/// While this lives, `brain::worth` and `brain::breaks` on this thread count what maps ask for (like `boss::aim`).
#[must_use]
pub struct Aim(());
/// None, or `caps` off: nothing is counted.
pub fn aim(_m: Option<Maps>) -> Aim {
    Aim(())
}
/// The character as it is, once per analysis or plan, right after `aim`: is it thin for the level?
pub fn look(_now: &Stats) {}
/// Resistances come first on this thread.
pub fn on() -> bool {
    false
}
/// What `brain::worth` adds; 0 when off.
pub fn worth_of_maps(_after: &Stats, _before: &Stats) -> f64 {
    0.0
}
/// No resistance at its limit falls below it, and no more points are missing than before. True when off.
pub fn keeps_caps(_after: &Stats, _before: &Stats) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::Request;

    #[test]
    fn a_request_only_changes_with_what_counts() {
        let of = |maps| Request { act: "endgame".into(), maps, ..Default::default() };
        // the campaign: not a letter more than before there were maps
        assert_eq!(
            serde_json::to_string(&Request { act: "3".into(), ..Default::default() }).unwrap(),
            r#"{"plan":"","character":"","character_json":null,"gear":{},"level":0.0,"act":"3","combat":{"mode":"","overrides":{}}}"#
        );
        let (first, damage) = (|l| Maps::new(l, None), |l| Maps::new(l, Some(Choice::Damage)));
        assert_eq!(first(69), Maps::new(69, Some(Choice::Resistances)));
        assert_ne!(of(Some(first(69))).key(), of(Some(first(74))).key());
        assert_ne!(of(Some(first(69))).key(), of(Some(damage(69))).key());
        assert_eq!(of(Some(damage(69))).key(), of(Some(damage(74))).key());
    }
}
