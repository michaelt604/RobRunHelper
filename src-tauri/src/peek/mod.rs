//! Hotkey peek: hold a key in the game to see the timers, let go to hide them.
//!
//! The decisions and the layout live in `rob_run_core::peek`. This module owns
//! a small click-through window and checks the key with `GetAsyncKeyState`,
//! which only asks Windows whether a key is down. No hooks, nothing injected
//! into the game, and no polling at all unless the game is running with the
//! feature switched on.

#[cfg(windows)]
mod windows;

pub fn spawn(app: tauri::AppHandle) {
    #[cfg(windows)]
    windows::spawn(app);
    #[cfg(not(windows))]
    let _ = app;
}

#[cfg(windows)]
pub use windows::render_over;
