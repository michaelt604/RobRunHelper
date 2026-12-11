use serde::{Deserialize, Serialize};

/// Item rarity as shown by the slot background colour in the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rarity {
    /// Grey / white slot.
    Common,
    /// Green slot.
    Uncommon,
    /// Purple slot.
    Epic,
    /// Gold slot.
    Legendary,
}

impl Rarity {
    pub const ALL: [Rarity; 4] = [Rarity::Common, Rarity::Uncommon, Rarity::Epic, Rarity::Legendary];

    /// Highlight colour as 0xRRGGBB.
    pub fn color(self) -> u32 {
        match self {
            Rarity::Common => 0xECEBE6,
            Rarity::Uncommon => 0x60DC80,
            Rarity::Epic => 0xC48CFF,
            Rarity::Legendary => 0xFFBE32,
        }
    }
}

/// Which rarities get a highlight box. Common (white) items never get one, and uncommon
/// (green) ones only when switched on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RarityFilter {
    pub uncommon: bool,
    pub epic: bool,
    pub legendary: bool,
}

impl Default for RarityFilter {
    fn default() -> Self {
        Self { uncommon: false, epic: true, legendary: true }
    }
}

impl RarityFilter {
    pub fn allows(&self, r: Rarity) -> bool {
        match r {
            Rarity::Common => false,
            Rarity::Uncommon => self.uncommon,
            Rarity::Epic => self.epic,
            Rarity::Legendary => self.legendary,
        }
    }
}
