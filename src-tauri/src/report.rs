//! "Report a problem": one text file a friend can send in, and a GitHub issue page filled
//! in with the short version.
//!
//! The file holds what the user wrote, the app version, the PC facts from `pc.rs`, the
//! current problem list, the settings (not timers) and the app's own log. It never holds
//! screen pictures, and the user's Windows folder name is replaced with `%USERPROFILE%`.

use crate::{health, AppCtx};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

/// Where friends post problems. Issues have to live in a public repository so that
/// testers without access to the code can open one.
pub const ISSUES_URL: &str = "https://github.com/michaelt604/RobRunHelper/issues/new";
/// What the user typed is cut to this many characters.
const MAX_NOTE: usize = 2000;
/// Most of the log that goes in, so the file stays small enough for Discord.
const MAX_LOG: usize = 400 * 1024;
/// Browsers and GitHub turn away very long addresses.
const MAX_URL: usize = 6000;

/// Writes the report file into Downloads (else the app's folder), shows it in Explorer
/// and returns its name.
pub fn save(app: &AppHandle, note: &str) -> Result<String, String> {
    let text = build(app, note);
    let name = format!("RobRunHelper-report-{}.txt", crate::log::file_stamp());
    let dir = downloads().or_else(|| app.path().app_config_dir().ok()).ok_or("no folder to save the report in")?;
    let path = dir.join(&name);
    std::fs::write(&path, text).map_err(|e| format!("could not save the report: {e}"))?;
    crate::log::line("problem report saved");
    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", path.display())).spawn();
    Ok(name)
}

/// Opens the GitHub page for a new issue, filled in with the note and the short facts.
pub fn open_issue(app: &AppHandle, note: &str, file: Option<&str>) -> Result<(), String> {
    let url = issue_url(&note_of(note), &short_facts(app), file);
    crate::log::line("opened the issue page");
    open_url(&url)
}

fn note_of(note: &str) -> String {
    note.trim().chars().take(MAX_NOTE).collect()
}

/// Version, PC and problem list: the part of the report that fits in an address.
fn short_facts(app: &AppHandle) -> String {
    let ctx = app.state::<AppCtx>();
    let mut s = format!("Version {}\n{}\n", app.package_info().version, crate::pc::describe());
    s += &format!("Rob Run {}\n", if ctx.game_running.load(std::sync::atomic::Ordering::Relaxed) { "running" } else { "not running" });
    let problems = health::list();
    if problems.is_empty() {
        s += "No problems listed\n";
    }
    for p in problems {
        s += &format!("{}: {}\n", if p.level == health::Level::Warn { "Warning" } else { "Note" }, p.title);
    }
    redact(&s)
}

fn build(app: &AppHandle, note: &str) -> String {
    let ctx = app.state::<AppCtx>();
    let note = note_of(note);
    let settings = serde_json::to_string_pretty(&ctx.state.lock().unwrap().settings).unwrap_or_default();
    let mut s = String::from("Rob Run Helper problem report\n\n");
    s += "What happened\n";
    s += if note.is_empty() { "(nothing written)" } else { &note };
    s += "\n\n";
    s += &short_facts(app);
    for p in health::list() {
        s += &format!("  {}: {}\n", p.title, p.fix);
    }
    s += "\nSettings\n";
    s += &settings;
    s += "\n\nLog\n";
    s += &redact(&log_tail(crate::log::path(), MAX_LOG));
    s
}

/// The end of the log, starting with the previous log file if the current one is short.
fn log_tail(path: Option<&Path>, max: usize) -> String {
    let Some(path) = path else { return "(no log)".into() };
    let read = |p: &Path| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let all = read(&path.with_extension("old.log")) + &read(path);
    if all.len() <= max {
        return all;
    }
    // Start on a whole line, on a character boundary.
    let mut from = all.len() - max;
    while !all.is_char_boundary(from) {
        from += 1;
    }
    let from = all[from..].find('\n').map_or(from, |i| from + i + 1);
    all[from..].to_string()
}

/// Takes the user's Windows folder (which carries their name) out of the text.
fn redact(text: &str) -> String {
    let Some(home) = std::env::var_os("USERPROFILE").map(|h| h.to_string_lossy().into_owned()) else { return text.into() };
    redact_with(text, &home)
}

fn redact_with(text: &str, home: &str) -> String {
    if home.len() < 4 {
        return text.into();
    }
    let mut out = text.replace(home, "%USERPROFILE%");
    // Also the same path written with forward slashes, as Unity does.
    out = out.replace(&home.replace('\\', "/"), "%USERPROFILE%");
    out
}

fn issue_url(note: &str, facts: &str, file: Option<&str>) -> String {
    let title = note.lines().next().unwrap_or("").chars().take(80).collect::<String>();
    let attach = match file {
        Some(f) => format!("\n\nPlease drag {f} from your Downloads folder into this box."),
        None => "\n\nIf you can, press Save report in the app and drag the file into this box.".into(),
    };
    let mut body = format!("{}\n\n```\n{}```{attach}", if note.is_empty() { "What happened:" } else { note }, facts);
    loop {
        let url = format!("{ISSUES_URL}?title={}&body={}", encode(&title), encode(&body));
        if url.len() <= MAX_URL || body.is_empty() {
            return url;
        }
        let keep = body.chars().count() * 3 / 4;
        body = body.chars().take(keep).collect();
    }
}

/// Percent-encodes everything but letters, digits and `-_.~`.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

/// The Downloads folder, asked of Windows since it can be moved.
#[cfg(windows)]
fn downloads() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};
    let asked = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None).ok().map(|text| {
            let path = PathBuf::from(std::ffi::OsString::from_wide(text.as_wide()));
            CoTaskMemFree(Some(text.0 as *const _));
            path
        })
    };
    asked
        .filter(|p| p.is_dir())
        .or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join("Downloads")).filter(|p| p.is_dir()))
}

#[cfg(not(windows))]
fn downloads() -> Option<PathBuf> {
    None
}

/// Opens an address in the default browser. Only the issue page is ever opened, and its
/// address is built here, never taken from the window.
#[cfg(windows)]
fn open_url(url: &str) -> Result<(), String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    if !url.starts_with(ISSUES_URL) {
        return Err("not the issue page".into());
    }
    let done = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL) };
    // Anything above 32 means it worked.
    if done.0 as isize > 32 {
        Ok(())
    } else {
        Err("could not open the browser".into())
    }
}

#[cfg(not(windows))]
fn open_url(_url: &str) -> Result<(), String> {
    Err("only on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_folder_is_taken_out() {
        let t = "found C:\\Users\\Sam\\AppData\\LocalLow and C:/Users/Sam/AppData/LocalLow";
        assert_eq!(redact_with(t, "C:\\Users\\Sam"), "found %USERPROFILE%\\AppData\\LocalLow and %USERPROFILE%/AppData/LocalLow");
    }

    #[test]
    fn issue_address_is_encoded_and_short() {
        let url = issue_url("Boxes are gone\nsince today", "Version 0.1.3\n", Some("RobRunHelper-report-x.txt"));
        assert!(url.starts_with(ISSUES_URL));
        assert!(url.contains("title=Boxes%20are%20gone&body="));
        assert!(!url.contains(' ') && !url.contains('\n'));
        let long = "x".repeat(MAX_NOTE);
        assert!(issue_url(&long, &"y".repeat(5000), None).len() <= MAX_URL);
    }

    #[test]
    fn log_tail_starts_on_a_line() {
        let dir = std::env::temp_dir().join(format!("rrh-report-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("helper.log");
        std::fs::write(&path, "first line\nsecond line\nthird\n").unwrap();
        assert_eq!(log_tail(Some(&path), 1000), "first line\nsecond line\nthird\n");
        assert_eq!(log_tail(Some(&path), 15), "third\n");
        let _ = std::fs::remove_dir_all(dir);
    }
}
