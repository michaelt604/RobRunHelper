//! Rob Run Helper: tray app that watches for the game, keeps timers and
//! draws the highlight overlay. The game is never touched: the app only
//! lists process names, reads the screen and reads the game's log files.

mod background;
mod bagreader;
mod commands;
mod game;
mod gameart;
mod gamewin;
mod health;
mod hud;
mod launch;
mod log;
mod overlay;
mod pc;
mod peek;
mod probe;
mod report;
mod roulettewatch;
mod runlog;
mod store;
mod tray;
mod updates;
mod watchdog;

use rob_run_core::collections::SetProgress;
use rob_run_core::state::Summary;
use rob_run_core::stock::{ContainerKind, Stock};
use rob_run_core::timers::TimerId;
use rob_run_core::{AppState, Balance};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Manager, RunEvent};

/// Passed by the Windows start-up entry so the app starts in the tray without a window.
pub const HIDDEN_FLAG: &str = "--hidden";

pub struct AppCtx {
    pub state: Mutex<AppState>,
    pub balance: Balance,
    pub store: store::Store,
    pub overlay: overlay::Overlay,
    pub hud: hud::Hud,
    /// What was seen in which container. Shared with the overlay thread, which files each look.
    pub stock: Arc<Mutex<Stock>>,
    /// Set when `stock` changed and has not been written to disk yet.
    pub stock_dirty: Arc<AtomicBool>,
    pub stock_path: PathBuf,
    pub game_running: AtomicBool,
    /// Whether the game's log file exists, so the window can say why timers do not start.
    pub game_log_found: AtomicBool,
    /// Set while the game holds the screen in exclusive fullscreen, where nothing can be drawn over it.
    pub exclusive_fullscreen: AtomicBool,
    /// On-screen timers hidden with Alt+G until it is pressed again. Not saved.
    pub pills_hidden: AtomicBool,
    /// When the log last said the roulette table was used (wall ms), 0 when not since the last map load.
    pub roulette_used: std::sync::atomic::AtomicU64,
    /// The newer version the last check found, if any.
    pub update_available: Mutex<Option<String>>,
}

/// Everything the window needs to draw itself, sent in one piece.
#[derive(Serialize)]
pub struct Snapshot {
    pub state: AppState,
    pub summary: Summary,
    /// Seconds each timer would run if started now.
    pub durations: Durations,
    pub game_running: bool,
    pub overlay_test: bool,
    pub app_version: String,
    pub now_ms: u64,
    pub update_available: Option<String>,
    pub game_log_found: bool,
    pub exclusive_fullscreen: bool,
    pub collections: Collections,
    /// Boxes and on-screen timers hidden with Alt+F and Alt+G.
    pub boxes_hidden: bool,
    pub pills_hidden: bool,
    /// What keeps the app from working fully, warnings first.
    pub problems: Vec<health::Problem>,
}

/// Set progress and the containers it was counted from.
#[derive(Serialize)]
pub struct Collections {
    pub sets: Vec<SetProgress>,
    pub containers: Vec<ContainerInfo>,
}

#[derive(Serialize)]
pub struct ContainerInfo {
    pub id: u32,
    pub kind: ContainerKind,
    pub label: String,
    /// The name the player gave it, empty if none.
    pub name: String,
    pub seen_ms: u64,
    /// How many collection items it held when last seen.
    pub items: u32,
}

#[derive(Serialize)]
pub struct Durations {
    pub grow: f64,
    pub reactor: f64,
    pub freezer: f64,
    pub workbench: f64,
    pub tax: f64,
}

impl AppCtx {
    pub fn snapshot(&self, app: &tauri::AppHandle) -> Snapshot {
        let state = self.state.lock().unwrap().clone();
        let b = &self.balance;
        let dur = |id| state.timer_duration_secs(&id, b).unwrap_or(0.0);
        // A grow room nobody set up times with the base grow time; each room's own time is in the summary.
        let grow = b.grow_base_min * 60.0;
        Snapshot {
            summary: state.summary(b),
            durations: Durations { grow, reactor: dur(TimerId::Reactor), freezer: dur(TimerId::Freezer), workbench: dur(TimerId::Workbench), tax: dur(TimerId::Tax) },
            game_running: self.game_running.load(Ordering::Relaxed),
            overlay_test: self.overlay.test_mode(),
            app_version: app.package_info().version.to_string(),
            now_ms: wall_ms(),
            update_available: self.update_available.lock().unwrap().clone(),
            game_log_found: self.game_log_found.load(Ordering::Relaxed),
            exclusive_fullscreen: self.exclusive_fullscreen.load(Ordering::Relaxed),
            collections: self.collections(&state.settings),
            boxes_hidden: self.overlay.hidden(),
            pills_hidden: self.pills_hidden.load(Ordering::Relaxed),
            problems: health::list(),
            state,
        }
    }

    pub fn collections(&self, settings: &rob_run_core::state::Settings) -> Collections {
        let stock = self.stock.lock().unwrap();
        let ids = rob_run_core::collections::collection_item_ids();
        let containers = stock
            .containers
            .iter()
            .map(|c| ContainerInfo {
                id: c.id,
                kind: c.kind,
                label: stock.label(c.id),
                name: c.name.clone(),
                seen_ms: c.seen_ms,
                items: c.totals().iter().filter(|(id, _)| ids.contains(**id)).map(|(_, n)| *n).sum(),
            })
            .collect();
        Collections { sets: rob_run_core::collections::set_progress(&stock, settings), containers }
    }

    /// Writes the container memory to disk if it changed since the last write.
    pub fn save_stock(&self) {
        if self.stock_dirty.swap(false, Ordering::Relaxed) {
            let stock = self.stock.lock().unwrap().clone();
            if let Err(e) = store::save_json(&self.stock_path, &stock) {
                log::line(&format!("could not save what the containers hold: {e}"));
            }
        }
    }

    /// Brings the on-screen timers up to date with the timers and settings.
    pub fn refresh_hud(&self) {
        let (pills, panel, size) = {
            let state = self.state.lock().unwrap();
            let hidden = self.pills_hidden.load(Ordering::Relaxed);
            let panel = if hidden { None } else { rob_run_core::roulette_hud::panel(&state) };
            let pills = if hidden || panel.is_some() { Vec::new() } else { rob_run_core::pills::pills(&state, wall_ms()) };
            (pills, panel, state.settings.pill_size)
        };
        self.hud.set_pills(pills, panel, size);
    }

    pub fn save(&self) {
        let state = self.state.lock().unwrap().clone();
        match self.store.save(&state) {
            Ok(()) => health::clear(health::key::SAVE),
            Err(e) => {
                log::line(&format!("could not save settings and timers: {e}"));
                health::raise(health::key::SAVE, health::Level::Warn, "Settings can't be saved", format!("{e}. Changes and timers are lost when the app closes."));
            }
        }
    }
}

/// Wall-clock milliseconds since 1970, used for timers so they survive restarts.
pub fn wall_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Passed by hand to run a self-check instead of the app. See `probe.rs`.
pub const PROBE_FLAG: &str = "--probe";

pub fn run() {
    let mut args = std::env::args().skip_while(|a| a != PROBE_FLAG).skip(1);
    if std::env::args().any(|a| a == PROBE_FLAG) {
        return probe::run(args.next().and_then(|s| s.parse().ok()).unwrap_or(30));
    }
    // The start-up entry's watcher: no window, no tray, just waits for the game.
    if std::env::args().any(|a| a == launch::WATCH_FLAG) {
        launch::run_watcher();
        return;
    }
    // Started by the watchdog of a copy that froze: give that copy a moment to be gone, or
    // this one would take it for a running app and step aside.
    if std::env::args().any(|a| a == watchdog::RESTARTED_FLAG) {
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
    let app = tauri::Builder::default()
        // A second launch just brings up the window of the copy already running, unless it
        // was a start in the background (say, by the game watcher), which changes nothing.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !args.iter().any(|a| a == HIDDEN_FLAG) {
                tray::open_main(app);
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            commands::load,
            commands::save,
            commands::timer_start,
            commands::timer_reset,
            commands::grow_room_add,
            commands::grow_room_rename,
            commands::grow_room_remove,
            commands::overlay_test,
            commands::check_update,
            commands::install_update,
            commands::ui_icons,
            commands::item_icons,
            commands::container_rename,
            commands::container_forget,
            commands::roulette,
            runlog::runs_load,
            runlog::runs_clear,
            runlog::recap_show,
            runlog::open_runs,
            runlog::take_goto,
            runlog::window_close,
            commands::report_save,
            commands::report_issue,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let config_dir = app.path().app_config_dir()?;
            log::init(&config_dir);
            watchdog::catch_crashes();
            let with_game = std::env::args().any(|a| a == launch::WITH_GAME_FLAG);
            log::line(&format!("started, version {}{}", app.package_info().version, if with_game { " (started by the game watcher)" } else { "" }));
            log::line(&pc::describe());
            gameart::init(&config_dir);
            health::init(&handle);
            if pc::hdr_on() {
                health::raise(health::key::HDR, health::Level::Note, "HDR is on", "Colours look different with HDR. If items get no boxes, try with HDR off.");
            }
            if std::env::args().any(|a| a == watchdog::RESTARTED_FLAG) {
                health::raise(health::key::RESTARTED, health::Level::Note, "Restarted after a problem", "The app stopped responding or crashed and started again. Report a problem below to send the details.");
            }
            let store = store::Store::new(&config_dir);
            app.manage(runlog::RunLog::load(&config_dir));
            let hud = hud::Hud::start(&config_dir);
            let state = store.load();
            let stock_path = config_dir.join("stock.json");
            let stock = Arc::new(Mutex::new(store::load_json::<Stock>(&stock_path)));
            let stock_dirty = Arc::new(AtomicBool::new(false));
            let overlay = overlay::Overlay::start(&state.settings, {
                let (stock, dirty) = (stock.clone(), stock_dirty.clone());
                Arc::new(move |look| {
                    let mut stock = stock.lock().unwrap();
                    match look {
                        Some(found) => {
                            if stock.on_look(found, wall_ms()) {
                                dirty.store(true, Ordering::Relaxed);
                            }
                        }
                        None => stock.on_closed(),
                    }
                })
            });
            overlay.apply_settings(&state.settings);
            let hidden = std::env::args().any(|a| a == HIDDEN_FLAG);
            // Also moves copies set up before the start choice existed off the old entry.
            launch::apply(&app.package_info().name, state.settings.start_mode);
            app.manage(AppCtx { state: Mutex::new(state), balance: Balance::default(), store, overlay, hud,
                stock, stock_dirty, stock_path,
                game_running: AtomicBool::new(false),
                game_log_found: AtomicBool::new(false),
                exclusive_fullscreen: AtomicBool::new(false),
                pills_hidden: AtomicBool::new(false),
                roulette_used: std::sync::atomic::AtomicU64::new(0),
                update_available: Mutex::new(None),
            });

            tray::create(&handle)?;
            background::spawn(handle.clone());
            watchdog::spawn(handle.clone());
            runlog::spawn(handle.clone());
            peek::spawn(handle.clone());
            roulettewatch::spawn(handle.clone());
            if !hidden {
                tray::open_main(&handle);
            }
            updates::spawn(handle, hidden);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to start Rob Run Helper");

    app.run(|_app, event| {
        // Closing the window frees its memory but the app stays in the tray.
        // Only an explicit Quit (which passes an exit code) ends the app.
        if let RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() {
                api.prevent_exit();
            }
        }
    });
}
