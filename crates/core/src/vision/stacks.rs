//! Reads the stack count the game prints in the bottom-right corner of an item tile.
//!
//! The count is near-white text in one fixed font, at a fixed place and size relative to
//! the slot. Each bright blob of the right height on the text's baseline is cut out, shrunk
//! to a small grid and compared with the ten digit shapes. Anything that does not read
//! cleanly gives `None`, so a wrong number is rarer than no number.

use super::Frame;
use crate::grid::Rect;

/// (width / height of the digit's outline, its shape on an 8 by 12 grid). Built by tools/build_digits.py.
const DIGITS: [(f32, [u8; 96]); 10] = [
    (0.557, [0, 76, 203, 250, 245, 191, 54, 0, 63, 252, 255, 193, 212, 255, 243, 36, 178, 255, 180, 0, 3, 216, 255, 141, 238, 255, 110, 0, 0, 149, 255, 201, 255, 255, 89, 0, 0, 127, 255, 228, 255, 255, 87, 0, 0, 125, 255, 233, 255, 255, 87, 0, 0, 125, 255, 233, 255, 255, 89, 0, 0, 127, 255, 227, 242, 255, 109, 0, 0, 146, 255, 203, 176, 255, 186, 0, 3, 217, 255, 137, 61, 252, 255, 194, 212, 255, 242, 33, 0, 72, 202, 250, 245, 191, 53, 0]),
    (0.382, [0, 0, 0, 28, 81, 142, 204, 234, 69, 151, 225, 255, 255, 255, 255, 239, 217, 255, 246, 200, 233, 255, 255, 239, 93, 55, 4, 0, 191, 255, 255, 239, 0, 0, 0, 0, 191, 255, 255, 239, 0, 0, 0, 0, 191, 255, 255, 239, 0, 0, 0, 0, 191, 255, 255, 239, 0, 0, 0, 0, 191, 255, 255, 239, 0, 0, 0, 0, 191, 255, 255, 239, 0, 0, 0, 0, 191, 255, 255, 239, 0, 0, 0, 0, 191, 255, 255, 239, 0, 0, 0, 0, 191, 255, 255, 239]),
    (0.580, [0, 77, 199, 247, 247, 201, 80, 0, 89, 254, 255, 194, 210, 255, 254, 70, 217, 255, 164, 0, 5, 227, 255, 163, 212, 213, 80, 0, 0, 181, 255, 180, 0, 0, 0, 0, 7, 229, 255, 128, 0, 0, 0, 0, 133, 255, 238, 22, 0, 0, 0, 74, 254, 255, 91, 0, 0, 0, 51, 241, 255, 135, 0, 0, 0, 41, 235, 255, 161, 1, 0, 0, 32, 227, 255, 190, 6, 0, 0, 0, 196, 255, 255, 219, 206, 206, 206, 206, 219, 255, 255, 255, 255, 255, 255, 255]),
    (0.557, [0, 98, 209, 250, 246, 203, 91, 0, 115, 255, 255, 191, 202, 255, 255, 97, 226, 255, 159, 0, 0, 186, 255, 197, 83, 85, 37, 0, 0, 144, 255, 215, 0, 0, 0, 0, 31, 218, 255, 141, 0, 0, 143, 249, 255, 255, 168, 7, 0, 0, 96, 171, 200, 255, 242, 71, 0, 0, 0, 0, 0, 150, 255, 222, 102, 102, 33, 0, 0, 99, 255, 255, 245, 255, 145, 0, 0, 160, 255, 229, 137, 255, 254, 188, 199, 255, 255, 111, 2, 111, 213, 251, 245, 200, 90, 0]),
    (0.618, [0, 0, 0, 2, 202, 255, 196, 0, 0, 0, 0, 94, 255, 255, 196, 0, 0, 0, 14, 227, 255, 255, 196, 0, 0, 0, 146, 255, 200, 255, 196, 0, 0, 34, 252, 211, 113, 255, 196, 0, 0, 154, 255, 80, 112, 255, 196, 0, 44, 251, 191, 0, 112, 255, 196, 0, 186, 255, 154, 104, 171, 255, 221, 104, 250, 255, 255, 255, 255, 255, 255, 255, 80, 85, 85, 85, 160, 255, 216, 85, 0, 0, 0, 0, 112, 255, 196, 0, 0, 0, 0, 0, 112, 255, 196, 0]),
    (0.565, [22, 255, 255, 255, 255, 255, 255, 157, 51, 255, 251, 193, 193, 193, 193, 119, 78, 255, 226, 0, 0, 0, 0, 0, 106, 255, 200, 0, 0, 0, 0, 0, 136, 255, 228, 222, 252, 225, 119, 1, 151, 255, 233, 161, 196, 255, 255, 114, 0, 30, 27, 0, 0, 177, 255, 215, 0, 0, 0, 0, 0, 107, 255, 253, 124, 128, 54, 0, 0, 110, 255, 251, 204, 255, 184, 4, 6, 194, 255, 195, 76, 254, 255, 228, 234, 255, 254, 69, 0, 78, 199, 248, 248, 203, 81, 0]),
    (0.580, [0, 0, 39, 157, 225, 251, 34, 0, 0, 79, 247, 255, 238, 190, 24, 0, 19, 241, 255, 165, 9, 0, 0, 0, 121, 255, 221, 7, 0, 0, 0, 0, 198, 255, 190, 201, 251, 226, 106, 0, 239, 255, 255, 196, 209, 255, 255, 84, 251, 255, 165, 0, 4, 214, 255, 182, 250, 255, 108, 0, 0, 138, 255, 222, 223, 255, 129, 0, 0, 138, 255, 220, 145, 255, 217, 14, 16, 221, 255, 157, 25, 237, 255, 236, 239, 255, 245, 37, 0, 45, 183, 245, 246, 190, 56, 0]),
    (0.603, [235, 255, 255, 255, 255, 255, 255, 255, 190, 206, 206, 206, 206, 232, 255, 230, 0, 0, 0, 0, 0, 203, 255, 133, 0, 0, 0, 0, 65, 255, 250, 27, 0, 0, 0, 0, 171, 255, 176, 0, 0, 0, 0, 24, 250, 255, 75, 0, 0, 0, 0, 116, 255, 218, 2, 0, 0, 0, 0, 206, 255, 119, 0, 0, 0, 0, 48, 255, 249, 24, 0, 0, 0, 0, 164, 255, 162, 0, 0, 0, 0, 21, 249, 255, 61, 0, 0, 0, 0, 123, 255, 221, 1, 0, 0, 0]),
    (0.543, [0, 92, 201, 246, 247, 197, 87, 0, 88, 255, 255, 210, 206, 255, 255, 101, 182, 255, 237, 9, 5, 232, 255, 194, 197, 255, 202, 0, 0, 200, 255, 209, 129, 255, 248, 49, 39, 245, 255, 141, 7, 171, 255, 255, 255, 255, 162, 9, 58, 238, 255, 203, 199, 255, 238, 66, 212, 255, 185, 1, 0, 189, 255, 223, 255, 255, 125, 0, 0, 140, 255, 255, 236, 255, 193, 1, 0, 193, 255, 245, 131, 255, 255, 204, 199, 255, 255, 144, 1, 110, 206, 246, 248, 203, 106, 3]),
    (0.565, [0, 54, 190, 247, 247, 192, 53, 0, 47, 246, 255, 204, 212, 255, 243, 40, 166, 255, 210, 2, 3, 206, 255, 157, 222, 255, 134, 0, 0, 124, 255, 224, 229, 255, 130, 0, 0, 103, 255, 253, 183, 255, 207, 6, 1, 160, 255, 255, 77, 255, 255, 219, 217, 255, 255, 243, 0, 108, 225, 251, 205, 184, 255, 209, 0, 0, 0, 0, 0, 193, 255, 136, 0, 0, 0, 36, 163, 255, 240, 26, 0, 48, 237, 255, 255, 251, 78, 0, 0, 54, 249, 218, 156, 50, 0, 0]),
];

const GW: usize = 8;
const GH: usize = 12;

/// Where the text sits, as shares of the slot size (measured at 99 px slots: digits
/// 15 px tall, their feet 13 px above the tile's bottom edge, 8 px in from the right).
const DIGIT_HEIGHT: f32 = 0.155;
const FEET_ABOVE_BOTTOM: f32 = 0.111;
/// How far left of the tile's right edge the text may reach: room for four digits.
const REACH_LEFT: f32 = 0.50;
/// Brightness (darkest channel) from which a pixel belongs to a digit.
const INK: u8 = 168;
/// A blob must resemble a digit at least this much.
const MIN_LIKENESS: f32 = 0.62;

/// The stack count on the tile at `rect`: `Some(1)` when no count is printed (a single
/// item), `None` when something is there that could not be read.
pub fn read_count(f: &Frame, rect: Rect, slot: f32) -> Option<u32> {
    let s = slot;
    let (x1, y1) = (rect.x + rect.w, rect.y + rect.h);
    let x0 = (x1 as f32 - REACH_LEFT * s).round() as i32;
    let y0 = (y1 as f32 - (FEET_ABOVE_BOTTOM + DIGIT_HEIGHT + 0.07) * s).round() as i32;
    let x0 = x0.max(rect.x).max(0);
    let y0 = y0.max(rect.y).max(0);
    let (x1, y1) = (x1.min(f.width as i32), ((y1 as f32 - 0.04 * s).round() as i32).min(f.height as i32));
    if x1 - x0 < 6 || y1 - y0 < 6 {
        return None;
    }
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let light: Vec<u8> = (0..w * h)
        .map(|i| {
            let c = f.rgb((x0 + (i % w) as i32) as u32, (y0 + (i / w) as i32) as u32);
            c[0].min(c[1]).min(c[2])
        })
        .collect();

    // Bright blobs, joined across corners.
    let mut label = vec![0u16; w * h];
    let mut blobs: Vec<[usize; 4]> = Vec::new(); // left, top, right, bottom (inclusive)
    let mut stack = Vec::new();
    for start in 0..w * h {
        if light[start] < INK || label[start] != 0 {
            continue;
        }
        let id = blobs.len() as u16 + 1;
        let mut b = [usize::MAX, usize::MAX, 0, 0];
        label[start] = id;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            for (dx, dy) in [(-1i32, -1i32), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if light[j] >= INK && label[j] == 0 {
                    label[j] = id;
                    stack.push(j);
                }
            }
        }
        blobs.push(b);
    }

    // Digits: the right height, standing on the baseline.
    let feet = (y1 - y0) as f32 - (FEET_ABOVE_BOTTOM - 0.04) * s - 1.0;
    let tall = DIGIT_HEIGHT * s;
    let fits = |b: &[usize; 4]| {
        let bh = (b[3] - b[1] + 1) as f32;
        (bh - tall).abs() <= (0.2 * tall).max(1.6) && (b[3] as f32 - feet).abs() <= (0.03 * s).max(1.6)
    };
    let mut digits: Vec<(usize, [usize; 4])> = blobs.iter().enumerate().filter(|(_, b)| fits(b)).map(|(i, b)| (i, *b)).collect();
    if digits.is_empty() {
        return Some(1);
    }
    digits.sort_by_key(|(_, b)| std::cmp::Reverse(b[2]));
    // The number ends near the right edge and its digits follow each other closely.
    let mut value_digits: Vec<u32> = Vec::new();
    let mut right = w as f32;
    let mut first = true;
    for (i, b) in &digits {
        let gap = right - b[2] as f32 - 1.0;
        let limit = if first { 0.16 * s } else { 0.045 * s + 1.0 };
        if gap > limit {
            if first {
                // Nothing where a count would end: bright parts of the picture further left.
                return Some(1);
            }
            break;
        }
        if gap < -0.5 {
            continue;
        }
        value_digits.push(classify(&light, &label, w, *i as u16 + 1, *b)?);
        right = b[0] as f32;
        first = false;
        if value_digits.len() == 4 {
            break;
        }
    }
    if value_digits.is_empty() {
        return Some(1);
    }
    let value = value_digits.iter().rev().fold(0u32, |n, d| n * 10 + d);
    (value >= 1).then_some(value)
}

/// Which digit a blob is, or `None` if it resembles none well enough.
fn classify(light: &[u8], label: &[u16], w: usize, id: u16, b: [usize; 4]) -> Option<u32> {
    let (bw, bh) = (b[2] - b[0] + 1, b[3] - b[1] + 1);
    // The blob's own pixels, as ink strength, averaged into the small grid.
    let ink = |x: usize, y: usize| -> f32 {
        let i = y * w + x;
        if label[i] == id {
            ((light[i] as f32 - 120.0) / 110.0).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let mut grid = [0f32; GW * GH];
    for (gy, row) in grid.as_chunks_mut::<GW>().0.iter_mut().enumerate() {
        for (gx, cell) in row.iter_mut().enumerate() {
            // Sample a few points inside the cell.
            let mut sum = 0.0;
            for sy in 0..3 {
                for sx in 0..3 {
                    let fx = (gx as f32 + (sx as f32 + 0.5) / 3.0) / GW as f32 * bw as f32;
                    let fy = (gy as f32 + (sy as f32 + 0.5) / 3.0) / GH as f32 * bh as f32;
                    sum += ink(b[0] + (fx as usize).min(bw - 1), b[1] + (fy as usize).min(bh - 1));
                }
            }
            *cell = sum / 9.0;
        }
    }
    let aspect = bw as f32 / bh as f32;
    let mean = grid.iter().sum::<f32>() / grid.len() as f32;
    let norm = grid.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>().sqrt();
    let mut best = (0u32, f32::MIN, f32::MIN);
    for (d, (shape_aspect, shape)) in DIGITS.iter().enumerate() {
        let tm = shape.iter().map(|&v| v as f32).sum::<f32>() / shape.len() as f32;
        let tn = shape.iter().map(|&v| (v as f32 - tm) * (v as f32 - tm)).sum::<f32>().sqrt();
        let dot: f32 = grid.iter().zip(shape).map(|(g, &t)| (g - mean) * (t as f32 - tm)).sum();
        // A "1" stretched to the grid looks like a bar, as does part of any other shape, so
        // the outline's proportions count too.
        let score = dot / (norm * tn).max(1e-6) - 1.2 * (aspect - shape_aspect).abs();
        if score > best.1 {
            best = (d as u32, score, best.1);
        } else if score > best.2 {
            best.2 = score;
        }
    }
    (best.1 >= MIN_LIKENESS && best.1 - best.2 >= 0.04).then_some(best.0)
}
