//! Geometry of the inventory grids on screen.
//!
//! Measured on a 2557x1437 screenshot: slots are 99 px, the pitch between
//! slots is 101.35 px, the container grid starts at x=812, the bag grid at
//! x=1488, and the first row at y=257. ASSUMPTION: the layout scales with
//! window height and stays anchored the same way at other resolutions and
//! aspect ratios. This needs checking on other screens.

use serde::{Deserialize, Serialize};

pub const REF_WIDTH: f64 = 2557.0;
pub const REF_HEIGHT: f64 = 1437.0;
const REF_SLOT: f64 = 99.0;
const REF_PITCH: f64 = 101.35;
const REF_TOP: f64 = 257.0;
const REF_CONTAINER_X: f64 = 812.0;
const REF_BAG_X: f64 = 1488.0;
pub const GRID_COLUMNS: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridKind {
    /// Safe, trunk, storage: the left grid.
    Container,
    /// The player's bag: the right grid.
    Bag,
}

/// A rectangle in pixels, relative to the top-left of the game's client area.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridLayout {
    pub scale: f64,
    pub slot: f64,
    pub pitch: f64,
    pub top: f64,
    pub container_x: f64,
    pub bag_x: f64,
}

impl GridLayout {
    pub fn for_client(width: u32, height: u32) -> Self {
        let scale = height as f64 / REF_HEIGHT;
        // Anchor horizontally around the centre so wider or narrower windows keep the grids in place.
        let cx = width as f64 / 2.0;
        let from_centre = |ref_x: f64| cx + (ref_x - REF_WIDTH / 2.0) * scale;
        Self {
            scale,
            slot: REF_SLOT * scale,
            pitch: REF_PITCH * scale,
            top: REF_TOP * scale,
            container_x: from_centre(REF_CONTAINER_X),
            bag_x: from_centre(REF_BAG_X),
        }
    }

    /// Rectangle of an item whose top-left cell is (`col`, `row`) and which spans `w` x `h` cells.
    /// `scroll_px` is how far the grid has been scrolled down, in pixels.
    pub fn item_rect(&self, grid: GridKind, col: u32, row: u32, w: u32, h: u32, scroll_px: f64) -> Rect {
        let x0 = match grid {
            GridKind::Container => self.container_x,
            GridKind::Bag => self.bag_x,
        };
        let x = x0 + self.pitch * col as f64;
        let y = self.top + self.pitch * row as f64 - scroll_px;
        let span = |n: u32| self.slot + self.pitch * (n.max(1) - 1) as f64;
        Rect { x: x.round() as i32, y: y.round() as i32, w: span(w).round() as i32, h: span(h).round() as i32 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_resolution_matches_measurements() {
        let g = GridLayout::for_client(2557, 1437);
        assert_eq!(g.item_rect(GridKind::Bag, 0, 0, 1, 1, 0.0), Rect { x: 1488, y: 257, w: 99, h: 99 });
        assert_eq!(g.item_rect(GridKind::Container, 1, 2, 2, 1, 0.0), Rect { x: 913, y: 460, w: 200, h: 99 });
    }

    #[test]
    fn scales_with_height() {
        let g = GridLayout::for_client(1920, 1080);
        let r = g.item_rect(GridKind::Bag, 0, 0, 1, 1, 0.0);
        assert_eq!(r.w, 74);
        assert_eq!(r.y, 193);
    }
}
