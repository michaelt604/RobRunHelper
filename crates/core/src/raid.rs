//! Raid calculator: how many decoders open a building's security system, and what a
//! stack of decoders can open.
//!
//! Each building (and fence) has a security panel with a base defense, plus fuse slots.
//! Every fuse adds defense by its rarity; every decoder used on the panel removes
//! defense by its rarity and is used up. The panel opens when its defense reaches zero.
//! Each panel is hacked on its own, so decoders cannot be shared between panels.
//! Numbers live in `Balance` (`raid_*`, `decoder_*`, `fuse_*`); see there for sources.

use crate::Balance;
use serde::{Deserialize, Serialize};

/// Uncommon, epic, legendary: the order used for every `[_; 3]` here.
pub const TIERS: usize = 3;
/// Most targets one raid plan holds.
pub const MAX_PLAN: usize = 12;
/// Most decoders of one tier the owned-decoder fields accept.
pub const MAX_OWNED: u32 = 9_999;

/// A building or fence that has a security panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RaidTargetDef {
    /// The game's item id of the building's blueprint (`home_2`), also its picture.
    pub id: String,
    pub name: String,
    /// Wall, building or production room, for grouping on the page.
    pub kind: TargetKind,
    pub base_defense: u32,
    pub fuse_slots: u32,
    /// How sure the numbers are, shown on the page.
    pub source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetKind {
    Fence,
    Home,
    Building,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Seen on video by community sites.
    Verified,
    /// Reported by players, agreed between community sites.
    Reported,
    /// Sites disagree; the larger figure is used so a plan never comes up short.
    Disputed,
}

/// One target in the plan and the fuses its owner fitted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlanTarget {
    pub target: String,
    /// Fuses fitted by rarity: uncommon, epic, legendary.
    pub fuses: [u32; TIERS],
}

impl Default for PlanTarget {
    fn default() -> Self {
        Self {
            target: "home_2".into(),
            fuses: [0; TIERS],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RaidInputs {
    pub plan: Vec<PlanTarget>,
    /// Decoders the player has: uncommon, epic, legendary.
    pub owned: [u32; TIERS],
}

impl Default for RaidInputs {
    fn default() -> Self {
        Self {
            plan: vec![PlanTarget::default()],
            owned: [0; TIERS],
        }
    }
}

impl RaidInputs {
    /// Drops unknown targets and fuses beyond a target's slots.
    pub fn sanitize(&mut self, b: &Balance) {
        self.plan
            .retain(|p| b.raid_targets.iter().any(|t| t.id == p.target));
        self.plan.truncate(MAX_PLAN);
        for p in &mut self.plan {
            let slots = b
                .raid_targets
                .iter()
                .find(|t| t.id == p.target)
                .map_or(0, |t| t.fuse_slots);
            clamp_fuses(&mut p.fuses, slots);
        }
        for o in &mut self.owned {
            *o = (*o).min(MAX_OWNED);
        }
    }
}

/// Keeps the total number of fuses within the slots, taking from the most common first.
fn clamp_fuses(fuses: &mut [u32; TIERS], slots: u32) {
    let mut over = fuses.iter().sum::<u32>().saturating_sub(slots);
    for f in fuses.iter_mut() {
        let cut = over.min(*f);
        *f -= cut;
        over -= cut;
    }
}

pub fn defense(target: &RaidTargetDef, fuses: &[u32; TIERS], b: &Balance) -> u32 {
    target.base_defense
        + fuses
            .iter()
            .zip(b.fuse_defense)
            .map(|(n, d)| n * d)
            .sum::<u32>()
}

/// Decoders of only one tier that open `defense`: uncommon, epic, legendary.
pub fn single_tier(defense: u32, b: &Balance) -> [u32; TIERS] {
    b.decoder_breach.map(|p| defense.div_ceil(p.max(1)))
}

/// Raid power of a set of decoders: the defense they remove together.
pub fn power(decoders: &[u32; TIERS], b: &Balance) -> u32 {
    decoders
        .iter()
        .zip(b.decoder_breach)
        .map(|(n, p)| n * p)
        .sum()
}

/// The decoders to use on one panel out of `have`, or `None` if they are not enough.
/// Picks the fewest decoders (each takes the same time at the panel), then the least
/// wasted power, then the cheapest by the decoders' base prices.
pub fn pick(defense: u32, have: &[u32; TIERS], b: &Balance) -> Option<[u32; TIERS]> {
    if defense == 0 {
        return Some([0; TIERS]);
    }
    let [pu, pe, pl] = b.decoder_breach.map(|p| p.max(1));
    let mut best: Option<([u32; TIERS], (u32, u32, u64))> = None;
    for l in 0..=have[2].min(defense.div_ceil(pl)) {
        let after_l = defense.saturating_sub(l * pl);
        for e in 0..=have[1].min(after_l.div_ceil(pe)) {
            let left = after_l.saturating_sub(e * pe);
            let u = left.div_ceil(pu);
            if u > have[0] {
                continue;
            }
            let use_ = [u, e, l];
            let waste = power(&use_, b) - defense;
            let cost = use_
                .iter()
                .zip(b.decoder_price)
                .map(|(n, p)| *n as u64 * p as u64)
                .sum::<u64>();
            let score = (u + e + l, waste, cost);
            if best.as_ref().is_none_or(|(_, s)| score < *s) {
                best = Some((use_, score));
            }
        }
    }
    best.map(|(u, _)| u)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanRow {
    pub target: String,
    pub defense: u32,
    /// Decoders of one tier only that open it: uncommon, epic, legendary.
    pub single: [u32; TIERS],
    /// What to use from the owned decoders, in plan order; `None` when they run out.
    pub from_owned: Option<[u32; TIERS]>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TargetReach {
    pub target: String,
    pub base_defense: u32,
    pub max_defense: u32,
    /// How many of this target, with no fuses, the owned decoders open one after another.
    pub opens_unfused: u32,
    /// True when the owned decoders open it even with every slot holding a legendary fuse.
    pub opens_full: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RaidSummary {
    pub rows: Vec<PlanRow>,
    /// Sum over the plan of the decoders needed with one tier only.
    pub total_single: [u32; TIERS],
    pub total_defense: u32,
    /// Raid power of the owned decoders.
    pub owned_power: u32,
    /// Everything the owned decoders would use across the plan, when they are enough.
    pub owned_use: Option<[u32; TIERS]>,
    /// Defense left standing after the owned decoders are spent, when they are not enough.
    pub short_by: u32,
    /// Seconds at the panels using the owned decoders, when they are enough.
    pub owned_secs: u32,
    pub reach: Vec<TargetReach>,
    /// Seconds one decoder takes at the panel.
    pub decoder_secs: u32,
    pub decoder_breach: [u32; TIERS],
    pub fuse_defense: [u32; TIERS],
    /// Every target the page can offer, with its numbers.
    pub targets: Vec<RaidTargetDef>,
}

pub fn summarize(i: &RaidInputs, b: &Balance) -> RaidSummary {
    let find = |id: &str| b.raid_targets.iter().find(|t| t.id == id);
    let mut left = i.owned;
    let mut enough = true;
    let mut used = [0u32; TIERS];
    let mut short_by = 0;
    let mut rows = Vec::new();
    for p in &i.plan {
        let Some(t) = find(&p.target) else { continue };
        let d = defense(t, &p.fuses, b);
        let from_owned = if enough { pick(d, &left, b) } else { None };
        match from_owned {
            Some(u) => {
                for k in 0..TIERS {
                    left[k] -= u[k];
                    used[k] += u[k];
                }
            }
            None => {
                // Whatever is left goes at this panel; everything after it stands untouched.
                short_by += if enough {
                    d.saturating_sub(power(&left, b))
                } else {
                    d
                };
                enough = false;
                left = [0; TIERS];
            }
        }
        rows.push(PlanRow {
            target: t.id.clone(),
            defense: d,
            single: single_tier(d, b),
            from_owned,
        });
    }
    let total_single = rows
        .iter()
        .fold([0; TIERS], |acc, r| [0, 1, 2].map(|k| acc[k] + r.single[k]));
    let reach = b
        .raid_targets
        .iter()
        .map(|t| {
            let full = defense(t, &[0, 0, t.fuse_slots], b);
            let mut have = i.owned;
            let mut opens_unfused = 0;
            while opens_unfused < 99 {
                let Some(u) = pick(t.base_defense, &have, b) else {
                    break;
                };
                if t.base_defense == 0 {
                    break;
                }
                for k in 0..TIERS {
                    have[k] -= u[k];
                }
                opens_unfused += 1;
            }
            TargetReach {
                target: t.id.clone(),
                base_defense: t.base_defense,
                max_defense: full,
                opens_unfused,
                opens_full: pick(full, &i.owned, b).is_some(),
            }
        })
        .collect();
    let owned_use = enough.then_some(used);
    RaidSummary {
        total_defense: rows.iter().map(|r| r.defense).sum(),
        rows,
        total_single,
        owned_power: power(&i.owned, b),
        owned_secs: owned_use.map_or(0, |u| u.iter().sum::<u32>() * b.decoder_secs),
        owned_use,
        short_by,
        reach,
        decoder_secs: b.decoder_secs,
        decoder_breach: b.decoder_breach,
        fuse_defense: b.fuse_defense,
        targets: b.raid_targets.clone(),
    }
}

/// The raid targets as community sources give them. See `Balance::raid_targets`.
pub fn default_targets() -> Vec<RaidTargetDef> {
    use Source::*;
    use TargetKind::*;
    let t = |id: &str, name: &str, kind, base_defense, fuse_slots, source| RaidTargetDef {
        id: id.into(),
        name: name.into(),
        kind,
        base_defense,
        fuse_slots,
        source,
    };
    vec![
        t("wall_2", "Mesh Fence", Fence, 2, 3, Reported),
        t("wall_3", "Metal Fence", Fence, 5, 6, Reported),
        t("wall_4", "Concrete Fence", Fence, 10, 9, Reported),
        t("home_1", "Trailer", Home, 5, 9, Verified),
        t("home_2", "Small House", Home, 15, 27, Verified),
        t("home_3", "Mansion", Home, 30, 42, Reported),
        t("car_garage_1", "Car Garage", Building, 4, 6, Disputed),
        t(
            "car_garage_2",
            "Large Car Garage",
            Building,
            6,
            12,
            Reported,
        ),
        t(
            "storage_building_1",
            "Warehouse",
            Building,
            10,
            15,
            Disputed,
        ),
        t("workshop_building_1", "Workshop", Building, 5, 9, Verified),
        t("narco_farm_1", "Grow Room", Building, 5, 9, Reported),
        t(
            "meth_lab_1",
            "Chemical Laboratory",
            Building,
            3,
            6,
            Reported,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target<'a>(b: &'a Balance, id: &str) -> &'a RaidTargetDef {
        b.raid_targets.iter().find(|t| t.id == id).unwrap()
    }

    #[test]
    fn max_defense_matches_the_community_tables() {
        // Fully fitted with legendary fuses (timesaver.gg, gamerch): the "max" column.
        let b = Balance::default();
        for (id, max, single) in [
            ("home_1", 50, [50, 17, 10]),
            ("home_2", 150, [150, 50, 30]),
            ("home_3", 240, [240, 80, 48]),
            ("car_garage_1", 34, [34, 12, 7]),
            ("car_garage_2", 66, [66, 22, 14]),
            ("storage_building_1", 85, [85, 29, 17]),
            ("meth_lab_1", 33, [33, 11, 7]),
            ("wall_2", 17, [17, 6, 4]),
            ("wall_3", 35, [35, 12, 7]),
            ("wall_4", 55, [55, 19, 11]),
        ] {
            let t = target(&b, id);
            let d = defense(t, &[0, 0, t.fuse_slots], &b);
            assert_eq!(d, max, "{id}");
            assert_eq!(single_tier(d, &b), single, "{id}");
        }
    }

    #[test]
    fn small_house_with_ten_epic_fuses_needs_fifteen_epic_decoders() {
        // The worked example from gamerch and keengamer.
        let b = Balance::default();
        let d = defense(target(&b, "home_2"), &[0, 10, 0], &b);
        assert_eq!(d, 45);
        assert_eq!(single_tier(d, &b)[1], 15);
    }

    #[test]
    fn picks_the_fewest_decoders_then_the_least_waste() {
        let b = Balance::default();
        // 7 defense: a legendary and an epic (2 decoders, 1 wasted) beats a legendary
        // and two uncommon (3 decoders, none wasted): fewer decoders is less time at the panel.
        assert_eq!(pick(7, &[5, 5, 5], &b), Some([0, 1, 1]));
        // 6 defense with epics and uncommons only: two epics.
        assert_eq!(pick(6, &[9, 9, 0], &b), Some([0, 2, 0]));
        // Not enough.
        assert_eq!(pick(20, &[2, 2, 2], &b), None);
        // Exactly enough.
        assert_eq!(pick(18, &[5, 1, 2], &b), Some([5, 1, 2]));
        assert_eq!(pick(0, &[0, 0, 0], &b), Some([0, 0, 0]));
    }

    #[test]
    fn owned_decoders_go_through_the_plan_in_order() {
        let b = Balance::default();
        let i = RaidInputs {
            plan: vec![
                PlanTarget {
                    target: "wall_4".into(),
                    fuses: [0; 3],
                },
                PlanTarget {
                    target: "home_2".into(),
                    fuses: [0; 3],
                },
            ],
            owned: [0, 10, 0],
        };
        let s = summarize(&i, &b);
        assert_eq!(s.owned_power, 30);
        assert_eq!(s.rows[0].from_owned, Some([0, 4, 0]));
        assert_eq!(s.rows[1].from_owned, Some([0, 5, 0]));
        assert_eq!(s.owned_use, Some([0, 9, 0]));
        assert_eq!(s.owned_secs, 9 * 12);
        assert_eq!(s.total_single, [25, 9, 5]);

        // Two short: the house panel gets the last 1 epic (3) against 15.
        let s = summarize(
            &RaidInputs {
                owned: [0, 5, 0],
                ..i
            },
            &b,
        );
        assert_eq!(s.rows[1].from_owned, None);
        assert_eq!(s.owned_use, None);
        assert_eq!(s.short_by, 12);
    }

    #[test]
    fn reach_counts_unfused_targets_and_full_fuses() {
        let b = Balance::default();
        let s = summarize(
            &RaidInputs {
                plan: vec![],
                owned: [0, 20, 0],
            },
            &b,
        );
        let r = |id: &str| s.reach.iter().find(|r| r.target == id).unwrap().clone();
        assert_eq!(r("home_2").opens_unfused, 4); // 5 epics each
        assert!(!r("home_2").opens_full);
        assert!(r("wall_4").opens_full); // 55 needs 19 epics
        assert_eq!(r("home_3").opens_unfused, 2);
    }

    #[test]
    fn sanitize_keeps_fuses_within_the_slots() {
        let b = Balance::default();
        let mut i = RaidInputs {
            plan: vec![
                PlanTarget {
                    target: "wall_2".into(),
                    fuses: [2, 2, 2],
                },
                PlanTarget {
                    target: "nope".into(),
                    fuses: [0; 3],
                },
            ],
            owned: [1, 2, 99_999],
        };
        i.sanitize(&b);
        assert_eq!(i.plan.len(), 1);
        assert_eq!(i.plan[0].fuses, [0, 1, 2]);
        assert_eq!(i.owned[2], MAX_OWNED);
    }
}
