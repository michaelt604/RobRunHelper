//! Remembers which items were seen in which container, so set progress can be counted
//! across everything the player owns.
//!
//! Nothing here reads the game's memory or files. Each time the item recogniser looks at an
//! open inventory, the tiles it named are filed under the container that is open:
//!
//! * The game log says what kind of container was just used (a storage on the plot, a car
//!   trunk), but not which one. Containers of one kind are told apart by what is in them:
//!   a view that mostly matches a remembered container is that container.
//! * A container shows only some of its rows at a time. Rows are remembered by position,
//!   and a new view is lined up against them, so scrolling never counts an item twice and
//!   rows that were not looked at this time keep what they held last time.

use crate::grid::Rect;
use crate::vision::{Detection, GAP_RATIO};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContainerKind {
    Bag,
    /// `plot_container_small` in the game log.
    Storage,
    /// `plot_container_big`.
    BigStorage,
    /// `hint_targetname_trunk`.
    Trunk,
}

impl ContainerKind {
    pub fn label(self) -> &'static str {
        match self {
            ContainerKind::Bag => "Bag",
            ContainerKind::Storage => "Storage",
            ContainerKind::BigStorage => "Large storage",
            ContainerKind::Trunk => "Car trunk",
        }
    }

    /// The kind of container a `Use target:` log line opens, if it is one the player keeps things in.
    pub fn from_log_line(line: &str) -> Option<Self> {
        let rest = line.split_once("Use target: ")?.1;
        let (target, provider) = rest.split_once(" via ")?;
        match (target.trim(), provider.trim()) {
            ("plot_container_big", _) => Some(ContainerKind::BigStorage),
            (_, "PlotContainerTargetProvider") => Some(ContainerKind::Storage),
            (_, "CarTrunkTargetProvider") => Some(ContainerKind::Trunk),
            _ => None,
        }
    }
}

/// One tile as remembered: where in its row, what it is and how many.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub col: u8,
    /// The item id, or `?` for a tile that could not be named.
    pub item: String,
    pub count: u32,
}

type Row = Vec<Cell>;

/// The tiles of one grid as seen in one look, top row first. Empty rows are kept.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PanelView {
    pub rows: Vec<Row>,
}

impl PanelView {
    fn is_empty(&self) -> bool {
        self.rows.iter().all(|r| r.is_empty())
    }
}

/// Splits what one look found into its grids, left to right. Narrow groups of tiles (the
/// equipment column, say) are left out: a container or the bag is at least four slots wide.
pub fn panels(d: &Detection) -> Vec<PanelView> {
    let pitch = d.slot as f64 * (1.0 + GAP_RATIO);
    let mut out = Vec::new();
    for (x0, x1, y0, y1) in panel_bounds(d) {
        let row_count = (((y1 - y0) as f64 / pitch).round() as usize).clamp(1, 64);
        let mut rows = vec![Row::new(); row_count];
        let inside = |r: &Rect| r.x >= x0 && r.x < x1 && r.y >= y0 && r.y < y1;
        let place = |r: &Rect| (((r.x - x0) as f64 / pitch).round() as u8, (((r.y - y0) as f64 / pitch).round() as usize).min(row_count - 1));
        for i in d.items.iter().filter(|i| inside(&i.rect)) {
            let (col, row) = place(&i.rect);
            rows[row].push(Cell { col, item: i.id.clone(), count: i.count.unwrap_or(1) });
        }
        for u in d.unsure.iter().filter(|u| inside(&u.rect)) {
            let (col, row) = place(&u.rect);
            rows[row].push(Cell { col, item: "?".into(), count: 1 });
        }
        for r in &mut rows {
            r.sort_by_key(|c| c.col);
        }
        out.push(PanelView { rows });
    }
    out
}

/// Where the bag grid starts on screen (its left edge): the rightmost wide grid. On the
/// collection table's screen everything left of it is the table, whose pictures show what
/// the offered set needs, not items the player holds.
pub fn bag_left(d: &Detection) -> Option<i32> {
    panel_bounds(d).last().map(|b| b.0)
}

/// The wide grids of one look, left to right, as (left, right, top, bottom).
fn panel_bounds(d: &Detection) -> Vec<(i32, i32, i32, i32)> {
    if !d.inventory_open || d.slot < 8.0 || d.grid.is_empty() {
        return Vec::new();
    }
    let slot = d.slot as f64;
    let pitch = slot * (1.0 + GAP_RATIO);
    let mut tiles: Vec<Rect> = d.grid.clone();
    tiles.sort_by_key(|r| r.x);
    let mut groups: Vec<Vec<Rect>> = Vec::new();
    let mut right = i32::MIN;
    for t in tiles {
        if groups.is_empty() || (t.x - right) as f64 > 0.3 * slot {
            groups.push(Vec::new());
        }
        right = right.max(t.x + t.w);
        groups.last_mut().expect("just pushed").push(t);
    }
    groups
        .iter()
        .map(|g| {
            let (x0, x1) = (g.iter().map(|r| r.x).min().unwrap_or(0), g.iter().map(|r| r.x + r.w).max().unwrap_or(0));
            let (y0, y1) = (g.iter().map(|r| r.y).min().unwrap_or(0), g.iter().map(|r| r.y + r.h).max().unwrap_or(0));
            (x0, x1, y0, y1)
        })
        .filter(|(x0, x1, _, _)| ((x1 - x0) as f64) >= 3.5 * pitch)
        .collect()
}

/// How two rows compare, going by what is where (counts change too easily to count).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fit {
    /// Both hold tiles and one holds everything the other does: a tile cut off by the edge
    /// of the list is missing from one of them.
    Same,
    /// At least one is empty: says nothing either way.
    Blank,
    Differs,
}

fn fit(a: &Row, b: &Row) -> Fit {
    if a.is_empty() || b.is_empty() {
        return Fit::Blank;
    }
    let (small, big) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    // A tile cut off by the edge is often seen but not named, so an unnamed tile fits any.
    if small.iter().all(|c| big.iter().any(|o| o.col == c.col && (o.item == c.item || o.item == "?" || c.item == "?"))) {
        Fit::Same
    } else {
        Fit::Differs
    }
}

/// A container the app has seen the inside of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Container {
    pub id: u32,
    pub kind: ContainerKind,
    /// A name the player gave it; empty for the default ("Storage 2").
    #[serde(default)]
    pub name: String,
    /// When it was last looked into.
    pub seen_ms: u64,
    /// Its rows by position from the top.
    pub rows: BTreeMap<i32, Row>,
    /// Which remembered row is at the top of the list right now. Not saved: a container
    /// opens scrolled to the top.
    #[serde(skip)]
    top: i32,
}

impl Container {
    /// How many things it holds, named or not.
    pub fn held(&self) -> u32 {
        self.rows.values().flatten().map(|c| c.count).sum()
    }

    /// How many of each item it holds.
    pub fn totals(&self) -> BTreeMap<&str, u32> {
        let mut out = BTreeMap::new();
        for c in self.rows.values().flatten().filter(|c| c.item != "?") {
            *out.entry(c.item.as_str()).or_insert(0) += c.count;
        }
        out
    }

    /// (rows that agree, rows that differ) if `view`'s top row were row `top`.
    fn agreement(&self, view: &PanelView, top: i32) -> (u32, u32) {
        let (mut same, mut differs) = (0, 0);
        for (i, row) in view.rows.iter().enumerate() {
            match self.rows.get(&(top + i as i32)).map(|known| fit(known, row)) {
                Some(Fit::Same) => same += 1,
                Some(Fit::Differs) => differs += 1,
                _ => {}
            }
        }
        (same, differs)
    }

    /// How much a view of a container that just opened (so it shows the top of the list)
    /// looks like this one, from 0 to 1: tiles in the same place holding the same item,
    /// over the tiles either of them has there. Whole rows are not compared, because one
    /// shared item (a stack of ammo in the first slot, say) would make two different
    /// storages look the same. Unnamed tiles fit any item, but at least one named item
    /// must agree unless neither side has any.
    /// The game may also open a container where it was last scrolled to, so every place
    /// in the remembered list is tried. Returns the likeness and the row at the top.
    fn likeness(&self, view: &PanelView) -> (f32, i32) {
        let lowest = self.rows.keys().next().copied().unwrap_or(0);
        let highest = self.rows.keys().next_back().copied().unwrap_or(0);
        let mut best = (self.likeness_at(view, 0, 1), 0);
        // Away from the top, a lone item lining up by chance is too likely: two must agree.
        for top in (lowest - view.rows.len() as i32 + 1)..=highest {
            let l = self.likeness_at(view, top, 2);
            if l > best.0 {
                best = (l, top);
            }
        }
        best
    }

    fn likeness_at(&self, view: &PanelView, top: i32, min_named: u32) -> f32 {
        let (mut matched, mut named_matched, mut mine, mut theirs, mut named) = (0u32, 0u32, 0u32, 0u32, 0u32);
        for (i, row) in view.rows.iter().enumerate() {
            let known = self.rows.get(&(top + i as i32));
            mine += known.map_or(0, |k| k.len() as u32);
            theirs += row.len() as u32;
            named += known.map_or(0, |k| k.iter().filter(|c| c.item != "?").count() as u32);
            named += row.iter().filter(|c| c.item != "?").count() as u32;
            for c in row {
                if let Some(k) = known.and_then(|k| k.iter().find(|k| k.col == c.col)) {
                    if k.item == c.item && c.item != "?" {
                        matched += 1;
                        named_matched += 1;
                    } else if k.item == "?" || c.item == "?" {
                        matched += 1;
                    }
                }
            }
        }
        if matched == 0 || (named_matched < min_named.min(named) && named > 0) {
            return 0.0;
        }
        matched as f32 / mine.max(theirs) as f32
    }

    /// Files a view of a container open next to the bag, which has gained `bag_gained`
    /// things since the container was opened.
    fn take_beside_bag(&mut self, view: &PanelView, bag_gained: u32, now_ms: u64) {
        if view.rows.len() >= 3 && view.is_empty() {
            // Nothing in sight: either it was emptied ("Take all") or the list was scrolled
            // to where it holds nothing. Only the first moves things into the bag, so it is
            // forgotten only when the bag grew by about as much as it held.
            if bag_gained > 0 && 2 * bag_gained >= self.held() {
                self.rows.clear();
            }
            self.seen_ms = now_ms;
        } else {
            self.take(view, now_ms);
        }
    }

    /// Files a new view: finds where in the list it sits and replaces those rows.
    fn take(&mut self, view: &PanelView, now_ms: u64) {
        self.seen_ms = now_ms;
        if self.rows.is_empty() {
            self.top = 0;
        } else {
            let lowest = self.rows.keys().next().copied().unwrap_or(0);
            let highest = self.rows.keys().next_back().copied().unwrap_or(0);
            let reach = (highest - lowest + 1).max(view.rows.len() as i32) + 2;
            // Nearest position first where nothing contradicts; failing that, the position
            // that agrees best (an item was moved); failing that, below everything known.
            let mut exact = None;
            let mut best: Option<(i32, i32)> = None;
            for step in 0..=2 * reach {
                let d = if step % 2 == 0 { step / 2 } else { -(step + 1) / 2 };
                let (same, differs) = self.agreement(view, self.top + d);
                if same >= 1 && differs == 0 {
                    exact = Some(d);
                    break;
                }
                let score = same as i32 - 2 * differs as i32;
                if same >= 1 && score > 0 && best.is_none_or(|(_, s)| score > s) {
                    best = Some((d, score));
                }
            }
            self.top = match exact.or(best.map(|(d, _)| d)) {
                Some(d) => self.top + d,
                // Still at the same place and everything in view changed, or nothing known is in view.
                None if self.agreement(view, self.top) != (0, 0) => self.top,
                None => highest + 2,
            };
        }
        let last = view.rows.len().saturating_sub(1);
        for (i, row) in view.rows.iter().enumerate() {
            let at = self.top + i as i32;
            // At the edge of the list a tile may be cut off, and then it is missed or not
            // named: what was known about the row fills in what this view lacks.
            let edge = i == 0 || i == last;
            let mut row = row.clone();
            if let (true, Some(known)) = (edge, self.rows.get(&at).filter(|known| fit(known, &row) == Fit::Same)) {
                for k in known {
                    match row.iter_mut().find(|c| c.col == k.col) {
                        Some(c) if c.item == "?" => *c = k.clone(),
                        Some(_) => {}
                        None => row.push(k.clone()),
                    }
                }
                row.sort_by_key(|c| c.col);
            }
            if row.is_empty() {
                self.rows.remove(&at);
            } else {
                self.rows.insert(at, row);
            }
        }
    }
}

/// Everything remembered about what is where.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stock {
    pub containers: Vec<Container>,
    next_id: u32,
    /// The kind of container the player last used, and when. Not saved.
    #[serde(skip)]
    last_use: Option<(ContainerKind, u64)>,
    /// True while the player is in a settlement. Trunks and storages opened elsewhere
    /// (a stolen car, say) are not theirs to count.
    #[serde(skip)]
    in_settlement: bool,
    /// The inventory on screen right now.
    #[serde(skip)]
    open: Option<Open>,
}

/// An inventory that is on screen: which remembered containers its grids are.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Open {
    bag: Option<u32>,
    /// The kind of container on the left, when a container use opened this inventory.
    left_kind: Option<ContainerKind>,
    left: Option<u32>,
    /// How many things the bag held at the first look, to tell "Take all" from scrolling.
    bag_start: Option<u32>,
}

/// A container use counts for an inventory that opens within this long after it.
const USE_TO_OPEN_MS: u64 = 8_000;
/// Most containers remembered; the one not seen for longest makes room.
pub const MAX_CONTAINERS: usize = 24;
/// How alike (`Container::likeness`) a view and a remembered container must be to be the same one.
const SAME_CONTAINER: f32 = 0.5;

impl Stock {
    /// A map finished loading: `settlement` says whether it is a settlement.
    pub fn on_map_loaded(&mut self, settlement: bool) {
        self.in_settlement = settlement;
        self.last_use = None;
        self.open = None;
    }

    /// Takes one line of the game's log: map loads say whether the player is in a
    /// settlement, and `Use target` lines say which kind of container was opened, if any.
    pub fn on_log_line(&mut self, line: &str, now_ms: u64) {
        if let Some(role) = line.split_once("Init role: ").map(|p| p.1.trim()) {
            self.on_map_loaded(role == "settler");
        } else if let Some(kind) = ContainerKind::from_log_line(line) {
            self.on_container_used(kind, now_ms);
        } else if line.contains("Use target: ") {
            // Something else was used since (a trader, a loot spot): the grid on the left
            // of the next inventory is not the player's container.
            self.last_use = None;
        }
    }

    /// The player used a container of this kind.
    pub fn on_container_used(&mut self, kind: ContainerKind, now_ms: u64) {
        self.last_use = Some((kind, now_ms));
        // Going straight from one container to the next without the grids leaving the screen.
        self.open = None;
    }

    /// The inventory left the screen.
    pub fn on_closed(&mut self) {
        self.open = None;
    }

    /// Files what one complete look at an open inventory found. Returns true when what is
    /// remembered changed (the time a container was last seen does not count).
    pub fn on_look(&mut self, d: &Detection, now_ms: u64) -> bool {
        if !d.inventory_open {
            self.on_closed();
            return false;
        }
        if !d.complete {
            return false;
        }
        let views = panels(d);
        let Some(bag_view) = views.last() else { return false };
        let contents = |s: &Self| s.containers.iter().map(|c| (c.id, c.rows.clone())).collect::<Vec<_>>();
        let before = contents(self);
        let mut open = self.open.unwrap_or_else(|| Open {
            bag: None,
            left_kind: self.last_use.filter(|(_, at)| self.in_settlement && now_ms.saturating_sub(*at) <= USE_TO_OPEN_MS).map(|(k, _)| k),
            left: None,
            bag_start: None,
        });
        // A container that was empty when opened gets its entry once something is put in.
        if open.bag.is_none() {
            open.bag = self.resolve(ContainerKind::Bag, bag_view);
        }
        if let (None, Some(kind), true) = (open.left, open.left_kind, views.len() >= 2) {
            open.left = self.resolve(kind, &views[0]);
        }
        let mut bag_now = None;
        if let Some(c) = open.bag.and_then(|id| self.containers.iter_mut().find(|c| c.id == id)) {
            c.take(bag_view, now_ms);
            bag_now = Some(c.held());
        }
        let bag_start = *open.bag_start.get_or_insert(bag_now.unwrap_or(0));
        self.open = Some(open);
        if let (Some(id), true) = (open.left, views.len() >= 2) {
            if let Some(c) = self.containers.iter_mut().find(|c| c.id == id) {
                c.take_beside_bag(&views[0], bag_now.unwrap_or(0).saturating_sub(bag_start), now_ms);
            }
        }
        // Nothing is kept for a container with nothing in it.
        self.containers.retain(|c| !c.rows.is_empty());
        contents(self) != before
    }

    /// The remembered container this view belongs to, or a new one. `None` for an empty
    /// view of a container not seen before.
    fn resolve(&mut self, kind: ContainerKind, view: &PanelView) -> Option<u32> {
        if kind == ContainerKind::Bag {
            if let Some(c) = self.containers.iter_mut().find(|c| c.kind == kind) {
                c.top = 0;
                return Some(c.id);
            }
        } else {
            let mut best: Option<(u32, f32, i32)> = None;
            for c in self.containers.iter().filter(|c| c.kind == kind) {
                let (share, top) = c.likeness(view);
                if share >= SAME_CONTAINER && best.is_none_or(|(_, s, _)| share > s) {
                    best = Some((c.id, share, top));
                }
            }
            if let Some((id, _, top)) = best {
                if let Some(c) = self.containers.iter_mut().find(|c| c.id == id) {
                    c.top = top;
                }
                return Some(id);
            }
        }
        if view.is_empty() {
            return None;
        }
        if self.containers.len() >= MAX_CONTAINERS {
            if let Some(oldest) = self.containers.iter().filter(|c| c.kind != ContainerKind::Bag).min_by_key(|c| c.seen_ms).map(|c| c.id) {
                self.containers.retain(|c| c.id != oldest);
            }
        }
        self.next_id = self.next_id.max(self.containers.iter().map(|c| c.id).max().unwrap_or(0)) + 1;
        self.containers.push(Container { id: self.next_id, kind, name: String::new(), seen_ms: 0, rows: BTreeMap::new(), top: 0 });
        Some(self.next_id)
    }

    pub fn forget(&mut self, id: u32) {
        self.containers.retain(|c| c.id != id);
        self.open = None;
    }

    pub fn rename(&mut self, id: u32, name: &str) {
        if let Some(c) = self.containers.iter_mut().find(|c| c.id == id) {
            c.name = name.trim().chars().take(40).collect();
        }
    }

    /// What to call a container: its own name, or its kind with a number when there are several.
    pub fn label(&self, id: u32) -> String {
        let Some(c) = self.containers.iter().find(|c| c.id == id) else { return String::new() };
        if !c.name.is_empty() {
            return c.name.clone();
        }
        let same: Vec<u32> = self.containers.iter().filter(|o| o.kind == c.kind).map(|o| o.id).collect();
        match same.iter().position(|&o| o == id) {
            Some(n) if same.len() > 1 => format!("{} {}", c.kind.label(), n + 1),
            _ => c.kind.label().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bag_is_the_rightmost_wide_grid() {
        // The collection table at 1440p: a 6x3 table grid, the 6-wide bag, and the
        // 2-wide pouch, which is too narrow to count.
        let slot = 99;
        let pitch = |n: i32| (n as f64 * 101.35) as i32;
        let grid = |x: i32, cols: i32, rows: i32| (0..cols).flat_map(move |c| (0..rows).map(move |r| Rect { x: x + pitch(c), y: 360 + pitch(r), w: slot, h: slot }));
        let d = Detection { inventory_open: true, slot: slot as f32, grid: grid(820, 6, 3).chain(grid(1488, 6, 9)).chain(grid(2286, 2, 2)).collect(), ..Detection::default() };
        assert_eq!(bag_left(&d), Some(1488));
        assert_eq!(panels(&d).len(), 2);
        assert_eq!(bag_left(&Detection::default()), None);
    }

    fn row(items: &[(u8, &str, u32)]) -> Row {
        items.iter().map(|&(col, item, count)| Cell { col, item: item.into(), count }).collect()
    }

    fn view(rows: &[&[(u8, &str, u32)]]) -> PanelView {
        PanelView { rows: rows.iter().map(|r| row(r)).collect() }
    }

    fn container() -> Container {
        Container { id: 1, kind: ContainerKind::Storage, name: String::new(), seen_ms: 0, rows: BTreeMap::new(), top: 0 }
    }

    const A: &[(u8, &str, u32)] = &[(0, "ring_5", 1), (1, "alcohol_box_1", 10)];
    const B: &[(u8, &str, u32)] = &[(0, "watch_3", 1)];
    const C: &[(u8, &str, u32)] = &[(2, "alcohol_box_1", 10), (3, "?", 1)];
    const D: &[(u8, &str, u32)] = &[(0, "laptop_6", 1)];
    const E: &[(u8, &str, u32)] = &[(5, "ring_5", 2)];

    #[test]
    fn scrolling_down_and_back_counts_every_item_once() {
        let mut c = container();
        c.take(&view(&[A, B, C]), 1);
        c.take(&view(&[B, C, D]), 2);
        c.take(&view(&[C, D, E]), 3);
        c.take(&view(&[A, B, C]), 4);
        assert_eq!(c.rows.len(), 5);
        let t = c.totals();
        assert_eq!((t["ring_5"], t["alcohol_box_1"], t["watch_3"], t["laptop_6"]), (3, 20, 1, 1));
        assert!(!t.contains_key("?"));
    }

    #[test]
    fn rows_not_looked_at_keep_what_they_held() {
        let mut c = container();
        c.take(&view(&[A, B, C]), 1);
        c.take(&view(&[C, D, E]), 2);
        // Opened again later: only the top is looked at, and one item was taken out of it.
        c.top = 0;
        c.take(&view(&[A, &[], C]), 3);
        let t = c.totals();
        assert_eq!(t.get("watch_3"), None);
        assert_eq!((t["laptop_6"], t["ring_5"]), (1, 3));
    }

    #[test]
    fn a_tile_cut_off_at_the_edge_does_not_remove_it() {
        let mut c = container();
        c.take(&view(&[A, B, C]), 1);
        // Scrolled down two rows; the bottom row is new, the top row lost its unnamed tile to the edge.
        c.take(&view(&[&[(2, "?", 1)], D, E]), 2);
        assert_eq!(c.rows[&2].len(), 2);
        assert_eq!(c.totals()["alcohol_box_1"], 20);
    }

    #[test]
    fn an_emptied_container_is_forgotten() {
        let mut c = container();
        c.take(&view(&[A, B, C]), 1);
        c.take(&view(&[C, D, E]), 2);
        // "Take all": the bag gained what the storage held.
        c.take_beside_bag(&view(&[&[], &[], &[]]), 40, 3);
        assert!(c.rows.is_empty());
    }

    #[test]
    fn scrolling_to_empty_rows_keeps_what_is_above() {
        let mut c = container();
        c.take_beside_bag(&view(&[A, B, C]), 0, 1);
        let before = c.totals().values().sum::<u32>();
        // Scrolled to the bottom of a big storage where nothing is kept.
        c.take_beside_bag(&view(&[&[], &[], &[], &[]]), 0, 2);
        assert_eq!(c.totals().values().sum::<u32>(), before);
        // A single item moved to the bag meanwhile is not a "Take all" either.
        c.take_beside_bag(&view(&[&[], &[], &[], &[]]), 1, 3);
        assert_eq!(c.totals().values().sum::<u32>(), before);
        // And scrolling back up still lines up.
        c.take_beside_bag(&view(&[B, C, D]), 0, 4);
        c.take_beside_bag(&view(&[A, B, C]), 0, 5);
        assert_eq!(c.totals()["ring_5"], 1);
    }

    #[test]
    fn a_storage_opened_where_it_was_scrolled_to_is_known_again() {
        let mut s = Stock::default();
        let first = view(&[A, B, C, D]);
        let a = open(&mut s, ContainerKind::Storage, &first, 1);
        let a2 = open(&mut s, ContainerKind::Storage, &view(&[C, D, &[], &[]]), 2);
        assert_eq!(a2, a, "rows further down, two named items agree");
        let c = s.containers.iter().find(|c| Some(c.id) == a).unwrap();
        assert_eq!(c.totals()["laptop_6"], 1, "the same row was not filed twice");
        assert_eq!((c.totals()["ring_5"], c.totals()["alcohol_box_1"]), (1, 20));
    }

    #[test]
    fn only_a_container_used_in_a_settlement_is_filed() {
        let mut s = Stock::default();
        s.on_log_line("[Info] Init role: citizen", 0);
        s.on_log_line("[Info] Use target: hint_targetname_trunk via CarTrunkTargetProvider", 1_000);
        assert_eq!(s.last_use, Some((ContainerKind::Trunk, 1_000)));
        assert!(!s.in_settlement);
        s.on_log_line("[Info] Init role: settler", 2_000);
        assert!(s.in_settlement && s.last_use.is_none());
        s.on_log_line("[Info] Use target: plot_container_small via PlotContainerTargetProvider", 3_000);
        s.on_log_line("[Info] Use target: settlement_npc_trader_role via BuyerTargetProvider", 4_000);
        assert!(s.last_use.is_none());
    }

    #[test]
    fn the_log_names_the_kind_of_container() {
        let kind = |l| ContainerKind::from_log_line(l);
        assert_eq!(kind("[Info] Use target: plot_container_small via PlotContainerTargetProvider"), Some(ContainerKind::Storage));
        assert_eq!(kind("[Info] Use target: plot_container_big via PlotContainerTargetProvider"), Some(ContainerKind::BigStorage));
        assert_eq!(kind("[Info] Use target: hint_targetname_trunk via CarTrunkTargetProvider"), Some(ContainerKind::Trunk));
        assert_eq!(kind("[Info] Use target: cupboard_name via ContainerTargetProvider"), None);
    }

    fn open(s: &mut Stock, kind: ContainerKind, view: &PanelView, t: u64) -> Option<u32> {
        s.on_container_used(kind, t);
        let id = s.resolve(kind, view);
        if let Some(c) = id.and_then(|id| s.containers.iter_mut().find(|c| c.id == id)) {
            c.take(view, t);
        }
        id
    }

    #[test]
    fn two_storages_sharing_one_item_are_kept_apart() {
        let mut s = Stock::default();
        let first = view(&[&[(0, "rifle_ammo_1", 360), (1, "ring_5", 1), (2, "watch_3", 1)], D, &[], &[]]);
        let second = view(&[&[(0, "rifle_ammo_1", 120)], &[], &[(3, "alcohol_6", 1)], &[]]);
        let a = open(&mut s, ContainerKind::Storage, &first, 1);
        let b = open(&mut s, ContainerKind::Storage, &second, 2);
        assert_ne!(a, b);
        let ring: u32 = s.containers.iter().map(|c| c.totals().get("ring_5").copied().unwrap_or(0)).sum();
        assert_eq!((s.containers.len(), ring), (2, 1), "the first storage keeps its ring");
        // Tiles that could not be named are not enough to call it a storage with named items.
        let unnamed = view(&[&[(0, "?", 1)], &[(0, "?", 1)], &[], &[]]);
        assert!(![a, b].contains(&open(&mut s, ContainerKind::Storage, &unnamed, 3)));
    }

    #[test]
    fn a_storage_is_known_again_after_things_were_moved() {
        let mut s = Stock::default();
        let before = view(&[&[(0, "ring_5", 1), (1, "watch_3", 1), (2, "laptop_6", 1)], &[(0, "alcohol_6", 2), (1, "necklace_4", 1)], &[]]);
        let a = open(&mut s, ContainerKind::Storage, &before, 1);
        open(&mut s, ContainerKind::Storage, &view(&[&[(0, "cigar_2", 1)], &[], &[]]), 2);
        // One item taken out and two put in since.
        let after = view(&[&[(0, "ring_5", 1), (2, "laptop_6", 1), (3, "earrings_2", 1)], &[(0, "alcohol_6", 2), (1, "necklace_4", 1), (2, "condoms_5", 1)], &[]]);
        assert_eq!(open(&mut s, ContainerKind::Storage, &after, 3), a);
        assert_eq!(s.containers.len(), 2);
    }
}

