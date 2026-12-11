use super::{Frame, Tile, CANONICAL_SLOT, GAP_RATIO};

/// Result of comparing a tile with every icon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Match {
    /// Index into the template set.
    pub index: usize,
    /// Best similarity, from -1 to 1.
    pub score: f32,
    /// Similarity of the next best, different icon.
    pub runner_up: f32,
    /// Which icon that was, if there was one.
    pub runner_up_index: Option<usize>,
}

/// A tile shrunk to the working size, as RGB floats, plus a half-size copy for the first pass.
pub struct CanonicalTile {
    pub cols: u32,
    pub rows: u32,
    full: Image,
    half: Image,
}

impl CanonicalTile {
    /// A key that is equal for tiles that look exactly the same.
    pub fn key(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325 ^ ((self.cols as u64) << 8 | self.rows as u64);
        for v in &self.half.px {
            h = (h ^ (*v as u64)).wrapping_mul(0x100000001b3);
        }
        h
    }

    /// True when `other` is the same picture give or take a few levels: what the world
    /// moving faintly behind a see-through panel does to a tile that did not change.
    pub fn close_to(&self, other: &CanonicalTile) -> bool {
        if self.cols != other.cols || self.rows != other.rows || self.half.px.len() != other.half.px.len() || self.half.px.is_empty() {
            return false;
        }
        let (mut sum, mut worst) = (0f32, 0f32);
        for (a, b) in self.half.px.iter().zip(&other.half.px) {
            let d = (a - b).abs();
            sum += d;
            worst = worst.max(d);
        }
        sum / (self.half.px.len() as f32) <= 4.0 && worst <= 28.0
    }
}

#[derive(Clone)]
struct Image {
    w: usize,
    h: usize,
    /// RGB interleaved.
    px: Vec<f32>,
}

fn canonical_len(span: u32) -> usize {
    let slot = CANONICAL_SLOT as f64;
    (slot * span as f64 + (span - 1) as f64 * slot * GAP_RATIO).round() as usize
}

/// Area-averaging resize of a region of the frame.
fn shrink_frame(f: &Frame, x0: i32, y0: i32, sw: i32, sh: i32, dw: usize, dh: usize) -> Image {
    let mut px = vec![0f32; dw * dh * 3];
    let (fx, fy) = (sw as f64 / dw as f64, sh as f64 / dh as f64);
    for dy in 0..dh {
        let (ya, yb) = (dy as f64 * fy, (dy + 1) as f64 * fy);
        for dx in 0..dw {
            let (xa, xb) = (dx as f64 * fx, (dx + 1) as f64 * fx);
            let mut acc = [0f64; 3];
            let mut wsum = 0f64;
            let mut sy = ya.floor() as i32;
            while (sy as f64) < yb {
                let wy = ((sy + 1) as f64).min(yb) - (sy as f64).max(ya);
                let mut sx = xa.floor() as i32;
                while (sx as f64) < xb {
                    let wx = ((sx + 1) as f64).min(xb) - (sx as f64).max(xa);
                    let (px_x, px_y) = ((x0 + sx.min(sw - 1)).clamp(0, f.width as i32 - 1), (y0 + sy.min(sh - 1)).clamp(0, f.height as i32 - 1));
                    let c = f.rgb(px_x as u32, px_y as u32);
                    let wgt = wx * wy;
                    for k in 0..3 {
                        acc[k] += c[k] as f64 * wgt;
                    }
                    wsum += wgt;
                    sx += 1;
                }
                sy += 1;
            }
            let o = (dy * dw + dx) * 3;
            for k in 0..3 {
                px[o + k] = (acc[k] / wsum) as f32;
            }
        }
    }
    Image { w: dw, h: dh, px }
}

fn halve(src: &Image) -> Image {
    let (w, h) = (src.w / 2, src.h / 2);
    let mut px = vec![0f32; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            for k in 0..3 {
                let at = |xx: usize, yy: usize| src.px[(yy * src.w + xx) * 3 + k];
                px[(y * w + x) * 3 + k] = (at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1)) / 4.0;
            }
        }
    }
    Image { w, h, px }
}

pub fn canonical_tile(f: &Frame, t: &Tile) -> CanonicalTile {
    let full = shrink_frame(f, t.rect.x, t.rect.y, t.rect.w, t.rect.h, canonical_len(t.cols), canonical_len(t.rows));
    let half = halve(&full);
    CanonicalTile { cols: t.cols, rows: t.rows, full, half }
}

/// An icon prepared for comparing: only its opaque pixels, with their mean removed.
struct Sprite {
    w: usize,
    h: usize,
    /// (x, y) of each opaque pixel.
    at: Vec<(u16, u16)>,
    /// Mean-free RGB of each opaque pixel.
    val: Vec<[f32; 3]>,
    /// Sum of squares of `val`.
    energy: f32,
}

impl Sprite {
    fn new(w: usize, h: usize, rgba: &[f32]) -> Self {
        let mut at = Vec::new();
        let mut val = Vec::new();
        let mut mean = [0f64; 3];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                if rgba[o + 3] > 128.0 {
                    at.push((x as u16, y as u16));
                    val.push([rgba[o], rgba[o + 1], rgba[o + 2]]);
                    for k in 0..3 {
                        mean[k] += rgba[o + k] as f64;
                    }
                }
            }
        }
        // One mean over all three channels, so colour differences count.
        let m = ((mean[0] + mean[1] + mean[2]) / (3.0 * val.len().max(1) as f64)) as f32;
        let mut energy = 0f32;
        for v in &mut val {
            for c in v.iter_mut() {
                *c -= m;
                energy += *c * *c;
            }
        }
        Self { w, h, at, val, energy }
    }

    fn halved(w: usize, h: usize, rgba: &[f32]) -> Self {
        let (hw, hh) = ((w / 2).max(1), (h / 2).max(1));
        let mut out = vec![0f32; hw * hh * 4];
        for y in 0..hh {
            for x in 0..hw {
                for k in 0..4 {
                    let at = |xx: usize, yy: usize| rgba[(yy.min(h - 1) * w + xx.min(w - 1)) * 4 + k];
                    out[(y * hw + x) * 4 + k] = (at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1)) / 4.0;
                }
            }
        }
        Self::new(hw, hh, &out)
    }

    /// Normalised cross-correlation with the image when the sprite is centred plus an offset.
    fn score(&self, img: &Image, dx: i32, dy: i32) -> f32 {
        let ox = (img.w as i32 - self.w as i32) / 2 + dx;
        let oy = (img.h as i32 - self.h as i32) / 2 + dy;
        if ox < 0 || oy < 0 || ox as usize + self.w > img.w || oy as usize + self.h > img.h || self.at.is_empty() {
            return -1.0;
        }
        let (ox, oy) = (ox as usize, oy as usize);
        let (mut sum, mut sum2, mut dot) = (0f32, 0f32, 0f32);
        for (&(x, y), v) in self.at.iter().zip(&self.val) {
            let o = ((oy + y as usize) * img.w + ox + x as usize) * 3;
            let p = &img.px[o..o + 3];
            sum += p[0] + p[1] + p[2];
            sum2 += p[0] * p[0] + p[1] * p[1] + p[2] * p[2];
            dot += p[0] * v[0] + p[1] * v[1] + p[2] * v[2];
        }
        let n = (self.at.len() * 3) as f32;
        let var = sum2 - sum * sum / n;
        let den = (var * self.energy).sqrt();
        if den > 1e-3 {
            dot / den
        } else {
            -1.0
        }
    }

    fn best_score(&self, img: &Image, reach: i32) -> f32 {
        let mut best = -1f32;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                best = best.max(self.score(img, dx, dy));
            }
        }
        best
    }
}

struct Template {
    id: String,
    full: Sprite,
    half: Sprite,
}

/// The icon thumbnails every tile is compared against.
pub struct TemplateSet {
    templates: Vec<Template>,
}

/// How many first-pass candidates get the careful second pass.
const SHORTLIST: usize = 12;

/// A small picture of an item: width, height and RGBA pixels.
pub struct Thumbnail {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The thumbnails of the items `wanted` picks, straight from the template file. The
/// window uses them as item pictures, so no second set of pictures has to ship.
pub fn thumbnails(bytes: &[u8], wanted: impl Fn(&str) -> bool) -> Vec<Thumbnail> {
    let mut out = Vec::new();
    if bytes.len() < 8 || &bytes[..4] != b"RRT1" {
        return out;
    }
    let count = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
    let Ok(raw) = miniz_oxide::inflate::decompress_to_vec_zlib(&bytes[8..]) else { return out };
    let mut i = 0usize;
    for _ in 0..count {
        let Some(&n) = raw.get(i) else { break };
        let Some(id) = raw.get(i + 1..i + 1 + n as usize) else { break };
        i += 1 + n as usize;
        let (Some(&w), Some(&h)) = (raw.get(i), raw.get(i + 1)) else { break };
        i += 2;
        let Some(rgba) = raw.get(i..i + w as usize * h as usize * 4) else { break };
        i += rgba.len();
        let id = String::from_utf8_lossy(id).into_owned();
        if wanted(&id) {
            out.push(Thumbnail { id, width: w as u32, height: h as u32, rgba: rgba.to_vec() });
        }
    }
    out
}

impl TemplateSet {
    /// Reads the file written by `gamefiles::icons::build_templates`.
    pub fn load(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 8 || &bytes[..4] != b"RRT1" {
            return Err("not a template file".into());
        }
        let slot = u16::from_le_bytes([bytes[4], bytes[5]]) as u32;
        let count = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        if slot != CANONICAL_SLOT {
            return Err(format!("templates were built for slot size {slot}, expected {CANONICAL_SLOT}"));
        }
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&bytes[8..]).map_err(|e| format!("template file is damaged: {e:?}"))?;
        let mut templates = Vec::with_capacity(count);
        let mut i = 0usize;
        let short = || "template file is cut short".to_string();
        for _ in 0..count {
            let n = *raw.get(i).ok_or_else(short)? as usize;
            let id = String::from_utf8_lossy(raw.get(i + 1..i + 1 + n).ok_or_else(short)?).into_owned();
            i += 1 + n;
            let (w, h) = (*raw.get(i).ok_or_else(short)? as usize, *raw.get(i + 1).ok_or_else(short)? as usize);
            i += 2;
            let rgba: Vec<f32> = raw.get(i..i + w * h * 4).ok_or_else(short)?.iter().map(|&b| b as f32).collect();
            i += w * h * 4;
            templates.push(Template { id, full: Sprite::new(w, h, &rgba), half: Sprite::halved(w, h, &rgba) });
        }
        Ok(Self { templates })
    }

    pub fn len(&self) -> usize {
        self.templates.len()
    }

    pub fn is_empty(&self) -> bool {
        self.templates.is_empty()
    }

    pub fn id(&self, index: usize) -> &str {
        &self.templates[index].id
    }

    /// Best matching icon for a tile. Two passes: a quick one at half size over every icon
    /// that could fit the tile, then a careful one over the best few.
    pub fn best(&self, tile: &CanonicalTile) -> Option<Match> {
        let (cw, ch) = (tile.full.w, tile.full.h);
        let mut first: Vec<(f32, usize)> = self
            .templates
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                let (w, h) = (t.full.w, t.full.h);
                // Must fit, and must not be a small icon lost in a big tile.
                w <= cw + 1 && h <= ch + 1 && !((w as f64) < cw as f64 * 0.45 && (h as f64) < ch as f64 * 0.45)
            })
            .map(|(i, t)| (t.half.best_score(&tile.half, 1), i))
            .collect();
        first.sort_by(|a, b| b.0.total_cmp(&a.0));
        first.truncate(SHORTLIST);
        let mut second: Vec<(f32, usize)> = first.iter().map(|&(_, i)| (self.templates[i].full.best_score(&tile.full, 2), i)).collect();
        second.sort_by(|a, b| b.0.total_cmp(&a.0));
        let &(score, index) = second.first()?;
        Some(Match { index, score, runner_up: second.get(1).map_or(-1.0, |s| s.0), runner_up_index: second.get(1).map(|s| s.1) })
    }
}
