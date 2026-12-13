//! Watches the roulette table and marks each round won or lost on the Roulette page by
//! itself (see `rob_run_core::roulette_watch` for what is read and why). Only runs while
//! the game is in front and the log says the table was used since the last map load.
//! Once a second it checks a thin strip at the bottom for the chip tray's lime slot; text
//! is only recognised in the tray while bets are open and in the winners panel while the
//! tray is hidden. Nothing leaves the PC.

use crate::gamewin::{capture, GameView, GameWindow};
use crate::{log, wall_ms, AppCtx};
use rob_run_core::grid::Rect;
use rob_run_core::roulette::AutoRead;
use rob_run_core::roulette_watch::*;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// How long after the log says the table was used the pill shows, even before the tray is seen.
#[cfg_attr(not(windows), allow(dead_code))]
const JUST_SAT_MS: u64 = 60_000;

pub fn spawn(app: AppHandle) {
    let _ = std::thread::Builder::new().name("roulette".into()).spawn(move || run(app));
}

fn tray_rect(v: &GameView) -> Rect {
    let h = f64::from(v.client.h);
    let cx = f64::from(v.client.x) + f64::from(v.client.w) / 2.0;
    let x0 = (cx + TRAY_LEFT * h) as i32;
    let x1 = (cx + TRAY_RIGHT * h) as i32;
    let y0 = v.client.y + (TRAY_TOP * h) as i32;
    let y1 = v.client.y + (TRAY_BOTTOM * h) as i32;
    Rect { x: x0.max(v.client.x), y: y0, w: (x1 - x0).max(1), h: (y1 - y0).max(1) }
}

fn winners_rect(v: &GameView) -> Rect {
    let (w, h) = (f64::from(v.client.w), f64::from(v.client.h));
    let x0 = (WINNERS_LEFT * w) as i32;
    let y0 = (WINNERS_TOP * h) as i32;
    Rect { x: v.client.x + x0, y: v.client.y + y0, w: ((WINNERS_RIGHT * w) as i32 - x0).max(1), h: ((WINNERS_BOTTOM * h) as i32 - y0).max(1) }
}

/// Whether the screen reader should look at all right now.
fn wanted(app: &AppHandle) -> bool {
    let ctx = app.state::<AppCtx>();
    let s = ctx.state.lock().unwrap().settings.clone();
    s.roulette_page && s.roulette_auto && ctx.game_running.load(Ordering::Relaxed)
}

fn set_at_table(app: &AppHandle, at: bool) {
    let ctx = app.state::<AppCtx>();
    let changed = {
        let mut st = ctx.state.lock().unwrap();
        let changed = st.roulette.at_table != at;
        st.roulette.at_table = at;
        changed
    };
    if changed {
        ctx.refresh_hud();
        let _ = app.emit("changed", ());
    }
}

fn mark(app: &AppHandle, outcome: Outcome) {
    let ctx = app.state::<AppCtx>();
    {
        let mut st = ctx.state.lock().unwrap();
        let won = match outcome {
            Outcome::Won { amount } => {
                st.roulette.won();
                Some(amount)
            }
            Outcome::Lost => {
                st.roulette.lost();
                None
            }
        };
        st.roulette.last_read = Some(AutoRead { won, at_ms: wall_ms() });
    }
    log::line(&format!("roulette: marked {outcome:?}"));
    ctx.save();
    ctx.refresh_hud();
    let _ = app.emit("changed", ());
}

#[cfg(windows)]
fn run(app: AppHandle) {
    use crate::bagreader::recognise;
    use windows::Media::Ocr::OcrEngine;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() else {
        log::line("roulette: no text recogniser in Windows, results are not read");
        return;
    };
    let mut window = GameWindow::default();
    let mut watcher = Watcher::default();
    let (mut last_tray, mut last_text) = (false, String::new());
    log::line("roulette: watching for the table");
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let used_ms = app.state::<AppCtx>().roulette_used.load(Ordering::Relaxed);
        let now = wall_ms();
        // Sitting down at the table shows the pill at once, before the chip tray is seen.
        let just_sat = used_ms != 0 && now.saturating_sub(used_ms) < JUST_SAT_MS;
        if !wanted(&app) || (used_ms == 0 && !watcher.at_table()) {
            if watcher.at_table() {
                watcher = Watcher::default();
                set_at_table(&app, false);
            }
            continue;
        }
        let Some(view) = window.view(now).filter(|v| v.focused) else {
            set_at_table(&app, watcher.at_table() || just_sat);
            continue;
        };
        let area = tray_rect(&view);
        let Some(strip) = capture(area) else { continue };
        let lime = lime_share(&strip);
        let mut look = Look { tray: lime > TRAY_LIME, ..Look::default() };
        let mut seen_text = String::new();
        if look.tray {
            let (big, w2, h2) = tray_for_reading(&strip, area.w as usize, area.h as usize);
            if let Ok(words) = recognise(&engine, &big, w2 as i32, h2 as i32) {
                // Back to the strip's own pixels.
                let words: Vec<_> = words
                    .into_iter()
                    .map(|mut w| {
                        w.x /= 2.0;
                        w.y /= 2.0;
                        w.w /= 2.0;
                        w.h /= 2.0;
                        w
                    })
                    .collect();
                look.chips = tray_counts(&words, area.w as f32, view.client.h as f32).map(|c| tray_value(&c));
            }
        } else if watcher.at_table() {
            let r = winners_rect(&view);
            if let Some(px) = capture(r) {
                if let Ok(words) = recognise(&engine, &px, r.w, r.h) {
                    let text = lines(&words);
                    look.winners = winners(&text);
                    seen_text = text.join(" | ");
                }
            }
        }
        let before = watcher.phase_name();
        let outcome = watcher.feed(&look, now);
        if before != watcher.phase_name() || look.tray != last_tray || (look.winners.is_some() && seen_text != last_text) {
            log::line(&format!(
                "roulette: {before} -> {}, tray lime {:.1}%, chips {:?}, winners {:?}{}",
                watcher.phase_name(),
                lime * 100.0,
                look.chips,
                look.winners,
                if seen_text.is_empty() { String::new() } else { format!(", read: {}", seen_text.chars().take(200).collect::<String>()) }
            ));
        }
        last_tray = look.tray;
        if !seen_text.is_empty() {
            last_text = seen_text;
        }
        set_at_table(&app, watcher.at_table() || just_sat);
        if let Some(o) = outcome {
            mark(&app, o);
        }
    }
}

#[cfg(not(windows))]
fn run(app: AppHandle) {
    let _ = (wanted(&app), tray_rect, winners_rect, capture, GameWindow::default());
    set_at_table(&app, false);
    let _ = mark as fn(&AppHandle, Outcome);
}
