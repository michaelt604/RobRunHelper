//! The highlight overlay: a transparent, click-through window drawn over the
//! game. All the decisions live in `rob_run_core::overlay`; this module owns
//! the window, listens for the mouse wheel and uploads pixels.
//!
//! Test mode draws sample boxes on the bag grid instead of recognised items,
//! to try the window, the click-through and the hide-on-scroll behaviour.

use rob_run_core::overlay::OverlayController;
use rob_run_core::state::{BoxStyle, Settings};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod windows;

/// Called with what each settled look at an open inventory found, and with `None` when
/// the inventory leaves the screen. Runs on the overlay thread, so it must be quick.
pub type LookSink = Arc<dyn Fn(Option<&rob_run_core::vision::Detection>) + Send + Sync>;

pub struct Shared {
    pub on_look: Option<LookSink>,
    pub controller: OverlayController,
    pub style: BoxStyle,
    pub thickness: u8,
    pub game_pid: Option<u32>,
    /// Until when (overlay clock) a menu is about to open: the game log just said the
    /// player used a container. The overlay checks for it on every round until then.
    pub expect_until: u64,
    pub test_mode: bool,
    /// The player is at the collection table: its left panel pictures the items the offered
    /// set needs, so only the bag on the right gets boxes.
    pub at_table: bool,
    /// Boxes hidden with Alt+F until it is pressed again. Highlights themselves stay on.
    pub hidden: bool,
    /// Items that get a box, changed when sets are hidden. Taken by the overlay thread.
    pub boxed: Option<std::collections::HashSet<String>>,
    /// The last list handed over, so an unrelated settings change does not redo it.
    pub(crate) boxed_now: Option<std::collections::HashSet<String>>,
}

#[derive(Clone)]
pub struct Overlay {
    shared: Arc<Mutex<Shared>>,
    #[cfg(windows)]
    window: Arc<windows::WindowHandle>,
}

impl Overlay {
    pub fn start(settings: &Settings, on_look: LookSink) -> Self {
        let mut controller = OverlayController::default();
        controller.filter = settings.highlight;
        let shared = Arc::new(Mutex::new(Shared {
            on_look: Some(on_look),
            controller,
            style: settings.box_style,
            thickness: settings.box_thickness,
            game_pid: None,
            expect_until: 0,
            test_mode: false,
            at_table: false,
            hidden: false,
            boxed: Some(rob_run_core::collections::boxed_item_ids(settings)),
            boxed_now: Some(rob_run_core::collections::boxed_item_ids(settings)),
        }));
        Self {
            #[cfg(windows)]
            window: Arc::new(windows::spawn(shared.clone())),
            shared,
        }
    }

    fn update(&self, f: impl FnOnce(&mut Shared)) {
        f(&mut self.shared.lock().unwrap());
        #[cfg(windows)]
        self.window.sync();
    }

    pub fn apply_settings(&self, s: &Settings) {
        let now = now_ms();
        self.update(|sh| {
            sh.controller.filter = s.highlight;
            let on = s.overlay_enabled && !sh.hidden;
            sh.controller.set_enabled(on, now);
            sh.style = s.box_style;
            sh.thickness = s.box_thickness;
            let boxed = rob_run_core::collections::boxed_item_ids(s);
            if sh.boxed_now.as_ref() != Some(&boxed) {
                sh.boxed_now = Some(boxed.clone());
                sh.boxed = Some(boxed);
            }
        });
    }

    pub fn set_game(&self, pid: Option<u32>) {
        self.update(|sh| {
            sh.game_pid = pid;
            if pid.is_none() {
                sh.test_mode = false;
            }
        });
    }

    /// The game log says the player just used something that opens an inventory.
    pub fn expect_menu(&self) {
        let until = now_ms() + 2500;
        self.update(|sh| sh.expect_until = until);
    }

    /// The game log says what the player used last: true when it was the collection table.
    pub fn set_at_table(&self, on: bool) {
        self.update(|sh| sh.at_table = on);
    }

    pub fn set_test_mode(&self, on: bool) {
        self.update(|sh| sh.test_mode = on);
    }

    /// Alt+F: hides the boxes, or brings them back. Returns true when they are now hidden.
    pub fn toggle_hidden(&self) -> bool {
        let now = now_ms();
        let mut hidden = false;
        self.update(|sh| {
            sh.hidden = !sh.hidden;
            hidden = sh.hidden;
            sh.controller.set_enabled(!sh.hidden, now);
        });
        hidden
    }

    pub fn hidden(&self) -> bool {
        self.shared.lock().unwrap().hidden
    }

    pub fn test_mode(&self) -> bool {
        self.shared.lock().unwrap().test_mode
    }
}

/// Monotonic milliseconds for the overlay state machine.
pub fn now_ms() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}
