//! Decides when highlight boxes may be on screen.
//!
//! The rule that matters: a box is never shown in a stale position. Any
//! sign of movement (mouse wheel, grid pixels changing, inventory closing,
//! game losing focus) hides every box at once and bumps a generation
//! counter. Boxes come back only from a detection that was requested after
//! the grid had been still for `settle_ms`, and only if nothing moved since
//! that request.
//!
//! This is a plain state machine with the clock passed in, so the OS layer
//! (window, input, screen capture) stays thin and this logic is unit tested.

use crate::grid::Rect;
use crate::rarity::{Rarity, RarityFilter};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HighlightBox {
    pub rect: Rect,
    pub rarity: Rarity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetectRequest {
    pub generation: u64,
}

#[derive(Debug, Clone)]
pub struct OverlayController {
    /// How long the grid must be still before boxes may be drawn again.
    pub settle_ms: u64,
    pub filter: RarityFilter,
    enabled: bool,
    inventory_open: bool,
    game_focused: bool,
    generation: u64,
    last_motion_ms: u64,
    requested: Option<u64>,
    boxes: Vec<HighlightBox>,
    boxes_generation: Option<u64>,
}

impl Default for OverlayController {
    fn default() -> Self {
        Self::new(70)
    }
}

impl OverlayController {
    pub fn new(settle_ms: u64) -> Self {
        Self {
            settle_ms,
            filter: RarityFilter::default(),
            enabled: true,
            inventory_open: false,
            game_focused: false,
            generation: 0,
            last_motion_ms: 0,
            requested: None,
            boxes: Vec::new(),
            boxes_generation: None,
        }
    }

    fn invalidate(&mut self, now_ms: u64) {
        self.generation += 1;
        self.last_motion_ms = now_ms;
        self.boxes.clear();
        self.boxes_generation = None;
    }

    pub fn set_enabled(&mut self, on: bool, now_ms: u64) {
        if self.enabled != on {
            self.enabled = on;
            self.invalidate(now_ms);
        }
    }

    pub fn set_inventory_open(&mut self, open: bool, now_ms: u64) {
        if self.inventory_open != open {
            self.inventory_open = open;
            self.invalidate(now_ms);
        }
    }

    pub fn set_game_focused(&mut self, focused: bool, now_ms: u64) {
        if self.game_focused != focused {
            self.game_focused = focused;
            self.invalidate(now_ms);
        }
    }

    /// The mouse wheel moved. Hides boxes immediately.
    pub fn on_wheel(&mut self, now_ms: u64) {
        self.invalidate(now_ms);
    }

    /// The screen watcher saw the grid pixels change (scroll animation, drag, item moved).
    pub fn on_grid_motion(&mut self, now_ms: u64) {
        self.invalidate(now_ms);
    }

    fn active(&self) -> bool {
        self.enabled && self.inventory_open && self.game_focused
    }

    /// Call regularly. Returns a request when a fresh detection should run.
    pub fn poll(&mut self, now_ms: u64) -> Option<DetectRequest> {
        if !self.active() || self.requested == Some(self.generation) {
            return None;
        }
        if now_ms.saturating_sub(self.last_motion_ms) < self.settle_ms {
            return None;
        }
        self.requested = Some(self.generation);
        Some(DetectRequest { generation: self.generation })
    }

    /// When `poll` should next be called, if a detection is still pending.
    pub fn next_poll_ms(&self) -> Option<u64> {
        if self.active() && self.requested != Some(self.generation) {
            Some(self.last_motion_ms + self.settle_ms)
        } else {
            None
        }
    }

    /// Swap the boxes for an updated set without hiding anything, for when single boxes
    /// are added or dropped while nothing has moved. Returns false, and changes nothing,
    /// unless boxes from a detection are currently valid.
    pub fn replace_boxes(&mut self, boxes: Vec<HighlightBox>) -> bool {
        if !self.active() || self.boxes_generation != Some(self.generation) {
            return false;
        }
        self.boxes = boxes;
        true
    }

    /// Boxes already checked against the screen as it is now (each tile still looks as it
    /// did when it was named). They may show at once, without waiting for the grid to settle.
    pub fn confirmed(&mut self, boxes: Vec<HighlightBox>) -> bool {
        if !self.active() {
            return false;
        }
        self.boxes = boxes;
        self.boxes_generation = Some(self.generation);
        self.requested = Some(self.generation);
        true
    }

    /// Deliver a detection result. Returns false (and draws nothing) if anything moved since the request.
    pub fn on_detection(&mut self, request: DetectRequest, boxes: Vec<HighlightBox>) -> bool {
        if !self.active() || request.generation != self.generation {
            return false;
        }
        self.boxes = boxes;
        self.boxes_generation = Some(self.generation);
        true
    }

    /// The boxes that may be drawn right now. Empty whenever there is any doubt.
    pub fn visible(&self) -> Vec<HighlightBox> {
        if !self.active() || self.boxes_generation != Some(self.generation) {
            return Vec::new();
        }
        self.boxes.iter().filter(|b| self.filter.allows(b.rarity)).copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(r: Rarity) -> HighlightBox {
        HighlightBox { rect: Rect { x: 1, y: 2, w: 3, h: 4 }, rarity: r }
    }

    fn open(c: &mut OverlayController, now: u64) {
        c.set_game_focused(true, now);
        c.set_inventory_open(true, now);
    }

    #[test]
    fn confirmed_boxes_show_at_once() {
        let mut c = OverlayController::default();
        assert!(!c.confirmed(vec![bx(Rarity::Epic)]));
        open(&mut c, 0);
        assert!(c.confirmed(vec![bx(Rarity::Epic)]));
        assert_eq!(c.visible().len(), 1);
        assert_eq!(c.poll(1000), None);
        c.on_wheel(10);
        assert!(c.visible().is_empty());
    }

    #[test]
    fn boxes_can_be_swapped_only_while_a_detection_stands() {
        let mut c = OverlayController::new(100);
        open(&mut c, 1000);
        assert!(!c.replace_boxes(vec![bx(Rarity::Epic)]));
        let req = c.poll(1200).unwrap();
        assert!(c.on_detection(req, Vec::new()));
        assert!(c.replace_boxes(vec![bx(Rarity::Epic)]));
        assert_eq!(c.visible().len(), 1);
        c.on_wheel(1300);
        assert!(!c.replace_boxes(vec![bx(Rarity::Epic)]));
        assert!(c.visible().is_empty());
    }

    #[test]
    fn waits_for_the_grid_to_settle_before_detecting() {
        let mut c = OverlayController::new(100);
        open(&mut c, 1000);
        assert_eq!(c.poll(1050), None);
        assert_eq!(c.next_poll_ms(), Some(1100));
        let req = c.poll(1100).expect("settled");
        assert_eq!(c.poll(1200), None, "only one request per generation");
        assert!(c.on_detection(req, vec![bx(Rarity::Epic)]));
        assert_eq!(c.visible().len(), 1);
        assert_eq!(c.next_poll_ms(), None);
    }

    #[test]
    fn wheel_hides_instantly_and_boxes_return_after_settle() {
        let mut c = OverlayController::new(100);
        open(&mut c, 0);
        let req = c.poll(100).unwrap();
        c.on_detection(req, vec![bx(Rarity::Epic)]);
        c.on_wheel(500);
        assert!(c.visible().is_empty(), "hidden the instant the wheel moves");
        c.on_wheel(560);
        assert_eq!(c.poll(620), None, "still scrolling");
        let req2 = c.poll(660).unwrap();
        assert!(c.on_detection(req2, vec![bx(Rarity::Epic), bx(Rarity::Legendary)]));
        assert_eq!(c.visible().len(), 2);
    }

    #[test]
    fn a_detection_that_raced_with_a_scroll_is_dropped() {
        let mut c = OverlayController::new(100);
        open(&mut c, 0);
        let req = c.poll(100).unwrap();
        c.on_wheel(110); // scroll started while detection was running
        assert!(!c.on_detection(req, vec![bx(Rarity::Epic)]));
        assert!(c.visible().is_empty());
        assert!(c.poll(210).is_some(), "a new detection is requested after settling");
    }

    #[test]
    fn nothing_shows_when_closed_unfocused_or_disabled() {
        let mut c = OverlayController::new(0);
        open(&mut c, 0);
        let req = c.poll(0).unwrap();
        c.on_detection(req, vec![bx(Rarity::Epic)]);
        c.set_game_focused(false, 1);
        assert!(c.visible().is_empty());
        assert_eq!(c.poll(10), None);
        c.set_game_focused(true, 2);
        assert!(c.visible().is_empty(), "old boxes do not come back on refocus");
        let req = c.poll(2).unwrap();
        c.on_detection(req, vec![bx(Rarity::Epic)]);
        c.set_inventory_open(false, 3);
        assert!(c.visible().is_empty());
        c.set_inventory_open(true, 4);
        c.set_enabled(false, 5);
        assert_eq!(c.poll(100), None);
    }

    #[test]
    fn rarity_filter_applies_without_a_new_detection() {
        let mut c = OverlayController::new(0);
        open(&mut c, 0);
        let req = c.poll(0).unwrap();
        c.on_detection(req, vec![bx(Rarity::Common), bx(Rarity::Uncommon), bx(Rarity::Epic), bx(Rarity::Legendary)]);
        // White items never get a box and green ones are off until switched on.
        assert_eq!(c.visible().iter().map(|b| b.rarity).collect::<Vec<_>>(), [Rarity::Epic, Rarity::Legendary]);
        c.filter.uncommon = true;
        c.filter.epic = false;
        assert_eq!(c.visible().iter().map(|b| b.rarity).collect::<Vec<_>>(), [Rarity::Uncommon, Rarity::Legendary]);
    }
}

/// Software renderer for the highlight boxes. Kept here, free of OS types,
/// so it can be tested; the Windows layer only uploads the pixels.
pub mod paint {
    use super::HighlightBox;
    use crate::grid::Rect;
    use crate::state::BoxStyle;

    /// A painted image: `pixels` are premultiplied 0xAARRGGBB, row by row, top first.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Canvas {
        /// Position of the image's top-left corner, in the same coordinates as the boxes.
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
        pub pixels: Vec<u32>,
    }

    /// Smallest rectangle containing all boxes, clipped to `bounds`. `None` if nothing is visible.
    pub fn union(boxes: &[HighlightBox], bounds: Rect) -> Option<Rect> {
        let mut it = boxes.iter().map(|b| b.rect).filter(|r| r.w > 0 && r.h > 0);
        let first = it.next()?;
        let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x + first.w, first.y + first.h);
        for r in it {
            x0 = x0.min(r.x);
            y0 = y0.min(r.y);
            x1 = x1.max(r.x + r.w);
            y1 = y1.max(r.y + r.h);
        }
        x0 = x0.max(bounds.x);
        y0 = y0.max(bounds.y);
        x1 = x1.min(bounds.x + bounds.w);
        y1 = y1.min(bounds.y + bounds.h);
        (x1 > x0 && y1 > y0).then_some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
    }

    /// Paints the boxes onto a transparent canvas just big enough to hold them.
    pub fn render(boxes: &[HighlightBox], bounds: Rect, style: BoxStyle, thickness: u8) -> Option<Canvas> {
        let area = union(boxes, bounds)?;
        let mut c = Canvas { x: area.x, y: area.y, w: area.w, h: area.h, pixels: vec![0; (area.w as usize) * (area.h as usize)] };
        let t = thickness.clamp(1, 3) as i32;
        for b in boxes {
            let r = b.rect;
            let color = 0xFF00_0000 | b.rarity.color();
            match style {
                BoxStyle::Outline => {
                    fill(&mut c, r.x, r.y, r.w, t, color);
                    fill(&mut c, r.x, r.y + r.h - t, r.w, t, color);
                    fill(&mut c, r.x, r.y, t, r.h, color);
                    fill(&mut c, r.x + r.w - t, r.y, t, r.h, color);
                }
                BoxStyle::Corners => {
                    let len = (r.w.min(r.h) / 4).max(t);
                    for (cx, cy) in [(r.x, r.y), (r.x + r.w - len, r.y), (r.x, r.y + r.h - len), (r.x + r.w - len, r.y + r.h - len)] {
                        let top = cy == r.y;
                        let left = cx == r.x;
                        fill(&mut c, cx, if top { r.y } else { r.y + r.h - t }, len, t, color);
                        fill(&mut c, if left { r.x } else { r.x + r.w - t }, cy, t, len, color);
                    }
                }
            }
        }
        Some(c)
    }

    fn fill(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x0 = (x - c.x).max(0);
        let y0 = (y - c.y).max(0);
        let x1 = (x - c.x + w).min(c.w);
        let y1 = (y - c.y + h).min(c.h);
        for yy in y0..y1 {
            let row = (yy * c.w) as usize;
            for xx in x0..x1 {
                c.pixels[row + xx as usize] = color;
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::Rarity;

        fn hb(x: i32, y: i32, w: i32, h: i32) -> HighlightBox {
            HighlightBox { rect: Rect { x, y, w, h }, rarity: Rarity::Epic }
        }

        const SCREEN: Rect = Rect { x: 0, y: 0, w: 1000, h: 1000 };

        #[test]
        fn canvas_is_only_as_big_as_the_boxes() {
            let c = render(&[hb(100, 200, 10, 10), hb(150, 220, 20, 10)], SCREEN, BoxStyle::Outline, 1).unwrap();
            assert_eq!((c.x, c.y, c.w, c.h), (100, 200, 70, 30));
        }

        #[test]
        fn outline_draws_the_border_and_leaves_the_middle_clear() {
            let c = render(&[hb(5, 5, 10, 10)], SCREEN, BoxStyle::Outline, 1).unwrap();
            let px = |x: i32, y: i32| c.pixels[(y * c.w + x) as usize];
            assert_eq!(px(0, 0), 0xFFC48CFF);
            assert_eq!(px(9, 9), 0xFFC48CFF);
            assert_eq!(px(5, 5), 0);
            assert_eq!(c.pixels.iter().filter(|p| **p != 0).count(), 36);
        }

        #[test]
        fn corners_leave_the_edge_midpoints_clear() {
            let c = render(&[hb(0, 0, 40, 40)], SCREEN, BoxStyle::Corners, 2).unwrap();
            let px = |x: i32, y: i32| c.pixels[(y * c.w + x) as usize];
            assert_ne!(px(0, 0), 0);
            assert_ne!(px(39, 39), 0);
            assert_eq!(px(20, 0), 0);
            assert_eq!(px(0, 20), 0);
        }

        #[test]
        fn boxes_off_screen_are_clipped_or_dropped() {
            assert!(render(&[hb(2000, 2000, 10, 10)], SCREEN, BoxStyle::Outline, 1).is_none());
            assert!(render(&[], SCREEN, BoxStyle::Outline, 1).is_none());
            let c = render(&[hb(-5, -5, 10, 10)], SCREEN, BoxStyle::Outline, 1).unwrap();
            assert_eq!((c.x, c.y, c.w, c.h), (0, 0, 5, 5));
        }
    }
}
