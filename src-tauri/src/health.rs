//! Things that keep the app from working fully on this PC, shown in the window as a short
//! list with a warning badge, so a friend testing a beta sees "the game is in exclusive
//! fullscreen" instead of wondering where the boxes went.
//!
//! Any part of the app can raise a problem with [`raise`] and take it back with [`clear`].
//! Each one is keyed, so raising the same problem twice keeps one entry. A change wakes the
//! window. Problems are also written to `helper.log` once when they appear and go.

use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Something the user should fix: a feature does not work until they do.
    Warn,
    /// Worth knowing, but nothing is broken.
    Note,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    pub key: &'static str,
    pub level: Level,
    /// A few words, such as "Game log not found".
    pub title: String,
    /// One sentence on what it means or what to do.
    pub fix: String,
}

static PROBLEMS: Mutex<BTreeMap<&'static str, Problem>> = Mutex::new(BTreeMap::new());
static APP: OnceLock<AppHandle> = OnceLock::new();

pub fn init(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

pub fn raise(key: &'static str, level: Level, title: impl Into<String>, fix: impl Into<String>) {
    let problem = Problem { key, level, title: title.into(), fix: fix.into() };
    let changed = {
        let mut all = PROBLEMS.lock().unwrap();
        let changed = all.get(key) != Some(&problem);
        if changed {
            crate::log::line(&format!("problem: {}. {}", problem.title, problem.fix));
            all.insert(key, problem);
        }
        changed
    };
    if changed {
        wake();
    }
}

pub fn clear(key: &'static str) {
    let gone = PROBLEMS.lock().unwrap().remove(key);
    if let Some(p) = gone {
        crate::log::line(&format!("problem solved: {}", p.title));
        wake();
    }
}

/// Raises the problem when `bad` is true, clears it otherwise.
pub fn set(key: &'static str, bad: bool, level: Level, title: &str, fix: &str) {
    if bad {
        raise(key, level, title, fix);
    } else {
        clear(key);
    }
}

/// Warnings first, then notes, each in a fixed order so the list does not jump around.
pub fn list() -> Vec<Problem> {
    let mut all: Vec<Problem> = PROBLEMS.lock().unwrap().values().cloned().collect();
    all.sort_by_key(|p| (p.level, p.key));
    all
}

fn wake() {
    if let Some(app) = APP.get() {
        let _ = app.emit("changed", ());
    }
}

/// Problem keys, in one place so a key is never spelled two ways.
pub mod key {
    pub const GAME_LOG: &str = "game-log";
    pub const FULLSCREEN: &str = "fullscreen";
    pub const HDR: &str = "hdr";
    pub const SMALL_GAME: &str = "small-game";
    pub const RECOGNITION: &str = "recognition";
    pub const SCREEN_READ: &str = "screen-read";
    pub const INVENTORY: &str = "inventory";
    pub const ICONS: &str = "icons";
    pub const UPDATE: &str = "update";
    pub const SAVE: &str = "save";
    pub const RESTARTED: &str = "restarted";
}

/// Problems the overlay can only notice over many checks. The overlay reports each
/// check here in one line, so its own code stays about drawing boxes.
pub mod watch {
    use super::{clear, key, raise, Level};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    /// Screen copies in a row that failed or came back black. Checks run about five times
    /// a second during play, so this is about half a minute: longer than a loading screen.
    const BAD_COPIES: u32 = 150;
    /// Looks in a row, with a menu up, that found no item slots.
    const BLIND_LOOKS: u32 = 10;
    /// Below this game height the slots get too small to read reliably.
    const SMALL_HEIGHT: i32 = 1000;

    static BAD: AtomicU32 = AtomicU32::new(0);
    static BLIND: AtomicU32 = AtomicU32::new(0);
    /// Set once any look has read the slots: from then on a miss is just another menu.
    static EVER_READ: AtomicBool = AtomicBool::new(false);

    /// One copy of the screen while the game is in front: `None` if Windows refused it,
    /// else its pixels (BGRX).
    pub fn copy(pixels: Option<&[u8]>) {
        let good = pixels.is_some_and(|p| p.as_chunks::<4>().0.iter().step_by(97).any(|px| px[0] > 12 || px[1] > 12 || px[2] > 12));
        if good {
            if BAD.swap(0, Ordering::Relaxed) >= BAD_COPIES {
                clear(key::SCREEN_READ);
            }
        } else if BAD.fetch_add(1, Ordering::Relaxed) + 1 == BAD_COPIES {
            raise(
                key::SCREEN_READ,
                Level::Warn,
                "Can't see the game",
                "Copies of the screen come back empty, so items can't be boxed. Set the game to Borderless, and close apps that block screen capture.",
            );
        }
    }

    /// One full look with a menu up: whether it found the item slots.
    pub fn look(read_slots: bool) {
        if read_slots {
            EVER_READ.store(true, Ordering::Relaxed);
            BLIND.store(0, Ordering::Relaxed);
            clear(key::INVENTORY);
        } else if !EVER_READ.load(Ordering::Relaxed) && BLIND.fetch_add(1, Ordering::Relaxed) + 1 == BLIND_LOOKS {
            raise(
                key::INVENTORY,
                Level::Warn,
                "Can't read the inventory",
                "Menus are seen but not their item slots. HDR, night light, colour filters or a brightness boost can cause this.",
            );
        }
    }

    /// The size of the game's picture, when it changes.
    pub fn game_height(height: Option<i32>) {
        match height {
            Some(h) if h < SMALL_HEIGHT => raise(
                key::SMALL_GAME,
                Level::Note,
                "Game window is small",
                format!("The game is {h} pixels tall. Item boxes are most reliable at 1080p or more."),
            ),
            _ => clear(key::SMALL_GAME),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raising_twice_keeps_one_and_warnings_come_first() {
        raise("t-b", Level::Note, "B", "b");
        raise("t-a", Level::Warn, "A", "a");
        raise("t-a", Level::Warn, "A", "a");
        let mine: Vec<_> = list().into_iter().filter(|p| p.key.starts_with("t-")).map(|p| p.key).collect();
        assert_eq!(mine, ["t-a", "t-b"]);
        clear("t-a");
        set("t-b", false, Level::Note, "B", "b");
        assert!(list().iter().all(|p| !p.key.starts_with("t-")));
    }
}
