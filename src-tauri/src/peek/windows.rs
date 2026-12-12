use crate::gamewin::GameWindow;
use crate::runlog::RunLog;
use crate::{wall_ms, AppCtx};
use rob_run_core::grid::Rect;
use rob_run_core::peek::{self, Align, Chord, Chords, Face, Hold, Op, Panel, PeekKey};
use tauri::Emitter;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Manager};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, GdiFlush, GetDC, GetTextExtentPoint32W, ReleaseDC, SelectObject, SetBkMode,
    SetTextColor, TextOutW, AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DIB_RGB_COLORS, HBITMAP, HDC, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, MapVirtualKeyW, MAPVK_VSC_TO_VK_EX};
use windows::Win32::UI::WindowsAndMessaging::*;

const TIMER_POLL: usize = 1;
/// How often keys are checked while the game runs with the peek or the hotkeys switched on.
const FAST_MS: u32 = 40;
/// How often the app checks whether that is still the case otherwise.
const IDLE_MS: u32 = 1000;

struct Local {
    app: AppHandle,
    hold: Hold,
    chords: Chords,
    game: GameWindow,
    shown: bool,
    fast: bool,
    /// The second the panel was last drawn for; it is redrawn when the clock ticks over.
    drawn_sec: u64,
}

static LOCAL: OnceLock<Mutex<Local>> = OnceLock::new();

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("peek".into())
        .spawn(move || unsafe {
            let _ = LOCAL.set(Mutex::new(Local { app, hold: Hold::default(), chords: Chords::default(), game: GameWindow::default(), shown: false, fast: false, drawn_sec: 0 }));
            let Some(hwnd) = create_window() else { return };
            SetTimer(Some(hwnd), TIMER_POLL, IDLE_MS, None);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        })
        .expect("peek thread");
}

unsafe fn create_window() -> Option<HWND> {
    let instance = GetModuleHandleW(None).ok()?;
    let class = w!("RobRunHelperPeek");
    let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
    if RegisterClassW(&wc) == 0 {
        return None;
    }
    // Layered and transparent to input: clicks and keys pass through to the game and the window never takes focus.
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
        WM_TIMER if wparam.0 == TIMER_POLL => {
            tick(hwnd);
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
}

unsafe fn tick(hwnd: HWND) {
    let Some(local) = LOCAL.get() else { return };
    let mut local = local.lock().unwrap();
    let app = local.app.clone();
    let ctx = app.state::<AppCtx>();
    let (enabled, key, hotkeys) = {
        let s = ctx.state.lock().unwrap();
        (s.settings.hotkey_peek, s.settings.peek_key, s.settings.hotkeys)
    };
    let fast = (enabled || hotkeys) && ctx.game_running.load(Ordering::Relaxed);
    if fast != local.fast {
        // Setting a timer that exists changes its period.
        SetTimer(Some(hwnd), TIMER_POLL, if fast { FAST_MS } else { IDLE_MS }, None);
        local.fast = fast;
    }
    let now = wall_ms();
    let is_down = |vk: u16| (GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000) != 0;
    if fast && hotkeys {
        let chord = local.chords.update(is_down(under_esc()), is_down(peek::VK_F), is_down(peek::VK_G));
        // Only while the game is in front: `+F in another program is that program's.
        if let Some(chord) = chord.filter(|_| local.game.view(now).is_some_and(|v| v.focused)) {
            drop(local);
            on_chord(&app, chord);
            return;
        }
    }
    let vk = if key == PeekKey::Grave { under_esc() } else { key.vk() };
    let down = fast && enabled && !local.chords.used_mod && is_down(vk);
    // The game window is only looked at while the key is down.
    let view = if down { local.game.view(now) } else { None };
    let visible = local.hold.update(down, view.is_some_and(|v| v.focused), now);
    let Some(view) = view.filter(|_| visible) else {
        hide(hwnd, &mut local);
        return;
    };
    if local.shown && local.drawn_sec == now / 1000 {
        return;
    }
    let content = {
        let state = ctx.state.lock().unwrap();
        let sets = rob_run_core::collections::set_progress(&ctx.stock.lock().unwrap(), &state.settings);
        peek::content(&state, &app.state::<RunLog>().session(), &sets, now)
    };
    let panel = peek::layout(&content, view.client.w, view.client.h);
    if present(hwnd, &panel, view.client) {
        if !local.shown {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            local.shown = true;
        }
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        local.drawn_sec = now / 1000;
    }
}

/// The virtual key of the key under Esc on the player's keyboard layout (` on US,
/// other characters elsewhere), so the peek and the chords use that key on any layout.
fn under_esc() -> u16 {
    // SAFETY: a plain lookup with no pointers.
    let vk = unsafe { MapVirtualKeyW(peek::SCAN_UNDER_ESC, MAPVK_VSC_TO_VK_EX) };
    if vk == 0 { peek::VK_UNDER_ESC } else { vk as u16 }
}

fn on_chord(app: &AppHandle, chord: Chord) {
    let ctx = app.state::<AppCtx>();
    match chord {
        Chord::Boxes => {
            let hidden = ctx.overlay.toggle_hidden();
            crate::log::line(if hidden { "`+F: boxes hidden" } else { "`+F: boxes shown" });
        }
        Chord::Timers => {
            let hidden = !ctx.pills_hidden.fetch_xor(true, Ordering::Relaxed);
            ctx.refresh_hud();
            crate::log::line(if hidden { "`+G: on-screen timers hidden" } else { "`+G: on-screen timers shown" });
        }
    }
    let _ = app.emit("changed", ());
}

/// A 32-bit top-down bitmap GDI can draw into, with direct access to its pixels.
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    old: windows::Win32::Graphics::Gdi::HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
}

impl Dib {
    unsafe fn new(screen: HDC, w: i32, h: i32) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(bitmap.into());
            return None;
        }
        let dc = CreateCompatibleDC(Some(screen));
        let old = SelectObject(dc, bitmap.into());
        Some(Self { dc, bitmap, old, bits: bits as *mut u32, w, h })
    }

    unsafe fn pixels(&mut self) -> &mut [u32] {
        std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Draws the panel into a premultiplied bitmap.
unsafe fn render(screen: HDC, panel: &Panel) -> Option<Dib> {
    let (w, h) = (panel.rect.w, panel.rect.h);
    if w <= 0 || h <= 0 {
        return None;
    }
    // `out` is what goes on screen. `mask` is scratch space GDI draws white text
    // into; its brightness is then used as coverage, because GDI text does not
    // write an alpha channel.
    let (mut out, mut mask) = (Dib::new(screen, w, h)?, Dib::new(screen, w, h)?);
    out.pixels().fill(0);
    SetBkMode(mask.dc, TRANSPARENT);
    SetTextColor(mask.dc, COLORREF(0x00FF_FFFF));
    for op in &panel.ops {
        match op {
            Op::Fill { rect, argb } => peek::fill(out.pixels(), w, *rect, *argb),
            Op::Text { x, y, px, face, align, argb, text } => draw_text(&mut out, &mut mask, *x, *y, *px, *face, *align, *argb, text),
        }
    }
    Some(out)
}

/// Draws the panel and puts it on screen. Returns false if Windows refused.
unsafe fn present(hwnd: HWND, panel: &Panel, client: Rect) -> bool {
    let screen = GetDC(None);
    let mut ok = false;
    if let Some(out) = render(screen, panel) {
        let pos = POINT { x: client.x + panel.rect.x, y: client.y + panel.rect.y };
        let size = SIZE { cx: out.w, cy: out.h };
        let src = POINT::default();
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        ok = UpdateLayeredWindow(hwnd, Some(screen), Some(&pos), Some(&size), Some(out.dc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
    }
    ReleaseDC(None, screen);
    ok
}

/// Draws the panel as it would look over a flat backdrop, for the `--probe` self-check.
/// Returns width, height and opaque BGRA pixels, top row first.
pub fn render_over(panel: &Panel, backdrop: u32) -> Option<(i32, i32, Vec<u8>)> {
    unsafe {
        let screen = GetDC(None);
        let out = render(screen, panel).map(|mut dib| {
            let over = |p: u32, shift: u32| ((p >> shift & 0xFF) + (backdrop >> shift & 0xFF) * (255 - (p >> 24)) / 255).min(255) as u8;
            let bytes = dib.pixels().iter().flat_map(|&p| [over(p, 0), over(p, 8), over(p, 16), 255]).collect();
            (dib.w, dib.h, bytes)
        });
        ReleaseDC(None, screen);
        out
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_text(out: &mut Dib, mask: &mut Dib, x: i32, y: i32, px: i32, face: Face, align: Align, argb: u32, text: &str) {
    let (name, weight, italic) = match face {
        Face::Heading | Face::Number => (w!("Bahnschrift Condensed"), 700, 1),
        Face::Body => (w!("Segoe UI"), 400, 0),
    };
    let font = CreateFontW(-px, 0, 0, 0, weight, italic, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, name);
    let old = SelectObject(mask.dc, font.into());
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut size = SIZE::default();
    let _ = GetTextExtentPoint32W(mask.dc, &wide, &mut size);
    let left = match align {
        Align::Left => x,
        Align::Right => x - size.cx,
        Align::Center => x - size.cx / 2,
    };
    // Italic glyphs lean past their measured box, so leave some room on both sides.
    let lean = px / 3 + 2;
    let (x0, x1) = ((left - lean).max(0), (left + size.cx + lean).min(out.w));
    let (y0, y1) = (y.max(0), (y + size.cy + 2).min(out.h));
    if x0 < x1 && y0 < y1 {
        let w = out.w as usize;
        for row in y0..y1 {
            mask.pixels()[row as usize * w + x0 as usize..row as usize * w + x1 as usize].fill(0);
        }
        let _ = TextOutW(mask.dc, left, y, &wide);
        let _ = GdiFlush();
        for row in y0..y1 {
            for col in x0..x1 {
                let i = row as usize * w + col as usize;
                let coverage = mask.pixels()[i] >> 8 & 0xFF;
                if coverage > 0 {
                    let dst = out.pixels()[i];
                    out.pixels()[i] = peek::blend(dst, argb, coverage);
                }
            }
        }
    }
    SelectObject(mask.dc, old);
    let _ = DeleteObject(font.into());
}
