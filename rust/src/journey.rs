//! Your run through the game: campaign permanent rewards (and missed ones), what the build unlocks next, a level and
//! death journal, and a post-mortem when you die.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::assess::{list, slot_name};
use crate::model::Analysis;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grant {
    Points(u32),
    Spirit(u32),
    Other,
}
#[derive(Debug, PartialEq)]
pub struct Reward {
    pub id: &'static str,
    pub act: u32,
    pub zone: &'static str,
    pub source: &'static str,
    pub grant: Grant,
    pub text: &'static str,
}
const fn r(id: &'static str, act: u32, zone: &'static str, source: &'static str, grant: Grant, text: &'static str) -> Reward {
    Reward { id, act, zone, source, grant, text }
}
/// Permanent campaign rewards, PoE2 1.0 (community-compiled, maxroll.gg, Dec 2026). Optional bosses/quests are easy to miss.
pub const CAMPAIGN: &[Reward] = &[
    r("a1-beira", 1, "Clearfell", "Beira of the Rotten Pack", Grant::Other, "+10% cold resistance"),
    r("a1-crowbell", 1, "Hunting Grounds", "Crowbell", Grant::Points(2), "+2 passive points"),
    r("a1-lute", 1, "Ogham Farmlands", "Una's Lute → Una", Grant::Points(2), "+2 passive points"),
    r("a1-mist", 1, "Freythorn", "The King in the Mist (ritual altars)", Grant::Spirit(30), "+30 spirit"),
    r("a1-candlemass", 1, "Ogham Manor", "Candlemass, the Living Rite", Grant::Other, "+20 maximum life"),
    r("a2-kabala", 2, "Keth", "Kabala, Constrictor Queen", Grant::Points(2), "+2 passive points"),
    r("a2-relics", 2, "Valley of the Titans", "Sun Clan relics at the altar", Grant::Other, "+1 charm slot and a charm bonus"),
    r("a2-letter", 2, "Deshar", "Final Letter → Shambrin", Grant::Points(2), "+2 passive points"),
    r("a2-sisters", 2, "The Spires of Deshar", "Sisters of Garukhan shrine", Grant::Other, "+10% lightning resistance"),
    r("a3-silverfist", 3, "Jungle Ruins", "Mighty Silverfist", Grant::Points(2), "+2 passive points"),
    r("a3-ignagduk", 3, "The Azak Bog", "Ignagduk, the Bog Witch", Grant::Spirit(30), "+30 spirit"),
    r("a3-venom", 3, "The Venom Crypts", "Venom Vial → Servi", Grant::Other, "harder to stun, or more mana regeneration"),
    r("a3-blackjaw", 3, "Jiquani's Machinarium", "Blackjaw, the Remnant", Grant::Other, "+10% fire resistance"),
    r("a3-heart", 3, "Aggorat", "Sacrificial Heart at the altar", Grant::Points(2), "+2 passive points"),
    r("a4-mists", 4, "Journey's End", "Omniphobia, Fear Manifest", Grant::Points(2), "+2 passive points"),
    r("a4-silent", 4, "Eye of Hinekora", "Pay respects at the Silent Hall", Grant::Other, "+5% maximum mana"),
    r("a4-tattoos", 4, "Halls of the Dead", "The three trials (tattoos)", Grant::Other, "+5 attribute or resistance each"),
    r("a4-yama", 4, "Trial of the Ancestors", "Yama the White → Hinekora", Grant::Points(2), "+2 passive points"),
    r("a4-justice", 4, "Abandoned Prison", "Goddess of Justice", Grant::Other, "+30% flask life or mana recovery"),
    r("a4-shark", 4, "Whakapanu Island", "Great White One (fin → Kaimana)", Grant::Other, "a defence bonus of your choice"),
    r("a5-supply", 5, "The Cisterns", "Restoring the Supply", Grant::Other, "+5% maximum life"),
    r("a5-veronica", 5, "The Grand Arena", "Thrax, Cyclops of Thrarthus", Grant::Points(2), "+2 passive points"),
    r("a5-blight", 5, "Blighted Crypt", "The Blighted (Gemcrust Skull)", Grant::Spirit(40), "+40 spirit"),
    r("a5-armando", 5, "Den of Pleasure", "Armando, the Showman", Grant::Points(2), "+2 passive points"),
    r("a6-oriana", 6, "Oriana's Dream", "Oriana, the Fractured", Grant::Points(2), "+2 passive points"),
    r("a6-doryani", 6, "The Ziggurat Refuge", "Doryani, after the campaign", Grant::Points(2), "+2 passive points"),
];

/// Reward passives the game puts on your tree when you get a campaign reward (PoB tree 1.0, `isQuestReward`).
pub const QUEST_NODES: &[(i64, &str)] = &[
    (34570, "a1-beira"),     // Head of the Winter Wolf
    (17386, "a1-candlemass"), // Candlemass' Essence
    (46213, "a1-mist"),      // Gembloom Skull
    (22820, "a2-relics"),    // Clan Relics
    (49308, "a2-sisters"),   // Sisters of Garukhan
    (14354, "a3-ignagduk"),  // Gemrot Skull
    (52660, "a3-venom"),     // Venom Draught
    (49123, "a3-blackjaw"),  // The Flame Core
    (9654, "a4-silent"),     // Eye of Hinekora
    (7855, "a4-tattoos"),    // Tattoo of Ngamahu
    (30762, "a4-tattoos"),   // Tattoo of Tawhoa
    (61559, "a4-tattoos"),   // Tattoo of Tasalio
    (64768, "a4-justice"),   // Goddess of Justice
    (61963, "a4-shark"),     // Karui Lesson
    (48343, "a5-supply"),    // Mysterious Vial
    (55625, "a5-blight"),    // Gemcrust Skull
    // other reward passives (interludes): not in the checklist, but not regular points either
    (7753, ""),
    (44745, ""),
    (57906, ""),
];

/// Campaign rewards your character shows it has: reward passives on its tree, and passive-point rewards in campaign
/// order for as many points as the tree has beyond what your level gives. `(id, exact)`; exact = seen on the tree.
pub fn inferred(a: &Analysis) -> Vec<(&'static str, bool)> {
    let Some(you) = a.you.as_ref() else { return vec![] };
    let ids = &you.details.node_ids;
    let mut out: Vec<(&'static str, bool)> = vec![];
    for (n, id) in QUEST_NODES {
        if !id.is_empty() && ids.contains(n) && !out.iter().any(|o| o.0 == *id) {
            out.push((id, true));
        }
    }
    let c = &you.details.counts;
    let regular = (c.normal + c.notable + c.keystone - c.shared) as i64 - quest_nodes_on(a);
    let mut proven = (regular - (you.state.level as i64 - 1).max(0)).max(0);
    for r in CAMPAIGN {
        if let Grant::Points(n) = r.grant {
            if proven >= n as i64 {
                proven -= n as i64;
                out.push((r.id, false));
            }
        }
    }
    out
}
/// How many reward passives are on the tree (they are free and don't use passive points).
fn quest_nodes_on(a: &Analysis) -> i64 {
    a.you.as_ref().map_or(0, |y| y.details.node_ids.iter().filter(|n| QUEST_NODES.iter().any(|q| q.0 == **n)).count() as i64)
}

/// The act the character has at least reached, going by the campaign rewards it shows (0 = no sign).
pub fn proven_act(a: &Analysis) -> u32 {
    inferred(a).iter().filter_map(|(id, _)| CAMPAIGN.iter().find(|r| r.id == *id)).map(|r| r.act).max().unwrap_or(0)
}

pub fn act_num(act: &str) -> u32 {
    if act == "endgame" {
        7
    } else {
        act.parse().unwrap_or(1)
    }
}

/// Passive points: allocated vs. what level + ticked quests give.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointsCheck {
    pub allocated: i64,
    pub from_level: i64,
    pub from_quests_ticked: i64,
    /// allocated beyond level points = proven quest points
    pub quest_proven: i64,
    pub unspent: i64,
    /// quest point rewards from acts you've finished that aren't ticked
    pub maybe_missed: Vec<&'static Reward>,
    /// points from earlier acts not accounted for by ticks or by your tree
    pub missed_points: i64,
}
pub fn points_check(a: &Analysis, act: &str, done: &BTreeSet<String>) -> Option<PointsCheck> {
    let you = a.you.as_ref()?;
    let c = &you.details.counts;
    let allocated = (c.normal + c.notable + c.keystone - c.shared) as i64 - quest_nodes_on(a);
    let from_level = (you.state.level as i64 - 1).max(0);
    let ticked: i64 = CAMPAIGN.iter().filter(|r| done.contains(r.id)).map(|r| if let Grant::Points(n) = r.grant { n as i64 } else { 0 }).sum();
    let quest_proven = (allocated - from_level).max(0);
    let unspent = (from_level + ticked.max(quest_proven) - allocated).max(0);
    let cur = act_num(act);
    let maybe_missed: Vec<&'static Reward> = CAMPAIGN.iter().filter(|r| r.act < cur && matches!(r.grant, Grant::Points(_)) && !done.contains(r.id)).collect();
    let earlier: i64 = CAMPAIGN.iter().filter(|r| r.act < cur).map(|r| if let Grant::Points(n) = r.grant { n as i64 } else { 0 }).sum();
    let missed_points = (earlier - ticked.max(quest_proven)).max(0);
    Some(PointsCheck { allocated, from_level, from_quests_ticked: ticked, quest_proven, unspent, maybe_missed, missed_points })
}

// ───────── what the build unlocks next ─────────

#[derive(Clone, Debug, PartialEq)]
pub struct Upcoming {
    pub level: f64,
    pub kind: &'static str,
    pub text: String,
}
pub fn stage_level(title: &str) -> Option<f64> {
    let re_l = regex::Regex::new(r"(?i)(?:lv?l|level)\s*\.?\s*(\d+)").unwrap();
    let re_a = regex::Regex::new(r"(?i)act\s*(\d)").unwrap();
    let acts = [0.0, 8.0, 20.0, 33.0, 45.0, 55.0, 62.0];
    if let Some(c) = re_l.captures(title) {
        return c[1].parse().ok();
    }
    re_a.captures(title).and_then(|c| c[1].parse::<usize>().ok()).and_then(|i| acts.get(i).copied()).filter(|v| *v > 0.0)
}
/// Gems the build uses that you don't have yet (by the level they need), build stages (tree / gear sets by level).
pub fn upcoming(a: &Analysis) -> Vec<Upcoming> {
    let mut out = vec![];
    let (Some(you), Some(plan)) = (a.you.as_ref(), a.plan.as_ref()) else { return out };
    let lvl = you.state.level;
    let have: BTreeSet<String> = you.details.groups.iter().flat_map(|g| g.gems.iter().map(|x| x.name.clone())).collect();
    let mut seen = BTreeSet::new();
    for g in plan.details.groups.iter().filter(|g| !g.from_item) {
        let active = g.active().map(|x| x.name.clone()).unwrap_or_default();
        for gem in &g.gems {
            if gem.name.is_empty() || have.contains(&gem.name) || !seen.insert(gem.name.clone()) {
                continue;
            }
            // a skill from when its gem can be had, not at the level the finished build has it
            let need = if gem.support { gem.req_level } else { gem.min_level.or(gem.req_level) }.unwrap_or(0.0);
            let text = if gem.support { format!("{} — support for {}", gem.name, active) } else { format!("{} — {}skill", gem.name, if g.main { "the build's main " } else { "" }) };
            out.push(Upcoming { level: need.max(1.0), kind: if gem.support { "support" } else { "skill" }, text });
        }
    }
    for s in &plan.state.specs {
        if let Some(l) = stage_level(&s.title).filter(|l| *l > lvl) {
            out.push(Upcoming { level: l, kind: "tree", text: format!("Passive tree stage \"{}\"", s.title) });
        }
    }
    for s in &plan.state.item_sets {
        if let Some(l) = stage_level(&s.title).filter(|l| *l > lvl) {
            out.push(Upcoming { level: l, kind: "gear", text: format!("Gear stage \"{}\"", s.title) });
        }
    }
    if let Some(dv) = &a.divergence {
        for (slot, p) in &dv.plan_items {
            if p.item.req.level > lvl {
                out.push(Upcoming { level: p.item.req.level, kind: "item", text: format!("The build's {}: {}", slot_name(slot), p.item.display_name()) });
            }
        }
    }
    out.sort_by(|x, y| x.level.partial_cmp(&y.level).unwrap());
    out
}

// ───────── journal ─────────

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DeathEntry {
    pub at: i64,
    pub area: String,
    pub area_level: Option<u32>,
    pub level: f64,
    pub cause: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Journal {
    /// (time ms, level)
    pub levels: Vec<(i64, u32)>,
    pub deaths: Vec<DeathEntry>,
    /// first entry into each act, per character (from the game log's area ids)
    pub acts: Vec<crate::extras::ActMark>,
    /// (time ms, total experience) from account syncs
    pub xp: Vec<(i64, f64)>,
}
impl Journal {
    pub fn add_level(&mut self, at: i64, level: u32) {
        if self.levels.last().map_or(true, |l| l.1 != level) {
            self.levels.push((at, level));
            if self.levels.len() > 200 {
                self.levels.remove(0);
            }
        }
    }
    pub fn add_act(&mut self, character: &str, act: u32, at: i64, level: u32) -> bool {
        if character.is_empty() || self.acts.iter().any(|m| m.character == character && m.act == act) {
            return false;
        }
        self.acts.push(crate::extras::ActMark { character: character.into(), act, at, level });
        if self.acts.len() > 300 {
            self.acts.remove(0);
        }
        true
    }
    pub fn add_xp(&mut self, at: i64, xp: f64) {
        if self.xp.last().map_or(true, |l| l.1 != xp) {
            self.xp.push((at, xp));
            if self.xp.len() > 400 {
                self.xp.remove(0);
            }
        }
    }
    pub fn add_death(&mut self, d: DeathEntry) {
        self.deaths.insert(0, d);
        self.deaths.truncate(50);
    }
    /// Levels per hour over the last `window_ms` of play (needs 2+ level-ups).
    pub fn pace(&self, now: i64, window_ms: i64) -> Option<f64> {
        let recent: Vec<&(i64, u32)> = self.levels.iter().filter(|l| now - l.0 <= window_ms).collect();
        if recent.len() < 2 {
            return None;
        }
        let (a, b) = (recent[0], recent[recent.len() - 1]);
        let h = (b.0 - a.0) as f64 / 3_600_000.0;
        (h > 0.02).then(|| (b.1 as f64 - a.1 as f64) / h)
    }
}

/// Why you probably died: the damage type you can take the least of (PoB's maximum hit), uncapped resistances,
/// and how your level compares to the area's.
pub fn post_mortem(a: &Analysis, area_level: Option<u32>) -> Vec<String> {
    let mut out = vec![];
    let Some(you) = a.you.as_ref() else { return out };
    let s = &you.state.stats;
    let mut hits: Vec<(&str, f64)> = [("physical", "PhysicalMaximumHitTaken"), ("fire", "FireMaximumHitTaken"), ("cold", "ColdMaximumHitTaken"), ("lightning", "LightningMaximumHitTaken"), ("chaos", "ChaosMaximumHitTaken")]
        .into_iter()
        .filter_map(|(n, k)| s.get(k).filter(|v| *v > 0.0).map(|v| (n, v)))
        .collect();
    hits.sort_by(|x, y| x.1.partial_cmp(&y.1).unwrap());
    if let (Some(lo), Some(hi)) = (hits.first(), hits.last()) {
        let others = hits[1..].iter().map(|(n, v)| format!("{n} {v:.0}")).collect::<Vec<_>>().join(", ");
        out.push(format!("Weakest to {} hits: the biggest you survive is {:.0} ({others}).", lo.0, lo.1));
        if hi.1 < lo.1 * 1.2 {
            out.push("Those are close together, so more life or energy shield is the best fix.".into());
        }
    }
    let low: Vec<String> = ["Fire", "Cold", "Lightning"].iter().filter(|e| s.g(&format!("{e}Resist")) < 75.0).map(|e| format!("{} {:.0}%", e.to_lowercase(), s.g(&format!("{e}Resist")))).collect();
    if !low.is_empty() {
        out.push(format!("Resistances below 75%: {}.", list(&low)));
    }
    if s.g("ChaosResist") < 0.0 {
        out.push(format!("Chaos resistance is {:.0}%. Chaos and poison hit harder than their numbers suggest.", s.g("ChaosResist")));
    }
    if let Some(al) = area_level {
        let gap = al as f64 - you.state.level;
        if gap >= 3.0 {
            out.push(format!("The area is level {al} and you're {}, {gap:.0} below it. A few extra levels make the campaign much safer.", you.state.level));
        }
    }
    if let Some(su) = s.get("SpiritUnreserved").filter(|v| *v < 0.0) {
        out.push(format!("A buff isn't running ({:.0} spirit short).", -su));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn campaign_totals_match_the_1_0_campaign() {
        let pts: u32 = CAMPAIGN.iter().map(|r| if let Grant::Points(n) = r.grant { n } else { 0 }).sum();
        let spirit: u32 = CAMPAIGN.iter().map(|r| if let Grant::Spirit(n) = r.grant { n } else { 0 }).sum();
        assert_eq!(pts, 24);
        assert_eq!(spirit, 100);
        let ids: BTreeSet<&str> = CAMPAIGN.iter().map(|r| r.id).collect();
        assert_eq!(ids.len(), CAMPAIGN.len());
    }
    #[test]
    fn stage_levels() {
        assert_eq!(stage_level("Level 45 tree"), Some(45.0));
        assert_eq!(stage_level("lvl12"), Some(12.0));
        assert_eq!(stage_level("Act 2"), Some(20.0));
        assert_eq!(stage_level("Endgame"), None);
    }
    #[test]
    fn pace() {
        let mut j = Journal::default();
        j.add_level(0, 10);
        j.add_level(1_800_000, 12);
        j.add_level(3_600_000, 14);
        j.add_level(3_600_000, 14);
        assert_eq!(j.levels.len(), 3);
        assert_eq!(j.pace(3_600_000, 10_000_000), Some(4.0));
    }
}
