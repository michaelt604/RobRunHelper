//! Notices when the app's main thread stops responding and starts the app afresh.
//!
//! The main thread runs the tray icon and the window. The highlights and on-screen timers
//! have threads of their own and keep working without it, but Windows offers to close an
//! app whose window does not answer, and that takes everything down. Timers are saved as
//! they change, so a fresh start loses nothing.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tauri::AppHandle;

/// Given to the fresh copy, so it waits for this one to be gone before starting.
pub const RESTARTED_FLAG: &str = "--restarted";
const EVERY: Duration = Duration::from_secs(2);
/// Checks in a row the main thread may miss: 16 seconds. Opening the window or waking from
/// sleep costs it a second or two.
const MISSES_ALLOWED: u32 = 8;
/// A copy that froze this soon after starting is not restarted, so a fault at start-up
/// cannot turn into an endless loop.
const MIN_UPTIME: Duration = Duration::from_secs(120);

static ANSWERED: AtomicU64 = AtomicU64::new(0);

pub fn spawn(app: AppHandle) {
    let started = Instant::now();
    let _ = std::thread::Builder::new().name("watchdog".into()).spawn(move || {
        let (mut asked, mut missed) = (0u64, 0u32);
        loop {
            std::thread::sleep(EVERY);
            if ANSWERED.load(Ordering::Relaxed) == asked {
                missed = 0;
                asked += 1;
                let n = asked;
                // Runs on the main thread the next time it handles anything at all.
                let _ = app.run_on_main_thread(move || ANSWERED.store(n, Ordering::Relaxed));
                continue;
            }
            missed += 1;
            if missed == MISSES_ALLOWED {
                let secs = MISSES_ALLOWED as u64 * EVERY.as_secs();
                if started.elapsed() < MIN_UPTIME {
                    crate::log::line(&format!("the main thread has not responded for {secs} s; too soon after starting to restart"));
                } else {
                    crate::log::line(&format!("the main thread has not responded for {secs} s; restarting"));
                    restart();
                }
            }
        }
    });
}

fn restart() {
    if start_fresh_copy() {
        std::process::exit(1);
    }
}

fn start_fresh_copy() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    std::process::Command::new(exe).args([crate::HIDDEN_FLAG, RESTARTED_FLAG]).spawn().is_ok()
}

/// Writes any crash to the log, with where in the code it happened, and brings the app
/// back in the tray. Without this a fault on any thread (say, an unusual screen size the
/// recognition did not expect) would make the app vanish with no trace, and the timers
/// and highlights would stay gone until the next sign-in.
pub fn catch_crashes() {
    static STARTED: OnceLock<Instant> = OnceLock::new();
    static CRASHED: AtomicBool = AtomicBool::new(false);
    let _ = STARTED.set(Instant::now());
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Only the first fault is handled; a second one while handling it goes straight on.
        if !CRASHED.swap(true, Ordering::SeqCst) {
            let what = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
            let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
            let thread = std::thread::current().name().unwrap_or("?").to_string();
            let young = STARTED.get().is_some_and(|t| t.elapsed() < MIN_UPTIME);
            crate::log::line(&format!(
                "crashed on thread {thread} at {place}: {what}; {}",
                if young { "too soon after starting to restart" } else { "restarting" }
            ));
            if !young {
                start_fresh_copy();
            }
        }
        default(info);
    }));
}
