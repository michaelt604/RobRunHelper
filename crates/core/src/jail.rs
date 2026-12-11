//! Jail time estimate. Community model (robruncalc.com), not confirmed by
//! the game: 1 year per $500k of counted value, capped at 40 years.
//! Shipments, cash and planted bushes count in full; property, land, cars
//! and fuses count at 40%.

use crate::Balance;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JailInputs {
    pub shipments: f64,
    pub property: f64,
    pub land: f64,
    pub cars: f64,
    pub fuses: f64,
    pub cash: f64,
    /// Add the value of the bushes planted in the grow room.
    pub include_grow_room: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JailSummary {
    pub counted: f64,
    pub years: u32,
    pub capped: bool,
    /// Counted dollars until the next year is added; `None` at the cap.
    pub to_next_year: Option<f64>,
    /// What each source adds to `counted`, after its share: shipments, cash, grow room,
    /// property, land, cars, fuses, in that order.
    pub parts: [f64; 7],
}

pub fn summarize(i: &JailInputs, bush_value: f64, b: &Balance) -> JailSummary {
    let pos = |v: f64| v.max(0.0);
    let full = pos(i.shipments) + pos(i.cash) + if i.include_grow_room { pos(bush_value) } else { 0.0 };
    let part = pos(i.property) + pos(i.land) + pos(i.cars) + pos(i.fuses);
    let counted = full + part * b.jail_asset_share;
    let share = b.jail_asset_share;
    let grow = if i.include_grow_room { pos(bush_value) } else { 0.0 };
    let parts = [pos(i.shipments), pos(i.cash), grow, pos(i.property) * share, pos(i.land) * share, pos(i.cars) * share, pos(i.fuses) * share];
    let raw = (counted / b.jail_dollars_per_year).floor() as u32;
    let years = raw.min(b.jail_cap_years);
    let capped = raw >= b.jail_cap_years;
    JailSummary {
        counted,
        years,
        capped,
        to_next_year: if capped { None } else { Some((years as f64 + 1.0) * b.jail_dollars_per_year - counted) },
        parts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assets_count_at_forty_percent() {
        let b = Balance::default();
        let i = JailInputs { shipments: 210_000.0, property: 25_000.0, land: 100_000.0, cars: 200_000.0, ..Default::default() };
        let s = summarize(&i, 0.0, &b);
        assert_eq!(s.counted, 210_000.0 + 325_000.0 * 0.4);
        assert_eq!(s.years, 0);
        assert_eq!(s.to_next_year, Some(500_000.0 - 340_000.0));
        assert_eq!(s.parts, [210_000.0, 0.0, 0.0, 10_000.0, 40_000.0, 80_000.0, 0.0]);
        assert!((s.parts.iter().sum::<f64>() - s.counted).abs() < 1e-6);
    }

    #[test]
    fn grow_room_counts_only_when_included() {
        let b = Balance::default();
        let mut i = JailInputs { cash: 400_000.0, ..Default::default() };
        assert_eq!(summarize(&i, 150_000.0, &b).years, 0);
        i.include_grow_room = true;
        assert_eq!(summarize(&i, 150_000.0, &b).years, 1);
    }

    #[test]
    fn caps_at_forty_years() {
        let s = summarize(&JailInputs { cash: 1e9, ..Default::default() }, 0.0, &Balance::default());
        assert_eq!(s.years, 40);
        assert!(s.capped);
        assert_eq!(s.to_next_year, None);
    }
}
