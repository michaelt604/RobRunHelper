use crate::Balance;
use serde::{Deserialize, Serialize};

/// Rarity of a planted bush. Bushes only come in three rarities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bush {
    Uncommon,
    Epic,
    Legendary,
}

impl Bush {
    fn idx(self) -> usize {
        self as usize
    }
}

/// One grow table: its pots and its own three upgrades.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GrowTable {
    /// One entry per pot; `None` is an empty pot.
    pub pots: Vec<Option<Bush>>,
    pub fan: bool,
    pub water_pump: bool,
    pub uv_lamp: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TableSummary {
    pub bushes: usize,
    /// Seconds from harvest to the next harvest.
    pub grow_secs: f64,
    pub harvest_value: f64,
    pub per_hour: f64,
    /// Value of the planted bushes (counts towards jail time).
    pub bush_value: f64,
}

/// One grow room: its tables and the time its single timer runs.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RoomSummary {
    pub id: u32,
    pub tables: Vec<TableSummary>,
    /// Seconds from a harvest until the whole room is ready again.
    pub grow_secs: f64,
    pub bushes: usize,
    pub harvest_value: f64,
    pub per_hour: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GrowSummary {
    pub rooms: Vec<RoomSummary>,
    pub bushes: usize,
    pub harvest_value: f64,
    pub per_hour: f64,
    pub bush_value: f64,
}

impl GrowTable {
    pub fn empty(b: &Balance) -> Self {
        Self { pots: vec![None; b.pots_per_table], ..Default::default() }
    }

    /// Total growth time cut. The three upgrades add up (12% + 14% + 24% = 50%).
    pub fn bonus(&self, b: &Balance) -> f64 {
        let mut s = 0.0;
        if self.fan {
            s += b.fan_bonus;
        }
        if self.water_pump {
            s += b.water_pump_bonus;
        }
        if self.uv_lamp {
            s += b.uv_lamp_bonus;
        }
        s
    }

    /// Each upgrade takes its percentage off the base time: every upgrade fitted is
    /// 60 min x (1 - 0.50) = 30 min, which Michael confirmed in game (2026-12-15).
    /// Partial sets follow the same rule (e.g. UV Lamp alone: 60 x 0.76 = 45.6 min),
    /// not confirmed in game.
    pub fn grow_secs(&self, b: &Balance) -> f64 {
        b.grow_base_min * 60.0 * (1.0 - self.bonus(b)).max(0.05)
    }

    pub fn summary(&self, b: &Balance) -> TableSummary {
        let planted: Vec<Bush> = self.pots.iter().flatten().copied().collect();
        let harvest_value: f64 = planted.iter().map(|p| b.bags_per_bush * b.bag_value[p.idx()]).sum();
        let grow_secs = self.grow_secs(b);
        TableSummary {
            bushes: planted.len(),
            grow_secs,
            harvest_value,
            per_hour: harvest_value * 3600.0 / grow_secs,
            bush_value: planted.iter().map(|p| b.bush_value[p.idx()]).sum(),
        }
    }
}

/// Time from a harvest until a whole grow room is ready again: the slowest table that
/// has bushes (tables can have different upgrades). ASSUMPTION: "ready" means every
/// planted table is ready, not just the fastest one. With nothing planted, the slowest
/// table; with no tables at all (a party member's room), the base time.
pub fn room_secs(tables: &[GrowTable], b: &Balance) -> f64 {
    let slowest = |planted_only: bool| {
        tables
            .iter()
            .filter(|t| !planted_only || t.pots.iter().any(Option::is_some))
            .map(|t| t.grow_secs(b))
            .fold(None, |acc: Option<f64>, s| Some(acc.map_or(s, |a| a.max(s))))
    };
    slowest(true).or_else(|| slowest(false)).unwrap_or(b.grow_base_min * 60.0)
}

pub fn summarize_room(id: u32, tables: &[GrowTable], b: &Balance) -> RoomSummary {
    let t: Vec<TableSummary> = tables.iter().map(|t| t.summary(b)).collect();
    RoomSummary {
        id,
        grow_secs: room_secs(tables, b),
        bushes: t.iter().map(|x| x.bushes).sum(),
        harvest_value: t.iter().map(|x| x.harvest_value).sum(),
        per_hour: t.iter().map(|x| x.per_hour).sum(),
        tables: t,
    }
}

/// Sums every grow room. `rooms` pairs each room's id with its tables.
pub fn summarize<'a>(rooms: impl IntoIterator<Item = (u32, &'a [GrowTable])>, b: &Balance) -> GrowSummary {
    let mut bush_value = 0.0;
    let rooms: Vec<RoomSummary> = rooms
        .into_iter()
        .map(|(id, tables)| {
            bush_value += tables.iter().map(|t| t.summary(b).bush_value).sum::<f64>();
            summarize_room(id, tables, b)
        })
        .collect();
    GrowSummary {
        bushes: rooms.iter().map(|x| x.bushes).sum(),
        harvest_value: rooms.iter().map(|x| x.harvest_value).sum(),
        per_hour: rooms.iter().map(|x| x.per_hour).sum(),
        bush_value,
        rooms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_upgrades_halve_the_grow_time_to_30_minutes() {
        let b = Balance::default();
        let mut t = GrowTable::empty(&b);
        assert_eq!(t.grow_secs(&b), 3600.0);
        t.fan = true;
        t.water_pump = true;
        t.uv_lamp = true;
        assert!((t.grow_secs(&b) - 1800.0).abs() < 1e-6);
        t.fan = false;
        t.water_pump = false;
        assert!((t.grow_secs(&b) - 3600.0 * 0.76).abs() < 1e-6);
    }

    #[test]
    fn harvest_value_counts_three_bags_per_bush() {
        let b = Balance::default();
        let mut t = GrowTable::empty(&b);
        t.pots[0] = Some(Bush::Uncommon);
        t.pots[1] = Some(Bush::Legendary);
        let s = t.summary(&b);
        assert_eq!(s.bushes, 2);
        assert_eq!(s.harvest_value, 3.0 * 4000.0 + 3.0 * 8000.0);
        assert_eq!(s.per_hour, s.harvest_value); // 1 hour base
        assert_eq!(s.bush_value, 90_000.0);
    }
}
