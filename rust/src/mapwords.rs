//! What the app says about maps. No numbers are made up here and nothing is decided: `maps` says how you stand, `road` where you
//! are, and these are the sentences.
use crate::boss::Boss;
use crate::brain::BrainPlan;
use crate::maps::{Choice, Gap, Outcome, Outcomes};
use crate::model::{Analysis, Stats};
use crate::road::{Goal, Trail};

// ───────── resistances first, or more damage ─────────

/// "Resistances cost damage here. Which matters more to you?"
pub fn choice_title() -> &'static str {
    ""
}
/// "Resistances first" | "More damage"
pub fn choice_name(c: Choice) -> &'static str {
    match c {
        Choice::Resistances => "Resistances first",
        Choice::Damage => "More damage",
    }
}
/// The line under its name: "Fire 33%, cold 25%, lightning -27%. 1,961 damage, 5,300 tankiness. A lightning hit does about five times
/// what it would at 75%."
pub fn choice_line(_o: &Outcome) -> String {
    String::new()
}
/// Under the two rows: "Both are after the whole plan, if you find items like these."; None when neither plan has items to find.
pub fn choice_note(_o: &Outcomes) -> Option<&'static str> {
    None
}
/// Folded, before the link "Change": "Resistances first, your choice."
pub fn choice_made(_c: Choice) -> String {
    String::new()
}

// ───────── Home ─────────

/// Home's sentence and the line under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    /// "1,833 → ", in the quiet colour
    pub was: Option<String>,
    pub says: String,
    pub note: String,
}
/// None = today's: outside maps, for a fight, with more damage chosen, or when nothing is short or thin.
pub fn headline(_p: &BrainPlan) -> Option<Head> {
    None
}
/// Title and text of the section about what's next. The only place on Home that says how you stand. `plan`: the finished one on
/// screen, if there is one. `at`: now, in ms.
pub fn next_text(_g: &Goal, _now: &Stats, _plan: Option<&BrainPlan>, _t: &Trail, _hardcore: bool, _at: i64) -> (String, String) {
    (String::new(), String::new())
}

// ───────── elsewhere ─────────

/// Over the game, in a map of this level: "Risky for you: fire resistance 32%."
pub fn danger(_s: &Stats, _level: u32, _through: u32) -> Option<String> {
    None
}
/// Item check: what `maps::drops` found. "Fire drops to 52%. In maps you want 75%, so find it in another slot first."
pub fn drops_line(_d: &[Gap]) -> Option<String> {
    None
}
/// Journey, right of a boss: "Tier 5", "Two fragments", "Two key halves"
pub fn takes(_b: &Boss) -> &'static str {
    ""
}
/// The block for the coach, with what the player chose; "" outside maps.
pub fn coach_note(_a: &Analysis, _g: &Goal, _t: &Trail, _at: i64) -> String {
    String::new()
}
