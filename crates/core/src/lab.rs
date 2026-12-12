use crate::Balance;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LabSetup {
    /// 1, 2 or 3.
    pub reactor_tier: u8,
    /// 1, 2 or 3.
    pub freezer_tier: u8,
    pub regular_reagents: u32,
    pub quality_reagents: u32,
    // Reactor add-ons.
    pub mixing_engine: bool,
    pub thermometer: bool,
    pub converter: bool,
    /// Laboratory Scales. Effect unknown, so it changes nothing yet.
    /// Laboratory Scales (item lab_slot_1, slot type "weigher"): the Lab Table's "additional slot"
    /// upgrade, the same kind as the Cargo Workbench's Bench Vise (game files, 2026-12-12). It adds
    /// cargo slot(s) to the Lab Table; it does not speed anything up. How many slots is server-side.
    pub scales: bool,
    // Freezer upgrades.
    pub evaporator: bool,
    pub refrigerant: bool,
}

impl Default for LabSetup {
    fn default() -> Self {
        Self {
            reactor_tier: 1,
            freezer_tier: 1,
            regular_reagents: 4,
            quality_reagents: 0,
            mixing_engine: false,
            thermometer: false,
            converter: false,
            scales: false,
            evaporator: false,
            refrigerant: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LabSummary {
    pub reagents: u32,
    /// Concentrate units made by the batch.
    pub units: u32,
    /// Odds in percent: uncommon, epic, legendary.
    pub odds: [f64; 3],
    /// Expected crystals by rarity.
    pub expected: [f64; 3],
    pub concentrate_value: f64,
    pub crystal_value: f64,
    pub powder_units: f64,
    pub powder_value: f64,
    pub reactor_secs_per_reagent: f64,
    pub reactor_secs: f64,
    pub freezer_slots: u32,
    pub freezer_loads: u32,
    pub freezer_secs_per_load: f64,
    pub freezer_secs: f64,
    pub batch_secs: f64,
    /// Best of crystals or powder, per hour of batch time.
    pub per_hour: f64,
    /// Which upgrades the chosen reactor and freezer tiers can take.
    pub fits: LabFits,
    /// Reference numbers for the page, so it never hard-codes them.
    pub tiers: LabTierInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LabTierInfo {
    pub concentrate_per_reagent: [u32; 3],
    pub freezer_slots: [u32; 3],
    pub reactor_addon_min_tier: [u8; 3],
    pub freezer_upgrade_min_tier: [u8; 2],
    pub evaporator_bonus: f64,
    pub refrigerant_bonus: f64,
}

/// Whether each upgrade fits the chosen machine tier. An upgrade that does not fit
/// changes nothing, even if its switch was left on from a higher tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LabFits {
    pub mixing_engine: bool,
    pub thermometer: bool,
    pub converter: bool,
    pub evaporator: bool,
    pub refrigerant: bool,
}

fn tier(t: u8) -> usize {
    (t.clamp(1, 3) - 1) as usize
}

impl LabSetup {
    pub fn fits(&self, b: &Balance) -> LabFits {
        let (r, f) = (self.reactor_tier.clamp(1, 3), self.freezer_tier.clamp(1, 3));
        LabFits {
            mixing_engine: r >= b.reactor_addon_min_tier[0],
            thermometer: r >= b.reactor_addon_min_tier[1],
            converter: r >= b.reactor_addon_min_tier[2],
            evaporator: f >= b.freezer_upgrade_min_tier[0],
            refrigerant: f >= b.freezer_upgrade_min_tier[1],
        }
    }

    pub fn freezer_bonus(&self, b: &Balance) -> f64 {
        let fits = self.fits(b);
        (if self.evaporator && fits.evaporator { b.evaporator_bonus } else { 0.0 })
            + (if self.refrigerant && fits.refrigerant { b.refrigerant_bonus } else { 0.0 })
    }

    pub fn reactor_secs_per_reagent(&self, b: &Balance) -> f64 {
        b.reactor_secs_per_reagent[tier(self.reactor_tier)]
    }

    pub fn freezer_secs_per_load(&self, b: &Balance) -> f64 {
        b.freezer_base_min * 60.0 / (1.0 + self.freezer_bonus(b))
    }

    pub fn odds(&self, b: &Balance) -> [f64; 3] {
        let reagents = self.regular_reagents + self.quality_reagents;
        let q = if reagents > 0 { self.quality_reagents as f64 / reagents as f64 } else { 0.0 };
        let mut e = b.base_odds[1] + b.quality_odds[0] * q;
        let mut l = b.base_odds[2] + b.quality_odds[1] * q;
        let fits = self.fits(b);
        for (on, add) in [
            (self.mixing_engine && fits.mixing_engine, b.mixing_engine_odds),
            (self.thermometer && fits.thermometer, b.thermometer_odds),
            (self.converter && fits.converter, b.converter_odds),
        ] {
            if on {
                e += add[0];
                l += add[1];
            }
        }
        [(100.0 - e - l).max(0.0), e, l]
    }

    pub fn summary(&self, b: &Balance) -> LabSummary {
        let reagents = self.regular_reagents + self.quality_reagents;
        let units = reagents * b.concentrate_per_reagent[tier(self.reactor_tier)];
        let odds = self.odds(b);
        let mix = |v: [f64; 3]| (odds[0] * v[0] + odds[1] * v[1] + odds[2] * v[2]) / 100.0;
        let u = units as f64;
        let crystal_value = u * mix(b.crystal_value);
        let powder_units = u * b.powder_per_crystal;
        let powder_value = powder_units * mix(b.powder_value);
        let reactor_secs_per_reagent = self.reactor_secs_per_reagent(b);
        let reactor_secs = reagents as f64 * reactor_secs_per_reagent;
        let freezer_slots = b.freezer_slots[tier(self.freezer_tier)];
        let freezer_loads = units.div_ceil(freezer_slots);
        let freezer_secs_per_load = self.freezer_secs_per_load(b);
        let freezer_secs = freezer_loads as f64 * freezer_secs_per_load;
        let batch_secs = reactor_secs + freezer_secs;
        let best = crystal_value.max(powder_value);
        LabSummary {
            reagents,
            units,
            odds,
            expected: [u * odds[0] / 100.0, u * odds[1] / 100.0, u * odds[2] / 100.0],
            concentrate_value: u * mix(b.concentrate_value),
            crystal_value,
            powder_units,
            powder_value,
            reactor_secs_per_reagent,
            reactor_secs,
            freezer_slots,
            freezer_loads,
            freezer_secs_per_load,
            freezer_secs,
            batch_secs,
            per_hour: if batch_secs > 0.0 { best * 3600.0 / batch_secs } else { 0.0 },
            fits: self.fits(b),
            tiers: LabTierInfo {
                concentrate_per_reagent: b.concentrate_per_reagent,
                freezer_slots: b.freezer_slots,
                reactor_addon_min_tier: b.reactor_addon_min_tier,
                freezer_upgrade_min_tier: b.freezer_upgrade_min_tier,
                evaporator_bonus: b.evaporator_bonus,
                refrigerant_bonus: b.refrigerant_bonus,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactor_tiers_give_four_six_eight() {
        let b = Balance::default();
        for (t, per) in [(1u8, 4u32), (2, 6), (3, 8)] {
            let s = LabSetup { reactor_tier: t, regular_reagents: 2, ..Default::default() }.summary(&b);
            assert_eq!(s.units, 2 * per);
        }
    }

    #[test]
    fn base_batch_matches_reference_numbers() {
        let b = Balance::default();
        let s = LabSetup::default().summary(&b);
        assert_eq!(s.units, 16);
        assert_eq!(s.odds, [70.0, 25.0, 5.0]);
        // 16 * (0.7*30k + 0.25*45k + 0.05*75k)
        assert!((s.crystal_value - 16.0 * 36_000.0).abs() < 1e-6);
        assert_eq!(s.freezer_loads, 4);
        assert!((s.batch_secs - (4.0 * 3600.0 + 4.0 * 3600.0)).abs() < 1e-6);
    }

    #[test]
    fn odds_always_sum_to_100() {
        let b = Balance::default();
        let s = LabSetup { reactor_tier: 3, quality_reagents: 4, regular_reagents: 0, mixing_engine: true, thermometer: true, converter: true, ..Default::default() };
        let o = s.odds(&b);
        assert!((o[0] + o[1] + o[2] - 100.0).abs() < 1e-9);
        assert!(o[2] > 5.0);
    }

    #[test]
    fn freezer_upgrades_shorten_a_load() {
        let b = Balance::default();
        let s = LabSetup { freezer_tier: 3, evaporator: true, refrigerant: true, ..Default::default() };
        assert!((s.freezer_secs_per_load(&b) - 3600.0 / 1.247).abs() < 1e-6);
    }

    #[test]
    fn upgrades_that_do_not_fit_the_tier_change_nothing() {
        let b = Balance::default();
        let all = |r, f| LabSetup {
            reactor_tier: r, freezer_tier: f,
            mixing_engine: true, thermometer: true, converter: true, evaporator: true, refrigerant: true,
            ..Default::default()
        };
        // Tier I: only the engine counts, and the freezer takes nothing.
        let low = all(1, 1);
        assert_eq!(low.odds(&b), LabSetup { mixing_engine: true, ..Default::default() }.odds(&b));
        assert_eq!(low.freezer_secs_per_load(&b), 3600.0);
        assert_eq!(low.fits(&b), LabFits { mixing_engine: true, thermometer: false, converter: false, evaporator: false, refrigerant: false });
        // Tier II adds the thermometer and the evaporator.
        let mid = all(2, 2);
        assert!(mid.odds(&b)[2] > low.odds(&b)[2] && mid.odds(&b)[2] < all(3, 3).odds(&b)[2]);
        assert!((mid.freezer_secs_per_load(&b) - 3600.0 / 1.117).abs() < 1e-6);
        // Tier III takes everything.
        assert!((all(3, 3).freezer_secs_per_load(&b) - 3600.0 / 1.247).abs() < 1e-6);
    }

    #[test]
    fn empty_batch_is_all_zero() {
        let s = LabSetup { regular_reagents: 0, ..Default::default() }.summary(&Balance::default());
        assert_eq!(s.units, 0);
        assert_eq!(s.per_hour, 0.0);
    }
}
