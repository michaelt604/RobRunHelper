//! Watches the roulette table and marks each round won or lost on the Roulette page by
//! itself (see `rob_run_core::roulette_watch` for what is read and why). Only runs while
//! the game is in front and the log says the table was used since the last map load.
//! Once a second it checks a thin strip at the bottom for the chip tray's lime slot; text
//! is only recognised in the tray while bets are open and in the winners panel while the
//! tray is hidden. Nothing leaves the PC.

use crate::gamewin::{capture, GameView, GameWindow};
use crate::{log, wall_ms, AppCtx};
use rob_run_core::grid::Rect;
use rob_run_core::roulette::{AutoRead, RouletteInputs};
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

/// A break this long between results starts a fresh session (setup kept), so totals
/// from another day don't pile onto tonight's.
const NEW_SESSION_AFTER_MS: u64 = 3 * 60 * 60 * 1000;

fn set_at_table(app: &AppHandle, at: bool) {
    let ctx = app.state::<AppCtx>();
    let changed = {
        let mut st = ctx.state.lock().unwrap();
        let changed = st.roulette.at_table != at;
        let r = &mut st.roulette;
        if changed && at && r.last_mark_ms != 0 && wall_ms().saturating_sub(r.last_mark_ms) > NEW_SESSION_AFTER_MS {
            log::line("roulette: back at the table after a long break, new session");
            r.new_session();
        }
        st.roulette.at_table = at;
        changed
    };
    if changed {
        ctx.refresh_hud();
        let _ = app.emit("changed", ());
    }
}

fn badge_rect(v: &GameView) -> Rect {
    let h = f64::from(v.client.h);
    let half = (BADGE_HALF_W * h) as i32;
    let cx = v.client.x + v.client.w / 2;
    let y0 = v.client.y + (BADGE_TOP * h) as i32;
    Rect { x: cx - half, y: y0, w: 2 * half, h: ((BADGE_BOTTOM - BADGE_TOP) * h) as i32 }
}

/// Payouts read off the screen may be off by rounding in the panel.
const CHIP_SLACK: u64 = 1_000;

/// Whether the winning number pays the bet the helper told the player to place.
fn spin_wins(spin: Spin, target: rob_run_core::roulette::Target) -> Option<bool> {
    use rob_run_core::roulette::Target;
    match (spin.number, target) {
        (Some(n), t) => Some(t.numbers().contains(&n)),
        (None, Target::Red) => Some(spin.colour == Colour::Red),
        (None, Target::Black) => Some(spin.colour == Colour::Black),
        (None, _) => (spin.colour == Colour::Green).then_some(false),
    }
}

fn mark(app: &AppHandle, outcome: Option<Outcome>, spin: Option<Spin>) {
    let ctx = app.state::<AppCtx>();
    {
        let mut st = ctx.state.lock().unwrap();
        if let Some(sp) = spin {
            st.roulette.spun(sp);
        }
        let sum = st.roulette.summary();
        let now = &sum.ladder[sum.step as usize];
        if st.roulette.strategy == rob_run_core::roulette::Strategy::TwentyFourEight {
            use std::cmp::Ordering::*;
            let stake = now.stake;
            // The number decides; without it, a payout about the stake is a dozen (push).
            let result = match (spin.and_then(|sp| sp.number), outcome) {
                (Some(n), _) => Some(RouletteInputs::result_24_8(n)),
                (None, _) if spin.is_some_and(|sp| sp.colour == Colour::Green) => Some(Less),
                (_, Some(Outcome::Won { amount })) if amount.abs_diff(stake) <= stake / 10 => Some(Equal),
                (_, Some(Outcome::Won { .. })) => Some(Greater),
                (_, Some(Outcome::Lost)) => Some(Less),
                (None, None) => None,
            };
            let won = match result {
                Some(Greater) => {
                    st.roulette.won();
                    Some(Some(now.up_if_won as u64))
                }
                Some(Equal) => {
                    st.roulette.push();
                    Some(Some(0))
                }
                Some(Less) => {
                    st.roulette.lost();
                    Some(None)
                }
                None => None,
            };
            if let Some(won) = won {
                st.roulette.last_read = Some(AutoRead { won, at_ms: wall_ms() });
                st.roulette.last_mark_ms = wall_ms();
            }
            drop(st);
            log::line(&format!("roulette: 24+8 {result:?} from {outcome:?}, spin {spin:?}"));
            ctx.save();
            ctx.refresh_hud();
            let _ = app.emit("changed", ());
            return;
        }
        let (on, side) = (now.on, now.side);
        let by_spin = spin.and_then(|sp| spin_wins(sp, on));
        let zero_hit = spin.is_some_and(|sp| sp.colour == Colour::Green)
            || (side > 0 && matches!(outcome, Some(Outcome::Won { amount }) if amount.abs_diff(side * 36) <= CHIP_SLACK));
        // The player's own "You" line is the surest sign; without it, the winning number
        // against the bet the page asked for.
        let won = match (outcome, by_spin) {
            (None, None) if !zero_hit => None,
            _ if zero_hit => Some((side > 0).then_some(side * 36)),
            // No readable winners list: the winning number against the bet the page asked for.
            (None, Some(true)) => Some(Some(0)),
            (None, _) => Some(None),
            (Some(Outcome::Won { amount }), _) => Some(Some(amount)),
            (Some(Outcome::Lost), Some(true)) => Some(Some(0)),
            (Some(Outcome::Lost), _) => Some(None),
        };
        let Some(won) = won else {
            drop(st);
            ctx.save();
            ctx.refresh_hud();
            let _ = app.emit("changed", ());
            return;
        };
        if zero_hit {
            st.roulette.zero();
        } else if won.is_some() {
            st.roulette.won();
        } else {
            st.roulette.lost();
        }
        st.roulette.last_read = Some(AutoRead { won, at_ms: wall_ms() });
        st.roulette.last_mark_ms = wall_ms();
    }
    log::line(&format!("roulette: marked {outcome:?}, spin {spin:?}"));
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
    // Started while already at the table (an update, a restart): the log says so.
    if table_used_in_log() {
        app.state::<AppCtx>().roulette_used.store(wall_ms(), Ordering::Relaxed);
        log::line("roulette: the log says the table was used since the last map load");
    }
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
            let b = badge_rect(&view);
            if let Some(px) = capture(b) {
                if let Some(colour) = badge(&px) {
                    let (big, w2, h2) = badge_for_reading(&px, b.w as usize, b.h as usize);
                    let text =
                        recognise(&engine, &big, w2 as i32, h2 as i32).map(|ws| ws.iter().map(|w| w.text.clone()).collect::<String>()).unwrap_or_default();
                    look.spin = Some(Spin { colour, number: badge_number(&text, colour) });
                    log::line(&format!("roulette: badge {colour:?}, read {text:?}"));
                }
            }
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
        let spin = watcher.take_spin();
        if outcome.is_some() || spin.is_some() {
            mark(&app, outcome, spin);
        }
    }
}

/// Whether the game's log shows the roulette table used since the last map load. Reads
/// only the end of the log.
#[cfg_attr(not(windows), allow(dead_code))]
fn table_used_in_log() -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Some(home) = std::env::var_os("USERPROFILE") else { return false };
    let path = std::path::PathBuf::from(home).join("AppData").join("LocalLow").join("Kefir").join("ROB RUN").join("Player.log");
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(4 << 20)));
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return false;
    }
    let text = String::from_utf8_lossy(&buf);
    let load = text.rfind("Init role:").unwrap_or(0);
    text[load..].contains("RouletteTargetProvider")
}

#[cfg(not(windows))]
fn run(app: AppHandle) {
    let _ = (wanted(&app), tray_rect, winners_rect, capture, GameWindow::default());
    set_at_table(&app, false);
    let _ = (mark as fn(&AppHandle, Option<Outcome>, Option<Spin>), badge_rect, table_used_in_log);
}
