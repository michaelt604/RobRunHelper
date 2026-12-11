//! Self-update from the project's GitHub releases. Downloads are verified
//! against the public key in `tauri.conf.json` before anything is installed.

use crate::AppCtx;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

/// How long after one look for a new version the next one happens. Many PCs are only
/// ever put to sleep, so a check at start-up alone could leave a copy weeks behind.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

pub async fn check(app: &AppHandle) -> Result<Option<String>, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let update = updater.check().await.map_err(|e| e.to_string())?;
    let version = update.map(|u| u.version);
    // Remembered so a window opened later still offers it.
    *app.state::<AppCtx>().update_available.lock().unwrap() = version.clone();
    Ok(version)
}

/// Set while an update is being installed, so the app does not close under it.
pub static BUSY: AtomicBool = AtomicBool::new(false);

/// Downloads and installs the newest version, then restarts. Returns false if already up to date.
pub async fn install(app: &AppHandle) -> Result<bool, String> {
    BUSY.store(true, Ordering::Relaxed);
    let result = install_inner(app).await;
    BUSY.store(false, Ordering::Relaxed);
    result
}

async fn install_inner(app: &AppHandle) -> Result<bool, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok(false);
    };
    crate::log::line(&format!("installing version {}", update.version));
    update.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
    app.restart();
}

/// Shown until the next check or install works. Also used when an install started from the window fails.
pub fn update_failed(error: &str) {
    let error: String = error.chars().take(160).collect();
    crate::health::raise(crate::health::key::UPDATE, crate::health::Level::Warn, "Update failed", format!("{error}. Try again from Updates below, or download the newest installer."));
}

/// Looks for a new version at start-up and every few hours after. An update is installed
/// straight away only when nobody would notice the restart: the game is not running and
/// the app's window is not open. Otherwise the window offers it, so nothing restarts
/// under the user.
pub fn spawn(app: AppHandle, started_hidden: bool) {
    let _ = std::thread::Builder::new().name("updates".into()).spawn(move || {
        let mut first = true;
        loop {
            if app.state::<AppCtx>().state.lock().unwrap().settings.auto_update {
                // On a normal start the window is about to open, so only offer the update.
                let quiet = if first { started_hidden } else { app.get_webview_window("main").is_none() };
                tauri::async_runtime::block_on(round(&app, quiet));
            }
            first = false;
            std::thread::sleep(CHECK_EVERY);
        }
    });
}

async fn round(app: &AppHandle, quiet: bool) {
    let version = match check(app).await {
        Ok(Some(v)) => v,
        Ok(None) => {
            crate::health::clear(crate::health::key::UPDATE);
            return;
        }
        Err(e) => {
            crate::log::line(&format!("could not check for updates: {e}"));
            crate::health::raise(crate::health::key::UPDATE, crate::health::Level::Note, "Could not check for updates", "Will try again later. Check the internet connection if this stays.");
            return;
        }
    };
    crate::log::line(&format!("version {version} is available"));
    let game_running = crate::game::find_game_pid().is_some() || app.state::<AppCtx>().game_running.load(Ordering::Relaxed);
    if quiet && !game_running {
        if let Err(e) = install(app).await {
            crate::log::line(&format!("update failed: {e}"));
            update_failed(&e);
        }
    } else {
        let _ = app.emit("changed", ());
    }
}

/// Closes the app once the game has closed. This is the moment nobody notices a restart,
/// and with the app only running alongside the game it may be the only one, so a waiting
/// update is installed first (which starts the new version, and that one closes again).
pub fn close_after_game(app: &AppHandle) {
    if app.state::<AppCtx>().state.lock().unwrap().settings.auto_update {
        if let Err(e) = tauri::async_runtime::block_on(install(app)) {
            crate::log::line(&format!("could not update before closing: {e}"));
        }
    }
    crate::log::line("closing: Rob Run is not running and the window is closed");
    app.exit(0);
}
