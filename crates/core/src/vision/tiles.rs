use super::{Frame, GAP_RATIO};
use crate::grid::Rect;

/// One inventory tile: its pixels and how many slots it spans.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile {
    pub rect: Rect,
    pub cols: u32,
    pub rows: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    /// Size of a 1x1 slot in pixels, measured from the frame.
    pub slot: f64,
    pub tiles: Vec<Tile>,
    /// The panel colour the tiles were read with: the picture's own, or the one measured
    /// from its slot lines when that did not work.
    pub panel: [u8; 3],
}

/// Fewer cleanly outlined tiles than this and the frame is not treated as an inventory.
const MIN_SEEDS: usize = 4;
/// A tile is at most this many slots wide or tall.
const MAX_SPAN: u32 = 4;
/// Share of a line between two slots that must be there for it to count as a line. Small
/// markers drawn over a corner hide part of it.
const LINE_SHARE: f64 = 0.5;
/// Share of a slot's inside that must not be panel colour for it to count as a slot.
const SLOT_FILL: f64 = 0.6;

struct Blob {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

/// Finds the inventory tiles. Returns `None` when no inventory is on screen.
///
/// Two passes. First, patches that are not panel colour and are a whole number of slots in
/// size give the slot size and where the grids sit. That alone misses tiles whose outline
/// is broken (the panels are slightly see-through), so the second pass lays a lattice over
/// each grid and reads every line between two slots directly: slots with no line between
/// them belong to one tile.
pub fn find_tiles(f: &Frame) -> Option<Grid> {
    // What colour are the panels in this picture? The lines between slots say, whatever
    // the brightness, gamma or colour filter, and wherever a bright scene shows through.
    // Without a clear row of slots, go by the colour the frame came with.
    let colours = super::panel_colours(f, f.height);
    if let Some(&measured) = colours.first() {
        if let Some(grid) = tiles_from(&f.with_panel(measured), &panel_map(f, &colours)) {
            return Some(grid);
        }
    }
    tiles_from(f, &panel_map(f, &[f.panel]))
}

/// One byte per pixel: 1 where the pixel is any of the panel colours.
fn panel_map(f: &Frame, colours: &[[u8; 3]]) -> Vec<u8> {
    let (w, h) = (f.width as usize, f.height as usize);
    // Lowest and highest value of each channel that still counts, per colour, in the
    // B, G, R order the pixels are stored in.
    let bands: Vec<([u8; 3], [u8; 3])> = colours
        .iter()
        .map(|c| {
            let lo = [c[2], c[1], c[0]].map(|v| v.saturating_sub(super::PANEL_BELOW));
            let hi = [c[2], c[1], c[0]].map(|v| v.saturating_add(super::PANEL_ABOVE));
            (lo, hi)
        })
        .collect();
    let mut panel = vec![0u8; w * h];
    for y in 0..h {
        let row = &f.data[y * f.stride..y * f.stride + w * 4];
        for (out, px) in panel[y * w..(y + 1) * w].iter_mut().zip(row.as_chunks::<4>().0) {
            *out = bands.iter().any(|(lo, hi)| (0..3).all(|k| px[k] >= lo[k] && px[k] <= hi[k])) as u8;
        }
    }
    panel
}

/// The tiles, given which pixels are panel or line (`panel`, one byte per pixel).
fn tiles_from(f: &Frame, panel: &[u8]) -> Option<Grid> {
    let (w, h) = (f.width as usize, f.height as usize);
    let blobs = solid_blobs(panel, w, h);
    // The slot size is the commonest size among square blobs. Equipment panels have a few
    // bigger squares; item slots are the smallest common size, so take the lower quartile.
    let mut squares: Vec<u32> = blobs
        .iter()
        .filter_map(|b| {
            let (bw, bh) = (b.x1 - b.x0 + 1, b.y1 - b.y0 + 1);
            (bw.abs_diff(bh) <= 2 + bw / 50).then_some(bw)
        })
        .collect();
    if squares.len() < MIN_SEEDS {
        return None;
    }
    squares.sort_unstable();
    let slot = squares[squares.len() / 4] as f64;
    let gap = slot * GAP_RATIO;
    let pitch = slot + gap;

    let span = |px: u32| -> bool {
        let exact = (px as f64 + gap) / pitch;
        let n = exact.round();
        n >= 1.0 && n <= MAX_SPAN as f64 && (exact - n).abs() <= 0.06
    };
    // Top-left corners of cleanly outlined tiles: points on a grid's lattice.
    let seeds: Vec<(f64, f64)> = blobs.iter().filter(|b| span(b.x1 - b.x0 + 1) && span(b.y1 - b.y0 + 1)).map(|b| (b.x0 as f64, b.y0 as f64)).collect();
    if seeds.len() < MIN_SEEDS {
        return None;
    }

    let mut tiles: Vec<Tile> = Vec::new();
    for group in group_seeds(&seeds, pitch) {
        if group.len() < MIN_SEEDS {
            continue;
        }
        let xs: Vec<f64> = group.iter().map(|&i| seeds[i].0).collect();
        let ys: Vec<f64> = group.iter().map(|&i| seeds[i].1).collect();
        let (ox, px, cols) = fit_axis(&xs, pitch);
        let (oy, py, rows) = fit_axis(&ys, pitch);
        let lattice = Lattice { ox, oy, px, py, slot_w: px / (1.0 + GAP_RATIO), slot_h: py / (1.0 + GAP_RATIO) };
        for t in lattice.tiles(f, panel, w, h, cols, rows) {
            // Two groups can cover the same grid; keep one copy of each tile.
            if !tiles.iter().any(|o| overlap(&o.rect, &t.rect)) {
                tiles.push(t);
            }
        }
    }
    if tiles.len() < MIN_SEEDS {
        return None;
    }
    tiles.sort_by_key(|t| (t.rect.y, t.rect.x));
    Some(Grid { slot, tiles, panel: f.panel })
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    let (ix, iy) = ((a.x + a.w).min(b.x + b.w) - a.x.max(b.x), (a.y + a.h).min(b.y + b.h) - a.y.max(b.y));
    ix > 0 && iy > 0 && (ix * iy) as i64 * 2 > (a.w * a.h).min(b.w * b.h) as i64
}

/// Connected patches of non-panel pixels that are solid rectangles of a plausible tile size.
fn solid_blobs(panel: &[u8], w: usize, h: usize) -> Vec<Blob> {
    // Plausible slot sizes: 2.5% to 12% of the frame height covers 720p to 4K layouts.
    let min_side = (h as f64 * 0.025).max(12.0) as u32;
    let max_side = (h as f64 * 0.12 * MAX_SPAN as f64) as u32;
    let mut done = panel.to_vec();
    // A stretch of one row wider than any tile cannot be part of one. Most of the game
    // world goes this way, in one cheap pass, and never has to be walked.
    for row in done.chunks_exact_mut(w) {
        let mut x = 0;
        while x < w {
            if row[x] != 0 {
                x += 1;
                continue;
            }
            let start = x;
            while x < w && row[x] == 0 {
                x += 1;
            }
            if x - start > max_side as usize {
                row[start..x].fill(1);
            }
        }
    }
    let mut blobs = Vec::new();
    let mut stack: Vec<u32> = Vec::new();
    for start in 0..w * h {
        if done[start] != 0 {
            continue;
        }
        done[start] = 1;
        stack.push(start as u32);
        let mut b = Blob { x0: u32::MAX, y0: u32::MAX, x1: 0, y1: 0 };
        let mut area = 0u32;
        while let Some(i) = stack.pop() {
            let i = i as usize;
            let (x, y) = ((i % w) as u32, (i / w) as u32);
            b.x0 = b.x0.min(x);
            b.x1 = b.x1.max(x);
            b.y0 = b.y0.min(y);
            b.y1 = b.y1.max(y);
            area += 1;
            let mut visit = |j: usize| {
                if done[j] == 0 {
                    done[j] = 1;
                    stack.push(j as u32);
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if (x as usize) + 1 < w {
                visit(i + 1);
            }
            if y > 0 {
                visit(i - w);
            }
            if (y as usize) + 1 < h {
                visit(i + w);
            }
        }
        let (bw, bh) = (b.x1 - b.x0 + 1, b.y1 - b.y0 + 1);
        // Tiles are solid rectangles (rounded corners cost a few pixels).
        if bw >= min_side && bh >= min_side && bw <= max_side && bh <= max_side && area as f64 >= 0.9 * (bw * bh) as f64 {
            blobs.push(b);
        }
    }
    blobs
}

/// Splits the seeds into grids: seeds a few slots apart whose offsets are whole slots.
fn group_seeds(seeds: &[(f64, f64)], pitch: f64) -> Vec<Vec<usize>> {
    let whole = |d: f64| {
        let k = (d / pitch).round();
        // The pitch is only an estimate here, so allow more slack the further apart.
        (k.abs() <= 3.0 && (d - k * pitch).abs() <= 2.0 + k.abs() * pitch * 0.02).then_some(k)
    };
    let mut parent: Vec<usize> = (0..seeds.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for a in 0..seeds.len() {
        for b in a + 1..seeds.len() {
            if whole(seeds[a].0 - seeds[b].0).is_some() && whole(seeds[a].1 - seeds[b].1).is_some() {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[ra] = rb;
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); seeds.len()];
    for i in 0..seeds.len() {
        let r = root(&mut parent, i);
        groups[r].push(i);
    }
    groups.retain(|g| !g.is_empty());
    groups
}

/// Fits `value = origin + index * pitch` to lattice points along one axis. Returns the
/// origin, the fitted pitch and how many slots the points cover.
fn fit_axis(values: &[f64], pitch: f64) -> (f64, f64, i32) {
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    // Walk outwards so a slightly wrong pitch cannot put a far point in the wrong slot.
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mut index = Vec::with_capacity(sorted.len());
    let (mut last_v, mut last_i) = (min, 0.0);
    for &v in &sorted {
        let i = last_i + ((v - last_v) / pitch).round();
        index.push(i);
        (last_v, last_i) = (v, i);
    }
    let n = sorted.len() as f64;
    let (mi, mv) = (index.iter().sum::<f64>() / n, sorted.iter().sum::<f64>() / n);
    let var: f64 = index.iter().map(|i| (i - mi).powi(2)).sum();
    let fitted = if var > 0.0 { index.iter().zip(&sorted).map(|(i, v)| (i - mi) * (v - mv)).sum::<f64>() / var } else { pitch };
    // A fit from a couple of points can be off; never stray far from the measured slot size.
    let fitted = if (fitted - pitch).abs() <= pitch * 0.03 { fitted } else { pitch };
    (mv - mi * fitted, fitted, last_i as i32 + 1)
}

struct Lattice {
    ox: f64,
    oy: f64,
    px: f64,
    py: f64,
    slot_w: f64,
    slot_h: f64,
}

impl Lattice {
    /// Reads the tiles of one grid. `cols` by `rows` is the part the seeds cover; occupied
    /// slots can lie outside it, so the search goes a tile's width further each way.
    fn tiles(&self, f: &Frame, panel: &[u8], w: usize, h: usize, cols: i32, rows: i32) -> Vec<Tile> {
        let pad = MAX_SPAN as i32;
        let (c0, r0) = (-pad, -pad);
        let (nc, nr) = ((cols + 2 * pad) as usize, (rows + 2 * pad) as usize);
        let at = |x: i64, y: i64| -> Option<bool> { (x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h).then(|| panel[y as usize * w + x as usize] != 0) };

        // Which slots are slots at all: inside the frame and mostly not panel colour.
        let mut slot = vec![false; nc * nr];
        for r in 0..nr {
            for c in 0..nc {
                let (x, y) = (self.ox + (c as i32 + c0) as f64 * self.px, self.oy + (r as i32 + r0) as f64 * self.py);
                let (mut total, mut filled, mut inside) = (0, 0, true);
                for sy in 0..8 {
                    for sx in 0..8 {
                        let px = (x + self.slot_w * (0.15 + 0.1 * sx as f64)) as i64;
                        let py = (y + self.slot_h * (0.15 + 0.1 * sy as f64)) as i64;
                        match at(px, py) {
                            Some(p) => {
                                total += 1;
                                filled += !p as u32;
                            }
                            None => inside = false,
                        }
                    }
                }
                slot[r * nc + c] = inside && filled as f64 >= SLOT_FILL * total as f64;
            }
        }

        // How much of the line on the left of (c, r), or above it, is there.
        let reach = ((self.slot_w.min(self.slot_h) * 0.04).round() as i32).clamp(3, 8);
        let line = |c: usize, r: usize, vertical: bool| -> f64 {
            let (x, y) = (self.ox + (c as i32 + c0) as f64 * self.px, self.oy + (r as i32 + r0) as f64 * self.py);
            let (gap_w, gap_h) = (self.px - self.slot_w, self.py - self.slot_h);
            let mut best = 0.0f64;
            // The line is two or three pixels wide; try the pixel rows around its middle.
            for shift in [-1i64, 0, 1] {
                let (mut total, mut hits) = (0u32, 0u32);
                for k in 0..24 {
                    let along = 0.15 + 0.7 * k as f64 / 23.0;
                    let (px, py) = if vertical {
                        ((x - gap_w / 2.0).round() as i64 + shift, (y + self.slot_h * along) as i64)
                    } else {
                        ((x + self.slot_w * along) as i64, (y - gap_h / 2.0).round() as i64 + shift)
                    };
                    let (dx, dy) = if vertical { (reach, 0) } else { (0, reach) };
                    if let Some(p) = super::on_line(f, px as i32, py as i32, dx, dy) {
                        total += 1;
                        hits += p as u32;
                    }
                }
                if total >= 12 {
                    best = best.max(hits as f64 / total as f64);
                }
            }
            best
        };

        // Join neighbouring slots that have no line between them.
        let mut parent: Vec<usize> = (0..nc * nr).collect();
        fn root(parent: &mut [usize], mut i: usize) -> usize {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        let mut open_left = vec![false; nc * nr];
        let mut open_top = vec![false; nc * nr];
        for r in 0..nr {
            for c in 0..nc {
                let i = r * nc + c;
                open_left[i] = line(c, r, true) < LINE_SHARE;
                open_top[i] = line(c, r, false) < LINE_SHARE;
                if !slot[i] {
                    continue;
                }
                if c > 0 && slot[i - 1] && open_left[i] {
                    let (a, b) = (root(&mut parent, i), root(&mut parent, i - 1));
                    parent[a] = b;
                }
                if r > 0 && slot[i - nc] && open_top[i] {
                    let (a, b) = (root(&mut parent, i), root(&mut parent, i - nc));
                    parent[a] = b;
                }
            }
        }

        // Each joined set must be a full rectangle with a line all the way round.
        let mut boxes: std::collections::HashMap<usize, (usize, usize, usize, usize, usize)> = std::collections::HashMap::new();
        for r in 0..nr {
            for c in 0..nc {
                if slot[r * nc + c] {
                    let e = boxes.entry(root(&mut parent, r * nc + c)).or_insert((c, r, c, r, 0));
                    *e = (e.0.min(c), e.1.min(r), e.2.max(c), e.3.max(r), e.4 + 1);
                }
            }
        }
        let mut tiles = Vec::new();
        for (ca, ra, cb, rb, count) in boxes.into_values() {
            let (tc, tr) = (cb - ca + 1, rb - ra + 1);
            if tc > MAX_SPAN as usize || tr > MAX_SPAN as usize || count != tc * tr || cb + 1 >= nc || rb + 1 >= nr {
                continue;
            }
            let closed = (ca..=cb).all(|c| !open_top[ra * nc + c] && !open_top[(rb + 1) * nc + c]) && (ra..=rb).all(|r| !open_left[r * nc + ca] && !open_left[r * nc + cb + 1]);
            if !closed {
                continue;
            }
            let (x0, y0) = (self.ox + (ca as i32 + c0) as f64 * self.px, self.oy + (ra as i32 + r0) as f64 * self.py);
            let (x1, y1) = (self.ox + (cb as i32 + c0) as f64 * self.px + self.slot_w, self.oy + (rb as i32 + r0) as f64 * self.py + self.slot_h);
            let rect = Rect { x: x0.round() as i32, y: y0.round() as i32, w: (x1 - x0).round() as i32, h: (y1 - y0).round() as i32 };
            tiles.push(Tile { rect, cols: tc as u32, rows: tr as u32 });
        }
        tiles
    }
}
