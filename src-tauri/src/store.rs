//! Loads and saves the app state as one JSON file in the app's config folder.

use rob_run_core::AppState;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Reads a JSON file kept beside the state file, or the type's default when it is not
/// there or cannot be read.
pub fn load_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Writes a JSON file through a temporary file, so a crash mid-write cannot corrupt it.
pub fn save_json<T: serde::Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(serde_json::to_string(value).map_err(std::io::Error::other)?.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(dir: &Path) -> Self {
        let _ = fs::create_dir_all(dir);
        Self { path: dir.join("state.json") }
    }

    /// Returns saved state, or defaults on first run. A file that cannot be read is
    /// kept as `state.broken.json` rather than silently overwritten.
    pub fn load(&self) -> AppState {
        match fs::read_to_string(&self.path) {
            Ok(text) => match AppState::from_json(&text) {
                Ok(s) => s,
                Err(e) => {
                    crate::log::line(&format!("saved settings could not be read ({e}); kept as state.broken.json and starting fresh"));
                    let _ = fs::rename(&self.path, self.path.with_file_name("state.broken.json"));
                    AppState::default()
                }
            },
            Err(_) => AppState::default(),
        }
    }

    /// Writes to a temporary file first and renames it, so a crash mid-write cannot corrupt the state.
    pub fn save(&self, state: &AppState) -> std::io::Result<()> {
        let tmp = self.path.with_extension("json.tmp");
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(state.to_json().as_bytes())?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &self.path)
    }
}
