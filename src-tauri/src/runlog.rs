//! The run log's own background thread: replays the game's log on start,
//! follows it while the game runs, reads the bag total off the inventory
//! screen, saves finished runs and shows the session recap when the game
//! closes. It wakes once a second.
//!
//! Runs are kept in `runs.json` next to the app's other state.

use crate::bagreader::BagReader;
use crate::gamewin::GameWindow;
use crate::{game, wall_ms, AppCtx};
use rob_run_core::gamelog::LogTail;
use rob_run_core::runs::{crate_label, stats, Crack, Run, RunHistory, RunStats, Session, Tracker};
use std::collections::BTreeMap;
use serde::Serialize;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

/// How many runs the Runs page lists.
const PAGE_RUNS: usize = 300;
const PAGE_CRACKS: usize = 30;
/// A new bag total is read a second time this much later and must match, so a
/// number caught mid-change or misread is not recorded.
const CONFIRM_MS: u64 = 150;

#[derive(Default)]
struct Inner {
    tracker: Tracker,
    history: RunHistory,
    /// The last bag total read off the screen this session.
    last_bag: Option<u64>,
    reader_available: bool,
    /// A page the main window should switch to when it next asks.
    goto: Option<String>,
}

pub struct RunLog {
    inner: Mutex<Inner>,
    path: PathBuf,
}

/// Everything the Runs page and the recap show.
#[derive(Serialize)]
pub struct RunsView {
    /// Newest first.
    pub runs: Vec<Run>,
    pub stats: RunStats,
    pub session: Session,
    pub session_stats: RunStats,
    pub last_session: Option<Session>,
    pub last_session_stats: Option<RunStats>,
    /// Crates put on the Cargo Workbench, newest first.
    pub cracks: Vec<Crack>,
    /// Readable names for the crate types above and in the sessions.
    pub crate_labels: BTreeMap<String, String>,
    pub in_city: bool,
    pub last_bag: Option<u64>,
    /// False when Windows has no text recognition language installed, so run values cannot be read.
    pub reader_available: bool,
}

impl RunLog {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("runs.json");
        let history = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<RunHistory>(&t).ok()).unwrap_or_default();
        Self { inner: Mutex::new(Inner { history, ..Inner::default() }), path }
    }

    pub fn view(&self) -> RunsView {
        let inner = self.inner.lock().unwrap();
        let h = &inner.history;
        let session_cracks = inner.tracker.session.cracks.iter().chain(h.last_session.iter().flat_map(|s| &s.cracks));
        let crate_labels = h.cracks.iter().chain(session_cracks).filter_map(|c| c.kind.as_ref()).map(|k| (k.clone(), crate_label(k))).collect();
        RunsView {
            cracks: h.cracks.iter().rev().take(PAGE_CRACKS).cloned().collect(),
            crate_labels,
            runs: h.runs.iter().rev().take(PAGE_RUNS).copied().collect(),
            stats: stats(&h.runs),
            session_stats: stats(&inner.tracker.session.runs),
            session: inner.tracker.session.clone(),
            last_session_stats: h.last_session.as_ref().map(|s| stats(&s.runs)),
            last_session: h.last_session.clone(),
            in_city: inner.tracker.in_city(),
            last_bag: inner.last_bag,
            reader_available: inner.reader_available,
        }
    }

    /// The current session, for the peek panel.
    pub fn session(&self) -> Session {
        self.inner.lock().unwrap().tracker.session.clone()
    }

    pub fn clear(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.history.runs.clear();
        inner.history.cracks.clear();
        drop(inner);
        self.save();
    }

    pub fn set_goto(&self, page: &str) {
        self.inner.lock().unwrap().goto = Some(page.to_string());
    }

    pub fn take_goto(&self) -> Option<String> {
        self.inner.lock().unwrap().goto.take()
    }

    /// Writes to a temporary file first and renames it, so a crash mid-write cannot corrupt the history.
    fn save(&self) {
        let json = serde_json::to_string(&self.inner.lock().unwrap().history).expect("history is always serialisable");
        let tmp = self.path.with_extension("json.tmp");
        let written = fs::File::create(&tmp).and_then(|mut f| {
            f.write_all(json.as_bytes())?;
            f.sync_all()
        });
        if let Err(e) = written.and_then(|()| fs::rename(&tmp, &self.path)) {
            eprintln!("could not save the run log: {e}");
        }
    }
}

/// The game's log folder: `%USERPROFILE%\AppData\LocalLow\Kefir\ROB RUN`. Read only.
fn log_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    Some(PathBuf::from(home).join("AppData").join("LocalLow").join("Kefir").join("ROB RUN"))
}

/// Feeds a whole log file to the tracker a line at a time, without loading it
/// into memory. Returns the runs found and how many bytes of complete lines were read.
fn replay(path: &Path, tracker: &mut Tracker) -> (Vec<Run>, u64) {
    let Ok(file) = fs::File::open(path) else { return (Vec::new(), 0) };
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let (mut runs, mut offset, mut line) = (Vec::new(), 0u64, Vec::new());
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 && line.ends_with(b"\n") => {
                offset += n as u64;
                runs.extend(tracker.on_line(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n'])));
            }
            // End of file, or a last line the game has not finished writing.
            _ => return (runs, offset),
        }
    }
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new().name("runlog".into()).spawn(move || run(app)).expect("run log thread");
}

fn settings(app: &AppHandle) -> rob_run_core::state::Settings {
    app.state::<AppCtx>().state.lock().unwrap().settings.clone()
}

/// Stores the crates seen this session (when the run log is on) and tells the window.
fn record_cracks(app: &AppHandle) {
    if !settings(app).run_log {
        return;
    }
    let log = app.state::<RunLog>();
    let changed = {
        let mut inner = log.inner.lock().unwrap();
        let cracks = std::mem::take(&mut inner.tracker.session.cracks);
        let changed = inner.history.merge_cracks(&cracks);
        inner.tracker.session.cracks = cracks;
        changed
    };
    if changed {
        log.save();
        let _ = app.emit("runs-changed", ());
    }
}

/// Stores finished runs (when the run log is on) and tells the window.
fn record(app: &AppHandle, runs: Vec<Run>) {
    if runs.is_empty() {
        return;
    }
    let log = app.state::<RunLog>();
    if settings(app).run_log {
        let changed = {
            let mut inner = log.inner.lock().unwrap();
            runs.into_iter().fold(false, |any, r| inner.history.upsert(r) | any)
        };
        if changed {
            log.save();
        }
    }
    let _ = app.emit("runs-changed", ());
}

fn run(app: AppHandle) {
    let log = app.state::<RunLog>();
    let reader = BagReader::new();
    let mut window = GameWindow::default();
    let dir = log_dir();
    let current = dir.as_ref().map(|d| d.join("Player.log"));

    // Catch up: the previous session's log, then this session's so far.
    let mut found = Vec::new();
    if let Some(prev) = dir.as_ref().map(|d| d.join("Player-prev.log")) {
        let mut old = Tracker::default();
        found = replay(&prev, &mut old).0;
        if settings(&app).run_log && log.inner.lock().unwrap().history.merge_cracks(&old.session.cracks) {
            log.save();
        }
        found.extend(old.end_session());
    }
    let mut running = game::find_game_pid().is_some();
    let mut tail = current.as_ref().map(|path| {
        let mut inner = log.inner.lock().unwrap();
        inner.reader_available = reader.available();
        let (runs, offset) = replay(path, &mut inner.tracker);
        found.extend(runs);
        if !running {
            // The log on disk is from a session that is over.
            let cracks = std::mem::take(&mut inner.tracker.session.cracks);
            inner.history.merge_cracks(&cracks);
            found.extend(inner.tracker.end_session());
        }
        (LogTail::from_offset(path, offset), offset)
    });
    record(&app, found);
    record_cracks(&app);
    log.save();

    let mut confirmed_bag: Option<u64> = None;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let mut finished = Vec::new();

        if let (Some((tail, last_len)), Some(path)) = (tail.as_mut(), current.as_ref()) {
            let len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            if len < *last_len {
                // The game started and began a new log.
                finished.extend(log.inner.lock().unwrap().tracker.end_session());
                confirmed_bag = None;
            }
            *last_len = len;
            if let Ok(lines) = tail.read_new_lines() {
                if !lines.is_empty() {
                    {
                        let mut inner = log.inner.lock().unwrap();
                        finished.extend(lines.iter().filter_map(|l| inner.tracker.on_line(l)));
                    }
                    record_cracks(&app);
                }
            }
        }

        let now_running = app.state::<AppCtx>().game_running.load(Ordering::Relaxed);
        let s = settings(&app);
        if now_running && s.run_log && s.run_value {
            if let Some(value) = read_bag(&reader, &mut window, confirmed_bag) {
                confirmed_bag = Some(value);
                let mut inner = log.inner.lock().unwrap();
                if inner.last_bag != Some(value) {
                    inner.last_bag = Some(value);
                    let _ = app.emit("runs-changed", ());
                }
                finished.extend(inner.tracker.on_bag_reading(value));
            }
        }
        record(&app, std::mem::take(&mut finished));

        if running && !now_running {
            on_game_closed(&app, s.session_recap);
            confirmed_bag = None;
        }
        running = now_running;
    }
}

/// The bag total on screen, if the inventory is open in the focused game. A
/// value that differs from the last accepted one has to be read twice.
fn read_bag(reader: &BagReader, window: &mut GameWindow, confirmed: Option<u64>) -> Option<u64> {
    let view = window.view(wall_ms()).filter(|v| v.focused)?;
    let value = reader.read(&view)?;
    if confirmed == Some(value) {
        return Some(value);
    }
    std::thread::sleep(Duration::from_millis(CONFIRM_MS));
    let view = window.view(wall_ms()).filter(|v| v.focused)?;
    (reader.read(&view)? == value).then_some(value)
}

/// The game closed: keep the session for the recap and show it.
fn on_game_closed(app: &AppHandle, show_recap: bool) {
    let log = app.state::<RunLog>();
    let (open_run, has_activity) = {
        let mut inner = log.inner.lock().unwrap();
        let mut session = inner.tracker.session.clone();
        let open_run = inner.tracker.end_session();
        session.runs.extend(open_run);
        inner.last_bag = None;
        let has_activity = session.has_activity();
        if has_activity {
            inner.history.last_session = Some(session);
        }
        (open_run, has_activity)
    };
    record(app, open_run.into_iter().collect());
    if has_activity {
        log.save();
        if show_recap {
            show_recap_window(app);
        }
    }
    let _ = app.emit("runs-changed", ());
}

/// Opens the recap in its own small window (or brings it to the front).
pub fn show_recap_window(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(w) = handle.get_webview_window("recap") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            return;
        }
        let built = WebviewWindowBuilder::new(&handle, "recap", WebviewUrl::App("index.html".into()))
            .title("Session recap")
            // The page looks at this to draw the recap instead of the main window.
            .initialization_script("window.__RRH_VIEW = 'recap';")
            .inner_size(760.0, 800.0)
            .min_inner_size(520.0, 420.0)
            .build();
        if let Err(e) = built {
            eprintln!("could not open the recap: {e}");
        }
    });
}

#[tauri::command]
pub fn runs_load(log: tauri::State<RunLog>) -> RunsView {
    log.view()
}

/// Forgets every saved run. The game's own log files are not touched.
#[tauri::command]
pub fn runs_clear(log: tauri::State<RunLog>) -> RunsView {
    log.clear();
    log.view()
}

#[tauri::command]
pub fn recap_show(app: AppHandle) {
    show_recap_window(&app);
}

/// From the recap: opens the main window on the Runs page.
#[tauri::command]
pub fn open_runs(app: AppHandle, log: tauri::State<RunLog>) {
    log.set_goto("Runs");
    let handle = app.clone();
    // Creating a window inside a command handler can hang on Windows; do it on the main thread.
    let _ = app.run_on_main_thread(move || {
        crate::tray::open_main(&handle);
        let _ = handle.emit("goto", ());
    });
}

/// The page the main window was asked to show, if any. Asked once per request.
#[tauri::command]
pub fn take_goto(log: tauri::State<RunLog>) -> Option<String> {
    log.take_goto()
}

#[tauri::command]
pub fn window_close(window: tauri::WebviewWindow) {
    let _ = window.close();
}
