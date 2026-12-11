//! `rob-run-helper.exe --probe [seconds]`: a self-check of the parts that can
//! only be tried on a real PC next to the real game. It shows nothing on
//! screen and changes nothing. It writes to `%TEMP%\rob-run-helper-probe`:
//!
//! * `peek.bmp`: the peek panel with sample timers, as drawn by Windows.
//! * `probe.log`: once a second, where the game window is, what text was
//!   read in the inventory header strip and which bag total came out of it.
//! * `strip.bmp`: the strip of screen the first bag total was read from.

#[cfg(windows)]
pub fn run(seconds: u64) {
    use crate::bagreader::BagReader;
    use crate::gamewin::GameWindow;
    use rob_run_core::bag::bag_total;
    use rob_run_core::peek::{content, layout};
    use rob_run_core::runs::Session;
    use rob_run_core::{AppState, Balance};
    use std::io::Write;
    use std::time::{Duration, Instant};

    // The app proper becomes DPI aware when its window system starts; the probe never gets that far.
    unsafe {
        use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let dir = std::env::temp_dir().join("rob-run-helper-probe");
    let _ = std::fs::create_dir_all(&dir);
    let Ok(mut log) = std::fs::File::create(dir.join("probe.log")) else { return };

    // The peek panel, with timers started a few minutes ago.
    let b = Balance::default();
    let now = crate::wall_ms();
    let mut state = AppState::default();
    for (id, ago) in [(state.add_grow_room(false), 46 * 60_000), (state.add_grow_room(false), 20 * 60_000)] {
        if let Some(id) = id {
            state.start_timer(&rob_run_core::timers::TimerId::Grow(id), now - ago, true, &b);
        }
    }
    state.start_timer(&rob_run_core::timers::TimerId::Freezer, now - 7 * 60_000, true, &b);
    state.start_timer(&rob_run_core::timers::TimerId::Reactor, now - 9 * 60_000, true, &b);
    let mut session = Session::default();
    session.started_ms = Some(0);
    session.last_ms = 130 * 60_000;
    let panel = layout(&content(&state, &session, &[], now), 2560, 1440);
    match crate::peek::render_over(&panel, 0xFF4A_5040) {
        Some((w, h, bytes)) => {
            let _ = write_bmp(&dir.join("peek.bmp"), w, h, &bytes);
            let _ = writeln!(log, "peek panel drawn: {w}x{h}");
        }
        None => {
            let _ = writeln!(log, "peek panel could not be drawn");
        }
    }

    let reader = BagReader::new();
    let _ = writeln!(log, "text recogniser available: {}", reader.available());
    let mut window = GameWindow::default();
    let mut saved_strip = false;
    for i in 0..seconds {
        let line = match window.view(crate::wall_ms()) {
            None => "game window not found".to_string(),
            Some(view) => {
                let started = Instant::now();
                match reader.words(&view) {
                    None => format!("{:?} focused={} nothing read", view.client, view.focused),
                    Some((words, w, h, bytes)) => {
                        let total = bag_total(&words);
                        if total.is_some() && view.focused && !saved_strip {
                            saved_strip = write_bmp(&dir.join("strip.bmp"), w, h, &bytes).is_ok();
                        }
                        let text: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
                        format!("{:?} focused={} {} ms bag={total:?} words={text:?}", view.client, view.focused, started.elapsed().as_millis())
                    }
                }
            }
        };
        let _ = writeln!(log, "{i:>3} {line}");
        let _ = log.flush();
        std::thread::sleep(Duration::from_secs(1));
    }
    let _ = writeln!(log, "done");
}

/// Writes opaque BGRA pixels (top row first) as a 32-bit BMP.
#[cfg(windows)]
fn write_bmp(path: &std::path::Path, w: i32, h: i32, bgra: &[u8]) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(54 + bgra.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + bgra.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&(-h).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    out.extend_from_slice(bgra);
    std::fs::write(path, out)
}

#[cfg(not(windows))]
pub fn run(_seconds: u64) {}
