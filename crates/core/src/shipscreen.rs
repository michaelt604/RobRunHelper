//! Reads which shipments are researched off Lenny's shipments screen (the whole
//! tree, as the game shows it before zooming in with the scale key).
//!
//! Every shipment sits at a fixed spot in that view. A researched shipment's tile
//! is filled light grey; one that is not is near black, with or without a light
//! border, or shows a question mark while its jail time is not reached. So each
//! tile only needs its fill colour checked, away from the level numeral drawn in
//! its top left corner.
//!
//! Spots were measured on a 2560x1440 game window. Other sizes are scaled by
//! height and centred, as the game's menus are. If too few tiles look like tiles
//! (another screen, the zoomed-in view, a menu on top) nothing is read.

use std::collections::BTreeMap;

/// Tile rows above Lenny's line (`a` at the top) and below it (`A` at the top).
fn row_y(row: u8) -> Option<f64> {
    match row {
        b'a'..=b'e' => Some(88.0 + 96.0 * f64::from(row - b'a')),
        b'A'..=b'F' => Some(856.0 + 96.0 * f64::from(row - b'A')),
        _ => None,
    }
}

/// Column `k` is centred at `10 + 32k` pixels on the 2560 wide view.
fn col_x(k: u8) -> f64 {
    10.0 + 32.0 * f64::from(k)
}

/// Each shipment's tile: id, row, column, from the `tile` of the shipment list.
pub fn layout() -> &'static [(&'static str, u8, u8)] {
    static L: std::sync::OnceLock<Vec<(&'static str, u8, u8)>> = std::sync::OnceLock::new();
    L.get_or_init(|| {
        crate::jail::shipments()
            .iter()
            .filter_map(|s| {
                let t = s.tile.as_bytes();
                let col = std::str::from_utf8(t.get(1..)?).ok()?.parse().ok()?;
                Some((s.id.as_str(), *t.first()?, col))
            })
            .collect()
    })
}

/// Where a shipment's tile is in a window `w` x `h`: left, top and size in pixels.
pub fn tile_rect(row: u8, col: u8, w: u32, h: u32) -> Option<(i32, i32, i32)> {
    let s = f64::from(h) / 1440.0;
    let ox = (f64::from(w) - 2560.0 * s) / 2.0;
    let (x, y) = (ox + col_x(col) * s, row_y(row)? * s);
    let half = 28.0 * s;
    Some(((x - half).round() as i32, (y - half).round() as i32, (2.0 * half).round() as i32))
}

/// The band between the two halves of the tree that holds Lenny and the branch pictures,
/// in a window `w` x `h`: left, top, width, height. Same spot as in the 2560x1440 view
/// from 0,520 to 2560,800.
pub fn middle_rect(w: u32, h: u32) -> (i32, i32, i32, i32) {
    let s = f64::from(h) / 1440.0;
    let ox = (f64::from(w) - 2560.0 * s) / 2.0;
    (ox.round() as i32, (520.0 * s).round() as i32, (2560.0 * s).round() as i32, (280.0 * s).round() as i32)
}

/// Share of tiles that must look like tiles before the screen counts as the shipments tree.
const MIN_SHARE: f64 = 0.85;

/// A copy of part of the game window: `bgrx` holds `w` x `rows` pixels starting `top`
/// pixels down a window `h` pixels tall.
struct View<'a> {
    bgrx: &'a [u8],
    w: usize,
    rows: usize,
    top: usize,
    s: f64,
    ox: f64,
}

impl View<'_> {
    fn new(bgrx: &[u8], w: u32, h: u32, top: u32, rows: u32) -> Option<View<'_>> {
        let (w, rows) = (w as usize, rows as usize);
        if w < 640 || h < 360 || bgrx.len() < w * rows * 4 {
            return None;
        }
        let s = f64::from(h) / 1440.0;
        Some(View {
            bgrx,
            w,
            rows,
            top: top as usize,
            s,
            ox: (w as f64 - 2560.0 * s) / 2.0,
        })
    }

    /// Mean grey of a 5x5 patch centred on a point of the 2560x1440 view.
    fn grey(&self, x: f64, y: f64) -> Option<f64> {
        let (cx, cy) = (
            (self.ox + x * self.s).round() as isize,
            (y * self.s).round() as isize - self.top as isize,
        );
        let mut sum = 0u32;
        for dy in -2..=2 {
            for dx in -2..=2 {
                let (px, py) = (cx + dx, cy + dy);
                if px < 0 || py < 0 || px as usize >= self.w || py as usize >= self.rows {
                    return None;
                }
                let i = (py as usize * self.w + px as usize) * 4;
                sum += u32::from(self.bgrx[i])
                    + u32::from(self.bgrx[i + 1])
                    + u32::from(self.bgrx[i + 2]);
            }
        }
        Some(f64::from(sum) / 75.0)
    }

    /// `Some(true)` for a light (researched) tile, `Some(false)` for a dark one,
    /// `None` when there is no clear tile at that spot.
    fn tile(&self, row: u8, col: u8) -> Option<bool> {
        let (y, x) = (row_y(row)?, col_x(col));
        // Six spots along the tile's edges, away from the numeral in its top left corner.
        // Long icons (rifles) reach some of them, so the fill is the colour most agree on.
        const SPOTS: [(f64, f64); 6] = [
            (22.0, -22.0),
            (22.0, 0.0),
            (22.0, 22.0),
            (0.0, 22.0),
            (-22.0, 22.0),
            (-22.0, 0.0),
        ];
        let mut c = SPOTS
            .iter()
            .map(|(dx, dy)| self.grey(x + dx, y + dy))
            .collect::<Option<Vec<_>>>()?;
        let (l, r) = (self.grey(x - 32.0, y)?, self.grey(x + 32.0, y)?);
        c.sort_by(f64::total_cmp);
        let fill = (c[2] + c[3]) / 2.0;
        let agree = c.iter().filter(|v| (**v - fill).abs() < 14.0).count();
        let around = (l + r) / 2.0;
        // Light fill is about 155 (120 in the dimmer top row), dark about 48, the
        // background between them at 50 to 80.
        (agree >= 4 && (l - r).abs() < 16.0 && (fill - around).abs() > 10.0)
            .then_some(fill > around)
    }
}

/// The band of the window, as (top, height) in pixels, that holds the first row of
/// tiles below Lenny's line. Copying only this band is a cheap way to see whether the
/// shipments screen is open before copying the whole window.
pub fn band(h: u32) -> (u32, u32) {
    let s = f64::from(h) / 1440.0;
    (
        ((row_y(b'A').unwrap_or(0.0) - 40.0) * s) as u32,
        (80.0 * s) as u32,
    )
}

/// True when the band from `band` shows the shipments tree's first row of tiles.
pub fn band_looks_right(bgrx: &[u8], w: u32, h: u32) -> bool {
    let (seen, all) = band_score(bgrx, w, h);
    seen + 1 >= all
}

/// How many of the band's tiles look like shipment tiles, out of how many there are.
/// For the log: a near miss means the screen is open but something reads it wrong.
pub fn band_score(bgrx: &[u8], w: u32, h: u32) -> (usize, usize) {
    let (top, rows) = band(h);
    let row: Vec<_> = layout().iter().filter(|l| l.1 == b'A').collect();
    let Some(v) = View::new(bgrx, w, h, top, rows) else {
        return (0, row.len());
    };
    (row.iter().filter(|l| v.tile(l.1, l.2).is_some()).count(), row.len())
}

/// What the screen shows for each shipment whose tile could be read: `true` when
/// researched. `None` when the screen is not the shipments tree.
pub fn read(bgrx: &[u8], w: u32, h: u32) -> Option<BTreeMap<&'static str, bool>> {
    let v = View::new(bgrx, w, h, 0, h)?;
    let out: BTreeMap<_, _> = layout()
        .iter()
        .filter_map(|(id, row, col)| Some((*id, v.tile(*row, *col)?)))
        .collect();
    (out.len() as f64 >= MIN_SHARE * layout().len() as f64).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jail::shipments;

    #[test]
    fn layout_names_every_shipment_once_in_its_own_spot() {
        let mut ids: Vec<&str> = layout().iter().map(|l| l.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), shipments().len());
        assert!(shipments().iter().all(|s| ids.contains(&s.id.as_str())));
        let mut spots: Vec<(u8, u8)> = layout().iter().map(|l| (l.1, l.2)).collect();
        spots.sort_unstable();
        spots.dedup();
        assert_eq!(spots.len(), layout().len());
    }

    /// Draws a plain grey screen with every tile on it, light for the researched ones.
    fn draw(w: u32, h: u32, researched: &[&str]) -> Vec<u8> {
        let (wu, hu) = (w as usize, h as usize);
        let mut px = vec![72u8; wu * hu * 4];
        let s = f64::from(h) / 1440.0;
        let ox = (f64::from(w) - 2560.0 * s) / 2.0;
        for &(id, row, col) in layout() {
            let v = if researched.contains(&id) { 155 } else { 48 };
            let (cx, cy) = (ox + col_x(col) * s, row_y(row).unwrap() * s);
            let half = 27.0 * s;
            for y in (cy - half) as usize..(cy + half) as usize {
                for x in (cx - half) as usize..(cx + half) as usize {
                    px[(y * wu + x) * 4..(y * wu + x) * 4 + 3].fill(v);
                }
            }
        }
        px
    }

    #[test]
    fn reads_light_tiles_as_researched_at_any_16_9_size() {
        for (w, h) in [(2560, 1440), (1920, 1080), (3440, 1440)] {
            let got = read(&draw(w, h, &["royal_e", "afak"]), w, h).expect("tree found");
            assert_eq!(got.len(), layout().len(), "{w}x{h}");
            assert_eq!(
                got.iter()
                    .filter(|(_, r)| **r)
                    .map(|(id, _)| *id)
                    .collect::<Vec<_>>(),
                ["afak", "royal_e"]
            );
        }
    }

    #[test]
    fn the_band_alone_tells_the_tree_apart() {
        let (w, h) = (1920, 1080);
        let full = draw(w, h, &[]);
        let (top, rows) = band(h);
        let cut = &full[(top * w * 4) as usize..((top + rows) * w * 4) as usize];
        assert!(band_looks_right(cut, w, h));
        assert!(!band_looks_right(
            &vec![72u8; (rows * w * 4) as usize],
            w,
            h
        ));
    }

    #[test]
    fn other_screens_read_as_nothing() {
        assert!(read(&vec![72u8; 2560 * 1440 * 4], 2560, 1440).is_none());
        assert!(read(&vec![30u8; 1920 * 1080 * 4], 1920, 1080).is_none());
    }
}
