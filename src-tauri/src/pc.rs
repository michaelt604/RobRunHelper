//! Facts about the PC the app runs on: where the game keeps its log, what the screens
//! look like, and whether the game has taken the whole screen for itself. Everything
//! here only asks Windows; nothing touches the game.
//!
//! The screen facts go into `helper.log` once at start-up, because "it does not work
//! on my friend's PC" is nearly always answered by one of them: an older Windows,
//! display scaling, HDR, or a second screen.

use std::path::PathBuf;

/// The game's log, `Player.log`. Unity writes it to the user's `LocalLow` folder, which
/// has nothing to do with where Steam installed the game, so one path works for every
/// Steam library. Windows is asked where `LocalLow` is, since the user folder can be
/// moved; the usual place under the profile is the fallback.
pub fn player_log() -> Option<PathBuf> {
    let low = local_low().or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join("AppData").join("LocalLow")))?;
    Some(low.join("Kefir").join("ROB RUN").join("Player.log"))
}

#[cfg(windows)]
fn local_low() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppDataLow, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};
    unsafe {
        let text = SHGetKnownFolderPath(&FOLDERID_LocalAppDataLow, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let path = PathBuf::from(std::ffi::OsString::from_wide(text.as_wide()));
        CoTaskMemFree(Some(text.0 as *const _));
        (!path.as_os_str().is_empty()).then_some(path)
    }
}

#[cfg(not(windows))]
fn local_low() -> Option<PathBuf> {
    None
}

/// True while a program holds the screen in exclusive fullscreen. Windows cannot draw
/// any other window over that, so neither highlights nor on-screen timers can show.
/// Borderless and windowed modes do not count.
#[cfg(windows)]
pub fn exclusive_fullscreen() -> bool {
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
    unsafe { SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN) }
}

#[cfg(not(windows))]
pub fn exclusive_fullscreen() -> bool {
    false
}

/// One line for the log: Windows version and every screen with its size, scaling and HDR.
#[cfg(windows)]
pub fn describe() -> String {
    let v = windows_version::OsVersion::current();
    let screens = screens();
    let hdr = match hdr_screens() {
        Some(0) => "HDR off".to_string(),
        Some(n) => format!("HDR on for {n} screen(s)"),
        None => "HDR unknown".to_string(),
    };
    format!("Windows {}.{} build {}; screens: {}; {hdr}", v.major, v.minor, v.build, if screens.is_empty() { "unknown".into() } else { screens.join(", ") })
}

#[cfg(not(windows))]
pub fn describe() -> String {
    "not Windows".into()
}

/// True if any screen has HDR switched on.
#[cfg(windows)]
pub fn hdr_on() -> bool {
    hdr_screens().is_some_and(|n| n > 0)
}

#[cfg(not(windows))]
pub fn hdr_on() -> bool {
    false
}

/// Each screen as `2560x1440 at 125% (main)`.
#[cfg(windows)]
fn screens() -> Vec<String> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    // MONITORINFOF_PRIMARY
    const PRIMARY: u32 = 1;

    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let list = &mut *(out.0 as *mut Vec<String>);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let r = info.rcMonitor;
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let main = if info.dwFlags & PRIMARY != 0 { " (main)" } else { "" };
            list.push(format!("{}x{} at {}%{main}", r.right - r.left, r.bottom - r.top, (dx * 100 + 48) / 96));
        }
        BOOL(1)
    }

    let mut list: Vec<String> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// How many screens have HDR switched on, or `None` if Windows would not say. HDR changes
/// the colours a screen copy returns, which matters to anything that reads colours.
#[cfg(windows)]
fn hdr_screens() -> Option<usize> {
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig, DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, QDC_ONLY_ACTIVE_PATHS,
    };
    use windows::Win32::Foundation::ERROR_SUCCESS;
    /// Bit 1 of the answer: advanced colour (HDR) is enabled.
    const ENABLED: u32 = 0x2;

    unsafe {
        let (mut paths_len, mut modes_len) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths_len, &mut modes_len) != ERROR_SUCCESS {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); paths_len as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); modes_len as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths_len, paths.as_mut_ptr(), &mut modes_len, modes.as_mut_ptr(), None) != ERROR_SUCCESS {
            return None;
        }
        let mut on = 0;
        for path in paths.iter().take(paths_len as usize) {
            let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
            info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
            info.header.size = std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
            info.header.adapterId = path.targetInfo.adapterId;
            info.header.id = path.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut info.header) == 0 && info.Anonymous.value & ENABLED != 0 {
                on += 1;
            }
        }
        Some(on)
    }
}

/// Process id of the program whose window is in front, if any.
#[cfg(windows)]
pub fn foreground_pid() -> Option<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

#[cfg(not(windows))]
pub fn foreground_pid() -> Option<u32> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// These run on a real Windows machine in CI; the point is that asking Windows
    /// these questions works and never brings the app down.
    #[test]
    fn asks_windows_without_falling_over() {
        let line = describe();
        assert!(line.starts_with("Windows 10.0 build "), "{line}");
        assert!(line.contains("HDR"), "{line}");
        let log = player_log().expect("a place for the game's log");
        assert!(log.ends_with("Kefir/ROB RUN/Player.log"), "{log:?}");
        assert!(log.to_string_lossy().contains("LocalLow"), "{log:?}");
        assert!(!exclusive_fullscreen());
        let _ = foreground_pid();
    }
}
