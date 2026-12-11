//! Finds the game's window and reads the screen where it is. Like the rest of
//! the app this never touches the game process: it looks windows up by process
//! id, asks Windows where they are, and copies pixels from the desktop.

use rob_run_core::grid::Rect;

/// Where the game window is right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GameView {
    /// The client area in screen pixels.
    pub client: Rect,
    /// True when the game is the window in front and not minimised.
    pub focused: bool,
}

/// Remembers the game's window between looks so the process list is not walked every time.
#[derive(Default)]
pub struct GameWindow {
    hwnd: isize,
    last_search_ms: u64,
}

/// How often to look for the window while it has not been found.
const SEARCH_EVERY_MS: u64 = 3000;

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetClientRect, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
    };

    unsafe fn find_game_window(pid: u32) -> Option<HWND> {
        struct Search {
            pid: u32,
            found: Option<HWND>,
        }
        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let search = &mut *(lparam.0 as *mut Search);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == search.pid && IsWindowVisible(hwnd).as_bool() {
                let mut name = [0u16; 64];
                let len = GetClassNameW(hwnd, &mut name) as usize;
                // Every Unity game's main window uses this class.
                if String::from_utf16_lossy(&name[..len]) == "UnityWndClass" {
                    search.found = Some(hwnd);
                    return BOOL(0);
                }
            }
            BOOL(1)
        }
        let mut search = Search { pid, found: None };
        let _ = EnumWindows(Some(each), LPARAM(&mut search as *mut _ as isize));
        search.found
    }

    impl GameWindow {
        /// Looks at the game window. `None` when the game is not running or has no window yet.
        pub fn view(&mut self, now_ms: u64) -> Option<GameView> {
            unsafe {
                if self.hwnd == 0 || !IsWindow(Some(HWND(self.hwnd as *mut _))).as_bool() {
                    self.hwnd = 0;
                    if self.last_search_ms != 0 && now_ms.saturating_sub(self.last_search_ms) < SEARCH_EVERY_MS {
                        return None;
                    }
                    self.last_search_ms = now_ms.max(1);
                    self.hwnd = find_game_window(crate::game::find_game_pid()?)?.0 as isize;
                }
                let game = HWND(self.hwnd as *mut _);
                let mut rc = RECT::default();
                GetClientRect(game, &mut rc).ok()?;
                let mut origin = POINT::default();
                if !ClientToScreen(game, &mut origin).as_bool() {
                    return None;
                }
                let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
                if w <= 0 || h <= 0 {
                    return None;
                }
                let focused = GetForegroundWindow() == game && !IsIconic(game).as_bool();
                Some(GameView { client: Rect { x: origin.x, y: origin.y, w, h }, focused })
            }
        }
    }

    /// Copies a rectangle of the desktop as BGRA bytes, top row first. Windows
    /// drawn by this app (layered windows) are not included.
    pub fn capture(area: Rect) -> Option<Vec<u8>> {
        if area.w <= 0 || area.h <= 0 {
            return None;
        }
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: area.w,
                    biHeight: -area.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut out = None;
            if let Ok(bitmap) = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                if !bits.is_null() {
                    let old = SelectObject(mem, bitmap.into());
                    if BitBlt(mem, 0, 0, area.w, area.h, Some(screen), area.x, area.y, SRCCOPY).is_ok() {
                        let len = (area.w * area.h * 4) as usize;
                        let mut bytes = std::slice::from_raw_parts(bits as *const u8, len).to_vec();
                        // GDI leaves the alpha byte at zero; make the copy opaque.
                        for alpha in bytes.iter_mut().skip(3).step_by(4) {
                            *alpha = 255;
                        }
                        out = Some(bytes);
                    }
                    SelectObject(mem, old);
                }
                let _ = DeleteObject(bitmap.into());
            }
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            out
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    impl GameWindow {
        pub fn view(&mut self, now_ms: u64) -> Option<GameView> {
            let _ = (&mut self.hwnd, &mut self.last_search_ms, now_ms, SEARCH_EVERY_MS);
            None
        }
    }

    pub fn capture(_area: Rect) -> Option<Vec<u8>> {
        None
    }
}

pub use imp::capture;
