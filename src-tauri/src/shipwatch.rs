//! Reads which shipments are researched off Lenny's shipments screen for the Jail
//! time page. Once a second, while the game is in front and the switch in Settings
//! is on, a thin band of the game window is copied to see whether the shipments tree
//! is open; only then is the whole window copied and read. Two reads in a row must
//! agree before anything is saved, so a screen caught mid-fade is not taken.

use crate::gamewin::{capture, GameWindow};
use crate::{log, wall_ms, AppCtx};
use rob_run_core::grid::Rect;
use rob_run_core::shipscreen::{band, band_looks_right, read};
use std::collections::BTreeMap;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("shipments".into())
        .spawn(move || run(app))
        .expect("can start the shipments thread");
}

fn run(app: AppHandle) {
    let mut window = GameWindow::default();
    let mut last: Option<BTreeMap<&'static str, bool>> = None;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let ctx = app.state::<AppCtx>();
        if !ctx.state.lock().unwrap().settings.read_shipments {
            last = None;
            continue;
        }
        let Some(view) = window.view(wall_ms()).filter(|v| v.focused) else {
            last = None;
            continue;
        };
        let (w, h) = (view.client.w as u32, view.client.h as u32);
        let (top, rows) = band(h);
        let strip = Rect {
            x: view.client.x,
            y: view.client.y + top as i32,
            w: view.client.w,
            h: rows as i32,
        };
        if !capture(strip).is_some_and(|b| band_looks_right(&b, w, h)) {
            last = None;
            continue;
        }
        let Some(seen) = capture(view.client).and_then(|b| read(&b, w, h)) else {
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
                    state.jail.researched.len(), seen.len(), rob_run_core::shipscreen::LAYOUT.len()));
            }
            changed
        };
        // Saved either way so the page can say when the screen was last read.
        ctx.save();
        let _ = app.emit("changed", ());
        last = None;
        // Nothing new will show until the player researches something; look less often.
        std::thread::sleep(Duration::from_secs(if changed { 2 } else { 5 }));
    }
}
