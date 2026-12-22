//! The main path in maps: eight bosses, always in the same order, and where a character is on it. The game's log says which areas
//! you enter, not who won there, so what an area proves is written down per place (`Place`), and the rest is asked.
use serde::{Deserialize, Serialize};

use crate::boss::{Boss, Progress};
use crate::maps::Choice;

/// Where one of the path's bosses is.
pub struct Place {
    /// `Boss::area_id`
    pub area: &'static str,
    /// 1 to 5; the places of one stage come in any order
    pub stage: u32,
    /// areas whose boss is beaten if this one is
    pub after: &'static [&'static str],
    /// areas whose boss is beaten if you've been inside. Fewer than `after` where the story takes you there before the fight
    pub proves: &'static [&'static str],
}
pub const PLACES: &[Place] = &[];

/// What the log and the player said about maps. Saved with `Progress`, per character. What it has of maps and deaths is a lower
/// bound: the app isn't always running.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Trail {
    /// highest area level of a map you came out of alive, 0 = none seen
    pub through: u32,
    /// (when, area level) of deaths in maps, newest first; cleared up to the level you come through
    pub deaths: Vec<(i64, u32)>,
    pub inside: Option<Inside>,
    /// the campaign just ended and no map was entered yet
    pub fresh: bool,
    /// resistances first or more damage; none = not chosen yet, and the plan goes for resistances
    pub choice: Option<Choice>,
}
/// The map you're in, or were in last: going to a hideout or a town and back is the same stay.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Inside {
    pub area: String,
    pub level: u32,
    /// when you entered it last; 0 = you're outside
    pub since: i64,
    /// time spent in it before that
    pub spent: i64,
    pub died: bool,
}

/// What's next in maps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// the first map
    First,
    Boss(&'static Boss),
    /// you've been in its area for a while: did you beat it?
    Ask(&'static Boss),
    /// the path is behind you
    Done,
}
impl Goal {
    /// Area level to be ready for.
    pub fn level(&self) -> u32 {
        match self {
            Goal::First => 69,
            Goal::Boss(b) | Goal::Ask(b) => b.level,
            Goal::Done => 79,
        }
    }
}

/// `level`: as the log says it. (Map ids stand for hideouts in the campaign, too.)
pub fn is_map(_code: &str, _level: u32) -> bool {
    false
}
/// The act an area belongs to, 7 = maps; None for hideouts and trials.
pub fn act_of(code: &str, _level: u32) -> Option<u32> {
    crate::extras::act_of_area(code)
}
/// An area of the campaign where monsters are: only there does your level against the area's say something.
pub fn in_campaign(code: &str) -> bool {
    crate::extras::act_of_area(code).is_some()
}
/// The path's bosses, in order.
pub fn path() -> Vec<&'static Boss> {
    vec![]
}
/// You entered an area, any area; before `Progress::enter`. `new`: the character wasn't in maps until now.
pub fn step(_p: &mut Progress, _code: &str, _level: u32, _now: i64, _new: bool) {}
/// You died.
pub fn died(_p: &mut Progress, _now: i64) {}
pub fn goal(_p: &Progress) -> Goal {
    Goal::Done
}
/// For `Maps::level`: 69, 74 or 79. Never the area you're in, so walking around calculates nothing.
pub fn aim_level(p: &Progress) -> u32 {
    goal(p).level()
}
pub fn is_beaten(p: &Progress, b: &Boss) -> bool {
    p.past.contains(&b.key())
}
/// It, and everything before it.
pub fn beat(_p: &mut Progress, _b: &Boss) {}
/// Not beaten after all: it, and every later stage.
pub fn unbeat(_p: &mut Progress, _b: &Boss) {}
/// "Not yet", when asked: it stays the goal and isn't asked about until you've been there again.
pub fn not_yet(_p: &mut Progress, _b: &Boss) {}
/// Deaths in maps of this level or lower in the last day that you haven't made up for since.
pub fn died_lately(_p: &Trail, _level: u32, _now: i64) -> usize {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_state_loads_and_the_choice_is_kept() {
        let mut p: Progress = serde_json::from_str(r#"{"area":"G1_15","seen":[["G1_15",15]],"past":[],"aim":null}"#).unwrap();
        assert_eq!(p.trail, Trail::default());
        p.trail.choice = Some(Choice::Damage);
        let t = serde_json::to_string(&p).unwrap();
        assert!(t.contains(r#""choice":"damage""#));
        assert_eq!(serde_json::from_str::<Progress>(&t).unwrap(), p);
    }
}
