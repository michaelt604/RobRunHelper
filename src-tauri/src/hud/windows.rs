//! Windows side of the on-screen timers: one layered, click-through window on
//! its own thread, shown only while the game is the window in front.
//!
//! Same rules as the highlight overlay: `WS_EX_LAYERED | WS_EX_TRANSPARENT |
//! WS_EX_NOACTIVATE`, so clicks and keys go to the game and the window never
//! takes focus. The game window is only looked up by process id to learn where
//! it is and whether it is in front. Nothing is read from or sent to the game.

use super::Shared;
use rob_run_core::grid::Rect;
use rob_run_core::pills::{self, Pill};
use rob_run_core::roulette_hud::{self, Panel};
use rob_run_core::state::PillSize;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_SYNC: u32 = WM_APP + 1;
const TIMER_TRACK: usize = 1;
/// How often the game window's position and focus are re-checked while the game runs.
const TRACK_MS: u32 = 250;

pub struct WindowHandle {
    hwnd: isize,
}

impl WindowHandle {
    /// Tells the window thread that shared state changed.
    pub fn sync(&self) {
        if self.hwnd != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_SYNC, WPARAM(0), LPARAM(0));
            }
        }
    }
}

struct Ctx {
    shared: Arc<Mutex<Shared>>,
    /// State owned by the window thread only.
    local: Mutex<Local>,
}

#[derive(Default)]
struct Local {
    game_hwnd: isize,
    tracking: bool,
    shown: bool,
    /// What is on screen now, to skip repainting when nothing changed.
    drawn: Option<(Vec<Pill>, Option<Panel>, PillSize, Rect)>,
}

static CTX: OnceLock<Ctx> = OnceLock::new();

pub fn spawn(shared: Arc<Mutex<Shared>>) -> WindowHandle {
    let (tx, rx) = mpsc::channel::<isize>();
    std::thread::Builder::new()
        .name("hud".into())
        .spawn(move || unsafe {
            let _ = CTX.set(Ctx { shared, local: Mutex::new(Local::default()) });
            let hwnd = create_window();
            let _ = tx.send(hwnd.map(|h| h.0 as isize).unwrap_or(0));
            if hwnd.is_none() {
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        })
        .expect("hud thread");
    WindowHandle { hwnd: rx.recv().unwrap_or(0) }
}

unsafe fn create_window() -> Option<HWND> {
    let instance = GetModuleHandleW(None).ok()?;
    let class = w!("RobRunHelperTimers");
    let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
    if RegisterClassW(&wc) == 0 {
        return None;
    }
    CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
        class,
        PCWSTR::null(),
        WS_POPUP,
        0,
        0,
        0,
        0,
        None,
        None,
        Some(instance.into()),
        None,
    )
    .ok()
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SYNC => {
            refresh(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_TRACK {
                refresh(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn hide(hwnd: HWND, local: &mut Local) {
    if local.shown {
        let _ = ShowWindow(hwnd, SW_HIDE);
        local.shown = false;
    }
    local.drawn = None;
}

/// Brings the window in line with the timers and with where the game window is.
unsafe fn refresh(hwnd: HWND) {
    let Some(ctx) = CTX.get() else { return };
    let (pid, list, panel, size) = {
        let sh = ctx.shared.lock().unwrap();
        (sh.game_pid, sh.pills.clone(), sh.panel.clone(), sh.size)
    };
    let mut local = ctx.local.lock().unwrap();

    // Only follow the game window while there is something to show.
    let wanted = pid.is_some() && (!list.is_empty() || panel.is_some());
    if wanted != local.tracking {
        if wanted {
            SetTimer(Some(hwnd), TIMER_TRACK, TRACK_MS, None);
        } else {
            let _ = KillTimer(Some(hwnd), TIMER_TRACK);
        }
        local.tracking = wanted;
    }
    let Some(pid) = pid.filter(|_| wanted) else {
        local.game_hwnd = 0;
        hide(hwnd, &mut local);
        return;
    };

    if local.game_hwnd == 0 || !IsWindow(Some(HWND(local.game_hwnd as *mut _))).as_bool() {
        local.game_hwnd = find_game_window(pid).map(|h| h.0 as isize).unwrap_or(0);
    }
    let game = HWND(local.game_hwnd as *mut _);
    let focused = local.game_hwnd != 0 && GetForegroundWindow() == game && !IsIconic(game).as_bool();
    let Some(client) = focused.then_some(game).and_then(|g| client_rect_on_screen(g)) else {
        hide(hwnd, &mut local);
        return;
    };
    if local.drawn.as_ref().is_some_and(|(p, r, s, c)| *p == list && *r == panel && *s == size && *c == client) {
        return;
    }

    let canvas = {
        let sh = ctx.shared.lock().unwrap();
        // At the roulette table its panel takes the timers' place.
        match &panel {
            Some(p) => roulette_hud::render(p, client.w, client.h, size),
            None => pills::render(&list, client.w, client.h, size, &sh.icons),
        }
    };
    let Some(canvas) = canvas else {
        hide(hwnd, &mut local);
        return;
    };

    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: canvas.w,
            biHeight: -canvas.h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    if let Ok(bitmap) = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
        if !bits.is_null() {
            std::ptr::copy_nonoverlapping(canvas.pixels.as_ptr(), bits as *mut u32, canvas.pixels.len());
            let old = SelectObject(mem, bitmap.into());
            let pos = POINT { x: client.x + canvas.x, y: client.y + canvas.y };
            let dims = SIZE { cx: canvas.w, cy: canvas.h };
            let src = POINT::default();
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(hwnd, Some(screen), Some(&pos), Some(&dims), Some(mem), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
            if !local.shown {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                local.shown = true;
                // Stay above the game without taking focus.
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            local.drawn = Some((list, panel, size, client));
            SelectObject(mem, old);
        }
        let _ = DeleteObject(bitmap.into());
    }
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
}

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

unsafe fn client_rect_on_screen(game: HWND) -> Option<Rect> {
    let mut rc = RECT::default();
    GetClientRect(game, &mut rc).ok()?;
    let mut origin = POINT::default();
    if !ClientToScreen(game, &mut origin).as_bool() {
        return None;
    }
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    (w > 0 && h > 0).then_some(Rect { x: origin.x, y: origin.y, w, h })
}
