//! Finds where Rob Run is installed, without touching the game: first from the game's own
//! log (Unity writes its data folder there at every start), then from Steam's list of
//! library folders.

use std::path::{Path, PathBuf};

/// The folder, under the install, that holds the bundles the pictures come from.
pub const BUNDLES: &str = "ROB RUN_Data/StreamingAssets/aa/StandaloneWindows64";
const DATA_DIR: &str = "ROB RUN_Data";

/// The install folder named in a `Player.log`, from a line such as
/// `Discovering subsystems at path G:/SteamLibrary/steamapps/common/Rob Run/ROB RUN_Data/UnitySubsystems`.
pub fn install_from_log(text: &str) -> Option<PathBuf> {
    for line in text.lines().take(400) {
        let Some(at) = line.find(DATA_DIR) else { continue };
        let before = &line[..at];
        let start = before.rfind(" at path ").map(|i| i + 9).or_else(|| before.rfind(['\'', '"']).map(|i| i + 1))?;
        let dir = before[start..].trim_end_matches(['/', '\\']);
        if !dir.is_empty() {
            return Some(PathBuf::from(dir));
        }
    }
    None
}

/// Library folders listed in Steam's `steamapps/libraryfolders.vdf`.
pub fn steam_libraries(vdf: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in vdf.lines() {
        let parts: Vec<&str> = line.split('"').collect();
        // "path"		"G:\\SteamLibrary"  splits into ["", "path", "\t\t", "G:\\\\SteamLibrary", ""]
        if parts.len() >= 4 && parts[1] == "path" && !parts[3].is_empty() {
            out.push(PathBuf::from(parts[3].replace("\\\\", "\\")));
        }
    }
    out
}

/// The bundles folder of an install, if it is really there.
pub fn bundles_of(install: &Path) -> Option<PathBuf> {
    let dir = install.join(BUNDLES);
    dir.join("scriptableobjects_assets_all.bundle").is_file().then_some(dir)
}

/// Every place Rob Run could be, most likely first: the log's answer, then each Steam library.
pub fn candidates(log: Option<&str>, steam_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = log.and_then(install_from_log).into_iter().collect();
    for root in steam_roots {
        let mut libraries = vec![root.clone()];
        if let Ok(vdf) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
            libraries.extend(steam_libraries(&vdf));
        }
        for lib in libraries {
            let p = lib.join("steamapps").join("common").join("Rob Run");
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_install_from_the_log() {
        let log = "Initialize engine version: 6000.3.29f1\n[Subsystems] Discovering subsystems at path G:/SteamLibrary/steamapps/common/Rob Run/ROB RUN_Data/UnitySubsystems\n";
        assert_eq!(install_from_log(log), Some(PathBuf::from("G:/SteamLibrary/steamapps/common/Rob Run")));
        assert_eq!(install_from_log("nothing here\n"), None);
    }

    #[test]
    fn reads_steam_libraries() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"G:\\\\SteamLibrary\"\n\t\t\"label\"\t\t\"\"\n\t}\n}\n";
        assert_eq!(steam_libraries(vdf), vec![PathBuf::from("C:\\Program Files (x86)\\Steam"), PathBuf::from("G:\\SteamLibrary")]);
    }
}
