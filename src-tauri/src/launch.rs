//! Starting the app together with Rob Run.
//!
//! Windows has no way to run a program when another one starts without admin rights, so
//! something small has to be there first. The start-up entry runs this same program with
//! `--watch`: a watcher that starts no window, no web view and no Tauri at all. It looks
//! at the list of process names every few seconds (well under a millisecond of work) and
//! starts the app, hidden in the tray, when the game appears. The app closes again when
//! the game closes and its window is not open, so between games only the watcher is left.

use rob_run_core::state::StartMode;

/// Runs the program as the watcher instead of the app.
pub const WATCH_FLAG: &str = "--watch";
/// Lets the app's log say it was started because the game started.
pub const WITH_GAME_FLAG: &str = "--with-game";

/// Writes the Windows start-up entry for the chosen start mode. It keeps the name the
/// entry always had, so the old "start with Windows" entry is replaced, not doubled. Also
/// starts or stops the watcher so the choice takes effect without signing out.
pub fn apply(app_name: &str, mode: StartMode) {
    if cfg!(debug_assertions) {
        // A development copy never registers itself.
        return;
    }
    let result = start_entry(app_name, mode);
    if let Err(e) = result {
        crate::log::line(&format!("could not update the start-up entry: {e}"));
    }
    match mode {
        StartMode::Game => start_watcher(),
        StartMode::Windows | StartMode::Manual => stop_watcher(),
    }
}

fn start_entry(app_name: &str, mode: StartMode) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let args: &[&str] = match mode {
        StartMode::Game => &[WATCH_FLAG],
        StartMode::Windows => &[crate::HIDDEN_FLAG],
        StartMode::Manual => &[],
    };
    let auto = auto_launch::AutoLaunchBuilder::new()
        .set_app_name(app_name)
        .set_app_path(&exe.display().to_string())
        .set_args(args)
        .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
        .build()
        .map_err(|e| e.to_string())?;
    match mode {
        StartMode::Manual if auto.is_enabled().unwrap_or(true) => auto.disable(),
        StartMode::Manual => Ok(()),
        _ => auto.enable(),
    }
    .map_err(|e| e.to_string())
}

/// Starts the watcher if it is not running. A second watcher notices the first and quits
/// at once, so this is safe to call whenever the app starts (an update or reinstall
/// closes the watcher along with the app).
pub fn start_watcher() {
    if let Ok(exe) = std::env::current_exe() {
        if let Err(e) = std::process::Command::new(exe).arg(WATCH_FLAG).spawn() {
            crate::log::line(&format!("could not start the game watcher: {e}"));
        }
    }
}

#[cfg(windows)]
mod win {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, GetCurrentProcess, OpenEventW, ResetEvent, SetEvent,
        SetPriorityClass, WaitForSingleObject, EVENT_MODIFY_STATE, IDLE_PRIORITY_CLASS,
    };

    const MUTEX: &str = "Local\\RobRunHelper.Watcher";
    const STOP: &str = "Local\\RobRunHelper.WatcherStop";
    /// How often the watcher looks for the game, in milliseconds.
    const EVERY_MS: u32 = 3000;

    pub fn run_watcher() {
        unsafe {
            // Held until the watcher ends; a second watcher finds it taken and quits.
            let Ok(_mutex) = CreateMutexW(None, false, &HSTRING::from(MUTEX)) else {
                return;
            };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return;
            }
            let Ok(stop) = CreateEventW(None, true, false, &HSTRING::from(STOP)) else {
                return;
            };
            // A stop meant for a watcher that has since gone must not stop this one.
            let _ = ResetEvent(stop);
            let _ = SetPriorityClass(GetCurrentProcess(), IDLE_PRIORITY_CLASS);
            let me = std::process::id();
            let exe = std::env::current_exe().ok();
            let my_name = exe
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            // If the game is already running (the watcher was just started from the app),
            // the app is there already; only a new start of the game counts.
            let mut was_running = crate::game::find_game_pid().is_some();
            loop {
                if WaitForSingleObject(stop, EVERY_MS) == WAIT_OBJECT_0 {
                    return;
                }
                let running = crate::game::find_game_pid().is_some();
                if running && !was_running {
                    let app_running = crate::game::find_process(|name, pid| {
                        pid != me && name.to_lowercase() == my_name
                    })
                    .is_some();
                    if let (false, Some(exe)) = (app_running, exe.as_ref()) {
                        let _ = std::process::Command::new(exe)
                            .args([crate::HIDDEN_FLAG, super::WITH_GAME_FLAG])
                            .spawn();
                    }
                }
                was_running = running;
            }
        }
    }

    pub fn stop_watcher() {
        unsafe {
            if let Ok(stop) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(STOP)) {
                let _ = SetEvent(stop);
                let _ = CloseHandle(stop);
            }
        }
    }
}

#[cfg(windows)]
pub use win::{run_watcher, stop_watcher};

#[cfg(not(windows))]
pub fn run_watcher() {}

#[cfg(not(windows))]
pub fn stop_watcher() {}
