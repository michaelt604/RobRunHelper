//! Reads the inventory off a picture of the game window.
//!
//! How it works, in three steps:
//!
//! 1. **Tiles.** The inventory panels are painted in one flat colour, and
//!    every item tile is separated from its neighbours by a thin line of that
//!    colour. So every connected patch of "not panel colour" whose size is a
//!    whole number of slots is a tile. No fixed screen positions are used,
//!    which makes this independent of resolution, window size and scrolling.
//! 2. **Rarity.** The tile's background colour gives the rarity.
//! 3. **Item.** The game draws an item's icon centred in its tile at a fixed
//!    scale. The tile is shrunk to a small working size and compared against
//!    the icon thumbnails built from the game's own files (see `gamefiles`).
//!
//! Everything here is plain arithmetic on a pixel buffer; the Windows layer
//! only supplies the pixels.

mod matcher;
mod tiles;

pub use matcher::{Match, TemplateSet, Thumbnail};
pub use tiles::{find_tiles, Grid, Tile};
pub mod stacks;

use crate::grid::Rect;
use crate::overlay::HighlightBox;
use crate::Rarity;
use std::collections::{HashMap, HashSet};

/// Colour of the inventory panels and of the lines between tiles.
pub const PANEL_RGB: [u8; 3] = [58, 58, 55];
/// The panels are about 3% see-through, so what is behind them shifts each channel a
/// little: at most 2 darker (black behind) and 7 lighter (white behind). These are how far
/// below and above `PANEL_RGB` a channel may be and still count as panel when looking for
/// tile edges, with a point of slack either way.
pub const PANEL_BELOW: u8 = 3;
pub const PANEL_ABOVE: u8 = 8;
/// The same without the slack. Shaded ground in the game world sits about 4 below the
/// panel's green, and can cover a fifth of the screen, so the checks for "is a menu up" and
/// "has it moved" use this tighter band.
pub const PANEL_BELOW_STRICT: u8 = 2;
pub const PANEL_ABOVE_STRICT: u8 = 7;
/// Slot size, in pixels, that tiles are shrunk to before matching. Templates are built for this size.
pub const CANONICAL_SLOT: u32 = 48;
/// Gap between two slots as a fraction of the slot size (2.35 px for a 99 px slot).
pub const GAP_RATIO: f64 = 2.35 / 99.0;

/// A picture of the game's client area. `data` is 4 bytes per pixel in B, G, R, X order
/// (what Windows hands out), rows top to bottom, `stride` bytes per row.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub data: &'a [u8],
    /// The colour the menu panels have in this picture. `PANEL_RGB` unless it was measured
    /// on this screen (brightness, gamma and colour filters all move it).
    pub panel: [u8; 3],
}

impl<'a> Frame<'a> {
    pub fn new(width: u32, height: u32, data: &'a [u8]) -> Option<Self> {
        let stride = width as usize * 4;
        (data.len() >= stride * height as usize && width > 0 && height > 0).then_some(Self { width, height, stride, data, panel: PANEL_RGB })
    }

    #[inline]
    pub fn rgb(&self, x: u32, y: u32) -> [u8; 3] {
        let i = y as usize * self.stride + x as usize * 4;
        [self.data[i + 2], self.data[i + 1], self.data[i]]
    }

    /// The same picture, read with another panel colour.
    pub fn with_panel(mut self, panel: [u8; 3]) -> Self {
        self.panel = panel;
        self
    }

    #[inline]
    pub fn is_panel(&self, x: u32, y: u32) -> bool {
        self.panel_colour(self.rgb(x, y))
    }

    /// True when `rgb` is this picture's panel colour, give or take what shows through.
    #[inline]
    pub fn panel_colour(&self, rgb: [u8; 3]) -> bool {
        in_band(rgb, self.panel, PANEL_BELOW, PANEL_ABOVE)
    }

    #[inline]
    pub fn panel_colour_strict(&self, rgb: [u8; 3]) -> bool {
        // The panel is a touch greener than blue whatever shows through it; the shaded
        // ground that otherwise passes for it is the other way round. Measured relative to
        // the panel's own green and blue, so it holds for a tinted screen too.
        in_band(rgb, self.panel, PANEL_BELOW_STRICT, PANEL_ABOVE_STRICT) && rgb[1] as i32 - rgb[2] as i32 > self.panel[1] as i32 - self.panel[2] as i32 - 3
    }
}

#[inline]
fn in_band(rgb: [u8; 3], panel: [u8; 3], below: u8, above: u8) -> bool {
    rgb.iter().zip(panel).all(|(&c, p)| c as i32 + below as i32 >= p as i32 && c as i32 <= p as i32 + above as i32)
}

/// How far a pixel on a line between two tiles must differ (summed over red, green and
/// blue) from the tile next to it. Used where the line itself is not panel colour.
const LINE_CONTRAST: i32 = 16;
/// Two pixels this close count as the same flat colour.
const LINE_FLAT: i32 = 5;
/// How much a line's colour may change over a few pixels along it.
const LINE_EVEN: i32 = 9;

/// True when the pixel at (`x`, `y`) sits on a line between tiles. (`dx`, `dy`) points
/// across the line and is a few pixels long. `None` outside the frame.
///
/// On a dark scene the line is plain panel colour. The panels are see-through though, and a
/// bright wall or the sky behind lifts the line well out of that band, so a pixel also
/// counts when it stands out from the tiles beside it.
pub(crate) fn on_line(f: &Frame, x: i32, y: i32, dx: i32, dy: i32) -> Option<bool> {
    let get = |x: i32, y: i32| (x >= 0 && y >= 0 && (x as u32) < f.width && (y as u32) < f.height).then(|| f.rgb(x as u32, y as u32));
    let g = get(x, y)?;
    if f.panel_colour(g) {
        return Some(true);
    }
    Some(stands_out(f, x, y, dx, dy))
}

/// The colour-free half of `on_line`: an even line that stands out from what is beside it.
pub(crate) fn stands_out(f: &Frame, x: i32, y: i32, dx: i32, dy: i32) -> bool {
    let get = |x: i32, y: i32| (x >= 0 && y >= 0 && (x as u32) < f.width && (y as u32) < f.height).then(|| f.rgb(x as u32, y as u32));
    let Some(g) = get(x, y) else { return false };
    let apart = |o: Option<[u8; 3]>| o.map_or(0, |o| (0..3).map(|k| (g[k] as i32 - o[k] as i32).abs()).sum::<i32>());
    let (a, b) = (apart(get(x - dx, y - dy)), apart(get(x + dx, y + dy)));
    // Between two tiles the line differs from both. At the edge of a grid it is the same as
    // the panel beyond it and differs only from the tile.
    // A line is one even colour along its length; the picture of an item is not.
    let even = apart(get(x + dy.signum() * 3, y + dx.signum() * 3)) <= LINE_EVEN && apart(get(x - dy.signum() * 3, y - dx.signum() * 3)) <= LINE_EVEN;
    even && (a.min(b) >= LINE_CONTRAST || (a.max(b) >= LINE_CONTRAST && a.min(b) <= LINE_FLAT))
}

/// True when the pixel at (`x`, `y`) is on the line around a tile whose inside lies towards
/// (`dx`, `dy`): panel colour, or an even colour that stands out from the tile. Stricter
/// than `on_line`, which also accepts the edge of the tile next door: a box whose tile has
/// slid two pixels away must not pass.
fn on_outline(f: &Frame, x: i32, y: i32, dx: i32, dy: i32, by_contrast: bool) -> Option<bool> {
    let get = |x: i32, y: i32| (x >= 0 && y >= 0 && (x as u32) < f.width && (y as u32) < f.height).then(|| f.rgb(x as u32, y as u32));
    let g = get(x, y)?;
    if f.panel_colour(g) || !by_contrast {
        return Some(f.panel_colour(g));
    }
    let apart = |o: Option<[u8; 3]>| o.map_or(0, |o| (0..3).map(|k| (g[k] as i32 - o[k] as i32).abs()).sum::<i32>());
    let even = apart(get(x + dy.signum() * 3, y + dx.signum() * 3)) <= LINE_EVEN && apart(get(x - dy.signum() * 3, y - dx.signum() * 3)) <= LINE_EVEN;
    Some(even && apart(get(x + dx, y + dy)) >= LINE_CONTRAST)
}

/// True when (`x`, `y`) lies on a thin upright line: the same colour a little way up and
/// down, and clearly different from what is `reach` pixels to the left and to the right.
/// Uses no fixed colour at all. The caller keeps `x` and `y` far enough from the edges.
#[inline]
fn upright_line(f: &Frame, x: u32, y: u32, reach: u32) -> bool {
    let g = f.rgb(x, y);
    let apart = |o: [u8; 3]| (0..3).map(|k| (g[k] as i32 - o[k] as i32).abs()).sum::<i32>();
    apart(f.rgb(x - reach, y)) >= LINE_CONTRAST
        && apart(f.rgb(x + reach, y)) >= LINE_CONTRAST
        && apart(f.rgb(x, y - 3)) <= LINE_EVEN
        && apart(f.rgb(x, y + 3)) <= LINE_EVEN
        && apart(f.rgb(x, y - 8)) <= LINE_EVEN
        && apart(f.rgb(x, y + 8)) <= LINE_EVEN
}

/// A row of item slots found by its lines.
struct SlotRow {
    /// How many evenly spaced lines.
    lines: usize,
    /// Their colour: the colour of the menu panels there.
    colour: [u8; 3],
}

/// Fewest evenly spaced lines that count as a row of item slots.
const GRID_LINES: usize = 4;

/// Looks for a row of item slots between rows `y0` and `y1` of the picture by its shape
/// alone: several thin upright lines, evenly spaced. Returns how many lines it found and
/// their colour, which is the colour of the menu panels on this screen.
///
/// `screen_h` is the height of the whole game picture; `f` may be just a strip of it.
fn slot_lines(f: &Frame, y0: u32, y1: u32, screen_h: u32) -> Option<SlotRow> {
    let reach = ((screen_h as f64 * 0.00275).round() as u32).clamp(3, 8);
    let (y0, y1) = (y0.max(8), y1.min(f.height.saturating_sub(8)));
    if y1 <= y0 + 8 || f.width <= 2 * reach + 2 {
        return None;
    }
    let rows: Vec<u32> = (y0..y1).step_by(6).collect();
    let mut hits = vec![0u16; f.width as usize];
    for &y in &rows {
        for x in reach..f.width - reach {
            hits[x as usize] += upright_line(f, x, y, reach) as u16;
        }
    }
    // A line is two or three pixels wide: neighbouring columns that qualify are one line.
    let need = (rows.len() as u16).div_ceil(2);
    let mut lines: Vec<(f64, u32, u32)> = Vec::new();
    let mut x = 0usize;
    while x < hits.len() {
        if hits[x] >= need {
            let start = x;
            while x < hits.len() && hits[x] >= need {
                x += 1;
            }
            if x - start <= 2 * reach as usize {
                lines.push(((start + x - 1) as f64 / 2.0, start as u32, x as u32 - 1));
            }
        } else {
            x += 1;
        }
    }
    if lines.len() < GRID_LINES {
        return None;
    }
    // Slots are 2.5% to 12% of the screen height (more is allowed, for a cropped picture). Try the gap between each pair of
    // neighbouring lines as the spacing and follow it along the row; a wide item hides a
    // line, so the next one may be a few spacings on.
    let (min_pitch, max_pitch) = ((screen_h as f64 * 0.025).max(12.0), screen_h as f64 * 0.2);
    let mut best: Vec<usize> = Vec::new();
    for i in 0..lines.len() - 1 {
        let pitch = lines[i + 1].0 - lines[i].0;
        if pitch < min_pitch || pitch > max_pitch {
            continue;
        }
        let mut chain = vec![i];
        let mut last = i;
        for (j, line) in lines.iter().enumerate().skip(i + 1) {
            let d = line.0 - lines[last].0;
            let k = (d / pitch).round();
            if k > 4.0 {
                break;
            }
            if k >= 1.0 && (d - k * pitch).abs() <= 1.5 + 0.01 * d {
                chain.push(j);
                last = j;
            }
        }
        if chain.len() > best.len() {
            best = chain;
        }
    }
    if best.len() < GRID_LINES {
        return None;
    }
    // The lines' colour: the middle value of the pixels that qualified.
    let mut channels: [Vec<u8>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for &i in &best {
        for x in lines[i].1..=lines[i].2 {
            for &y in &rows {
                if x >= reach && x < f.width - reach && upright_line(f, x, y, reach) {
                    let c = f.rgb(x, y);
                    for k in 0..3 {
                        channels[k].push(c[k]);
                    }
                }
            }
        }
    }
    if channels[0].is_empty() {
        return None;
    }
    let colour = channels.map(|mut v| {
        let mid = v.len() / 2;
        *v.select_nth_unstable(mid).1
    });
    Some(SlotRow { lines: best.len(), colour })
}

/// The colour of the menu panels in this picture, measured from the lines between item
/// slots, or `None` when no row of slots is on screen. Works whatever the brightness,
/// gamma or colour filter, because it goes by the shape of the grid.
///
/// `screen_h` is the height of the whole game picture; `f` may be a strip of it.
pub fn measure_panel(f: &Frame, screen_h: u32) -> Option<[u8; 3]> {
    panel_colours(f, screen_h).first().copied()
}

/// Every panel colour the picture's rows of slots show, the one from the clearest row
/// first. More than one when a bright scene shows through the panels unevenly.
/// The menu panels are a dark, nearly neutral grey, whatever the screen settings: a tint
/// or a bright scene behind moves them a little, never to brown or near black. Evenly
/// spaced planks, fences and bricks in the game world are what this rules out.
fn could_be_panel(c: [u8; 3]) -> bool {
    let [r, g, b] = c.map(i32::from);
    let neutral = r - b <= 16 && b - r <= 16 && (g - r).abs() <= 24;
    // A bright desert behind the see-through panels warms them evenly, red over green over
    // blue by about the same steps (89,77,64 on Michael's screen); wood stays far redder.
    let warmed = r >= g && g >= b && r - b <= 32 && r - g <= 16 && g - b <= 18;
    (neutral || warmed) && r.min(g).min(b) >= 25 && r.max(g).max(b) <= 140
}

pub(crate) fn panel_colours(f: &Frame, screen_h: u32) -> Vec<[u8; 3]> {
    let band = ((screen_h as f64 * 0.05) as u32).max(24);
    let mut found: Vec<SlotRow> = Vec::new();
    let mut y = 0;
    while y + band / 2 < f.height {
        found.extend(slot_lines(f, y, y + band, screen_h).filter(|r| could_be_panel(r.colour)));
        y += band / 2;
    }
    found.sort_by_key(|r| std::cmp::Reverse(r.lines));
    let mut colours: Vec<[u8; 3]> = Vec::new();
    for r in &found {
        if colours.len() < 8 && !colours.iter().any(|o| (0..3).all(|k| o[k].abs_diff(r.colour[k]) <= 3)) {
            colours.push(r.colour);
        }
    }
    colours
}

/// Below this share of panel colour, no inventory-like menu is on screen.
pub const MENU_OPEN_SHARE: f32 = 0.05;

/// Below this share an open menu counts as closed. Lower than `MENU_OPEN_SHARE`, so a
/// small panel near the limit does not flicker open and shut.
pub const MENU_STAYS_OPEN_SHARE: f32 = 0.03;

/// Fraction of pixels that are panel colour, looking at every `step`-th pixel.
/// Cheap enough to run several times a second to notice a menu opening.
pub fn panel_share(f: &Frame, step: u32) -> f32 {
    let step = step.max(1);
    let (mut total, mut panel) = (0u32, 0u32);
    let mut y = step / 2;
    while y < f.height {
        let mut x = step / 2;
        while x < f.width {
            total += 1;
            panel += f.panel_colour_strict(f.rgb(x, y)) as u32;
            x += step;
        }
        y += step;
    }
    if total > 0 {
        panel as f32 / total as f32
    } else {
        0.0
    }
}

/// The most common colours in the frame (rounded to steps of 4) with the share of the
/// picture each one covers, looking at every `step`-th pixel. For the log only: it shows
/// what colour the game's panels have on a PC where menus are not being recognised.
pub fn common_colours(f: &Frame, step: u32, count: usize) -> Vec<([u8; 3], f32)> {
    let step = step.max(1);
    let mut seen = std::collections::HashMap::<[u8; 3], u32>::new();
    let mut total = 0u32;
    let mut y = step / 2;
    while y < f.height {
        let mut x = step / 2;
        while x < f.width {
            let c = f.rgb(x, y);
            *seen.entry([c[0] & !3, c[1] & !3, c[2] & !3]).or_default() += 1;
            total += 1;
            x += step;
        }
        y += step;
    }
    let mut list: Vec<_> = seen.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    list.truncate(count);
    list.into_iter().map(|(c, n)| (c, n as f32 / total.max(1) as f32)).collect()
}

/// How much panel colour each row of the frame holds. The thin lines between tiles make
/// this profile change as soon as a grid scrolls or a tile appears, moves or is covered,
/// while hovering and lighting changes in the 3D world behind leave it almost untouched.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PanelProfile {
    pub rows: Vec<u16>,
    pub total: u32,
}

impl PanelProfile {
    pub fn of(f: &Frame) -> Self {
        let w = f.width as usize;
        let mut rows = Vec::with_capacity(f.height as usize);
        let mut total = 0u32;
        for y in 0..f.height as usize {
            let row = &f.data[y * f.stride..y * f.stride + w * 4];
            let n = row.as_chunks::<4>().0.iter().filter(|px| f.panel_colour_strict([px[2], px[1], px[0]])).count();
            rows.push(n.min(u16::MAX as usize) as u16);
            total += n as u32;
        }
        Self { rows, total }
    }

    pub fn share(&self, f: &Frame) -> f32 {
        self.total as f32 / (f.width as f32 * f.height as f32)
    }

    /// True when the layout moved between the two frames. Scrolling a grid by even two
    /// pixels shifts every gap line and changes about 2% of the profile; the threshold
    /// sits well below that and above pixel noise from the world behind the panels.
    pub fn moved_since(&self, earlier: &PanelProfile) -> bool {
        if self.rows.len() != earlier.rows.len() {
            return true;
        }
        let diff: u32 = self.rows.iter().zip(&earlier.rows).map(|(a, b)| a.abs_diff(*b) as u32).sum();
        diff > self.total.max(earlier.total) / 200
    }
}

/// Middle colour of the two side strips of a tile between `y0` and `y1` (fractions of its
/// height). The sides are clear of the icon, the stack count and the corner markers.
fn side_colour(f: &Frame, t: &Tile, y0: f64, y1: f64) -> Option<[i32; 3]> {
    let r = t.rect;
    let mut channels: [Vec<u8>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let slot_w = r.w as f64 / t.cols.max(1) as f64;
    let (ya, yb) = (r.y + (r.h as f64 * y0) as i32, r.y + (r.h as f64 * y1) as i32);
    for (xa, xb) in [(0.08, 0.16), (0.84, 0.92)] {
        // Measured in slots from the nearer edge, so wide tiles are sampled like narrow ones.
        let (xa, xb) = if xa < 0.5 { (r.x as f64 + slot_w * xa, r.x as f64 + slot_w * xb) } else { ((r.x + r.w) as f64 - slot_w * (1.0 - xa), (r.x + r.w) as f64 - slot_w * (1.0 - xb)) };
        for y in ya..yb {
            for x in xa as i32..xb as i32 {
                if x < 0 || y < 0 || x as u32 >= f.width || y as u32 >= f.height {
                    return None;
                }
                let c = f.rgb(x as u32, y as u32);
                for k in 0..3 {
                    channels[k].push(c[k]);
                }
            }
        }
    }
    if channels[0].is_empty() {
        return None;
    }
    Some(channels.map(|mut v| {
        let mid = v.len() / 2;
        *v.select_nth_unstable(mid).1 as i32
    }))
}

/// The rarity shown by a tile's background, or `None` for an empty slot.
///
/// The background fades from near black at the top to the rarity's colour at the bottom.
/// Measured a little below the middle: grey (49, 48, 48), green (42, 62, 39), purple
/// (78, 50, 87), gold (123, 104, 34). An empty slot is a flat (45, 44, 42) top to bottom,
/// which is what tells it from a grey tile.
pub fn tile_rarity(f: &Frame, t: &Tile) -> Option<Rarity> {
    let [r, g, b] = side_colour(f, t, 0.52, 0.70)?;
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    if mx - mn < 12 {
        let top = side_colour(f, t, 0.06, 0.16)?;
        let fade = (r + g + b - top.iter().sum::<i32>()) / 3;
        return (fade >= 5).then_some(Rarity::Common);
    }
    Some(if g >= r && g >= b {
        Rarity::Uncommon
    } else if r > b && g > b {
        Rarity::Legendary
    } else {
        Rarity::Epic
    })
}

/// True when the whole tile is one flat dark colour, as an empty slot is. A tile covered by a
/// tooltip, a bar or a hover glow has text, edges or a gradient and does not pass.
pub fn is_empty_slot(f: &Frame, r: Rect) -> bool {
    let (x0, y0, x1, y1) = (r.x + r.w / 10, r.y + r.h / 10, r.x + r.w * 9 / 10, r.y + r.h * 9 / 10);
    if x0 < 0 || y0 < 0 || x1 as u32 > f.width || y1 as u32 > f.height || x1 <= x0 || y1 <= y0 {
        return false;
    }
    let (mut sum, mut sum2, mut n) = ([0f64; 3], [0f64; 3], 0f64);
    for y in (y0..y1).step_by(3) {
        for x in (x0..x1).step_by(3) {
            let c = f.rgb(x as u32, y as u32);
            for k in 0..3 {
                sum[k] += c[k] as f64;
                sum2[k] += (c[k] as f64).powi(2);
            }
            n += 1.0;
        }
    }
    (0..3).all(|k| {
        let mean = sum[k] / n;
        let sd = (sum2[k] / n - mean * mean).max(0.0).sqrt();
        sd < 6.0 && mean < 80.0
    })
}

/// One recognised item on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct SeenItem {
    /// The game's own item id, such as `ring_5`.
    pub id: String,
    pub rect: Rect,
    pub rarity: Rarity,
    pub score: f32,
    pub collection: bool,
    /// How many are in the stack, read from the number in the tile's corner. `None` when
    /// a number is there but could not be read.
    pub count: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Detection {
    /// Every slot and tile of the grids on screen, empty slots included.
    pub grid: Vec<Rect>,
    /// True when inventory tiles were found at all.
    pub inventory_open: bool,
    pub items: Vec<SeenItem>,
    /// Tiles found, and how many of those had a readable rarity background.
    pub tiles: usize,
    pub rated: usize,
    /// Slot size the grid was read at, in pixels.
    pub slot: f32,
    /// False when the time budget ran out before every tile was named.
    pub complete: bool,
    /// The panel colour the tiles were read with. Differs from the frame's own when that
    /// did not work and the colour had to be measured from the slot lines.
    pub panel: [u8; 3],
    /// Tiles that hold an item the matcher could not name with confidence, with its best
    /// guess. For the log, so a missed item can be tracked down.
    pub unsure: Vec<Unsure>,
    /// Slots that are plainly empty: one flat colour across the whole slot.
    pub empty: Vec<Rect>,
}

/// An item tile that was not named: the closest icon and how close it and the next one were.
#[derive(Debug, Clone, PartialEq)]
pub struct Unsure {
    pub rect: Rect,
    pub rarity: Rarity,
    pub guess: String,
    pub score: f32,
    pub runner_up: f32,
}

impl Detection {
    /// What was found and where, for telling whether two looks saw the same thing.
    pub fn signature(&self) -> Vec<(Rect, String)> {
        self.items.iter().map(|i| (i.rect, i.id.clone())).collect()
    }

    /// Guards for the collection items, the ones that get a box.
    pub fn guards(&self, f: &Frame) -> Vec<Guard> {
        self.items.iter().filter(|i| i.collection).filter_map(|i| Guard::of(f, i.rect)).collect()
    }

    /// Boxes for the collection items, in the frame's own coordinates.
    pub fn boxes(&self) -> Vec<HighlightBox> {
        self.items.iter().filter(|i| i.collection).map(|i| HighlightBox { rect: i.rect, rarity: i.rarity }).collect()
    }
}

/// A match must score at least this, and beat the runner-up by `MIN_MARGIN`, to count.
pub const MIN_SCORE: f32 = 0.72;
pub const MIN_MARGIN: f32 = 0.12;
/// A match below `MIN_SCORE` still counts at this score with this lead over the runner-up.
pub const LOW_SCORE: f32 = 0.60;
pub const LOW_SCORE_MARGIN: f32 = 0.18;

/// What a tile looked like when its box was drawn, to notice later that it has changed
/// or moved. Cheap enough to check several times a second.
#[derive(Debug, Clone, PartialEq)]
pub struct Guard {
    rect: Rect,
    /// Average colour of a 4 by 4 grid of blocks across the tile.
    print: [[u8; 3]; 16],
}

/// Largest change in a block's average colour that still counts as the same tile. The
/// world showing faintly through a tile moves it by a few levels; another item, a hover
/// highlight or a two pixel scroll moves it by far more.
const GUARD_TOLERANCE: u8 = 14;
/// Beyond this the tile is certainly not the same one.
const GUARD_BROKEN: u8 = 40;

impl Guard {
    pub fn of(f: &Frame, rect: Rect) -> Option<Self> {
        Some(Self { rect, print: Self::print(f, rect)? })
    }

    fn print(f: &Frame, r: Rect) -> Option<[[u8; 3]; 16]> {
        if r.x < 0 || r.y < 0 || r.w < 8 || r.h < 8 || (r.x + r.w) as u32 > f.width || (r.y + r.h) as u32 > f.height {
            return None;
        }
        let mut out = [[0u8; 3]; 16];
        for (i, block) in out.iter_mut().enumerate() {
            let (bx, by) = ((i % 4) as i32, (i / 4) as i32);
            let (x0, x1) = (r.x + r.w * bx / 4, r.x + r.w * (bx + 1) / 4);
            let (y0, y1) = (r.y + r.h * by / 4, r.y + r.h * (by + 1) / 4);
            let (mut sum, mut n) = ([0u32; 3], 0u32);
            // Every other pixel is plenty for an average.
            for y in (y0..y1).step_by(2) {
                for x in (x0..x1).step_by(2) {
                    let c = f.rgb(x as u32, y as u32);
                    for k in 0..3 {
                        sum[k] += c[k] as u32;
                    }
                    n += 1;
                }
            }
            *block = sum.map(|s| (s / n.max(1)) as u8);
        }
        Some(out)
    }

    /// True while the tile is still where it was and looks the same.
    pub fn holds(&self, f: &Frame) -> bool {
        self.check(f) == GuardState::Holds
    }

    /// Compares the tile with how it looked when the box was drawn: its colours, and the
    /// line of panel colour on all four sides.
    pub fn check(&self, f: &Frame) -> GuardState {
        self.check_in(f, 0, 0)
    }

    /// The same check on a picture of only part of the game area, whose top-left corner is
    /// at (`left`, `top`) of the full one. Lets the caller copy just the boxed region.
    pub fn check_in(&self, f: &Frame, left: i32, top: i32) -> GuardState {
        let here = Guard { rect: Rect { x: self.rect.x - left, y: self.rect.y - top, ..self.rect }, print: self.print };
        here.check_whole(f)
    }

    fn check_whole(&self, f: &Frame) -> GuardState {
        let Some(now) = Self::print(f, self.rect) else { return GuardState::Broken };
        let change = self.print.iter().zip(&now).flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| x.abs_diff(*y))).max().unwrap_or(0);
        let outline = self.outline(f);
        if change > GUARD_BROKEN || outline < 0.25 {
            GuardState::Broken
        } else if change > GUARD_TOLERANCE || outline < 0.5 {
            GuardState::Doubtful
        } else {
            GuardState::Holds
        }
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// The same guard for the tile moved by `dy` pixels, as when its row scrolled.
    pub fn shifted(&self, dy: i32) -> Guard {
        Guard { rect: Rect { y: self.rect.y + dy, ..self.rect }, print: self.print }
    }

    /// How much of the weakest of the four lines around the tile is still there.
    fn outline(&self, f: &Frame) -> f64 {
        let r = self.rect;
        let reach = (r.w.min(r.h) / 24).clamp(3, 8);
        let side = |horizontal: bool, at: i32, outward: i32| -> f64 {
            // The line sits just outside the tile; rounding can put it a pixel further out.
            let mut best = 0.0f64;
            for shift in [0, 1] {
                let (mut total, mut hits) = (0u32, 0u32);
                for k in 0..24 {
                    let along = 0.15 + 0.7 * k as f64 / 23.0;
                    let (x, y) = if horizontal { (r.x + (r.w as f64 * along) as i32, at + shift * outward) } else { (at + shift * outward, r.y + (r.h as f64 * along) as i32) };
                    // Towards the inside of the tile.
                    let (dx, dy) = if horizontal { (0, -outward * reach) } else { (-outward * reach, 0) };
                    // Standing out only counts on the middle of the line: its outer edge
                    // still stands out from a tile that has slid two pixels.
                    if let Some(hit) = on_outline(f, x, y, dx, dy, shift == 0) {
                        total += 1;
                        hits += hit as u32;
                    }
                }
                if total >= 12 {
                    best = best.max(hits as f64 / total as f64);
                }
            }
            best
        };
        side(true, r.y - 1, -1).min(side(true, r.y + r.h, 1)).min(side(false, r.x - 1, -1)).min(side(false, r.x + r.w, 1))
    }
}

/// What a guard makes of its tile now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardState {
    Holds,
    /// Changed a little: the world moving behind the see-through panels can do this for a
    /// moment. Worth a second check before acting.
    Doubtful,
    /// Changed a lot: another item, or the grid moved.
    Broken,
}

/// Small pictures of every collection item, for the window, cut from the thumbnails built
/// from the player's own game files.
pub fn collection_thumbnails(templates: &[u8]) -> Vec<Thumbnail> {
    let ids = crate::collections::collection_item_ids();
    matcher::thumbnails(templates, |id| ids.contains(id))
}

/// Most tiles one look will consider.
pub const MAX_TILES: usize = 400;
/// A match this good needs only this much margin over the next icon.
const STRONG_SCORE: f32 = 0.90;
const STRONG_MARGIN: f32 = 0.04;

/// Finds and names the items in a frame. Keeps a cache so tiles that look exactly the
/// same as last time are not matched again, and remembers what stood where, so a tile
/// that only shifted a few levels (the world behind the see-through panels) is not
/// matched again either.
pub struct Detector {
    templates: TemplateSet,
    collection: HashSet<String>,
    cache: HashMap<u64, Option<Match>>,
    /// What the last look saw at each place: the shrunk tile and what it matched.
    recent: Vec<(Rect, matcher::CanonicalTile, Option<Match>)>,
    /// Threads that name tiles side by side.
    threads: usize,
}

/// How many threads name tiles at once: half the cores, so the game keeps the rest.
fn matching_threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 6)
}

impl Detector {
    /// Takes the icon thumbnails (built from the player's own game files by
    /// `gamefiles::icons::build_templates`) and loads the list of collection items.
    pub fn new(templates: &[u8]) -> Result<Self, String> {
        let templates = TemplateSet::load(templates)?;
        Ok(Self { templates, collection: crate::collections::collection_item_ids(), cache: HashMap::new(), recent: Vec::new(), threads: matching_threads() })
    }

    /// Names tiles on this many threads at once (1 for one at a time).
    pub fn set_threads(&mut self, n: usize) {
        self.threads = n.max(1);
    }

    /// Changes which items count as collection items (get a box), for hidden sets.
    pub fn set_collection(&mut self, ids: HashSet<String>) {
        self.collection = ids;
    }

    pub fn detect(&mut self, f: &Frame) -> Detection {
        self.detect_within(f, None)
    }

    /// Like `detect`, but stops naming new tiles once `budget` has passed and says so in
    /// `complete`. Tiles named so far are remembered, so calling again finishes the job.
    pub fn detect_within(&mut self, f: &Frame, budget: Option<std::time::Duration>) -> Detection {
        let started = std::time::Instant::now();
        let Some(mut grid) = find_tiles(f) else {
            return Detection { complete: true, ..Detection::default() };
        };
        // No real menu shows this many tiles; something else on screen resembles a grid.
        let mut complete = grid.tiles.len() <= MAX_TILES;
        grid.tiles.truncate(MAX_TILES);
        if self.cache.len() > 4000 {
            self.cache.clear();
        }
        // First every tile with an item is shrunk and looked up; what is left is matched
        // on several threads at once, in rounds, so a time budget can still stop it.
        let mut tiles: Vec<(usize, Rarity, matcher::CanonicalTile, Option<Option<Match>>)> = Vec::new();
        let mut empty = Vec::new();
        for (i, t) in grid.tiles.iter().enumerate() {
            let Some(rarity) = tile_rarity(f, t) else {
                if is_empty_slot(f, t.rect) {
                    empty.push(t.rect);
                }
                continue;
            };
            let canon = matcher::canonical_tile(f, t);
            let known =
                self.cache.get(&canon.key()).copied().or_else(|| self.recent.iter().find(|(r, c, _)| *r == t.rect && c.close_to(&canon)).map(|(_, _, m)| *m));
            tiles.push((i, rarity, canon, known));
        }
        let todo: Vec<usize> = (0..tiles.len()).filter(|&k| tiles[k].3.is_none()).collect();
        let round = self.threads * 4;
        for chunk in todo.chunks(round.max(1)) {
            if budget.is_some_and(|b| started.elapsed() >= b) {
                complete = false;
                break;
            }
            let templates = &self.templates;
            let per = chunk.len().div_ceil(self.threads);
            let found: Vec<Option<Match>> = if self.threads <= 1 || chunk.len() <= 1 {
                chunk.iter().map(|&k| templates.best(&tiles[k].2)).collect()
            } else {
                let tiles = &tiles;
                std::thread::scope(|s| {
                    let handles: Vec<_> =
                        chunk.chunks(per).map(|part| s.spawn(move || part.iter().map(|&k| templates.best(&tiles[k].2)).collect::<Vec<_>>())).collect();
                    handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
                })
            };
            for (&k, m) in chunk.iter().zip(found) {
                self.cache.insert(tiles[k].2.key(), m);
                tiles[k].3 = Some(m);
            }
        }
        let mut items = Vec::new();
        let rated = tiles.len();
        let mut unsure = Vec::new();
        let mut recent = Vec::with_capacity(tiles.len());
        for (i, rarity, canon, found) in tiles {
            let t = &grid.tiles[i];
            let Some(found) = found else { continue };
            recent.push((t.rect, canon, found));
            if let Some(m) = found {
                let id = self.templates.id(m.index).to_string();
                let collection = self.collection.contains(&id);
                // Close look-alikes (three grades of the same crystal, say) leave little
                // margin. That only matters when it could change whether the tile gets a
                // box: if the runner-up is the same kind, or the match is very strong, the
                // answer stands.
                let margin = m.score - m.runner_up;
                let same_kind = m.runner_up_index.is_some_and(|i| self.collection.contains(self.templates.id(i)) == collection);
                let clear = margin >= MIN_MARGIN || (same_kind && margin >= 0.0) || (m.score >= STRONG_SCORE && margin >= STRONG_MARGIN);
                // A weaker match still counts when nothing else comes close: at some screen
                // sizes a few icons (night-vision goggles) never score higher once shrunk.
                if (m.score >= MIN_SCORE && clear) || (m.score >= LOW_SCORE && margin >= LOW_SCORE_MARGIN) {
                    let count = stacks::read_count(f, t.rect, grid.slot as f32);
                    items.push(SeenItem { id, rect: t.rect, rarity, score: m.score, collection, count });
                } else {
                    unsure.push(Unsure { rect: t.rect, rarity, guess: id, score: m.score, runner_up: m.runner_up });
                }
            }
        }
        self.recent = recent;
        Detection { grid: grid.tiles.iter().map(|t| t.rect).collect(), inventory_open: true, items, tiles: grid.tiles.len(), rated, slot: grid.slot as f32, complete, panel: grid.panel, unsure, empty }
    }
}
