//! One light background thread: notices the game starting and stopping, follows
//! the game's log to start timers, and announces finished timers. It wakes once a second and does almost nothing.

use crate::{game, wall_ms, AppCtx};
use rob_run_core::gamelog::{parse_line, stamped_events, zone_offset_ms, LogTail};
use rob_run_core::state::StartMode;
use rob_run_core::timers::TimerId;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

/// How often the process list is checked for the game, in seconds.
const GAME_CHECK_SECS: u64 = 3;

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("background".into())
        .spawn(move || {
            let mut tick: u64 = 0;
            if crate::gameart::refresh() {
                app.state::<AppCtx>().hud.reload_icons();
            }
            let started = std::time::Instant::now();
            let mut idle_checks = 0;
            let log_path = crate::pc::player_log();
            note_game_log(&app, log_path.as_deref(), true);
            let mut log = log_path.clone().map(|path| catch_up(&app, path));
            if let Some(path) = log_path.clone() {
                spawn_menu_hint(app.clone(), path);
            }
            loop {
                if let Some(log) = log.as_mut() {
                    check_log(&app, log);
                }
                if tick.is_multiple_of(GAME_CHECK_SECS) {
                    check_game(&app);
                    if idle(&app, started) {
                        idle_checks += 1;
                        if idle_checks == IDLE_CHECKS_TO_CLOSE {
                            crate::updates::close_after_game(&app);
                        }
                    } else {
                        idle_checks = 0;
                    }
                    note_game_log(&app, log_path.as_deref(), false);
                }
                check_timers(&app);
                {
                    // The overlay thread files what it sees; saving and telling the window happen here.
                    let ctx = app.state::<AppCtx>();
                    if ctx.stock_dirty.load(Ordering::Relaxed) {
                        ctx.save_stock();
                        let _ = app.emit("changed", ());
                    }
                }
                app.state::<AppCtx>().refresh_hud();
                tick += 1;
                std::thread::sleep(Duration::from_secs(1));
            }
        })
        .expect("background thread");
}

/// Watches the game's log closely while the game runs, and tells the overlay the moment
/// the player uses something (a storage, a trunk, a loot spot), so the inventory that opens
/// next is noticed on the very next check. Only the file's size is read between lines.
fn spawn_menu_hint(app: AppHandle, path: PathBuf) {
    let _ = std::thread::Builder::new().name("menu-hint".into()).spawn(move || {
        let mut tail = LogTail::from_end(&path);
        let mut size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        loop {
            let ctx = app.state::<AppCtx>();
            if !ctx.game_running.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            std::thread::sleep(Duration::from_millis(40));
            let now = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if now == size {
                continue;
            }
            size = now;
            let lines = tail.read_new_lines().unwrap_or_default();
            if lines.iter().any(|l| l.contains("Use target: ")) {
                ctx.overlay.expect_menu();
            }
            for l in &lines {
                if l.contains("RouletteTargetProvider") {
                    ctx.roulette_used.store(crate::wall_ms(), Ordering::Relaxed);
                } else if l.contains("Init role:") {
                    ctx.roulette_used.store(0, Ordering::Relaxed);
                }
            }
        }
    });
}

/// Checks in a row (one every few seconds) with nothing to do before the app closes itself.
const IDLE_CHECKS_TO_CLOSE: u32 = 3;
/// Time after starting before the app may close itself, so a window being opened is not
/// taken for no window, and a start that came just before the game shows up survives.
const STAY_AT_LEAST: Duration = Duration::from_secs(30);

/// Whether the app has nothing to do: it starts with the game, the game is not running and
/// its windows are closed. Then it should close, leaving only the tiny game watcher.
fn idle(app: &AppHandle, started: std::time::Instant) -> bool {
    let ctx = app.state::<AppCtx>();
    ctx.state.lock().unwrap().settings.start_mode == StartMode::Game
        && started.elapsed() >= STAY_AT_LEAST
        && !ctx.game_running.load(Ordering::Relaxed)
        // No window of any kind open: the main one, or a recap shown as the game closed.
        && app.webview_windows().is_empty()
        && !crate::updates::BUSY.load(Ordering::Relaxed)
}

fn check_game(app: &AppHandle) {
    let ctx = app.state::<AppCtx>();
    let pid = game::find_game_pid();
    let was = ctx.game_running.swap(pid.is_some(), Ordering::Relaxed);
    if was != pid.is_some() {
        ctx.overlay.set_game(pid);
        crate::log::line(if pid.is_some() { "Rob Run started" } else { "Rob Run closed" });
        ctx.hud.set_game(pid);
        // A game update can change the pictures; a first start can make them available.
        if pid.is_some() && crate::gameart::refresh() {
            ctx.hud.reload_icons();
        }
        let _ = app.emit("changed", ());
    }
    // Exclusive fullscreen: nothing can be drawn over the game, so tell the user rather
    // than leave them wondering where the boxes are. The answer is only trusted while the
    // game is in front; with another window in front it says nothing about the game.
    let exclusive = match pid {
        None => false,
        Some(_) if crate::pc::exclusive_fullscreen() => true,
        Some(pid) if crate::pc::foreground_pid() == Some(pid) => false,
        Some(_) => ctx.exclusive_fullscreen.load(Ordering::Relaxed),
    };
    crate::health::set(
        crate::health::key::FULLSCREEN,
        exclusive,
        crate::health::Level::Warn,
        "Exclusive fullscreen",
        "Nothing can be drawn over it. Set Rob Run to Borderless or Windowed in its video settings.",
    );
    if ctx.exclusive_fullscreen.swap(exclusive, Ordering::Relaxed) != exclusive {
        crate::log::line(if exclusive {
            "the game is in exclusive fullscreen: highlights and on-screen timers cannot show until it is set to borderless or windowed"
        } else {
            "the game is no longer in exclusive fullscreen"
        });
        let _ = app.emit("changed", ());
    }
}

/// Keeps track of whether the game's log file is there, and writes it down when that
/// changes. Without the file no timer can start by itself, and the window says so.
fn note_game_log(app: &AppHandle, path: Option<&Path>, first: bool) {
    let ctx = app.state::<AppCtx>();
    let found = path.is_some_and(Path::exists);
    let was = ctx.game_log_found.swap(found, Ordering::Relaxed);
    crate::health::set(
        crate::health::key::GAME_LOG,
        !found,
        crate::health::Level::Warn,
        "Game log not found",
        "Timers can't start by themselves until Rob Run has been played on this PC. Start them from the Timers page meanwhile.",
    );
    if first || was != found {
        crate::log::line(if found { "the game's log file is there" } else { "the game's log file was not found; timers cannot start by themselves until the game has run once" });
        let _ = app.emit("changed", ());
    }
}

/// Reads the log the game has written so far and acts on what happened while the app
/// was not running, using the times in the log itself. Returns a reader placed at the
/// end of the file, so nothing is acted on twice and nothing in between is missed.
fn catch_up(app: &AppHandle, path: PathBuf) -> LogTail {
    let mut log = LogTail::from_start(&path);
    let lines = log.read_new_lines().unwrap_or_default();
    let written = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    {
        // Old container uses do not matter, but whether the player is in a settlement does.
        let ctx = app.state::<AppCtx>();
        let mut stock = ctx.stock.lock().unwrap();
        for line in &lines {
            stock.on_log_line(line, 0);
        }
    }
    let stamped = stamped_events(&lines);
    let (Some(written), Some(&(newest, _))) = (written, stamped.last()) else { return log };
    // The log's stamps are local time; the file time says how far that is from UTC.
    let offset = zone_offset_ms(newest, written.as_millis() as u64);
    let events: Vec<_> = stamped.into_iter().filter_map(|(at, e)| Some((u64::try_from(at as i64 - offset).ok()?, e))).collect();
    let ctx = app.state::<AppCtx>();
    let changed = ctx.state.lock().unwrap().catch_up(&events, wall_ms(), &ctx.balance);
    if changed {
        ctx.save();
        let _ = app.emit("changed", ());
    }
    log
}

/// Starts timers for things the player just did, as reported by new log lines.
fn check_log(app: &AppHandle, log: &mut LogTail) {
    let lines = log.read_new_lines().unwrap_or_default();
    let ctx = app.state::<AppCtx>();
    let now = wall_ms();
    {
        let mut stock = ctx.stock.lock().unwrap();
        for line in &lines {
            stock.on_log_line(line, now);
        }
    }
    let started = {
        let mut state = ctx.state.lock().unwrap();
        let mut started = false;
        for event in lines.iter().filter_map(|l| parse_line(l)) {
            started |= state.on_game_event(event, now, &ctx.balance);
        }
        // Settles a station use that got no hands line to explain it.
        started | state.tick(now, &ctx.balance)
    };
    if started {
        ctx.save();
        let _ = app.emit("changed", ());
    }
}

fn check_timers(app: &AppHandle) {
    let ctx = app.state::<AppCtx>();
    let (finished, notify) = {
        let mut state = ctx.state.lock().unwrap();
        let finished: Vec<String> = state
            .timers
            .take_finished(wall_ms())
            .into_iter()
            .map(|id| match id {
                TimerId::Grow(room) => format!("{} is ready to harvest.", state.grow_room_name(room).unwrap_or("The grow room")),
                TimerId::Reactor => "The reactor has finished cooking.".into(),
                TimerId::Freezer => "The freezer load is done.".into(),
                TimerId::Workbench => "The Cargo Workbench has finished.".into(),
                TimerId::Tax => "Settlement tax should be ready to collect.".into(),
            })
            .collect();
        (finished, (state.settings.notify_on_finish, state.settings.sound_on_finish))
    };
    let (notify, sound) = notify;
    if finished.is_empty() {
        return;
    }
    ctx.save();
    let _ = app.emit("changed", ());
    if sound {
        play_ready_sound();
    }
    if notify {
        for body in finished {
            let _ = app.notification().builder().title("Rob Run Helper").body(body).show();
        }
    }
}

/// The Windows "notification" sound, once. Plays even when Windows holds the
/// notification itself back because a game is in front.
fn play_ready_sound() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::MessageBeep;
        use windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;
        let _ = MessageBeep(MB_ICONASTERISK);
    }
}
