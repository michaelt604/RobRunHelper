//! Every game number the app relies on, in one place.
//!
//! Rob Run does not ship its balance numbers in the game files (they look
//! server-side), so these come from the in-game upgrade descriptions and
//! community sources. Each field says how sure we are. `Balance` is
//! serialisable so corrected numbers can be shipped as data, without a code
//! change.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Balance {
    // ---- Grow room ----
    /// Minutes for a bush to grow with no upgrades. Community figure (1.0 h), not measured.
    pub grow_base_min: f64,
    /// Growth speed bonuses from the in-game upgrade text.
    pub fan_bonus: f64,
    pub water_pump_bonus: f64,
    pub uv_lamp_bonus: f64,
    /// Bags harvested per bush. Community figure ("about 3").
    pub bags_per_bush: f64,
    /// Sale value of one bag, by bush rarity: uncommon, epic, legendary.
    pub bag_value: [f64; 3],
    /// Value of a planted bush for jail time, by rarity. ASSUMPTION carried over from the mockup.
    pub bush_value: [f64; 3],
    /// Pots on one grow table. ASSUMPTION carried over from the mockup.
    pub pots_per_table: usize,

    // ---- Chem lab ----
    /// Concentrate made from one reagent, by reactor tier.
    pub concentrate_per_reagent: [u32; 3],
    /// Seconds to cook one reagent, by reactor tier: 4 cycles of 900 s, 6 of 530 s, 8 of 337 s, one
    /// concentrate per cycle. From mined game data (robrunmap.wiki, robruncompanion.com, timesaver.gg
    /// agree); not measured by us.
    pub reactor_secs_per_reagent: [f64; 3],
    /// Freezer slots by freezer tier.
    pub freezer_slots: [u32; 3],
    /// Minutes to freeze one load with no upgrades, same at every tier. The game shows no
    /// freezer timer; players measure about 30 minutes (robruncompanion.com, wipeplanner.online).
    /// The game data's 360 s is one freezer step, not a whole load. Not measured by us yet.
    pub freezer_base_min: f64,
    /// Freezer speed bonuses from the in-game upgrade text.
    pub evaporator_bonus: f64,
    pub refrigerant_bonus: f64,
    /// Lowest reactor tier that takes each add-on: engine, thermometer, converter.
    /// ASSUMPTION: an add-on needs a machine of at least its own shop tier (I, II, III).
    /// The game files do not say which machine tier has which slots.
    pub reactor_addon_min_tier: [u8; 3],
    /// Lowest freezer tier that takes each upgrade: evaporator, refrigerant. Same ASSUMPTION
    /// (the evaporator is a tier II item, the refrigerant tier III).
    pub freezer_upgrade_min_tier: [u8; 2],
    /// Odds in percent for uncommon, epic, legendary concentrate from one REGULAR reagent
    /// (Reagent Canister, an uncommon item) in a reactor with no add-ons. Community guess
    /// (robruncompanion.com), not measured.
    pub base_odds: [f64; 3],
    /// What a Quality Reagent (an epic item) does to the odds: it multiplies the epic and
    /// legendary weights of `base_odds`. Every guide only says quality reagents "give better
    /// crystals"; nobody publishes numbers. ESTIMATE: 2.8x / 7x turns 70/25/5 into 40/40/20.
    pub quality_weight: [f64; 2],
    /// What each reactor add-on does: multiplies the (epic, legendary) weights, so odds can
    /// never go negative or past 100. The game only says "slightly", "noticeably" and
    /// "greatly" better. ESTIMATES, sized so that a tier III reactor with all three on turns
    /// regular reagents into about 21/47/34: what Michael's Player.log showed on 2026-12-12
    /// (38 concentrates taken out of his reactor: 8 uncommon, 18 epic, 13 legendary; which
    /// reagents went in is not logged). The app counts the player's own results to check this.
    pub mixing_engine_weight: [f64; 2],
    pub thermometer_weight: [f64; 2],
    pub converter_weight: [f64; 2],
    /// Raw sale value of a regular and a quality reagent at the Smuggler (Notoriety 1,
    /// several guides agree), to compare against cooking it.
    pub reagent_value: [f64; 2],
    /// Value of one concentrate / one crystal, by rarity.
    pub concentrate_value: [f64; 3],
    pub crystal_value: [f64; 3],
    /// Powder made from one crystal and its value by rarity.
    pub powder_per_crystal: f64,
    pub powder_value: [f64; 3],

    // ---- Jail time (community model, robruncalc.com) ----
    pub jail_dollars_per_year: f64,
    pub jail_cap_years: u32,
    /// Share of property, land, cars and fuses that counts.
    pub jail_asset_share: f64,

    // ---- Raids (community figures; Kefir publishes none) ----
    /// Defense one decoder removes: uncommon, epic, legendary. Item text says "breaching 1"
    /// for the uncommon (wikily.gg); 3 and 5 agree across timesaver.gg, gamerch and keengamer.
    pub decoder_breach: [u32; 3],
    /// Seconds to use one decoder at a panel. Seen on video (timesaver.gg).
    pub decoder_secs: u32,
    /// Base prices of the decoders, only used to spend cheaper ones first on a tie (gamerch).
    pub decoder_price: [u32; 3],
    /// Defense one fuse adds: uncommon, epic, legendary. Community figures.
    pub fuse_defense: [u32; 3],
    /// Buildings and fences with a security panel. Base defense and fuse slots are
    /// community figures (timesaver.gg decoders tool, gamerch raid page); only the Trailer,
    /// Small House and Workshop bases are seen on video. Car Garage (4 or 3) and Warehouse
    /// (10 or 5) are disputed; the larger figure is used. Fuse slots are worked back from the
    /// sites' "max defense" (base + 5 per slot). The Farm Fence has no panel; the Helipad
    /// and the Crypto Farm Warehouse are left out until their numbers are known.
    pub raid_targets: Vec<crate::raid::RaidTargetDef>,
}

impl Default for Balance {
    fn default() -> Self {
        Self {
            grow_base_min: 60.0,
            fan_bonus: 0.12,
            water_pump_bonus: 0.14,
            uv_lamp_bonus: 0.24,
            bags_per_bush: 3.0,
            bag_value: [4_000.0, 6_000.0, 8_000.0],
            bush_value: [30_000.0, 45_000.0, 60_000.0],
            pots_per_table: 6,
            concentrate_per_reagent: [4, 6, 8],
            reactor_secs_per_reagent: [3600.0, 3180.0, 2696.0],
            freezer_slots: [4, 6, 8],
            freezer_base_min: 30.0,
            evaporator_bonus: 0.117,
            refrigerant_bonus: 0.13,
            reactor_addon_min_tier: [1, 2, 3],
            freezer_upgrade_min_tier: [2, 3],
            base_odds: [70.0, 25.0, 5.0],
            quality_weight: [2.8, 7.0],
            mixing_engine_weight: [1.4, 1.8],
            thermometer_weight: [1.9, 3.5],
            converter_weight: [2.35, 3.6],
            reagent_value: [20_000.0, 30_000.0],
            concentrate_value: [10_000.0, 15_000.0, 25_000.0],
            crystal_value: [30_000.0, 45_000.0, 75_000.0],
            powder_per_crystal: 10.0,
            powder_value: [1_000.0, 2_000.0, 4_000.0],
            jail_dollars_per_year: 500_000.0,
            jail_cap_years: 40,
            jail_asset_share: 0.4,
            decoder_breach: [1, 3, 5],
            decoder_secs: 12,
            decoder_price: [2_500, 12_500, 100_000],
            fuse_defense: [1, 3, 5],
            raid_targets: crate::raid::default_targets(),
        }
    }
}
