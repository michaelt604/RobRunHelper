//! Jail time estimate. Community model (robruncalc.com), not confirmed by
//! the game: 1 year per $500k of counted value, capped at 40 years.
//! Researched shipments, cash and planted bushes count in full; bought
//! property (base buildings, fuses, cars and parts, titles, furniture,
//! production gear) counts at 40% of its price.
//!
//! The shipment list with research and buy prices is community data
//! (robrun.city, 171 shipments, branch totals checked against the site's).

use crate::Balance;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// One of Lenny's shipments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shipment {
    pub id: String,
    pub name: String,
    pub branch: String,
    /// Research price, which counts in full once researched.
    pub research: f64,
    /// Price of one bought copy, which counts at 40% while owned.
    pub buy: f64,
    pub level: u8,
    /// Jail years needed before it can be researched.
    #[serde(default)]
    pub sentence: u32,
    /// The shipment that must be researched first.
    #[serde(default)]
    pub requires: Option<String>,
    /// Which group of owned things it belongs to, for things worth counting
    /// (`base`, `security`, `cars`, `car_parts`, `titles`, `production`, `furniture`).
    #[serde(default)]
    pub owned: Option<String>,
    /// Its tile on the game's shipments screen: row letter (`a`-`e` above Lenny's line,
    /// `A`-`F` below) and column number, as `shipscreen` reads them.
    pub tile: String,
    /// The game's picture for it (sprite name or item id), for the app's shipments map.
    #[serde(default)]
    pub art: String,
}

pub fn shipments() -> &'static [Shipment] {
    static LIST: OnceLock<Vec<Shipment>> = OnceLock::new();
    LIST.get_or_init(|| {
        serde_json::from_str(include_str!("../data/shipments.json"))
            .expect("built-in shipment list is valid")
    })
}

pub fn shipment(id: &str) -> Option<&'static Shipment> {
    shipments().iter().find(|s| s.id == id)
}

/// Groups of owned things, in the order the page and `JailSummary::parts` use.
pub const OWNED_GROUPS: [&str; 7] = [
    "base",
    "security",
    "cars",
    "car_parts",
    "titles",
    "production",
    "furniture",
];

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JailInputs {
    /// Ids of researched shipments.
    pub researched: BTreeSet<String>,
    /// How many of each shipment the player owns, by id.
    pub owned: BTreeMap<String, u32>,
    pub cash: f64,
    /// Anything else bought that is not in the lists, counted at 40%.
    pub other: f64,
    /// Add the value of the bushes planted in the grow room.
    pub include_grow_room: bool,
    /// When the researched list was last read off the shipments screen, 0 if never.
    pub read_ms: u64,
    // Dollar fields from before the lists existed. Read once and folded into
    // `other` by `sanitize`; never written back.
    #[serde(skip_serializing)]
    pub shipments: f64,
    #[serde(skip_serializing)]
    pub property: f64,
    #[serde(skip_serializing)]
    pub land: f64,
    #[serde(skip_serializing)]
    pub cars: f64,
    #[serde(skip_serializing)]
    pub fuses: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JailSummary {
    pub counted: f64,
    pub years: u32,
    pub capped: bool,
    /// Counted dollars until the next year is added; `None` at the cap.
    pub to_next_year: Option<f64>,
    /// What each source adds to `counted`, after its share: shipments, cash, grow room,
    /// then the seven `OWNED_GROUPS`, then other, in that order.
    pub parts: [f64; 11],
    pub researched: usize,
}

/// Biggest count a single owned thing can be set to.
pub const MAX_OWNED: u32 = 999;

/// Furniture is worth little, so Michael asked to leave it out of the count (2026-12-15).
pub const NOT_COUNTED: &str = "furniture";

impl JailInputs {
    /// Drops unknown ids and adds every missing prerequisite (the game will not let a
    /// shipment be researched before the one it requires). Folds old dollar fields in.
    pub fn sanitize(&mut self) {
        let legacy = [
            self.shipments,
            self.property,
            self.land,
            self.cars,
            self.fuses,
        ];
        if legacy.iter().any(|v| *v > 0.0) {
            // Shipments used to be typed in as dollars that count in full; at 40% they
            // would be counted at 2.5 times less, so scale them to keep the total.
            self.other +=
                self.shipments.max(0.0) / 0.4 + legacy[1..].iter().map(|v| v.max(0.0)).sum::<f64>();
        }
        self.shipments = 0.0;
        self.property = 0.0;
        self.land = 0.0;
        self.cars = 0.0;
        self.fuses = 0.0;
        let ids = std::mem::take(&mut self.researched);
        for id in ids {
            self.research(&id, true);
        }
        self.owned
            .retain(|id, n| *n > 0 && shipment(id).is_some_and(|s| s.owned.as_deref().is_some_and(|g| g != NOT_COUNTED)));
        for n in self.owned.values_mut() {
            *n = (*n).min(MAX_OWNED);
        }
        self.cash = self.cash.max(0.0);
        self.other = self.other.max(0.0);
    }

    /// Takes what the shipments screen showed: shipments it showed researched (and what
    /// they need) are marked, ones it showed not researched are cleared. Shipments it could
    /// not read keep what they had. Returns whether anything changed.
    pub fn apply_read<'a>(
        &mut self,
        seen: impl IntoIterator<Item = (&'a str, bool)> + Clone,
        now_ms: u64,
    ) -> bool {
        let before = self.researched.clone();
        for (id, on) in seen.clone() {
            if !on {
                self.research(id, false);
            }
        }
        for (id, on) in seen {
            if on {
                self.research(id, true);
            }
        }
        self.read_ms = now_ms;
        self.researched != before
    }

    /// Marks a shipment researched with everything it needs, or not researched with
    /// everything that needs it.
    pub fn research(&mut self, id: &str, on: bool) {
        if on {
            let mut cur = shipment(id);
            while let Some(s) = cur {
                if !self.researched.insert(s.id.clone()) {
                    break;
                }
                cur = s.requires.as_deref().and_then(shipment);
            }
        } else if self.researched.remove(id) {
            let below: Vec<String> = shipments()
                .iter()
                .filter(|s| s.requires.as_deref() == Some(id))
                .map(|s| s.id.clone())
                .collect();
            for b in below {
                self.research(&b, false);
            }
        }
    }
}

pub fn summarize(i: &JailInputs, bush_value: f64, b: &Balance) -> JailSummary {
    let pos = |v: f64| v.max(0.0);
    let share = b.jail_asset_share;
    let mut parts = [0.0; 11];
    for s in shipments() {
        if i.researched.contains(&s.id) {
            parts[0] += s.research;
        }
        if let (Some(g), Some(n)) = (&s.owned, i.owned.get(&s.id)) {
            if g == NOT_COUNTED {
                continue;
            }
            if let Some(k) = OWNED_GROUPS.iter().position(|x| x == g) {
                parts[3 + k] += s.buy * *n as f64 * share;
            }
        }
    }
    parts[1] = pos(i.cash);
    parts[2] = if i.include_grow_room {
        pos(bush_value)
    } else {
        0.0
    };
    parts[10] = pos(i.other) * share;
    let counted: f64 = parts.iter().sum();
    let raw = (counted / b.jail_dollars_per_year).floor() as u32;
    let years = raw.min(b.jail_cap_years);
    let capped = raw >= b.jail_cap_years;
    JailSummary {
        counted,
        years,
        capped,
        to_next_year: if capped {
            None
        } else {
            Some((years as f64 + 1.0) * b.jail_dollars_per_year - counted)
        },
        parts,
        researched: i.researched.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_matches_the_community_branch_totals() {
        let mut by: BTreeMap<&str, (usize, f64)> = BTreeMap::new();
        for s in shipments() {
            let e = by.entry(&s.branch).or_default();
            e.0 += 1;
            e.1 += s.research;
            if let Some(r) = &s.requires {
                assert!(shipment(r).is_some(), "{} requires unknown {r}", s.id);
            }
        }
        assert_eq!(shipments().len(), 171);
        assert_eq!(by["Weapons"], (42, 15_855_000.0));
        assert_eq!(by["Vehicles"], (24, 7_980_000.0));
        assert_eq!(by["Documents"], (9, 4_580_000.0));
        assert_eq!(by["Production"], (19, 2_180_000.0));
        assert_eq!(by["Furnishings"], (29, 1_862_000.0));
        assert_eq!(by["Construction"], (17, 1_785_000.0));
        assert_eq!(by["Gear"], (20, 1_365_000.0));
        assert_eq!(by["Gadgets"], (11, 525_000.0));
    }

    #[test]
    fn researching_adds_prerequisites_and_unresearching_removes_dependents() {
        let mut i = JailInputs::default();
        i.research("royal_e", true);
        assert!(i.researched.contains("fukurou_tensa"));
        i.research("turbo_kit", true);
        assert_eq!(i.researched.len(), 3);
        i.research("fukurou_tensa", false);
        assert!(i.researched.is_empty());
    }

    #[test]
    fn shipments_count_in_full_and_owned_things_at_forty_percent() {
        let b = Balance::default();
        let mut i = JailInputs::default();
        i.research("royal_e", true); // 200k + Fukurou Tensa 50k
        i.owned.insert("fukurou_tensa".into(), 1); // 200k car
        i.owned.insert("electronic_fuse_uncommon".into(), 2); // 2 x 20k fuse
        i.owned.insert("trailer".into(), 1);
        let s = summarize(&i, 0.0, &b);
        assert_eq!(s.parts[0], 250_000.0);
        assert_eq!(s.parts[3], 4_000.0);
        assert_eq!(s.parts[4], 16_000.0);
        assert_eq!(s.parts[5], 80_000.0);
        assert_eq!(s.counted, 350_000.0);
        assert_eq!(s.years, 0);
        assert_eq!(s.to_next_year, Some(150_000.0));
        assert_eq!(s.researched, 2);
    }

    #[test]
    fn a_read_replaces_what_it_saw_and_keeps_the_rest() {
        let mut i = JailInputs::default();
        i.research("captain_s_badge", true);
        i.research("royal_e", true);
        let seen = [
            ("royal_e", false),
            ("fukurou_tensa", false),
            ("trailer", true),
        ];
        assert!(i.apply_read(seen.iter().copied(), 5));
        assert!(i.researched.contains("captain_s_badge") && i.researched.contains("trailer"));
        assert!(!i.researched.contains("royal_e") && !i.researched.contains("fukurou_tensa"));
        assert_eq!(i.read_ms, 5);
        assert!(!i.apply_read(seen.iter().copied(), 6));
    }

    #[test]
    fn grow_room_counts_only_when_included() {
        let b = Balance::default();
        let mut i = JailInputs {
            cash: 400_000.0,
            ..Default::default()
        };
        assert_eq!(summarize(&i, 150_000.0, &b).years, 0);
        i.include_grow_room = true;
        assert_eq!(summarize(&i, 150_000.0, &b).years, 1);
    }

    #[test]
    fn caps_at_forty_years() {
        let s = summarize(
            &JailInputs {
                cash: 1e9,
                ..Default::default()
            },
            0.0,
            &Balance::default(),
        );
        assert_eq!(s.years, 40);
        assert!(s.capped);
        assert_eq!(s.to_next_year, None);
    }

    #[test]
    fn old_dollar_fields_keep_their_total() {
        let b = Balance::default();
        let mut i: JailInputs =
            serde_json::from_str(r#"{"shipments":200000,"cars":100000,"cash":5}"#).unwrap();
        i.sanitize();
        let s = summarize(&i, 0.0, &b);
        assert!((s.counted - (200_000.0 + 40_000.0 + 5.0)).abs() < 1e-6);
        assert!(!serde_json::to_string(&i).unwrap().contains("\"cars\""));
    }

    #[test]
    fn sanitize_fills_prerequisites_and_drops_unknowns() {
        let mut i = JailInputs::default();
        i.researched.insert("drm_14_mk1".into());
        i.researched.insert("nope".into());
        i.owned.insert("dp_9_mk1".into(), 3); // weapons are not counted as owned
        i.owned.insert("small_house".into(), 5000);
        i.sanitize();
        assert!(i.researched.contains("rc_5_56_mk1") && i.researched.contains("kl_545_mk1"));
        assert!(!i.researched.contains("nope"));
        assert_eq!(i.owned.get("dp_9_mk1"), None);
        assert_eq!(i.owned["small_house"], MAX_OWNED);
    }

    #[test]
    fn furniture_is_not_counted() {
        let f = shipments().iter().find(|s| s.owned.as_deref() == Some(NOT_COUNTED)).unwrap();
        let mut i = JailInputs::default();
        i.owned.insert(f.id.clone(), 3);
        assert_eq!(summarize(&i, 0.0, &Balance::default()).counted, 0.0);
        i.sanitize();
        assert!(i.owned.is_empty());
    }
}
