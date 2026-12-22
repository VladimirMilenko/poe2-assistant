//! The main path in maps: eight bosses, always in the same order, and where a character is on it. The game's log says which areas
//! you enter, not who won there, so what an area proves is written down per place (`Place`), and the rest is asked.
use serde::{Deserialize, Serialize};

use crate::boss::{Boss, Progress};
use crate::maps::Choice;

/// Where one of the path's bosses is.
pub struct Place {
    /// `Boss::area_id`
    pub area: &'static str,
    /// areas whose boss is beaten if this one is
    pub after: &'static [&'static str],
    /// areas whose boss is beaten if you've been inside. Fewer than `after` where the story takes you there before the fight
    pub proves: &'static [&'static str],
}
const WEST: &str = "MapUniqueReactor_01";
const EAST: &str = "MapUniqueReactor_03";
const GEONOR: &str = "MapUberBoss_IronCitadel_Quest";
const DORYANI: &str = "MapUberBoss_StoneCitadel_Quest";
const MONOLITH: &str = "MapUberBoss_Monolith";
const PHYX: &str = "MapMothersoul_Male_Quest";
const PHYA: &str = "MapMothersoul_Female_Quest";
const TOWER: &str = "MapUberBoss_Divinity";
const FIVE: &[&str] = &[WEST, EAST, GEONOR, DORYANI, MONOLITH];
/// From the areas' own "Complete X to access" and the steps of the quest. It takes you to the Burning Monolith before the fragments
/// and to the Origin Tower before the Halls, so being there says less than winning there. In order; the two gateways, chambers and
/// halls can be done either way round.
pub const PLACES: &[Place] = &[
    Place { area: WEST, after: &[], proves: &[] },
    Place { area: EAST, after: &[], proves: &[] },
    Place { area: GEONOR, after: &[WEST], proves: &[WEST] },
    Place { area: DORYANI, after: &[EAST], proves: &[EAST] },
    Place { area: MONOLITH, after: &[WEST, EAST, GEONOR, DORYANI], proves: &[] },
    Place { area: PHYX, after: FIVE, proves: FIVE },
    Place { area: PHYA, after: FIVE, proves: FIVE },
    Place { area: TOWER, after: &[WEST, EAST, GEONOR, DORYANI, MONOLITH, PHYX, PHYA], proves: FIVE },
];
/// A path boss's place, by any name the log may have for it. (The Citadels without "_Quest" are other places: maps for later.)
fn place(code: &str) -> Option<&'static Place> {
    PLACES.iter().find(|x| x.area == code || x.area.strip_suffix("_Quest").map_or(false, |a| a == code && a.starts_with("MapMothersoul")))
}
fn boss_of(area: &str) -> Option<&'static Boss> {
    crate::boss::all().iter().find(|b| b.area_id == area)
}

const MINUTE: i64 = 60_000;
/// In a boss's area for less, you only had a look.
const FOUGHT: i64 = MINUTE;
/// Out alive after less, the map wasn't played. After more, the app missed how it ended.
const PLAYED: std::ops::RangeInclusive<i64> = 2 * MINUTE..=120 * MINUTE;
const DAY: i64 = 24 * 60 * MINUTE;
const DEATHS: usize = 10;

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
    /// the app wasn't running for a part of it, so whether you died in it isn't known
    pub missed: bool,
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

/// `level`: as the log says it. (An area of act 4 is called "Map…" too.)
pub fn is_map(code: &str, level: u32) -> bool {
    code.starts_with("Map") && level >= 65
}
/// The act an area belongs to, 7 = maps; None for hideouts and trials.
pub fn act_of(code: &str, level: u32) -> Option<u32> {
    if is_map(code, level) || code.eq_ignore_ascii_case("G_Endgame_Town") { Some(7) } else { crate::extras::act_of_area(code) }
}
/// An area of the campaign where monsters are, its trials and side areas too: only there does your level against the area's say
/// something.
pub fn in_campaign(code: &str, level: u32) -> bool {
    let c = code.to_ascii_lowercase();
    (crate::extras::act_of_area(code).is_some() || level < 65) && !c.ends_with("_town") && !c.contains("hideout")
}
/// Opened with something else than a waystone: dying there costs nothing, and living says nothing about maps.
fn arena(code: &str) -> bool {
    code.starts_with("MapUberBoss_") && !code.contains("Citadel")
}
/// The path's bosses, in order.
pub fn path() -> Vec<&'static Boss> {
    PLACES.iter().filter_map(|x| boss_of(x.area)).collect()
}

/// The app just started. What happened since it last ran isn't known, so nobody is inside any more: `here` says so when it matters.
/// Whoever was in a boss's area then may have beaten it: that's asked.
pub fn restart(p: &mut Progress) {
    let Some(i) = p.trail.inside.as_mut().filter(|i| i.since > 0) else { return };
    let since = i.since;
    (i.missed, i.spent) = (true, i.spent.max(FOUGHT));
    leave(p, since);
}
/// It turned out that someone else is playing: how the map went for them says nothing about this one.
pub fn not_me(p: &mut Progress) {
    if let Some(i) = p.trail.inside.as_mut() {
        i.missed = true;
    }
}
/// The log's last area, for when you entered it before the app started. As long as it runs, `step` knows better.
pub fn here(p: &mut Progress, code: &str, level: u32, now: i64) {
    if !is_map(code, level) || p.trail.inside.as_ref().is_some_and(|i| i.since > 0) {
        return;
    }
    match p.trail.inside.as_mut().filter(|i| i.area == code && i.level == level) {
        Some(i) => (i.since, i.missed) = (now, true),
        None => p.trail.inside = Some(Inside { area: code.into(), level, since: now, missed: true, ..Default::default() }),
    }
}
/// You entered an area, any area; before `Progress::enter`. `new`: the character wasn't in maps until now. `sure`: it's certain who is
/// playing. If not, nobody's bosses are taken for beaten, and nobody came through the map.
pub fn step(p: &mut Progress, code: &str, level: u32, now: i64, new: bool, sure: bool) {
    leave(p, now);
    if code.eq_ignore_ascii_case("G_Endgame_Town") {
        p.trail.fresh |= new;
    }
    if !is_map(code, level) {
        return;
    }
    p.trail.fresh = false;
    if let Some(x) = place(code).filter(|_| sure) {
        past(p, x.proves);
    }
    // the same map after a hideout or a town is the same stay, with a death in it and all
    if let Some(i) = p.trail.inside.as_mut().filter(|i| i.area == code && i.level == level) {
        i.since = now;
        i.missed |= !sure;
        return;
    }
    let before = p.trail.inside.replace(Inside { area: code.into(), level, since: now, missed: !sure, ..Default::default() });
    if let Some(i) = before.filter(|i| !i.died && !i.missed && PLAYED.contains(&i.spent) && !arena(&i.area)) {
        p.trail.through = p.trail.through.max(i.level);
        p.trail.deaths.retain(|d| d.1 > i.level);
    }
}
/// Out of the map you were in, if you were. How it went is settled once you enter another one.
fn leave(p: &mut Progress, now: i64) {
    let Some(i) = p.trail.inside.as_mut().filter(|i| i.since > 0) else { return };
    i.spent += (now - i.since).max(0);
    i.since = 0;
    let Some(b) = place(&i.area).filter(|_| i.spent >= FOUGHT).filter(|x| open_here(p, x)).and_then(|x| boss_of(x.area)) else { return };
    let level = p.trail.inside.as_ref().map_or(b.level, |i| i.level);
    p.seen.retain(|s| s.0 != b.area_id);
    p.seen.push((b.area_id.clone(), level));
}
/// You died.
pub fn died(p: &mut Progress, now: i64) {
    let Some(i) = p.trail.inside.as_mut().filter(|i| i.since > 0) else { return };
    i.died = true;
    if !arena(&i.area) {
        p.trail.deaths.insert(0, (now, i.level));
        p.trail.deaths.truncate(DEATHS);
    }
}

fn beaten(p: &Progress, area: &str) -> bool {
    boss_of(area).map_or(false, |b| is_beaten(p, b))
}
/// Not beaten, and everything before it is: you can be there for the fight.
fn open_here(p: &Progress, x: &Place) -> bool {
    !beaten(p, x.area) && x.after.iter().all(|a| beaten(p, a))
}
/// The first one that isn't beaten.
fn next(p: &Progress) -> Option<&'static Boss> {
    path().into_iter().find(|b| !is_beaten(p, b))
}
pub fn goal(p: &Progress) -> Goal {
    if p.trail.fresh {
        return Goal::First;
    }
    if let Some(b) = place(&p.area).filter(|x| open_here(p, x)).and_then(|x| boss_of(x.area)) {
        return Goal::Boss(b);
    }
    // the one you were at last
    let was = p.seen.iter().rev().filter_map(|s| place(&s.0)).find(|x| open_here(p, x));
    match was.and_then(|x| boss_of(x.area)) {
        Some(b) => Goal::Ask(b),
        None => next(p).map_or(Goal::Done, Goal::Boss),
    }
}
/// For `Maps::level`: 69, 74 or 79, the level of the first boss that isn't beaten, or more if you've come through more. Never the
/// area you're in, so walking around calculates nothing.
pub fn aim_level(p: &Progress) -> u32 {
    let to = if p.trail.fresh { Goal::First } else { next(p).map_or(Goal::Done, Goal::Boss) }.level();
    let from = match p.trail.through {
        0..=69 => 69,
        70..=74 => 74,
        _ => 79,
    };
    to.max(from)
}
pub fn is_beaten(p: &Progress, b: &Boss) -> bool {
    p.past.contains(&b.key())
}
fn past(p: &mut Progress, areas: &[&str]) {
    p.past.extend(areas.iter().filter_map(|a| boss_of(a)).map(Boss::key));
    p.seen.retain(|s| !areas.contains(&s.0.as_str()));
}
/// It, and everything before it.
pub fn beat(p: &mut Progress, b: &Boss) {
    let Some(x) = place(&b.area_id) else { return };
    past(p, x.after);
    past(p, &[x.area]);
    p.trail.fresh = false;
}
/// Not beaten after all: it, and everything you only get to through it.
pub fn unbeat(p: &mut Progress, b: &Boss) {
    let gone = PLACES.iter().filter(|x| x.area == b.area_id || x.after.contains(&b.area_id.as_str())).filter_map(|x| boss_of(x.area));
    gone.for_each(|b| { p.past.remove(&b.key()); });
}
/// "Not yet", when asked: it isn't asked about until you've been there again.
pub fn not_yet(p: &mut Progress, b: &Boss) {
    p.seen.retain(|s| s.0 != b.area_id);
}
/// Deaths in maps of this level or lower in the last day that you haven't made up for since.
pub fn died_lately(t: &Trail, level: u32, now: i64) -> usize {
    t.deaths.iter().filter(|d| d.1 <= level && now - d.0 < DAY).count()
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

    const HOME: (&str, u32) = ("HideoutFelled", 65);
    /// Walks through areas, a number of seconds in each.
    struct Walk(Progress, i64);
    impl Walk {
        fn new() -> Walk {
            Walk(Progress::default(), 1_000_000)
        }
        fn to(&mut self, (code, level): (&str, u32), secs: i64) -> &mut Walk {
            step(&mut self.0, code, level, self.1, false, true);
            self.0.enter(code, level);
            self.1 += secs * 1000;
            self
        }
        /// there, and home again
        fn visit(&mut self, area: (&str, u32), secs: i64) -> &mut Walk {
            self.to(area, secs).to(HOME, 10)
        }
        fn beat(&mut self, area: &str) -> &mut Walk {
            beat(&mut self.0, boss_of(area).unwrap());
            self
        }
        fn next(&self) -> String {
            match goal(&self.0) {
                Goal::First => "first map".into(),
                Goal::Boss(b) => b.name.clone(),
                Goal::Ask(b) => format!("{}?", b.name),
                Goal::Done => "done".into(),
            }
        }
        fn beaten(&self) -> usize {
            path().into_iter().filter(|b| is_beaten(&self.0, b)).count()
        }
    }

    #[test]
    fn the_table_is_sound() {
        assert_eq!(path().len(), PLACES.len());
        for (i, x) in PLACES.iter().enumerate() {
            assert!(x.proves.iter().all(|a| x.after.contains(a)), "{}", x.area);
            // what comes before what's before it comes before it, too
            assert!(x.after.iter().filter_map(|a| place(a)).all(|b| PLACES[..i].iter().any(|y| y.area == b.area) && b.after.iter().all(|a| x.after.contains(a))), "{}", x.area);
        }
        assert!(crate::boss::all().iter().filter(|b| b.act == 7).all(|b| place(&b.area_id).is_some()));
    }
    #[test]
    fn what_the_log_calls_a_map() {
        assert!(is_map("MapLoftySummit", 80) && is_map("MapUniqueReactor_01", 69) && is_map("MapHideoutFarmlands", 65));
        assert!(!is_map("MapHideoutShoreline_Claimable", 46) && !is_map("HideoutFelled", 65) && !is_map("G1_4", 4));
        let act = |c, l| act_of(c, l);
        assert_eq!([act("MapLoftySummit", 65), act("G_Endgame_Town", 65), act("G_endgame_town", 65)], [Some(7); 3]);
        assert_eq!([act("MapHideoutShoreline_Claimable", 46), act("HideoutFelled", 65), act("Sanctum_1", 22)], [None; 3]);
        assert_eq!([act("G2_town", 16), act("C_G1_4", 50)], [Some(2), Some(1)]);
        assert!([("G1_4", 4), ("G6_6_2", 64), ("G3_10", 38), ("Sanctum_1", 45), ("Sanctum_2_Foyer_1", 22)].iter().all(|a| in_campaign(a.0, a.1)));
        assert!([("G2_town", 16), ("G3_Town", 33), ("G_Endgame_Town", 65), ("HideoutFelled", 60), ("MapHideoutShoreline_Claimable", 46), ("MapLoftySummit", 65), ("Sanctum_1", 75)].iter().all(|a| !in_campaign(a.0, a.1)));
    }
    #[test]
    fn from_the_campaign_to_the_last_boss() {
        let mut w = Walk::new();
        step(&mut w.0, "G_Endgame_Town", 65, w.1, true, true);
        w.0.enter("G_Endgame_Town", 65);
        assert_eq!((w.next().as_str(), aim_level(&w.0)), ("first map", 69));
        w.to(("MapSteppe", 65), 300);
        assert_eq!(w.next(), "Precursor Separator");
        // the town again isn't the start again
        w.to(("G_Endgame_Town", 65), 30);
        assert_eq!(w.next(), "Precursor Separator");
        // the quest shows you the Monolith first
        w.to((MONOLITH, 74), 300);
        assert_eq!((w.next().as_str(), w.beaten()), ("Precursor Separator", 0));
        w.to(HOME, 10);
        assert_eq!(w.next(), "Precursor Separator");
        // either side first
        w.visit((EAST, 69), 200);
        assert_eq!(w.next(), "Precursor Refiner?");
        w.beat(EAST).visit((WEST, 69), 200).beat(WEST);
        assert_eq!((w.next().as_str(), aim_level(&w.0)), ("Count Geonor", 74));
        w.to((DORYANI, 74), 20);
        assert_eq!(w.next(), "Doryani, Royal Thaumaturge");
        w.to(HOME, 10);
        assert_eq!(w.next(), "Count Geonor");
        w.beat(DORYANI).beat(GEONOR);
        w.to((MONOLITH, 74), 200);
        assert_eq!(w.next(), "The Arbiter of Ash");
        w.to(HOME, 10);
        assert_eq!(w.next(), "The Arbiter of Ash?");
        // the tower comes before the Halls: it proves the Monolith, and nothing about the Halls
        w.to((TOWER, 79), 300);
        assert_eq!((w.next().as_str(), w.beaten()), ("Phyx, Sentinel of the Spark", 5));
        w.to(HOME, 10);
        assert_eq!((w.next().as_str(), aim_level(&w.0)), ("Phyx, Sentinel of the Spark", 79));
        w.visit(("MapMothersoul_Female", 79), 200);
        assert_eq!(w.next(), "Phya, Sentinel of the Cradle?");
        w.beat(PHYA).beat(PHYX).to((TOWER, 79), 300);
        assert_eq!(w.next(), "The Arbiter of Divinity");
        w.to(HOME, 10).beat(TOWER);
        assert_eq!((w.next().as_str(), w.beaten(), aim_level(&w.0)), ("done", 8, 79));
    }
    #[test]
    fn being_somewhere_proves_what_opens_it() {
        let mut w = Walk::new();
        w.to((GEONOR, 74), 5);
        assert!(beaten(&w.0, WEST) && w.beaten() == 1);
        // he's next while you're there, although the other gateway is still open
        assert_eq!(w.next(), "Count Geonor");
        w.to(HOME, 5);
        assert_eq!((w.next().as_str(), aim_level(&w.0)), ("Precursor Refiner", 69));
        w.to(("MapMothersoul_Male", 79), 5);
        assert_eq!((w.beaten(), w.next().as_str()), (5, "Phyx, Sentinel of the Spark"));
        // a Citadel isn't its story twin
        let mut w = Walk::new();
        w.visit(("MapUberBoss_IronCitadel", 80), 300);
        assert_eq!((w.beaten(), w.next().as_str()), (0, "Precursor Separator"));
        // the last boss beaten, and all before it
        assert_eq!(Walk::new().beat(TOWER).beaten(), 8);
    }
    #[test]
    fn asks_once_until_you_were_there_again() {
        let mut w = Walk::new();
        w.visit((WEST, 69), 40);
        assert_eq!(w.next(), "Precursor Separator");
        // out for a moment and back in: it adds up
        w.visit((WEST, 69), 40);
        assert_eq!(w.next(), "Precursor Separator?");
        w.to(("MapSteppe", 66), 300);
        assert_eq!(w.next(), "Precursor Separator?");
        not_yet(&mut w.0, boss_of(WEST).unwrap());
        w.visit(("MapSteppe", 66), 300);
        assert_eq!(w.next(), "Precursor Separator");
        w.to((WEST, 70), 90);
        assert_eq!(w.next(), "Precursor Separator");
        w.to(HOME, 5);
        assert_eq!(w.next(), "Precursor Separator?");
        // both gateways: the last one first
        w.visit((EAST, 69), 90);
        assert_eq!(w.next(), "Precursor Refiner?");
        w.beat(EAST);
        assert_eq!(w.next(), "Precursor Separator?");
        // inside the next place there's nothing to ask
        w.to((GEONOR, 74), 5);
        assert_eq!(w.next(), "Count Geonor");
        w.to(HOME, 5);
        assert_eq!(w.next(), "Count Geonor");
    }
    #[test]
    fn unticking_takes_what_depends_on_it() {
        let mut w = Walk::new();
        w.beat(PHYX);
        assert_eq!(w.beaten(), 6);
        unbeat(&mut w.0, boss_of(WEST).unwrap());
        assert!(beaten(&w.0, EAST) && beaten(&w.0, DORYANI) && w.beaten() == 2);
        assert_eq!(w.next(), "Precursor Separator");
    }
    #[test]
    fn a_map_counts_once_you_came_out_of_it_alive() {
        let through = |w: &Walk| w.0.trail.through;
        let mut w = Walk::new();
        w.visit(("MapSteppe", 70), 300);
        assert_eq!(through(&w), 0); // you may go back in
        w.to(("MapBluff", 68), 60).to(("MapSteppe", 72), 9000).to(("MapBluff", 69), 1);
        assert_eq!((through(&w), aim_level(&w.0)), (70, 74)); // too short, and too long to know how it ended
        // two visits of a minute and a bit are one of more than two
        w.visit(("MapSteppe", 75), 70).visit(("MapSteppe", 75), 70).to(("MapBluff", 69), 1);
        assert_eq!((through(&w), aim_level(&w.0)), (75, 79));
        // an arena without a waystone says nothing about maps
        w.visit((TOWER, 79), 300).to(("MapBluff", 69), 1);
        assert_eq!(through(&w), 75);
        w.visit(("MapUberBoss_StoneCitadel", 80), 300).to(("MapBluff", 69), 1);
        assert_eq!(through(&w), 80);
        // the app was closed in a map
        w.to(("MapSteppe", 81), 100_000).to(("MapBluff", 69), 1);
        assert_eq!(through(&w), 80);
    }
    #[test]
    fn a_death_stays_with_its_map() {
        let mut w = Walk::new();
        w.to(("MapSteppe", 70), 60);
        died(&mut w.0, w.1);
        // back in, for three minutes: still the map you died in
        w.to(HOME, 20).to(("MapSteppe", 70), 180).to(("G_Endgame_Town", 65), 20).to(("MapSteppe", 70), 180).to(("MapBluff", 69), 60);
        assert_eq!((w.0.trail.through, died_lately(&w.0.trail, 70, w.1)), (0, 1));
        died(&mut w.0, w.1);
        assert_eq!([69, 70, 68].map(|l| died_lately(&w.0.trail, l, w.1)), [1, 2, 0]);
        assert_eq!(died_lately(&w.0.trail, 70, w.1 + DAY), 0);
        // outside of maps, and where it costs nothing
        w.to(HOME, 20);
        died(&mut w.0, w.1);
        w.to((MONOLITH, 74), 20);
        died(&mut w.0, w.1);
        assert_eq!(w.0.trail.deaths.len(), 2);
        // made up for: the lower one is, the higher one isn't
        w.to(("MapBluff", 69), 300).to(HOME, 5).to(("MapSteppe", 70), 5);
        assert_eq!((w.0.trail.through, w.0.trail.deaths.iter().map(|d| d.1).collect::<Vec<_>>()), (69, vec![70]));
    }
    #[test]
    fn what_happened_while_the_app_was_off_isnt_known() {
        let deaths = |w: &Walk| w.0.trail.deaths.iter().map(|d| d.1).collect::<Vec<_>>();
        // closed a minute into a map, and 40 minutes later the next line is about another one
        let mut w = Walk::new();
        w.to(("MapSteppe", 79), 60);
        restart(&mut w.0);
        w.1 += 40 * MINUTE;
        let closed = w.0.clone();
        w.to(("MapCrypt", 65), 300).to(("MapBluff", 65), 1);
        assert_eq!((w.0.trail.through, aim_level(&w.0)), (65, 69));
        // going back into it doesn't make it known
        let mut w = Walk(closed.clone(), w.1);
        w.to(("MapSteppe", 79), 300).to(("MapBluff", 65), 1);
        assert_eq!(w.0.trail.through, 0);
        // you die where the log says you are, not where the app last saw you
        let mut w = Walk(closed.clone(), w.1);
        here(&mut w.0, "MapBluff", 66, w.1);
        died(&mut w.0, w.1);
        assert_eq!(deaths(&w), [66]);
        let mut w = Walk(closed.clone(), w.1);
        here(&mut w.0, "Sanctum_1", 79, w.1);
        died(&mut w.0, w.1);
        assert!(deaths(&w).is_empty());
        // still the same map
        let mut w = Walk(closed, w.1);
        here(&mut w.0, "MapSteppe", 79, w.1);
        died(&mut w.0, w.1);
        assert_eq!(deaths(&w), [79]);
        // and while the app runs it changes nothing
        let mut w = Walk::new();
        w.to(("MapSteppe", 70), 300);
        let before = w.0.clone();
        here(&mut w.0, "MapBluff", 71, w.1);
        assert_eq!(w.0, before);
    }
    #[test]
    fn a_fight_the_app_saw_the_start_of_is_asked_about() {
        let mut w = Walk::new();
        w.to((WEST, 69), 480);
        restart(&mut w.0);
        w.1 += 5 * MINUTE;
        w.to(HOME, 10);
        assert_eq!((w.next().as_str(), w.0.trail.through), ("Precursor Separator?", 0));
        // once: the next start has nothing new to ask
        not_yet(&mut w.0, boss_of(WEST).unwrap());
        restart(&mut w.0);
        assert_eq!(w.next(), "Precursor Separator");
    }
    #[test]
    fn nobody_comes_through_a_map_someone_else_played() {
        let to = |p: &mut Progress, area: (&str, u32), now: i64, sure: bool| step(p, area.0, area.1, now * MINUTE, false, sure);
        // it wasn't certain who plays
        let mut p = Progress::default();
        to(&mut p, ("MapCrypt", 79), 1, false);
        to(&mut p, ("MapSteppe", 65), 20, false);
        assert_eq!(p.trail.through, 0);
        // back in, for certain now: what happened before still isn't known
        to(&mut p, ("MapSteppe", 65), 30, true);
        to(&mut p, ("MapBluff", 66), 40, true);
        assert_eq!(p.trail.through, 0);
        to(&mut p, ("MapSteppe", 65), 50, true);
        assert_eq!(p.trail.through, 66);
        // it was, and then a death says otherwise
        not_me(&mut p);
        to(&mut p, ("MapBluff", 66), 60, true);
        assert_eq!((p.trail.through, p.trail.inside.as_ref().unwrap().missed), (66, false));
    }
    #[test]
    fn nobody_beats_a_boss_when_its_not_known_who_plays() {
        let mut p = Progress::default();
        step(&mut p, TOWER, 79, 1, false, false);
        assert!(path().into_iter().all(|b| !is_beaten(&p, b)));
        step(&mut p, TOWER, 79, 2, false, true);
        assert_eq!(path().into_iter().filter(|b| is_beaten(&p, b)).count(), 5);
    }
    #[test]
    fn maps_and_the_campaign_dont_mix() {
        let mut w = Walk::new();
        w.to(("G6_6_2", 64), 300);
        let before = w.0.clone();
        assert_eq!(before.trail, Trail::default());
        w.visit((WEST, 69), 200).to(("G1_4", 4), 60);
        // an area of the campaign isn't "past" the gateway, and the question stays
        assert_eq!(w.next(), "Precursor Separator?");
        assert!(w.0.seen.contains(&("G6_6_2".to_string(), 64)));
    }
}
