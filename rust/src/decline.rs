//! Advice you turned down: what each "no" covers, how long it counts, and what the planner has to leave out because of it.
//!
//! A `Declined.id` names what it was about, several things joined with `|`:
//!   gear-<slot>     a rare for that slot          unique-<name>   one unique of the build
//!   craft-<slot>    currency on what you wear     make-<slot>     a new one you make yourself
//!   wear-<name>     an item you own               gem-<name>      a higher level for one gem
//!   support-<name>  one support gem               node-<id>       a passive to go for
//!   attr            points for attributes only    respec          refunding passives
//! Any other step is turned down by its own id.
use std::collections::HashSet;

use crate::brain::{DeclineWhy, Declined, GNode};

/// "Not now" and "Can't get it" count for this many levels.
pub const BACK_AFTER: f64 = 3.0;

/// One thing a step is about, that can be turned down by itself.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Part {
    pub id: String,
    /// "Level up Herald of Ice"
    pub title: String,
}
impl Part {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Part {
        Part { id: id.into(), title: title.into() }
    }
}
/// The id that turns all of `parts` down.
pub fn joined(parts: &[Part]) -> String {
    parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join("|")
}

impl Declined {
    /// The level at which it's suggested again. None = never.
    pub fn back_at(&self) -> Option<f64> {
        (self.why != DeclineWhy::Never).then(|| self.level + BACK_AFTER)
    }
    pub fn counts(&self, level: f64) -> bool {
        self.back_at().map_or(true, |l| level < l)
    }
}

/// Everything turned down, ready to ask.
#[derive(Clone, Debug, Default)]
pub struct No {
    ids: HashSet<String>,
    /// slots whose rares can't be had; everything else for the slot is still welcome
    cant_get: HashSet<String>,
}
impl No {
    pub fn new(list: &[Declined]) -> No {
        let mut no = No::default();
        for d in list {
            for id in d.id.split('|').filter(|x| !x.is_empty()) {
                match id.strip_prefix("gear-").filter(|_| d.why == DeclineWhy::CantGet) {
                    // a ring you can't get, you can't get for the other hand either
                    Some(s) if s.starts_with("Ring ") => no.cant_get.extend(["Ring 1".to_string(), "Ring 2".to_string()]),
                    Some(s) => drop(no.cant_get.insert(s.into())),
                    None => drop(no.ids.insert(id.into())),
                }
            }
        }
        no
    }
    pub fn has(&self, id: &str) -> bool {
        self.ids.contains(id) || id.strip_prefix("gear-").map_or(false, |s| self.cant_get.contains(s))
    }
    /// All of a step is turned down.
    pub fn all(&self, parts: &[Part]) -> bool {
        !parts.is_empty() && parts.iter().all(|p| self.has(&p.id))
    }
    /// Look for a rare in this slot?
    pub fn rare(&self, slot: &str) -> bool {
        self.has(&format!("gear-{slot}"))
    }
    /// A rare for this slot is welcome, but not to be had: only what you can make yourself.
    pub fn only_craft(&self, slot: &str) -> bool {
        self.cant_get.contains(slot) && !self.ids.contains(&format!("gear-{slot}"))
    }
    /// "Not now" to a better item for a slot is about the slot; "can't get it" only about the rare.
    pub fn unique(&self, name: &str, slot: &str) -> bool {
        self.has(&format!("unique-{name}")) || self.ids.contains(&format!("gear-{slot}"))
    }
    /// The quick tips that stand in for the plan while it's worked out.
    pub fn tip(&self, id: &str) -> bool {
        id.strip_prefix("gear-").map_or(false, |s| self.rare(s)) || id.strip_prefix("planitem-").map_or(false, |s| self.ids.contains(&format!("gear-{s}")))
    }
    /// Takes out the notables and keystones turned down. Returns the small passives that are only good to walk over now:
    /// the ones like those turned down, and attributes. (Taking those out too would cut the tree in pieces.)
    pub fn prune(&self, nodes: &mut Vec<GNode>) -> HashSet<i64> {
        let said: HashSet<i64> = self.ids.iter().filter_map(|x| x.strip_prefix("node-")?.parse().ok()).collect();
        let big = |n: &GNode| n.ty == "Notable" || n.ty == "Keystone";
        let small: HashSet<(String, Vec<String>)> = nodes.iter().filter(|n| said.contains(&n.id) && !big(n)).map(|n| (n.name.clone(), n.sd.clone())).collect();
        nodes.retain(|n| n.alloc || !big(n) || !said.contains(&n.id));
        let attr = self.has("attr");
        nodes.iter().filter(|n| !big(n) && (if n.attr { attr } else { small.contains(&(n.name.clone(), n.sd.clone())) })).map(|n| n.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(id: &str, why: DeclineWhy, level: f64) -> Declined {
        Declined { id: id.into(), title: String::new(), why, at: 0, level }
    }
    #[test]
    fn a_no_runs_out() {
        assert!(d("gems", DeclineWhy::Later, 37.0).counts(39.0));
        assert!(!d("gems", DeclineWhy::Later, 37.0).counts(40.0));
        assert!(!d("gear-Belt", DeclineWhy::CantGet, 37.0).counts(41.0));
        assert!(d("gear-Belt", DeclineWhy::Never, 1.0).counts(99.0));
    }
    #[test]
    fn a_slot_a_rare_and_a_unique_are_different_things() {
        let no = No::new(&[d("gear-Helmet", DeclineWhy::Later, 1.0), d("gear-Boots", DeclineWhy::CantGet, 1.0), d("unique-Goldrim", DeclineWhy::Never, 1.0)]);
        assert!(no.rare("Helmet") && no.unique("Deidbell", "Helmet"));
        // no luck with rare boots: the build's own are still an idea
        assert!(no.rare("Boots") && !no.unique("Wanderlust", "Boots"));
        assert!(no.only_craft("Boots") && !no.only_craft("Helmet") && !no.only_craft("Belt"));
        // not this unique: a rare may still come
        assert!(no.unique("Goldrim", "Gloves") && !no.rare("Gloves"));
        let no = No::new(&[d("gear-Ring 1", DeclineWhy::CantGet, 1.0)]);
        assert!(no.rare("Ring 1") && no.rare("Ring 2"));
        let no = No::new(&[d("gear-Ring 1", DeclineWhy::Later, 1.0)]);
        assert!(no.rare("Ring 1") && !no.rare("Ring 2"));
    }
    #[test]
    fn a_step_is_gone_when_all_of_it_is() {
        let parts = [Part::new("gem-Spark", ""), Part::new("gem-Orb of Storms", "")];
        assert!(!No::new(&[d("gem-Spark", DeclineWhy::Later, 1.0)]).all(&parts));
        assert!(No::new(&[d(&joined(&parts), DeclineWhy::Later, 1.0)]).all(&parts));
        assert!(!No::default().all(&[]));
    }
    #[test]
    fn small_passives_stay_as_a_way_through() {
        let n = |id: i64, ty: &str, name: &str, alloc: bool| GNode { id, ty: ty.into(), name: name.into(), alloc, attr: name == "Attribute", ..Default::default() };
        let tree = || vec![n(1, "Notable", "Full Salvo", false), n(2, "Normal", "Reload", false), n(3, "Normal", "Reload", false), n(4, "Normal", "Attribute", false), n(5, "Notable", "Mine", true)];
        let mut t = tree();
        let soft = No::new(&[d("node-1|node-5", DeclineWhy::Later, 1.0)]).prune(&mut t);
        assert_eq!(t.iter().map(|n| n.id).collect::<Vec<_>>(), vec![2, 3, 4, 5]); // what you have stays
        assert!(soft.is_empty());
        let mut t = tree();
        let soft = No::new(&[d("node-2", DeclineWhy::Later, 1.0), d("attr", DeclineWhy::Never, 1.0)]).prune(&mut t);
        assert_eq!((t.len(), soft), (5, HashSet::from([2, 3, 4])));
    }
}
