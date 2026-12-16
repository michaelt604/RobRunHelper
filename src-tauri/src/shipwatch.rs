//! Reads which shipments are researched off Lenny's shipments screen for the Jail
//! time page. Once a second, while the game is in front and the switch in Settings
//! is on, a thin band of the game window is copied to see whether the shipments tree
//! is open; only then is the whole window copied and read. Two reads in a row must
//! agree before anything is saved, so a screen caught mid-fade is not taken.

use crate::gamewin::{capture, GameWindow};
use crate::{log, wall_ms, AppCtx};
use rob_run_core::grid::Rect;
use rob_run_core::shipscreen::{band, band_score, layout, middle_rect, read, tile_rect};
use std::collections::BTreeMap;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("shipments".into())
        .spawn(move || run(app))
        .expect("can start the shipments thread");
}

#[derive(Default)]
struct Tally {
    since: u64,
    focused: u32,
    captured: u32,
    best: (usize, usize),
}

fn run(app: AppHandle) {
    let mut window = GameWindow::default();
    let mut last: Option<BTreeMap<&'static str, bool>> = None;
    // When a near miss was last logged, so a screen that is almost read says so once a minute at most.
    let mut noted = 0u64;
    // A summary every five minutes of play, so the log shows whether the watcher runs at all.
    let mut tally = Tally { since: wall_ms(), ..Tally::default() };
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if wall_ms().saturating_sub(tally.since) > 300_000 {
            if tally.focused > 0 {
                log::line(&format!(
                    "shipments watcher, last 5 min: game in front {} s, pictures taken {}, best bottom row {} of {}",
                    tally.focused, tally.captured, tally.best.0, tally.best.1
                ));
            }
            tally = Tally { since: wall_ms(), ..Tally::default() };
        }
        let ctx = app.state::<AppCtx>();
        if !ctx.state.lock().unwrap().settings.read_shipments {
            last = None;
            continue;
        }
        let Some(view) = window.view(wall_ms()).filter(|v| v.focused) else {
            last = None;
            continue;
        };
        tally.focused += 1;
        let (w, h) = (view.client.w as u32, view.client.h as u32);
        let (top, rows) = band(h);
        let strip = Rect {
            x: view.client.x,
            y: view.client.y + top as i32,
            w: view.client.w,
            h: rows as i32,
        };
        let Some(strip_px) = capture(strip) else {
            last = None;
            continue;
        };
        let (got, all) = band_score(&strip_px, w, h);
        tally.captured += 1;
        if got >= tally.best.0 {
            tally.best = (got, all);
        }
        if got + 1 < all {
            if got * 2 >= all && wall_ms().saturating_sub(noted) > 60_000 {
                noted = wall_ms();
                log::line(&format!("shipments screen? only {got} of {all} tiles in the bottom row look right at {w}x{h}"));
                save_debug(&strip_px, w, rows);
            }
            last = None;
            continue;
        }
        let Some(bytes) = capture(view.client) else {
            last = None;
            continue;
        };
        let Some(seen) = read(&bytes, w, h) else {
            if wall_ms().saturating_sub(noted) > 60_000 {
                noted = wall_ms();
                log::line(&format!("shipments screen open at {w}x{h} but too few tiles could be read"));
                save_debug(&bytes, w, h);
            }
            last = None;
            continue;
        };
        if last.as_ref() != Some(&seen) {
            last = Some(seen);
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        let changed = {
            let mut state = ctx.state.lock().unwrap();
            let researched_before = state.jail.researched.len();
            let changed = state
                .jail
                .apply_read(seen.iter().map(|(k, v)| (*k, *v)), wall_ms());
            if changed {
                log::line(&format!("read the shipments screen: {} researched (was {researched_before}), {} of {} tiles read",
                    state.jail.researched.len(), seen.len(), rob_run_core::shipscreen::layout().len()));
            }
            changed
        };
        // The page draws the tree with the game's own tiles, cut from this picture.
        if changed || !tiles_saved() {
            save_tiles(&bytes, w, h);
        }
        // Saved either way so the page can say when the screen was last read.
        ctx.save();
        let _ = app.emit("changed", ());
        last = None;
        // Nothing new will show until the player researches something; look less often.
        std::thread::sleep(Duration::from_secs(if changed { 2 } else { 5 }));
    }
}

/// Folder of the tile pictures cut from the last shipments screen read.
pub fn tiles_dir() -> Option<std::path::PathBuf> {
    crate::gameart::dir().map(|d| d.join("shipments"))
}

fn tiles_saved() -> bool {
    tiles_dir().is_some_and(|d| d.join("middle.png").exists())
}

/// Cuts every shipment's tile and the middle band (Lenny and the branch pictures) out of
/// a picture of the shipments screen and saves them as PNGs for the Jail time page.
fn save_tiles(bgrx: &[u8], w: u32, h: u32) {
    let Some(dir) = tiles_dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut saved = 0;
    for &(id, row, col) in layout() {
        if let Some((x, y, size)) = tile_rect(row, col, w, h) {
            if save_cut(bgrx, w, h, (x, y, size, size), &dir.join(format!("{id}.png"))) {
                saved += 1;
            }
        }
    }
    save_cut(bgrx, w, h, middle_rect(w, h), &dir.join("middle.png"));
    log::line(&format!("saved {saved} shipment tile pictures"));
}

/// Keeps one picture of a near miss next to the log, for working out what went wrong.
fn save_debug(bgrx: &[u8], w: u32, h: u32) {
    let Some(dir) = tiles_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    save_cut(bgrx, w, h, (0, 0, w as i32, h as i32), &dir.join("last-miss.png"));
}

fn save_cut(bgrx: &[u8], w: u32, h: u32, (x, y, cw, ch): (i32, i32, i32, i32), path: &std::path::Path) -> bool {
    if x < 0 || y < 0 || cw <= 0 || ch <= 0 || (x + cw) as u32 > w || (y + ch) as u32 > h {
        return false;
    }
    let mut rgba = Vec::with_capacity((cw * ch * 4) as usize);
    for row in y..y + ch {
        let start = ((row as u32 * w + x as u32) * 4) as usize;
        for p in bgrx[start..start + (cw * 4) as usize].as_chunks::<4>().0 {
            rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, cw as u32, ch as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let Ok(mut wr) = enc.write_header() else { return false };
        if wr.write_image_data(&rgba).is_err() {
            return false;
        }
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &out).and_then(|()| std::fs::rename(&tmp, path)).is_ok()
}
