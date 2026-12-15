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

/// Each shipment's tile: id, row, column.
pub const LAYOUT: [(&str, u8, u8); 171] = [
    ("settlement_title_district_1", b'e', 4),
    ("settlement_title_district_2", b'd', 4),
    ("settlement_title_district_3", b'c', 4),
    ("land_plot_title_district_1", b'e', 6),
    ("land_plot_title_district_2", b'd', 6),
    ("land_plot_title_district_3", b'c', 6),
    ("sergeant_s_badge", b'e', 8),
    ("lieutenant_s_badge", b'c', 8),
    ("captain_s_badge", b'a', 8),
    ("mesh_fence", b'e', 14),
    ("metal_fence", b'c', 14),
    ("concrete_fence", b'a', 14),
    ("trailer", b'e', 16),
    ("small_house", b'c', 16),
    ("car_lift", b'e', 19),
    ("car_garage", b'd', 18),
    ("large_car_garage", b'c', 18),
    ("helipad", b'a', 18),
    ("workshop", b'd', 20),
    ("warehouse", b'c', 20),
    ("electronic_fuse_uncommon", b'e', 22),
    ("electronic_fuse_epic", b'c', 22),
    ("electronic_fuse_legendary", b'a', 22),
    ("alarm_system_owner_only", b'd', 24),
    ("alarm_system_whole_location", b'd', 26),
    ("clan_alarm_system", b'c', 24),
    ("first_aid_cabinet", b'e', 31),
    ("banknote_counter_uncommon", b'e', 33),
    ("banknote_counter_epic", b'c', 33),
    ("banknote_counter_legendary", b'a', 33),
    ("contraband_workbench", b'e', 35),
    ("tool_box_epic", b'c', 35),
    ("tool_box_legendary", b'a', 35),
    ("label_printer_uncommon", b'd', 37),
    ("label_printer_legendary", b'a', 37),
    ("cargo_workbench", b'e', 39),
    ("locksmith_tools", b'd', 39),
    ("cargo_saw", b'c', 39),
    ("bench_vise", b'a', 39),
    ("small_nightstand", b'e', 43),
    ("small_safe", b'd', 41),
    ("medium_safe", b'c', 41),
    ("large_safe", b'a', 41),
    ("medium_nightstand", b'c', 43),
    ("large_nightstand", b'a', 43),
    ("small_rack", b'e', 45),
    ("medium_rack", b'c', 45),
    ("large_rack", b'a', 45),
    ("small_security_cabinet", b'd', 47),
    ("medium_security_cabinet", b'c', 47),
    ("large_security_cabinet", b'a', 47),
    ("collection_table", b'e', 49),
    ("additional_collection", b'd', 49),
    ("special_collection", b'c', 49),
    ("unique_collection", b'a', 49),
    ("grow_room", b'e', 53),
    ("grow_table", b'd', 53),
    ("fan", b'c', 53),
    ("water_pump", b'b', 53),
    ("uv_lamp", b'a', 53),
    ("chemical_laboratory", b'e', 55),
    ("lab_table", b'd', 55),
    ("laboratory_scales", b'b', 55),
    ("chemical_reactor_uncommon", b'd', 57),
    ("chemical_reactor_epic", b'b', 57),
    ("chemical_reactor_legendary", b'a', 57),
    ("industrial_engine", b'c', 59),
    ("industrial_thermometer", b'b', 59),
    ("chemical_converter", b'a', 59),
    ("industrial_freezer_uncommon", b'c', 61),
    ("industrial_freezer_epic", b'b', 61),
    ("industrial_freezer_legendary", b'a', 61),
    ("improved_evaporator", b'b', 63),
    ("quality_refrigerant", b'a', 63),
    ("action_camera_uncommon", b'e', 69),
    ("action_camera_epic", b'c', 69),
    ("action_camera_legendary", b'a', 69),
    ("lockpick", b'e', 73),
    ("master_key", b'd', 73),
    ("mini_drill", b'd', 75),
    ("code_tablet", b'c', 71),
    ("usb_hacking_tool", b'b', 71),
    ("deposit_box_keys", b'a', 71),
    ("cargo_sheet", b'c', 67),
    ("police_radio_gadget", b'e', 77),
    ("fukurou_tensa", b'A', 12),
    ("ecu", b'B', 8),
    ("improved_ecu", b'D', 8),
    ("high_performance_ecu", b'E', 8),
    ("steering_rack", b'C', 6),
    ("racing_rotor", b'D', 4),
    ("reinforced_steering_rack", b'E', 6),
    ("intercooler", b'D', 10),
    ("improved_intercooler", b'E', 10),
    ("royal_e", b'C', 12),
    ("longhorn_wild", b'E', 12),
    ("buletti_soltempra", b'F', 12),
    ("turbo_kit", b'D', 14),
    ("improved_turbo_kit", b'E', 14),
    ("longhorn_van", b'A', 20),
    ("trunk_bags", b'B', 22),
    ("large_trunk_bags", b'D', 22),
    ("spacious_trunk_bags", b'E', 22),
    ("longhorn_titan", b'C', 20),
    ("cargo_rack", b'D', 18),
    ("reinforced_cargo_rack", b'E', 18),
    ("royal_j", b'E', 16),
    ("police_radio_car", b'E', 20),
    ("romanov_r8", b'F', 2),
    ("dp_9_mk1", b'A', 32),
    ("dp_9_mk2", b'B', 30),
    ("lbr_44_mk1", b'B', 32),
    ("vulture_50_mk1", b'C', 32),
    ("lbr_44_mk2", b'C', 34),
    ("vulture_50_mk2", b'D', 32),
    ("harris_500_mk1", b'A', 38),
    ("ordr_12_mk1", b'B', 38),
    ("harris_500_mk2", b'B', 40),
    ("ordr_12_mk2", b'C', 36),
    ("tag_12k_mk1", b'C', 38),
    ("harris_500_mk3", b'C', 40),
    ("ordr_12_mk3", b'D', 36),
    ("tag_12k_mk2", b'D', 38),
    ("tag_12k_mk3", b'E', 38),
    ("mc_10_mk1", b'A', 44),
    ("cb45_mk1", b'B', 42),
    ("mc_10_mk2", b'B', 44),
    ("jp_7_mk1", b'B', 46),
    ("cb45_mk2", b'C', 42),
    ("mc_10_mk3", b'C', 44),
    ("ap_scalar_mk1", b'C', 46),
    ("jp_7_mk2", b'C', 48),
    ("cb45_mk3", b'D', 42),
    ("ap_scalar_mk2", b'D', 46),
    ("jp_7_mk3", b'D', 48),
    ("ap_scalar_mk3", b'E', 46),
    ("kl_545_mk1", b'A', 52),
    ("kl_545_mk2", b'B', 50),
    ("rc_5_56_mk1", b'B', 52),
    ("star_h_mk1", b'B', 58),
    ("kl_545_mk3", b'C', 50),
    ("sr_reaper_mk1", b'C', 52),
    ("rc_5_56_mk2", b'C', 54),
    ("drm_14_mk1", b'C', 56),
    ("star_h_mk2", b'C', 58),
    ("sr_reaper_mk2", b'D', 52),
    ("rc_5_56_mk3", b'D', 54),
    ("drm_14_mk2", b'D', 56),
    ("star_h_mk3", b'D', 58),
    ("sr_reaper_mk3", b'E', 52),
    ("drm_14_mk3", b'E', 56),
    ("light_body_armor", b'A', 64),
    ("sports_bag_uncommon", b'A', 66),
    ("versatile_pouch_common", b'A', 68),
    ("steel_plate", b'B', 62),
    ("medium_body_armor", b'B', 64),
    ("versatile_pouch_uncommon", b'B', 68),
    ("painkillers_uncommon", b'B', 72),
    ("assault_body_armor", b'C', 64),
    ("sports_bag_epic", b'C', 66),
    ("versatile_pouch_epic", b'C', 68),
    ("flash_grenade", b'C', 70),
    ("painkillers_epic", b'C', 72),
    ("afak", b'C', 74),
    ("frag_grenade", b'D', 70),
    ("injector_epic", b'D', 72),
    ("steel_plate_legendary", b'E', 62),
    ("heavy_body_armor", b'E', 64),
    ("sports_bag_legendary", b'E', 66),
    ("versatile_pouch_legendary", b'E', 68),
    ("injector_legendary", b'E', 72),
];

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
    let (top, rows) = band(h);
    let Some(v) = View::new(bgrx, w, h, top, rows) else {
        return false;
    };
    let row: Vec<_> = LAYOUT.iter().filter(|l| l.1 == b'A').collect();
    row.iter().filter(|l| v.tile(l.1, l.2).is_some()).count() + 1 >= row.len()
}

/// What the screen shows for each shipment whose tile could be read: `true` when
/// researched. `None` when the screen is not the shipments tree.
pub fn read(bgrx: &[u8], w: u32, h: u32) -> Option<BTreeMap<&'static str, bool>> {
    let v = View::new(bgrx, w, h, 0, h)?;
    let out: BTreeMap<_, _> = LAYOUT
        .iter()
        .filter_map(|(id, row, col)| Some((*id, v.tile(*row, *col)?)))
        .collect();
    (out.len() as f64 >= MIN_SHARE * LAYOUT.len() as f64).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jail::shipments;

    #[test]
    fn layout_names_every_shipment_once_in_its_own_spot() {
        let mut ids: Vec<&str> = LAYOUT.iter().map(|l| l.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), shipments().len());
        assert!(shipments().iter().all(|s| ids.contains(&s.id.as_str())));
        let mut spots: Vec<(u8, u8)> = LAYOUT.iter().map(|l| (l.1, l.2)).collect();
        spots.sort_unstable();
        spots.dedup();
        assert_eq!(spots.len(), LAYOUT.len());
    }

    /// Draws a plain grey screen with every tile on it, light for the researched ones.
    fn draw(w: u32, h: u32, researched: &[&str]) -> Vec<u8> {
        let (wu, hu) = (w as usize, h as usize);
        let mut px = vec![72u8; wu * hu * 4];
        let s = f64::from(h) / 1440.0;
        let ox = (f64::from(w) - 2560.0 * s) / 2.0;
        for (id, row, col) in LAYOUT {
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
            assert_eq!(got.len(), LAYOUT.len(), "{w}x{h}");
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
