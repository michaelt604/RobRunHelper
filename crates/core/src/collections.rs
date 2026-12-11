//! The collection sets: which items make up each set on the Collection Table.
//!
//! The list comes from a community guide (games.gg) and was linked to the
//! game's own item ids through the game's English item names. The game does
//! not ship the set recipes in its files, so this list can go out of date
//! when the game changes its sets.

use crate::stock::Stock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Basic,
    Additional,
    Special,
    Top,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SetItem {
    /// The game's item id, such as `condoms_5`.
    pub id: String,
    /// English name as shown in game.
    pub name: String,
    pub qty: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CollectionSet {
    pub tier: Tier,
    pub items: Vec<SetItem>,
}

pub fn collection_sets() -> Vec<CollectionSet> {
    serde_json::from_str(include_str!("../data/collection_sets.json")).expect("built-in collection list is valid")
}

/// Ids of every item that is part of at least one set.
pub fn collection_item_ids() -> HashSet<String> {
    collection_sets().into_iter().flat_map(|s| s.items).map(|i| i.id).collect()
}

/// How far along one item of a set is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItemProgress {
    pub id: String,
    pub name: String,
    pub need: u32,
    pub have: u32,
    /// The containers it was last seen in, the one holding most first.
    pub places: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SetProgress {
    /// The set's place in the built-in list, which is how a hidden set is remembered.
    pub index: usize,
    pub tier: Tier,
    /// Hidden by the player, on its own or with its whole tier: left out of the peek,
    /// and its items get no box unless a set still shown needs them.
    pub hidden: bool,
    pub items: Vec<ItemProgress>,
    /// How many times the whole set can be packed from what was seen.
    pub packs: u32,
    /// How many of its items there are too few of.
    pub missing: u32,
}

/// Which sets the player has hidden, from Settings.
pub trait Hidden {
    fn is_hidden(&self, index: usize, tier: Tier) -> bool;
}

impl Hidden for crate::state::Settings {
    fn is_hidden(&self, index: usize, tier: Tier) -> bool {
        self.hidden_tiers.contains(&tier) || self.hidden_sets.contains(&(index as u32))
    }
}

/// Nothing hidden.
impl Hidden for () {
    fn is_hidden(&self, _: usize, _: Tier) -> bool {
        false
    }
}

/// Ids of the items that get a box: those in at least one set the player has not hidden.
pub fn boxed_item_ids(hidden: &impl Hidden) -> HashSet<String> {
    collection_sets().into_iter().enumerate().filter(|(n, s)| !hidden.is_hidden(*n, s.tier)).flat_map(|(_, s)| s.items).map(|i| i.id).collect()
}

/// Every set with what the remembered containers hold towards it, closest to complete
/// first: sets that can be packed (most packs first), then by how few items are missing,
/// then by how much of the needed amount is there.
///
/// Each set is counted on its own, so two sets that need the same item both count it.
pub fn set_progress(stock: &Stock, hidden: &impl Hidden) -> Vec<SetProgress> {
    // item id -> (container label, how many), per container.
    let mut held: BTreeMap<&str, Vec<(String, u32)>> = BTreeMap::new();
    for c in &stock.containers {
        let label = stock.label(c.id);
        for (id, n) in c.totals() {
            held.entry(id).or_default().push((label.clone(), n));
        }
    }
    let mut out: Vec<(f32, SetProgress)> = collection_sets()
        .into_iter()
        .enumerate()
        .map(|(index, set)| {
            let items: Vec<ItemProgress> = set
                .items
                .into_iter()
                .map(|i| {
                    let mut places = held.get(i.id.as_str()).cloned().unwrap_or_default();
                    places.sort_by_key(|p| std::cmp::Reverse(p.1));
                    ItemProgress { have: places.iter().map(|p| p.1).sum(), places: places.into_iter().map(|p| p.0).collect(), id: i.id, name: i.name, need: i.qty }
                })
                .collect();
            let packs = items.iter().map(|i| i.have / i.need.max(1)).min().unwrap_or(0);
            let missing = items.iter().filter(|i| i.have < i.need).count() as u32;
            let share = items.iter().map(|i| i.have.min(i.need) as f32 / i.need.max(1) as f32).sum::<f32>() / items.len().max(1) as f32;
            (share, SetProgress { index, hidden: hidden.is_hidden(index, set.tier), tier: set.tier, items, packs, missing })
        })
        .collect();
    out.sort_by(|a, b| b.1.packs.cmp(&a.1.packs).then(a.1.missing.cmp(&b.1.missing)).then(b.0.total_cmp(&a.0)));
    out.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_list_has_all_34_sets() {
        let sets = collection_sets();
        assert_eq!(sets.len(), 34);
        let count = |t| sets.iter().filter(|s| s.tier == t).count();
        assert_eq!((count(Tier::Basic), count(Tier::Additional), count(Tier::Special), count(Tier::Top)), (7, 7, 10, 10));
        assert!(sets.iter().all(|s| (3..=4).contains(&s.items.len()) && s.items.iter().all(|i| !i.id.is_empty() && i.qty >= 1)));
        assert_eq!(collection_item_ids().len(), 108);
    }

    #[test]
    fn hidden_tiers_and_sets_lose_their_boxes_unless_a_shown_set_needs_the_item() {
        let sets = collection_sets();
        let mut s = crate::state::Settings { hidden_tiers: Vec::new(), ..Default::default() };
        assert_eq!(boxed_item_ids(&s), collection_item_ids());
        s.hidden_tiers = vec![Tier::Basic, Tier::Additional];
        let boxed = boxed_item_ids(&s);
        for (n, set) in sets.iter().enumerate() {
            for i in &set.items {
                let elsewhere = sets.iter().enumerate().any(|(m, o)| m != n && !s.hidden_tiers.contains(&o.tier) && o.items.iter().any(|x| x.id == i.id));
                let shown = !s.hidden_tiers.contains(&set.tier);
                assert_eq!(boxed.contains(&i.id), shown || elsewhere, "{}", i.id);
            }
        }
        s.hidden_tiers.clear();
        s.hidden_sets = vec![0];
        let progress = set_progress(&Stock::default(), &s);
        assert_eq!(progress.iter().filter(|p| p.hidden).map(|p| p.index).collect::<Vec<_>>(), vec![0]);
        assert!(!boxed_item_ids(&s).contains("alcohol_8"));
    }
}
