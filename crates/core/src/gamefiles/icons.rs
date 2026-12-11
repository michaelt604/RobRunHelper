//! Finds Rob Run's item icons in the game's own files and turns them into the small
//! pictures the item matcher compares inventory slots against.
//!
//! Three bundles in `ROB RUN_Data/StreamingAssets/aa/StandaloneWindows64` are involved:
//! the item table (which icon each item uses), the bundle holding the icon objects (their
//! names and a key), and the icon sheet (where each key's picture sits on a big texture).

use super::serialized::{ObjectInfo, SerializedFile, Value};
use super::unityfs::Bundle;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::{Path, PathBuf};

const ITEM_TABLE_BUNDLE: &str = "scriptableobjects_assets_all.bundle";
const ICON_OBJECTS_BUNDLE: &str = "space-global_assets_all.bundle";
/// The icon sheet's file name has a long generated prefix; these are tried in order, sharpest first.
const ICON_SHEET_MARKS: [&str; 3] = ["fullspriteatlas_4k.", "fullspriteatlas_qhd.", "fullspriteatlas_hd."];

const CLASS_TEXTURE: i32 = 28;
const CLASS_BEHAVIOUR: i32 = 114;
const CLASS_SPRITE: i32 = 213;
const CLASS_SPRITE_ATLAS: i32 = 687078895;
const FORMAT_BC7: i64 = 25;
/// The table files are 15 to 20 MB; anything far beyond that is not what we expect.
const TABLE_LIMIT: u64 = 96 << 20;

/// A picture cut from the game's icon sheet: RGBA, top row first.
#[derive(Debug, Clone)]
pub struct Icon {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// An icon's key on the sheet: the id Unity gave the source picture.
type Key = ([u32; 4], i64);

#[derive(Debug, Clone)]
struct Placement {
    texture: i64,
    /// Left, bottom, width, height in texture pixels (Unity counts rows from the bottom).
    rect: [f64; 4],
    plain: bool,
}

struct Texture {
    width: usize,
    height: usize,
    /// Where its pixels start in the bundle's unpacked data.
    offset: u64,
}

/// The game's icon sheet, opened for cutting pictures out of it.
pub struct IconSheet<R> {
    bundle: Bundle<R>,
    textures: HashMap<i64, Texture>,
    placements: HashMap<Key, Placement>,
}

fn key_of(v: &Value) -> Option<Key> {
    let Value::Pair(p) = v else { return None };
    let part = |n: &str| p.0.get(n).and_then(Value::int).map(|v| v as u32);
    Some(([part("data[0]")?, part("data[1]")?, part("data[2]")?, part("data[3]")?], p.1.int()?))
}

fn objects_of<'a>(file: &'a SerializedFile, class: i32) -> impl Iterator<Item = &'a ObjectInfo> {
    file.objects.iter().filter(move |o| file.class_id(o) == class)
}

fn missing(what: &str) -> String {
    format!("the game's files are laid out differently than expected ({what})")
}

impl<R: Read + Seek> IconSheet<R> {
    pub fn open(reader: R) -> Result<Self, String> {
        let mut bundle = Bundle::open(reader)?;
        let table = bundle.read_node(0, TABLE_LIMIT)?;
        let file = SerializedFile::parse(&table)?;

        let atlas = objects_of(&file, CLASS_SPRITE_ATLAS).next().ok_or_else(|| missing("no icon sheet"))?;
        let atlas = file.read(atlas, "m_RenderDataMap")?;
        let mut placements = HashMap::new();
        for entry in atlas.get("m_RenderDataMap").and_then(Value::list).ok_or_else(|| missing("icon sheet index"))? {
            let Value::Pair(p) = entry else { continue };
            let (Some(key), Some(rect)) = (key_of(&p.0), p.1.get("textureRect")) else { continue };
            let f = |n: &str| rect.get(n).and_then(Value::float);
            let (Some(x), Some(y), Some(w), Some(h)) = (f("x"), f("y"), f("width"), f("height")) else { continue };
            let scale = p.1.get("downscaleMultiplier").and_then(Value::float).filter(|s| *s > 0.0).unwrap_or(1.0);
            let settings = p.1.get("settingsRaw").and_then(Value::int).unwrap_or(0);
            // Bit 1 set means packed as a plain rectangle; bits 2 to 5 say if it was turned or mirrored.
            let plain = settings & 0b10 != 0 && (settings >> 2) & 0xf == 0;
            let texture = p.1.get("texture").and_then(|t| t.get("m_PathID")).and_then(Value::int).unwrap_or(0);
            placements.insert(key, Placement { texture, rect: [x * scale, y * scale, w * scale, h * scale], plain });
        }

        let pixels = bundle.nodes.get(1).ok_or_else(|| missing("no pixel data"))?.clone();
        let mut textures = HashMap::new();
        for o in objects_of(&file, CLASS_TEXTURE) {
            let t = file.read(o, "m_StreamData")?;
            let int = |n: &str| t.get(n).and_then(Value::int);
            let stream = t.get("m_StreamData");
            let (Some(width), Some(height), Some(format)) = (int("m_Width"), int("m_Height"), int("m_TextureFormat")) else { continue };
            let (Some(offset), Some(size)) = (stream.and_then(|s| s.get("offset")).and_then(Value::int), stream.and_then(|s| s.get("size")).and_then(Value::int)) else { continue };
            let (width, height) = (width as usize, height as usize);
            let need = (width.div_ceil(4) * height.div_ceil(4) * 16) as u64;
            if format != FORMAT_BC7 || width == 0 || height == 0 || width > 16384 || height > 16384 || (size as u64) < need || offset as u64 + need > pixels.size {
                continue;
            }
            textures.insert(o.path_id, Texture { width, height, offset: pixels.offset + offset as u64 });
        }
        if textures.is_empty() {
            return Err(missing("no readable icon texture"));
        }
        Ok(Self { bundle, textures, placements })
    }

    /// Cuts one icon out of the sheet, or `None` if the sheet does not hold it in a form we read.
    fn cut(&mut self, key: &Key) -> Result<Option<Icon>, String> {
        let Some(place) = self.placements.get(key).filter(|p| p.plain) else { return Ok(None) };
        let Some(tex) = self.textures.get(&place.texture) else { return Ok(None) };
        let [x, y, w, h] = place.rect;
        // Same rounding as the tool the first templates were made with: each edge to the nearest pixel.
        let edge = |v: f64, max: usize| (v.round_ties_even().max(0.0) as usize).min(max);
        let (left, right) = (edge(x, tex.width), edge(x + w, tex.width));
        let (low, high) = (edge(y, tex.height), edge(y + h, tex.height));
        if right <= left || high <= low || right - left > 2048 || high - low > 2048 {
            return Ok(None);
        }
        // The texture is stored as 4x4 pixel blocks of 16 bytes, rows from the bottom up.
        let (bx0, bx1, by0, by1) = (left / 4, right.div_ceil(4), low / 4, high.div_ceil(4));
        let (bw, bh) = (bx1 - bx0, by1 - by0);
        let per_row = tex.width.div_ceil(4);
        let mut blocks = Vec::with_capacity(bw * bh * 16);
        for by in by0..by1 {
            blocks.extend(self.bundle.read(tex.offset + ((by * per_row + bx0) * 16) as u64, bw * 16)?);
        }
        let mut decoded = vec![0u32; bw * 4 * bh * 4];
        texture2ddecoder::decode_bc7(&blocks, bw * 4, bh * 4, &mut decoded).map_err(|e| format!("cannot decode icon: {e}"))?;
        let (width, height) = (right - left, high - low);
        let mut rgba = Vec::with_capacity(width * height * 4);
        for row in (0..height).rev() {
            let sy = low - by0 * 4 + row;
            for col in 0..width {
                let [b, g, r, a] = decoded[sy * bw * 4 + (left - bx0 * 4) + col].to_le_bytes();
                rgba.extend_from_slice(&[r, g, b, a]);
            }
        }
        Ok(Some(Icon { width, height, rgba }))
    }
}

/// Names and sheet keys of the game's icon objects, by their id in the bundle.
struct IconObjects {
    by_id: HashMap<i64, (String, Key)>,
}

impl IconObjects {
    fn open<R: Read + Seek>(reader: R) -> Result<Self, String> {
        let mut bundle = Bundle::open(reader)?;
        let table = bundle.read_node(0, TABLE_LIMIT)?;
        let file = SerializedFile::parse(&table)?;
        let mut by_id = HashMap::new();
        for o in objects_of(&file, CLASS_SPRITE) {
            let s = file.read(o, "m_RenderDataKey")?;
            if let (Some(name), Some(key)) = (s.get("m_Name").and_then(Value::str), s.get("m_RenderDataKey").and_then(key_of)) {
                by_id.insert(o.path_id, (name.to_string(), key));
            }
        }
        if by_id.is_empty() {
            return Err(missing("no icon objects"));
        }
        Ok(Self { by_id })
    }
}

/// Item id and the id of its icon object, from the game's item table.
fn item_icons<R: Read + Seek>(reader: R) -> Result<Vec<(String, i64)>, String> {
    let mut bundle = Bundle::open(reader)?;
    let table = bundle.read_node(0, TABLE_LIMIT)?;
    let file = SerializedFile::parse(&table)?;
    for o in objects_of(&file, CLASS_BEHAVIOUR) {
        let head = file.read(o, "m_Name")?;
        if head.get("m_Name").and_then(Value::str) != Some("InventoryItemViewDescriptions") {
            continue;
        }
        let all = file.read(o, "<List>k__BackingField")?;
        let list = all.get("<List>k__BackingField").and_then(Value::list).ok_or_else(|| missing("item table"))?;
        let mut out = Vec::with_capacity(list.len());
        for item in list {
            let id = item.get("<Identified>k__BackingField").and_then(|i| i.get("_id")).and_then(Value::str);
            let sprite = item.get("_sprite").and_then(|s| s.get("m_PathID")).and_then(Value::int);
            if let (Some(id), Some(sprite)) = (id, sprite) {
                if !id.is_empty() && id.len() < 256 && sprite != 0 {
                    out.push((id.to_string(), sprite));
                }
            }
        }
        return Ok(out);
    }
    Err(missing("no item table"))
}

fn open(path: &Path) -> Result<BufReader<File>, String> {
    File::open(path).map(BufReader::new).map_err(|e| format!("cannot open {}: {e}", path.display()))
}

fn find_sheet(dir: &Path) -> Result<PathBuf, String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot list {}: {e}", dir.display()))?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".bundle"))
        .collect();
    names.sort();
    for mark in ICON_SHEET_MARKS {
        if let Some(n) = names.iter().find(|n| n.contains(mark)) {
            return Ok(dir.join(n));
        }
    }
    Err(missing("icon sheet file not found"))
}

/// Area-averaging shrink of an RGBA picture; each output pixel is the mean of the source
/// area it covers, the same result as OpenCV's INTER_AREA.
fn shrink(src: &Icon, dw: usize, dh: usize) -> Vec<u8> {
    let (fx, fy) = (src.width as f64 / dw as f64, src.height as f64 / dh as f64);
    let mut out = Vec::with_capacity(dw * dh * 4);
    for dy in 0..dh {
        let (ya, yb) = (dy as f64 * fy, ((dy + 1) as f64 * fy).min(src.height as f64));
        for dx in 0..dw {
            let (xa, xb) = (dx as f64 * fx, ((dx + 1) as f64 * fx).min(src.width as f64));
            let mut acc = [0f64; 4];
            let mut total = 0f64;
            let mut sy = ya.floor() as usize;
            while (sy as f64) < yb && sy < src.height {
                let wy = ((sy + 1) as f64).min(yb) - (sy as f64).max(ya);
                let mut sx = xa.floor() as usize;
                while (sx as f64) < xb && sx < src.width {
                    let wx = ((sx + 1) as f64).min(xb) - (sx as f64).max(xa);
                    let p = &src.rgba[(sy * src.width + sx) * 4..][..4];
                    for k in 0..4 {
                        acc[k] += p[k] as f64 * wx * wy;
                    }
                    total += wx * wy;
                    sx += 1;
                }
                sy += 1;
            }
            for a in acc {
                out.push((a / total.max(1e-9)).round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    out
}

/// An inventory slot is 99 px on a 1437 px tall screen, and the sharpest sheet is drawn for 2160.
const SHEET_SLOT: f64 = 99.0 * 2160.0 / 1437.0;

/// Builds the matcher's template file (same layout as the old bundled `templates.bin`) from the
/// game folder that holds the bundles. `slot` is the matcher's working slot size.
pub fn build_templates(bundles: &Path, slot: u32) -> Result<Vec<u8>, String> {
    let mut items = item_icons(open(&bundles.join(ITEM_TABLE_BUNDLE))?)?;
    items.sort();
    items.dedup_by(|a, b| a.0 == b.0);
    let icons = IconObjects::open(open(&bundles.join(ICON_OBJECTS_BUNDLE))?)?;
    let mut sheet = IconSheet::open(open(&find_sheet(bundles)?)?)?;

    let k = slot as f64 / SHEET_SLOT;
    let mut body = Vec::new();
    let mut count = 0u16;
    let mut cache: HashMap<Key, Option<(usize, usize, Vec<u8>)>> = HashMap::new();
    // Several items share one picture (lottery tickets, car parts). Two identical icons
    // would tie in the matcher and neither could ever win, so only the last by id is kept.
    let mut seen = std::collections::HashSet::new();
    for (id, sprite) in items.iter().rev() {
        let Some((_, key)) = icons.by_id.get(sprite) else { continue };
        if !cache.contains_key(key) {
            let made = match sheet.cut(key)? {
                None => None,
                Some(icon) => {
                    let size = |v: usize| ((v as f64 * k).round_ties_even() as usize).max(2);
                    let (tw, th) = (size(icon.width), size(icon.height));
                    if tw > 255 || th > 255 {
                        None
                    } else {
                        let mut t = shrink(&icon, tw, th);
                        let mut solid = 0;
                        for p in t.as_chunks_mut::<4>().0 {
                            p[3] = if p[3] > 128 { 255 } else { 0 };
                            solid += (p[3] == 255) as usize;
                        }
                        (solid >= 30).then_some((tw, th, t))
                    }
                }
            };
            cache.insert(*key, made);
        }
        let Some(Some((tw, th, pixels))) = cache.get(key) else { continue };
        if !seen.insert((*tw, *th, pixels.clone())) {
            continue;
        }
        body.push(id.len() as u8);
        body.extend_from_slice(id.as_bytes());
        body.extend_from_slice(&[*tw as u8, *th as u8]);
        body.extend_from_slice(pixels);
        count += 1;
    }
    if count == 0 {
        return Err(missing("no item icons could be read"));
    }
    let mut out = b"RRT1".to_vec();
    out.extend_from_slice(&(slot as u16).to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend(miniz_oxide::deflate::compress_to_vec_zlib(&body, 8));
    Ok(out)
}

/// Cuts pictures from the game's sheet: icons named in `sprites` (for example `fan_1`) and
/// the icons of the items in `items` (by item id, for example `bush_drugs_1`). Each result is
/// keyed by the name asked for; names that are not found are left out.
pub fn pictures(bundles: &Path, sprites: &[&str], items: &[&str]) -> Result<HashMap<String, Icon>, String> {
    let icons = IconObjects::open(open(&bundles.join(ICON_OBJECTS_BUNDLE))?)?;
    let mut wanted: Vec<(String, Key)> = Vec::new();
    for (name, key) in icons.by_id.values() {
        if sprites.contains(&name.as_str()) && !wanted.iter().any(|(n, _)| n == name) {
            wanted.push((name.clone(), *key));
        }
    }
    if !items.is_empty() {
        for (id, sprite) in item_icons(open(&bundles.join(ITEM_TABLE_BUNDLE))?)? {
            if items.contains(&id.as_str()) && !wanted.iter().any(|(n, _)| *n == id) {
                if let Some((_, key)) = icons.by_id.get(&sprite) {
                    wanted.push((id, *key));
                }
            }
        }
    }
    let mut sheet = IconSheet::open(open(&find_sheet(bundles)?)?)?;
    let mut out = HashMap::new();
    for (name, key) in wanted {
        if let Some(icon) = sheet.cut(&key)? {
            out.insert(name, icon);
        }
    }
    Ok(out)
}

/// Shrinks a picture to fit in `max` x `max`, keeping its shape. Smaller pictures are returned as they are.
pub fn fit(icon: &Icon, max: usize) -> Icon {
    let scale = max as f64 / icon.width.max(icon.height) as f64;
    if scale >= 1.0 {
        return icon.clone();
    }
    let (w, h) = (((icon.width as f64 * scale).round() as usize).max(1), ((icon.height as f64 * scale).round() as usize).max(1));
    // Average colours weighted by coverage, so see-through edges do not turn dark.
    let mut pre = icon.clone();
    for p in pre.rgba.as_chunks_mut::<4>().0 {
        for k in 0..3 {
            p[k] = ((p[k] as u32 * p[3] as u32 + 127) / 255) as u8;
        }
    }
    let mut rgba = shrink(&pre, w, h);
    for p in rgba.as_chunks_mut::<4>().0 {
        if p[3] > 0 {
            for k in 0..3 {
                p[k] = ((p[k] as u32 * 255 + p[3] as u32 / 2) / p[3] as u32).min(255) as u8;
            }
        }
    }
    Icon { width: w, height: h, rgba }
}
