//! A small diagnostics file, `helper.log` in the app's config folder. It records what the
//! app noticed (never screen contents), so problems on someone else's PC can be understood.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static PATH: OnceLock<PathBuf> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());
/// The file is started over once it grows past this.
const MAX_BYTES: u64 = 512 * 1024;

pub fn init(dir: &std::path::Path) {
    let _ = fs::create_dir_all(dir);
    let _ = PATH.set(dir.join("helper.log"));
}

/// Where `helper.log` is, once the app has started.
pub fn path() -> Option<&'static std::path::Path> {
    PATH.get().map(PathBuf::as_path)
}

/// `20261211-0815` for now, for file names.
pub fn file_stamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let s = stamp(secs);
    format!("{}{}{}-{}{}", &s[0..4], &s[5..7], &s[8..10], &s[11..13], &s[14..16])
}

pub fn line(text: &str) {
    let Some(path) = PATH.get() else { return };
    let _guard = LOCK.lock();
    if fs::metadata(path).map(|m| m.len() > MAX_BYTES).unwrap_or(false) {
        let _ = fs::rename(path, path.with_extension("old.log"));
    }
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {text}", stamp(secs));
    }
}

/// `2026-12-11 08:15:02Z` for seconds since 1970. The date is there because a log that
/// a friend sends in can span several days.
fn stamp(secs: u64) -> String {
    let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = secs / 86_400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, mo) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + u64::from(mo <= 2);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02}Z")
}

/// Opens the folder that holds `helper.log` in Explorer with the file selected, so it can
/// be sent to whoever is helping.
pub fn show_folder() {
    let Some(path) = PATH.get() else { return };
    line("log folder opened from the tray");
    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", path.display())).spawn();
}

/// Saves the picture the app just looked at as `last-look.bmp` next to the log, but only
/// when a file named `debug-frames` exists in that folder. Off for everyone by default.
pub fn debug_frame(w: i32, h: i32, bgrx: &[u8]) {
    let Some(dir) = PATH.get().and_then(|p| p.parent()) else { return };
    if w <= 0 || h <= 0 || bgrx.len() != (w as usize) * (h as usize) * 4 || !dir.join("debug-frames").exists() {
        return;
    }
    let mut out = Vec::with_capacity(54 + bgrx.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + bgrx.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&(-h).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    out.extend_from_slice(bgrx);
    let _ = fs::write(dir.join("last-look.bmp"), out);
}

#[cfg(test)]
mod tests {
    #[test]
    fn stamps_carry_the_date() {
        assert_eq!(super::stamp(0), "1970-01-01 00:00:00Z");
        assert_eq!(super::stamp(1_709_164_800 + 86_399), "2024-02-29 23:59:59Z");
        assert_eq!(super::stamp(1_796_921_932), "2026-12-10 16:58:52Z");
    }
}
