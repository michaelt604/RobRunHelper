//! The on-screen timers: a second small click-through window over the game, on
//! the left under the minimap. What to show and how it looks is decided in
//! `rob_run_core::pills`; this module owns the window and uploads the pixels.
//!
//! It is separate from the highlight overlay on purpose: the two draw in
//! different places, change at different moments and can be switched off apart.
//!
//! Each timer's icon is read from the player's own game install (see `gameart`). A PNG
//! named `icons/<grow|reactor|freezer|workbench|tax|roulette>.png` in the app's config folder
//! replaces it; without either a plain coloured marker is drawn.

use rob_run_core::pills::{Icon, Icons, Pill, PillKind};
use rob_run_core::roulette_hud::Panel;
use rob_run_core::state::PillSize;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[cfg(windows)]
mod windows;

pub struct Shared {
    pub pills: Vec<Pill>,
    /// The roulette panel, shown instead of the pills while at the table.
    pub panel: Option<Panel>,
    pub size: PillSize,
    pub game_pid: Option<u32>,
    pub icons: Icons,
}

#[derive(Clone)]
pub struct Hud {
    shared: Arc<Mutex<Shared>>,
    icons_dir: Arc<std::path::PathBuf>,
    #[cfg(windows)]
    window: Arc<windows::WindowHandle>,
}

impl Hud {
    pub fn start(config_dir: &Path) -> Self {
        let shared = Arc::new(Mutex::new(Shared {
            pills: Vec::new(),
            panel: None,
            size: PillSize::Normal,
            game_pid: None,
            icons: load_icons(&config_dir.join("icons")),
        }));
        Self {
            icons_dir: Arc::new(config_dir.join("icons")),
            #[cfg(windows)]
            window: Arc::new(windows::spawn(shared.clone())),
            shared,
        }
    }

    fn sync(&self) {
        #[cfg(windows)]
        self.window.sync();
    }

    /// Reads the icons again, after the game's pictures have been (re)built.
    pub fn reload_icons(&self) {
        self.shared.lock().unwrap().icons = load_icons(&self.icons_dir);
        self.sync();
    }

    pub fn set_game(&self, pid: Option<u32>) {
        self.shared.lock().unwrap().game_pid = pid;
        self.sync();
    }

    /// Replaces what is shown. Does nothing when the pills are the same as before,
    /// so calling it every second costs next to nothing while no timer runs.
    pub fn set_pills(&self, pills: Vec<Pill>, panel: Option<Panel>, size: PillSize) {
        {
            let mut sh = self.shared.lock().unwrap();
            if sh.pills == pills && sh.panel == panel && sh.size == size {
                return;
            }
            sh.pills = pills;
            sh.panel = panel;
            sh.size = size;
        }
        self.sync();
    }
}

fn load_icons(dir: &Path) -> Icons {
    let mut icons = Icons::default();
    for kind in PillKind::ALL {
        let file = format!("{}.png", kind.icon_name());
        let read = |d: &Path| std::fs::read(d.join(&file)).ok().and_then(|bytes| decode_png(&bytes));
        if let Some(icon) = read(dir).or_else(|| crate::gameart::dir().and_then(read)) {
            icons.set(kind, icon);
        }
    }
    icons
}

/// Reads a small PNG as straight RGBA. Anything unreadable, huge or in another format is skipped.
fn decode_png(bytes: &[u8]) -> Option<Icon> {
    if bytes.len() > 4 << 20 {
        return None;
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (w, h) = reader.info().size();
    if w == 0 || h == 0 || w > 512 || h > 512 {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        _ => return None,
    };
    Some(Icon { w: info.width, h: info.height, rgba })
}
