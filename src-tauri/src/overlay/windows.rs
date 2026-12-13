//! Windows side of the overlay: one hidden-by-default layered window on its
//! own thread.
//!
//! * `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`: clicks and keys
//!   pass straight through to the game and the window never takes focus.
//! * The mouse wheel is observed with Raw Input (`RIDEV_INPUTSINK`), which is
//!   a passive, documented listener. No hooks, nothing injected into the game.
//! * The game window is only looked up by process id to learn where it is and
//!   whether it is in front.
//!
//! * Item recognition works on plain copies of the screen (`BitBlt` from the
//!   desktop, like a screenshot tool), taken only while the game is in front.
//!
//! The game must run in windowed or borderless mode; nothing can draw over
//! exclusive fullscreen.

use super::{now_ms, Shared};
use rob_run_core::grid::{GridKind, GridLayout, Rect};
use rob_run_core::overlay::{paint, HighlightBox};
use rob_run_core::state::BoxStyle;
use rob_run_core::vision::{common_colours, measure_panel, panel_share, Detector, Frame, Guard, GuardState, MENU_OPEN_SHARE, MENU_STAYS_OPEN_SHARE};
use rob_run_core::Rarity;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Devices::HumanInterfaceDevice::{HID_USAGE_GENERIC_MOUSE, HID_USAGE_PAGE_GENERIC};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC, SelectObject, SetStretchBltMode,
    StretchBlt, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, COLORONCOLOR, DIB_RGB_COLORS, HBITMAP, HDC, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEMOUSE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_SYNC: u32 = WM_APP + 1;
/// The recognition thread has finished a look.
const WM_LOOKED: u32 = WM_APP + 2;
const TIMER_TRACK: usize = 1;
const TIMER_SETTLE: usize = 2;
/// How often the boxes are checked against the screen while a menu is open.
const TRACK_MS: u32 = 50;
/// The same while the wheel is turning.
const TRACK_SCROLL_MS: u32 = 25;
/// Most boxes remembered from earlier looks.
const REMEMBER_MAX: usize = 400;
/// A full look for new items runs on every this many checks (about once a second).
const LOOK_EVERY: u32 = 20;
/// Longest a box stays up while its tile looks changed and no look has said what is there
/// now. A tooltip, a bar or the hover glow over the item does this; the box stays put.
const SUSPECT_MAX_MS: u64 = 20_000;
/// How long a box stays where looks find no slot at all.
const SLOTLESS_MS: u64 = 1000;
/// For this long after the mouse wheel turns, a changed tile loses its box at once.
const WHEEL_WINDOW_MS: u64 = 400;
const TIMER_NUDGE: usize = 4;
/// The same while no menu is open, when all there is to notice is one opening.
const TRACK_IDLE_MS: u32 = 100;
/// A look that has not come back after this long is given up on and asked for again.
const LOOK_LOST_MS: u64 = 3000;
const RI_MOUSE_WHEEL: u16 = 0x0400;
const RI_MOUSE_HWHEEL: u16 = 0x0800;

pub struct WindowHandle {
    hwnd: isize,
}

impl WindowHandle {
    /// Tells the overlay thread that shared state changed.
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
    /// State owned by the overlay thread only.
    local: Mutex<Local>,
    /// Hands looks to the recognition thread.
    worker: Mutex<Option<mpsc::Sender<Ask>>>,
}

#[derive(Default)]
struct Local {
    game_hwnd: isize,
    client: Option<Rect>,
    listening: bool,
    shown: bool,
    /// The boxes on screen, each with a guard that is checked several times a second.
    kept: Vec<Kept>,
    /// Looks to ask for straight after the one running, to bring boxes up quickly.
    fast_looks: u8,
    /// A look is running on the recognition thread, asked for at this time.
    busy: Option<u64>,
    /// Bumped whenever the grid moves or the menu closes. A look asked for before that
    /// comes back with the old number and is thrown away.
    look_gen: u64,
    /// Bumped each time a menu opens, so the recognition thread knows a new one is up.
    session: u64,
    /// Counts the regular checks, so a full look can run on every few.
    ticks: u32,
    /// How often the checks run now, in ms.
    interval: u32,
    /// Boxes from earlier looks this session. When a menu opens, every one whose tile looks
    /// exactly as it did is shown at once, before any look has run.
    remembered: Vec<Kept>,
    /// Distance from one row of slots to the next, from the last look.
    pitch: f32,
    /// Menu colours already written to the log.
    panels_logged: Vec<[u8; 3]>,
    /// Boxes that slid with their rows since the last paint: old place, new place.
    moves: Vec<(Rect, Rect)>,
    /// When the mouse wheel last turned.
    wheel_at: u64,
    /// Whether a menu with inventory panels was on screen at the last look.
    menu_open: bool,
    /// Checks in a row that saw no menu while one was up. One miss does not close it.
    misses: u8,
    /// The colour the menu panels have on this screen, once it has been measured from the
    /// lines between item slots. Brightness, gamma and colour filters all change it.
    panel: Option<[u8; 3]>,
    /// The boxes on screen or fading in or out, each at its own opacity.
    fading: Vec<Fading>,
    /// The game area the boxes were last painted over, and how they are drawn.
    painted_over: Option<Rect>,
    look: Option<(BoxStyle, u8)>,
    faded_at: u64,
}

/// A box on its way in, up, or on its way out.
struct Fading {
    boxed: HighlightBox,
    alpha: u8,
    wanted: bool,
}

/// One box on screen.
#[derive(Clone)]
struct Kept {
    boxed: HighlightBox,
    /// The item in the tile, so a look can tell it from a different one put there.
    id: String,
    guard: Guard,
    /// Since when the tile has looked changed, while no look has said what is there.
    suspect_since: Option<u64>,
    /// Since when looks have found no slot at all where the box is (the menu changed page).
    slotless_since: Option<u64>,
}

const TIMER_FADE: usize = 3;
const FADE_STEP_MS: u32 = 15;
/// Boxes come in a little slower than they go: a box that lingers is a box in the wrong place.
const FADE_IN_MS: u32 = 180;
const FADE_OUT_MS: u32 = 110;

/// A picture of part of the screen: 4 bytes per pixel, B G R X, top row first.
struct Shot {
    w: i32,
    h: i32,
    data: Vec<u8>,
    /// True when the copy came from Windows.Graphics.Capture, false for GDI.
    wgc: bool,
}

impl Shot {
    fn frame(&self) -> Option<Frame<'_>> {
        Frame::new(self.w as u32, self.h as u32, &self.data)
    }
}

/// A bitmap of one size to copy the screen into, kept between copies: making one zeroes
/// all its memory, which for the whole screen is as slow as the copy itself.
struct Surface {
    w: i32,
    h: i32,
    dc: HDC,
    bitmap: HBITMAP,
    bits: *const u8,
}

thread_local! {
    /// The few sizes the overlay copies: the strip, the small copy, the whole game, the boxes.
    static SURFACES: std::cell::RefCell<Vec<Surface>> = const { std::cell::RefCell::new(Vec::new()) };
}

unsafe fn surface(list: &mut Vec<Surface>, screen: HDC, w: i32, h: i32) -> Option<usize> {
    if let Some(i) = list.iter().position(|s| s.w == w && s.h == h) {
        return Some(i);
    }
    // The area around the boxes changes size as boxes come and go; keep only a handful.
    if list.len() >= 6 {
        let old = list.remove(0);
        let _ = DeleteDC(old.dc);
        let _ = DeleteObject(old.bitmap.into());
    }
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
    SelectObject(dc, bitmap.into());
    list.push(Surface { w, h, dc, bitmap, bits: bits as *const u8 });
    Some(list.len() - 1)
}

/// Copies a rectangle of the screen, optionally shrunk to `dw` x `dh`. This is the same
/// plain screen copy a screenshot tool makes; the overlay window itself is excluded from it.
unsafe fn grab(src: Rect, dw: i32, dh: i32) -> Option<Shot> {
    if dw <= 0 || dh <= 0 {
        return None;
    }
    // Straight from the game's own frames where Windows.Graphics.Capture runs.
    if dw == src.w && dh == src.h {
        let origin = *CLIENT_ORIGIN.lock().unwrap();
        if let Some((ox, oy)) = origin {
            if let Some(data) = super::capture::copy(Rect { x: src.x - ox, y: src.y - oy, ..src }) {
                return Some(Shot { w: dw, h: dh, data, wgc: true });
            }
        }
    }
    let screen = GetDC(None);
    let shot = SURFACES.with_borrow_mut(|list| {
        let i = surface(list, screen, dw, dh)?;
        let s = &list[i];
        let ok = if dw == src.w && dh == src.h {
            BitBlt(s.dc, 0, 0, dw, dh, Some(screen), src.x, src.y, SRCCOPY).is_ok()
        } else {
            SetStretchBltMode(s.dc, COLORONCOLOR);
            StretchBlt(s.dc, 0, 0, dw, dh, Some(screen), src.x, src.y, src.w, src.h, SRCCOPY).as_bool()
        };
        let _ = GdiFlush();
        ok.then(|| Shot { w: dw, h: dh, data: std::slice::from_raw_parts(s.bits, dw as usize * dh as usize * 4).to_vec(), wgc: false })
    });
    ReleaseDC(None, screen);
    shot
}

static CTX: OnceLock<Ctx> = OnceLock::new();
/// Where the game's client area starts on screen, for turning screen coordinates into
/// coordinates in the game's own frames.
static CLIENT_ORIGIN: Mutex<Option<(i32, i32)>> = Mutex::new(None);

/// What the overlay thread is doing, for the log if it ever stops responding.
#[derive(Clone, Copy, PartialEq)]
#[repr(u32)]
enum Stage {
    Idle,
    Track,
    Grab,
    Look,
    Paint,
}

static STAGE: AtomicU32 = AtomicU32::new(0);
static STAGE_SINCE: AtomicU64 = AtomicU64::new(0);

fn stage(s: Stage) {
    STAGE.store(s as u32, Ordering::Relaxed);
    STAGE_SINCE.store(now_ms(), Ordering::Relaxed);
}

/// Writes a line to the log if the overlay thread sits in one step for seconds. It should
/// never take more than a fraction of one; this is how a freeze gets tracked down.
fn spawn_watchdog() {
    let _ = std::thread::Builder::new().name("overlay-watch".into()).spawn(|| {
        let mut reported = 0u64;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let (at, since) = (STAGE.load(Ordering::Relaxed), STAGE_SINCE.load(Ordering::Relaxed));
            let stuck = now_ms().saturating_sub(since);
            if at != Stage::Idle as u32 && stuck >= 4000 && reported != since {
                reported = since;
                let name = ["idle", "checking the game window", "copying the screen", "recognising items", "drawing boxes"].get(at as usize).copied().unwrap_or("?");
                crate::log::line(&format!("overlay has been {name} for {} s without finishing", stuck / 1000));
            }
        }
    });
}

pub fn spawn(shared: Arc<Mutex<Shared>>) -> WindowHandle {
    let (tx, rx) = mpsc::channel::<isize>();
    std::thread::Builder::new()
        .name("overlay".into())
        .spawn(move || unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
            let _ = CTX.set(Ctx { shared: shared.clone(), local: Mutex::new(Local::default()), worker: Mutex::new(None) });
            spawn_watchdog();
            let hwnd = create_window();
            let _ = tx.send(hwnd.map(|h| h.0 as isize).unwrap_or(0));
            let Some(hwnd) = hwnd else { return };
            if let Some(ctx) = CTX.get() {
                *ctx.worker.lock().unwrap() = spawn_worker(shared, hwnd.0 as isize);
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        })
        .expect("overlay thread");
    WindowHandle { hwnd: rx.recv().unwrap_or(0) }
}

unsafe fn create_window() -> Option<HWND> {
    let instance = GetModuleHandleW(None).ok()?;
    let class = w!("RobRunHelperOverlay");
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
    .inspect(|hwnd| {
        // Keep our own boxes out of the pictures we take of the screen (Windows 10 2004 and later).
        if let Err(e) = SetWindowDisplayAffinity(*hwnd, WDA_EXCLUDEFROMCAPTURE) {
            crate::log::line(&format!("could not keep the boxes out of screen copies (needs Windows 10 version 2004 or later): {e}"));
        }
    })
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SYNC => {
            track(hwnd);
            LRESULT(0)
        }
        WM_LOOKED => {
            looked(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_TRACK => track(hwnd),
                TIMER_FADE => {
                    if let Some(ctx) = CTX.get() {
                        fade(hwnd, &mut ctx.local.lock().unwrap());
                    }
                }
                TIMER_NUDGE => {
                    let _ = KillTimer(Some(hwnd), TIMER_NUDGE);
                    track(hwnd);
                }
                TIMER_SETTLE => {
                    let _ = KillTimer(Some(hwnd), TIMER_SETTLE);
                    settle(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_INPUT => {
            if is_wheel(HRAWINPUT(lparam.0 as *mut _)) {
                // The wheel may have scrolled a grid, or done nothing at all. Rather than hide
                // every box on the off chance, check the boxed tiles straight away: the ones
                // that moved go, the rest stay put.
                if let Some(ctx) = CTX.get() {
                    let mut local = ctx.local.lock().unwrap();
                    local.wheel_at = now_ms();
                    local.fast_looks = local.fast_looks.max(2);
                }
                SetTimer(Some(hwnd), TIMER_NUDGE, 20, None);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn is_wheel(handle: HRAWINPUT) -> bool {
    let mut raw = RAWINPUT::default();
    let mut size = std::mem::size_of::<RAWINPUT>() as u32;
    let read = GetRawInputData(handle, RID_INPUT, Some(&mut raw as *mut _ as *mut _), &mut size, std::mem::size_of::<RAWINPUTHEADER>() as u32);
    if read == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE.0 {
        return false;
    }
    let flags = raw.data.mouse.Anonymous.Anonymous.usButtonFlags;
    flags & (RI_MOUSE_WHEEL | RI_MOUSE_HWHEEL) != 0
}

unsafe fn listen_for_wheel(hwnd: HWND, on: bool) {
    let dev = RAWINPUTDEVICE {
        usUsagePage: HID_USAGE_PAGE_GENERIC,
        usUsage: HID_USAGE_GENERIC_MOUSE,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { hwnd } else { HWND::default() },
    };
    let _ = RegisterRawInputDevices(&[dev], std::mem::size_of::<RAWINPUTDEVICE>() as u32);
}

unsafe fn arm_settle(hwnd: HWND) {
    let Some(ctx) = CTX.get() else { return };
    let next = ctx.shared.lock().unwrap().controller.next_poll_ms();
    if let Some(at) = next {
        let wait = at.saturating_sub(now_ms()).max(1) as u32;
        // Setting a timer that already exists restarts it, so every wheel notch pushes the redraw back.
        SetTimer(Some(hwnd), TIMER_SETTLE, wait, None);
    }
}

/// Called once the grid may have come to rest after a movement. From then on boxes may be
/// shown; the ones already confirmed since the movement go up now, the rest as looks find them.
unsafe fn settle(hwnd: HWND) {
    let Some(ctx) = CTX.get() else { return };
    let now = now_ms();
    {
        // `local` belongs to this thread alone. `shared` is also taken by the app's main
        // thread, so it is held only for moments.
        let local = ctx.local.lock().unwrap();
        let mut sh = ctx.shared.lock().unwrap();
        if let (Some(client), Some(req)) = (local.client, sh.controller.poll(now)) {
            let boxes = if sh.test_mode { test_boxes(client) } else { local.kept.iter().map(|k| k.boxed).collect() };
            sh.controller.on_detection(req, boxes);
        }
    }
    stage(Stage::Paint);
    present(hwnd);
    arm_settle(hwnd);
    stage(Stage::Idle);
}

/// What the overlay thread asks of the recognition thread.
enum Ask {
    /// Copy the game area and find the collection items in it.
    Look { client: Rect, panel: Option<[u8; 3]>, gen: u64, session: u64 },
    /// The game closed: let go of the item pictures.
    Forget,
}

/// What a look found, handed back to the overlay thread.
struct Looked {
    gen: u64,
    inventory_open: bool,
    /// Slot size the look read the grid at.
    slot: f32,
    complete: bool,
    panel: [u8; 3],
    /// Every collection item, with what its tile looked like in the copy that was read.
    items: Vec<(HighlightBox, String, Guard)>,
    /// Every item the look named, collection or not.
    named: Vec<(Rect, String)>,
    /// Slots the look saw plainly empty.
    empty: Vec<Rect>,
    /// Every slot and tile the look found.
    slots: Vec<Rect>,
    /// The sets that get boxes changed: the boxes up now may be wrong.
    reset: bool,
}

static LOOKED: Mutex<Option<Looked>> = Mutex::new(None);

/// State of the recognition thread.
#[derive(Default)]
struct Worker {
    /// Loaded the first time an inventory shows up, dropped when the game closes.
    detector: Option<Detector>,
    /// Which build of the game's pictures the detector was loaded from.
    detector_built: u64,
    /// The missing-pictures note has been written since the game started.
    told_no_pictures: bool,
    /// What the last log line about a look said, so the same result is not written twice.
    logged: Option<(usize, usize, bool)>,
    /// The last list of names written to the log.
    detail: Option<String>,
    /// Everything the last look named, with stack counts, and which menu it was in. A look
    /// is passed on to the container memory once two in a row agree, so a half-scrolled
    /// list is never filed.
    seen: Vec<(Rect, String, Option<u32>)>,
    session: u64,
}

/// Item recognition runs on its own thread, so copying the screen and naming tiles never
/// holds up the boxes already on screen, the fade, or the checks that remove boxes.
fn spawn_worker(shared: Arc<Mutex<Shared>>, hwnd: isize) -> Option<mpsc::Sender<Ask>> {
    let (tx, rx) = mpsc::channel::<Ask>();
    std::thread::Builder::new()
        .name("recognition".into())
        .spawn(move || {
            unsafe {
                let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
            }
            let mut w = Worker::default();
            while let Ok(mut ask) = rx.recv() {
                // Only the newest request matters.
                while let Ok(next) = rx.try_recv() {
                    ask = next;
                }
                match ask {
                    Ask::Forget => {
                        w = Worker::default();
                    }
                    Ask::Look { client, panel, gen, session } => {
                        let done = unsafe { w.look(&shared, client, panel, gen, session) };
                        *LOOKED.lock().unwrap() = Some(done);
                        unsafe {
                            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_LOOKED, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            }
        })
        .ok()?;
    Some(tx)
}

impl Worker {
    /// Copies the game area and finds the collection items in it.
    unsafe fn look(&mut self, shared: &Mutex<Shared>, client: Rect, panel: Option<[u8; 3]>, gen: u64, session: u64) -> Looked {
        let mut out =
            Looked { gen, inventory_open: false, slot: 0.0, complete: true, panel: panel.unwrap_or(rob_run_core::vision::PANEL_RGB), items: Vec::new(), named: Vec::new(), empty: Vec::new(), slots: Vec::new(), reset: false };
        if session != self.session {
            self.session = session;
            self.seen.clear();
        }
        let grab_started = std::time::Instant::now();
        let Some(shot) = grab(client, client.w, client.h) else {
            return out;
        };
        let grab_ms = grab_started.elapsed().as_millis();
        let Some(frame) = shot.frame() else {
            return out;
        };
        let frame = panel.map_or(frame, |p| frame.with_panel(p));
        if self.detector.is_some() && self.detector_built != crate::gameart::generation() {
            self.detector = None;
        }
        if self.detector.is_none() {
            let started = std::time::Instant::now();
            let Some(templates) = crate::gameart::templates() else {
                if !self.told_no_pictures {
                    crate::log::line("item pictures have not been read from the game yet, so items cannot be named");
                    self.told_no_pictures = true;
                }
                return out;
            };
            self.detector_built = crate::gameart::generation();
            match Detector::new(&templates) {
                Ok(d) => {
                    crate::log::line(&format!("item pictures loaded in {} ms", started.elapsed().as_millis()));
                    crate::health::clear(crate::health::key::RECOGNITION);
                    self.detector = Some(d);
                    // A new detector boxes every set; hand it the player's hidden sets again.
                    let mut sh = shared.lock().unwrap();
                    sh.boxed = sh.boxed_now.clone();
                }
                Err(e) => {
                    crate::log::line(&format!("item recognition is unavailable: {e}"));
                    crate::health::raise(
                        crate::health::key::RECOGNITION,
                        crate::health::Level::Warn,
                        "Item pictures missing",
                        "Collection items can't be recognised, so nothing gets a box. Restarting the app may help.",
                    );
                    return out;
                }
            }
        }
        // Sets hidden or shown again since the last look: boxes already up are dropped and
        // come back for the items that still get one.
        let boxed = shared.lock().unwrap().boxed.take();
        let Some(detector) = self.detector.as_mut() else {
            return out;
        };
        if let Some(ids) = boxed {
            detector.set_collection(ids);
            out.reset = true;
        }
        let started = std::time::Instant::now();
        let found = detector.detect(&frame);
        let look_ms = started.elapsed().as_millis();
        // At the collection table the left panel only pictures what the offered set needs.
        let table_edge = if shared.lock().unwrap().at_table { rob_run_core::stock::bag_left(&found) } else { None };
        let collection: Vec<_> = found.items.iter().filter(|i| i.collection && table_edge.is_none_or(|x| i.rect.x >= x)).collect();
        crate::health::watch::look(found.inventory_open && found.tiles > 0);
        out.inventory_open = found.inventory_open;
        out.slot = found.slot;
        out.complete = found.complete;
        out.panel = found.panel;
        let frame = frame.with_panel(found.panel);
        // Looks repeat while a menu is open; write down only the ones that found something new.
        let summary = (found.items.len(), collection.len(), found.inventory_open);
        if self.logged != Some(summary) {
            self.logged = Some(summary);
            crate::log::line(&format!(
                "looked at {}x{}: inventory {}, {} tiles ({} with a rarity, slot {:.1}), {} items recognised, {} collection, copy {} ms ({}), look {} ms{}",
                shot.w,
                shot.h,
                if found.inventory_open { "open" } else { "not found" },
                found.tiles,
                found.rated,
                found.slot,
                found.items.len(),
                collection.len(),
                grab_ms,
                if shot.wgc { "capture" } else { "gdi" },
                look_ms,
                if found.complete { "" } else { ", too many tiles, some skipped" }
            ));
            // What the picture is made of, so a PC where menus are not recognised can be understood.
            let colours: Vec<String> =
                common_colours(&frame, 8, 4).iter().map(|(c, share)| format!("{},{},{} {:.0}%", c[0], c[1], c[2], share * 100.0)).collect();
            crate::log::line(&format!("  panel colour covers {:.1}%; most common colours: {}", panel_share(&frame, 8) * 100.0, colours.join("; ")));
        }
        // What exactly was seen, once per distinct answer: collection items are starred, and
        // tiles that could not be named are listed with the closest guess.
        let mut names: Vec<String> = found.items.iter().map(|i| format!("{}{}", i.id, if i.collection { "*" } else { "" })).collect();
        names.sort();
        let mut doubts: Vec<String> =
            found.unsure.iter().map(|u| format!("{}? {:.2}/{:.2} {:?} at {},{}", u.guess, u.score, u.runner_up, u.rarity, u.rect.x, u.rect.y)).collect();
        doubts.sort();
        let detail = format!("  named: {}\n  unsure: {}", names.join(" "), doubts.join("; "));
        if !found.items.is_empty() && self.detail.as_deref() != Some(&detail) {
            crate::log::line(&detail);
            self.detail = Some(detail);
        }
        crate::log::debug_frame(shot.w, shot.h, &shot.data);
        crate::log::record_frame(
            shot.w,
            shot.h,
            &shot.data,
            &format!("{}\t{} tiles\t{} named\t{} collection\t{}", if found.inventory_open { "open" } else { "closed" }, found.tiles, found.items.len(), collection.len(), names.join(" ")),
        );

        out.items = collection.iter().filter_map(|i| Some((HighlightBox { rect: i.rect, rarity: i.rarity }, i.id.clone(), Guard::of(&frame, i.rect)?))).collect();
        out.named = found.items.iter().map(|i| (i.rect, i.id.clone())).collect();
        out.empty = found.empty.clone();
        out.slots = found.grid.clone();
        let seen: Vec<_> = found.items.iter().map(|i| (i.rect, i.id.clone(), i.count)).collect();
        if found.inventory_open && found.complete && seen == self.seen {
            // The lock is held only to copy the handle out, never while the look is filed.
            let sink = shared.lock().unwrap().on_look.clone();
            if let Some(sink) = sink {
                sink(Some(&found));
            }
        }
        self.seen = seen;
        out
    }
}

/// Asks the recognition thread for a look, unless one is already running.
fn request_look(ctx: &Ctx, local: &mut Local, client: Rect) -> bool {
    let now = now_ms();
    if local.busy.is_some_and(|at| now.saturating_sub(at) < LOOK_LOST_MS) {
        return false;
    }
    let ask = Ask::Look { client, panel: local.panel, gen: local.look_gen, session: local.session };
    let sent = ctx.worker.lock().unwrap().as_ref().is_some_and(|tx| tx.send(ask).is_ok());
    if sent {
        local.busy = Some(now);
    }
    sent
}

/// A look has come back. Its items are checked against a fresh copy of their tiles, and
/// every one that is still there gets its box at once, all together.
unsafe fn looked(hwnd: HWND) {
    let Some(ctx) = CTX.get() else { return };
    let Some(done) = LOOKED.lock().unwrap().take() else {
        return;
    };
    stage(Stage::Look);
    let now = now_ms();
    let mut local = ctx.local.lock().unwrap();
    local.busy = None;
    let Some(c) = local.client else {
        return stage(Stage::Idle);
    };
    if done.gen != local.look_gen || !local.menu_open {
        // Something moved while it ran. The next check asks again.
        if local.menu_open {
            local.fast_looks = local.fast_looks.max(1);
        }
        return stage(Stage::Idle);
    }
    if done.slot > 8.0 {
        local.pitch = done.slot * (1.0 + rob_run_core::vision::GAP_RATIO as f32);
    }
    if done.reset {
        local.remembered.clear();
    }
    if done.inventory_open && Some(done.panel) != local.panel {
        learn_panel(&mut local, done.panel);
    }
    let mut changed = false;
    if done.reset && !local.kept.is_empty() {
        local.kept.clear();
        changed = true;
    }
    // Boxes whose tiles looked changed. A tooltip, a bar or the hover glow over an item
    // changes its tile without the item going anywhere, so a box only goes when this look
    // sees something else there: another item, or an empty slot. The same item there again
    // makes its new look the reference.
    {
        let before = local.kept.len();
        local.kept.retain_mut(|k| {
            if k.suspect_since.is_none() {
                return true;
            }
            if !done.inventory_open {
                return false;
            }
            if let Some((_, _, guard)) = done.items.iter().find(|(b, id, _)| b.rect == k.boxed.rect && *id == k.id) {
                k.guard = guard.clone();
                k.suspect_since = None;
                return true;
            }
            // No slot there at all: the menu changed page, or a tooltip hides the lines. Give
            // a tooltip a moment before deciding.
            if done.slots.iter().any(|r| overlaps(*r, k.boxed.rect)) {
                k.slotless_since = None;
            } else if now.saturating_sub(*k.slotless_since.get_or_insert(now)) >= SLOTLESS_MS {
                return false;
            }
            let other = done.named.iter().any(|(r, id)| overlaps(*r, k.boxed.rect) && (*id != k.id || *r != k.boxed.rect));
            let emptied = done.empty.iter().any(|r| overlaps(*r, k.boxed.rect));
            !other && !emptied
        });
        changed |= local.kept.len() != before;
    }
    let fresh: Vec<_> = done.items.into_iter().filter(|(b, _, _)| !local.kept.iter().any(|k| overlaps(k.boxed.rect, b.rect))).collect();
    if !fresh.is_empty() {
        // The look read a copy taken a moment ago. A tile that still looks the same now was
        // not sliding or scrolling, so its box is safe to show. One copy of the area that
        // holds them all, then every box that passes goes up in the same paint.
        let rects: Vec<Rect> = fresh.iter().map(|(b, _, _)| b.rect).collect();
        let mut doubtful = 0;
        if let Some(area) = area_of(&rects, c) {
            stage(Stage::Grab);
            let part = grab(Rect { x: c.x + area.x, y: c.y + area.y, ..area }, area.w, area.h);
            let panel = local.panel;
            if let Some(frame) = part.as_ref().and_then(Shot::frame).map(|f| panel.map_or(f, |p| f.with_panel(p))) {
                for (boxed, id, guard) in fresh {
                    match guard.check_in(&frame, area.x, area.y) {
                        GuardState::Broken => doubtful += 1,
                        _ => {
                            let k = Kept { boxed, id, guard, suspect_since: None, slotless_since: None };
                            remember(&mut local, &k);
                            local.kept.push(k);
                            changed = true;
                        }
                    }
                }
            }
        }
        if doubtful > 0 {
            // Some tiles changed since the copy: look again straight away.
            local.fast_looks = local.fast_looks.max(2);
        }
    }
    if !done.complete {
        local.fast_looks = local.fast_looks.max(1);
    }
    let boxes: Vec<HighlightBox> = local.kept.iter().map(|k| k.boxed).collect();
    drop(local);
    if changed {
        ctx.shared.lock().unwrap().controller.confirmed(boxes);
        stage(Stage::Paint);
        present(hwnd);
    }
    stage(Stage::Idle);
}

/// Remembers the colour the menu panels have on this screen.
fn learn_panel(local: &mut Local, colour: [u8; 3]) {
    // The colour flickers between a few values as the world moves behind the panels; each
    // is written down once.
    let near = |a: &[u8; 3]| (0..3).all(|k| a[k].abs_diff(colour[k]) <= 2);
    if !local.panels_logged.iter().any(near) {
        crate::log::line(&format!("menu colour on this screen is {},{},{}", colour[0], colour[1], colour[2]));
        if local.panels_logged.len() >= 16 {
            local.panels_logged.remove(0);
        }
        local.panels_logged.push(colour);
    }
    local.panel = Some(colour);
}

/// The part of the game area that holds these tiles, with a small margin for the lines
/// around them. `None` when there are none.
fn area_of(rects: &[Rect], client: Rect) -> Option<Rect> {
    let first = rects.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x + first.w, first.y + first.h);
    for r in rects {
        (x0, y0, x1, y1) = (x0.min(r.x), y0.min(r.y), x1.max(r.x + r.w), y1.max(r.y + r.h));
    }
    let (x0, y0, x1, y1) = ((x0 - 4).max(0), (y0 - 4).max(0), (x1 + 4).min(client.w), (y1 + 4).min(client.h));
    (x1 > x0 && y1 > y0).then_some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
}

fn boxed_area(kept: &[Kept], client: Rect) -> Option<Rect> {
    area_of(&kept.iter().map(|k| k.boxed.rect).collect::<Vec<_>>(), client)
}

/// Keeps a box for the next time a menu opens, in place of any old one at that place.
fn remember(local: &mut Local, k: &Kept) {
    local.remembered.retain(|r| !overlaps(r.boxed.rect, k.boxed.rect));
    if local.remembered.len() >= REMEMBER_MAX {
        local.remembered.remove(0);
    }
    local.remembered.push(k.clone());
}

/// A menu just opened: every remembered box whose tile looks exactly as it did gets its box
/// back straight away. Returns true if any did.
unsafe fn recall(local: &mut Local, c: Rect) -> bool {
    let rects: Vec<Rect> = local.remembered.iter().map(|k| k.boxed.rect).collect();
    let Some(area) = area_of(&rects, c) else { return false };
    stage(Stage::Grab);
    let part = grab(Rect { x: c.x + area.x, y: c.y + area.y, ..area }, area.w, area.h);
    let panel = local.panel;
    let Some(frame) = part.as_ref().and_then(Shot::frame).map(|f| panel.map_or(f, |p| f.with_panel(p))) else { return false };
    let back: Vec<Kept> = local.remembered.iter().filter(|k| k.guard.check_in(&frame, area.x, area.y) == GuardState::Holds).cloned().collect();
    let any = !back.is_empty();
    for k in back {
        if !local.kept.iter().any(|o| overlaps(o.boxed.rect, k.boxed.rect)) {
            local.kept.push(k);
        }
    }
    any
}

/// Notes that a box moved, joining it onto an earlier move of the same box this paint.
fn local_move(moves: &mut Vec<(Rect, Rect)>, from: Rect, to: Rect) {
    match moves.iter_mut().find(|(_, t)| *t == from) {
        Some(m) => m.1 = to,
        None => moves.push((from, to)),
    }
}

/// After the wheel turned: how far the boxed tiles that changed moved up or down, found by
/// trying every shift up to a few rows and keeping the one that fits the most of them.
/// Returns the shift and, for every box, whether its tile is there at that shift.
unsafe fn find_shift(kept: &[Kept], states: &[GuardState], c: Rect, pitch: f32) -> Option<(i32, Vec<bool>)> {
    if pitch < 8.0 {
        return None;
    }
    let moved: Vec<usize> = (0..kept.len()).filter(|&i| states[i] != GuardState::Holds).collect();
    if moved.is_empty() {
        return None;
    }
    let reach = (pitch * 5.0) as i32;
    let rects: Vec<Rect> = moved.iter().map(|&i| kept[i].boxed.rect).collect();
    let around = area_of(&rects, c)?;
    let (y0, y1) = ((around.y - reach).max(0), (around.y + around.h + reach).min(c.h));
    let area = Rect { x: around.x, y: y0, w: around.w, h: y1 - y0 };
    stage(Stage::Grab);
    let part = grab(Rect { x: c.x + area.x, y: c.y + area.y, ..area }, area.w, area.h)?;
    let frame = part.frame()?;
    // A few boxes are enough to find the shift; all are checked at it afterwards.
    let probe: Vec<usize> = moved.iter().copied().take(6).collect();
    let fits = |dy: i32| probe.iter().filter(|&&i| kept[i].guard.shifted(dy).check_in(&frame, area.x, area.y) != GuardState::Broken).count();
    let mut best: Option<(usize, i32)> = None;
    for dy in (-reach..=reach).step_by(2).filter(|d| *d != 0) {
        let n = fits(dy);
        if n > 0 && best.is_none_or(|(b, bd)| n > b || (n == b && dy.abs() < bd.abs())) {
            best = Some((n, dy));
        }
    }
    let (_, coarse) = best?;
    let dy = [coarse - 1, coarse, coarse + 1].into_iter().filter(|d| *d != 0).max_by_key(|&d| (fits(d), -(d - coarse).abs()))?;
    let all = (0..kept.len()).map(|i| moved.contains(&i) && kept[i].guard.shifted(dy).check_in(&frame, area.x, area.y) != GuardState::Broken).collect::<Vec<_>>();
    // Half the probed boxes must agree, so one look-alike tile does not drag them all.
    (fits(dy) * 2 >= probe.len()).then_some((dy, all))
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Sample boxes on the bag grid, for trying the overlay without item recognition.
fn test_boxes(client: Rect) -> Vec<HighlightBox> {
    let g = GridLayout::for_client(client.w as u32, client.h as u32);
    [
        (0, 0, 1, 1, Rarity::Common),
        (1, 0, 2, 1, Rarity::Uncommon),
        (3, 0, 1, 2, Rarity::Epic),
        (4, 1, 2, 1, Rarity::Legendary),
        (2, 2, 1, 1, Rarity::Epic),
    ]
    .into_iter()
    .map(|(c, r, w, h, rarity)| HighlightBox { rect: g.item_rect(GridKind::Bag, c, r, w, h, 0.0), rarity })
    .collect()
}

/// Re-reads where the game window is and whether it is in front, then updates the overlay.
unsafe fn track(hwnd: HWND) {
    let Some(ctx) = CTX.get() else { return };
    stage(Stage::Track);
    let now = now_ms();
    let (pid, test_mode, expecting) = {
        let sh = ctx.shared.lock().unwrap();
        (sh.game_pid, sh.test_mode, now < sh.expect_until)
    };
    let mut local = ctx.local.lock().unwrap();

    let Some(pid) = pid else {
        // Game closed: stop listening and go fully idle (no timers, no input).
        if local.listening {
            if local.menu_open {
                listen_for_wheel(hwnd, false);
            }
            let _ = KillTimer(Some(hwnd), TIMER_TRACK);
            let _ = KillTimer(Some(hwnd), TIMER_SETTLE);
            local.listening = false;
        }
        if local.game_hwnd != 0 {
            if let Some(tx) = ctx.worker.lock().unwrap().as_ref() {
                let _ = tx.send(Ask::Forget);
            }
        }
        local.game_hwnd = 0;
        local.client = None;
        super::capture::stop();
        *CLIENT_ORIGIN.lock().unwrap() = None;
        local.kept.clear();
        local.look_gen += 1;
        local.busy = None;
        local.menu_open = false;
        drop(local);
        {
            let mut sh = ctx.shared.lock().unwrap();
            sh.controller.set_game_focused(false, now);
            sh.controller.set_inventory_open(false, now);
        }
        present(hwnd);
        return;
    };

    if !local.listening {
        SetTimer(Some(hwnd), TIMER_TRACK, TRACK_IDLE_MS, None);
        local.interval = TRACK_IDLE_MS;
        local.listening = true;
    }
    if local.game_hwnd == 0 || !IsWindow(Some(HWND(local.game_hwnd as *mut _))).as_bool() {
        local.game_hwnd = find_game_window(pid).map(|h| h.0 as isize).unwrap_or(0);
    }
    let game = HWND(local.game_hwnd as *mut _);
    let focused = local.game_hwnd != 0 && GetForegroundWindow() == game && !IsIconic(game).as_bool();
    let client = if local.game_hwnd != 0 { client_rect_on_screen(game) } else { None };
    let mut moved = client != local.client;
    if moved {
        match client {
            Some(c) => crate::log::line(&format!("game picture is {}x{} at {},{}", c.w, c.h, c.x, c.y)),
            None => crate::log::line("game picture not available"),
        }
        crate::health::watch::game_height(client.map(|c| c.h));
    }
    local.client = client;
    *CLIENT_ORIGIN.lock().unwrap() = client.map(|c| (c.x, c.y));
    if let (true, Some(c)) = (focused, client) {
        super::capture::start(local.game_hwnd, c);
    }

    // Look at the screen only while the game is in front.
    let mut menu_open = false;
    // Set when single boxes were added or dropped without the grid moving.
    let mut swap: Option<Vec<HighlightBox>> = None;
    if let (true, Some(c)) = (focused && !test_mode, client) {
        local.ticks = local.ticks.wrapping_add(1);
        // With a menu up, the menu itself is re-checked on every other round only: the boxed
        // tiles are checked every time, and they all change the moment a menu closes.
        menu_open = if local.menu_open && local.ticks % 2 == 1 {
            true
        } else {
            stage(Stage::Grab);
            // First by shape: a strip across the top rows of the inventory shows evenly
            // spaced lines between the slots, whatever colour the menu has on this screen.
            let (top, tall) = (c.h * 18 / 100, c.h * 18 / 100);
            let strip = grab(Rect { x: c.x, y: c.y + top, w: c.w, h: tall }, c.w, tall);
            crate::health::watch::copy(strip.as_ref().map(|s| s.data.as_slice()));
            let by_shape = strip.as_ref().and_then(Shot::frame).and_then(|f| measure_panel(&f, c.h as u32));
            let seen = match by_shape {
                Some(colour) => {
                    learn_panel(&mut local, colour);
                    true
                }
                // Then by colour, for menus laid out differently: a quarter-size copy is
                // enough to tell whether panels of the known colour are up.
                // During play that needs a copy of the whole screen, so only every third time.
                None if !local.menu_open && local.ticks % 3 != 0 && !expecting => false,
                None => {
                    let small = grab(c, c.w / 4, c.h / 4);
                    let needed = if local.menu_open { MENU_STAYS_OPEN_SHARE } else { MENU_OPEN_SHARE };
                    let panel = local.panel;
                    small.as_ref().and_then(Shot::frame).is_some_and(|f| panel_share(&panel.map_or(f, |p| f.with_panel(p)), 1) >= needed)
                }
            };
            // One glance that misses an open menu does not close it. The boxes do not wait
            // for this: each is checked against its own tile and goes the moment that changes.
            local.misses = if seen { 0 } else { local.misses.saturating_add(1) };
            seen || (local.menu_open && local.misses < 4)
        };
        if menu_open && local.menu_open {
            let wheel = now.saturating_sub(local.wheel_at) <= WHEEL_WINDOW_MS;
            // Is every boxed tile still where it was, looking the same? A tile that changed a
            // lot loses its box at once; one that changed a little (the world moving behind
            // the see-through panels does that) only if it stays changed. Only the region
            // holding the boxes is copied for this, which is far cheaper than the whole screen.
            let before = local.kept.len();
            let mut broken = 0;
            if let Some(area) = boxed_area(&local.kept, c) {
                stage(Stage::Grab);
                let part = grab(Rect { x: c.x + area.x, y: c.y + area.y, ..area }, area.w, area.h);
                let panel = local.panel;
                match part.as_ref().and_then(Shot::frame).map(|f| panel.map_or(f, |p| f.with_panel(p))) {
                    Some(frame) => {
                        let states: Vec<GuardState> = local.kept.iter().map(|k| k.guard.check_in(&frame, area.x, area.y)).collect();
                        broken = states.iter().filter(|s| **s == GuardState::Broken).count();
                        // A grid that moves changes many tiles at once, or tiles right after
                        // the wheel turned: those boxes go at once. Some tiles changing while
                        // others hold is a tooltip, the hover glow or the world behind the
                        // see-through panels: the boxes stay and a quick look decides.
                        let mut states = states;
                        // The wheel scrolled a grid: the boxes of the tiles that changed slide
                        // with their rows, if their tiles turn up again a whole number of
                        // pixels higher or lower. Those that left the view go.
                        let mut slid = false;
                        if wheel && broken >= 1 {
                            if let Some((dy, fits)) = find_shift(&local.kept, &states, c, local.pitch) {
                                let l = &mut *local;
                                for (i, ok) in fits.into_iter().enumerate() {
                                    if ok {
                                        let k = &mut l.kept[i];
                                        let to = Rect { y: k.boxed.rect.y + dy, ..k.boxed.rect };
                                        local_move(&mut l.moves, k.boxed.rect, to);
                                        k.boxed.rect = to;
                                        k.guard = k.guard.shifted(dy);
                                        states[i] = GuardState::Holds;
                                        slid = true;
                                    }
                                }
                            }
                        }
                        let at_once = wheel || (broken >= 3 && broken == before);
                        if slid {
                            broken = states.iter().filter(|s| **s == GuardState::Broken).count();
                            local.fast_looks = local.fast_looks.max(1);
                        }
                        let mut states = states.into_iter();
                        let mut new_suspects = false;
                        local.kept.retain_mut(|k| match states.next().unwrap_or(GuardState::Broken) {
                            GuardState::Holds => {
                                k.suspect_since = None;
                                true
                            }
                            GuardState::Broken if at_once => false,
                            _ => {
                                let since = *k.suspect_since.get_or_insert_with(|| {
                                    new_suspects = true;
                                    now
                                });
                                now.saturating_sub(since) < SUSPECT_MAX_MS
                            }
                        });
                        if new_suspects {
                            local.fast_looks = local.fast_looks.max(1);
                        }
                    }
                    None => {
                        broken = before;
                        local.kept.clear();
                    }
                }
            }
            if before > 0 && broken == before && local.kept.is_empty() {
                // Every box at once: the grid itself moved. Hide and start over.
                moved = true;
            } else {
                let dropped = local.kept.len() != before || !local.moves.is_empty();
                if dropped {
                    local.fast_looks = local.fast_looks.max(1);
                }
                // Look for anything new: straight after a change, and about once a second
                // otherwise. The look runs on its own thread; its boxes arrive with it.
                if local.fast_looks > 0 || local.ticks % LOOK_EVERY == 0 {
                    let asked = request_look(ctx, &mut local, c);
                    if asked {
                        local.fast_looks = local.fast_looks.saturating_sub(1);
                    }
                }
                if dropped {
                    swap = Some(local.kept.iter().map(|k| k.boxed).collect());
                }
            }
        }
    }
    if !menu_open || moved {
        if !local.kept.is_empty() || local.busy.is_some() {
            local.look_gen += 1;
        }
        local.kept.clear();
        // After a movement, look again at once: the confirmation step keeps a grid that is
        // still scrolling from getting boxes.
        local.fast_looks = if menu_open { 4 } else { 0 };
    }
    if menu_open != local.menu_open {
        crate::log::line(if menu_open { "inventory panels appeared" } else { "inventory panels gone" });
        if menu_open {
            local.session += 1;
            local.look_gen += 1;
            local.fast_looks = 4;
            if let Some(c) = client {
                if recall(&mut local, c) {
                    swap = Some(local.kept.iter().map(|k| k.boxed).collect());
                }
                request_look(ctx, &mut local, c);
            }
        } else {
            let sink = ctx.shared.lock().unwrap().on_look.clone();
            if let Some(sink) = sink {
                sink(None);
            }
        }
        // The mouse wheel only matters while boxes can be up. Listening all the time would
        // wake this thread on every mouse movement for as long as the game runs.
        listen_for_wheel(hwnd, menu_open);
    }
    local.menu_open = menu_open;
    // Check often while a menu is up, so boxes react quickly, and more often still while the
    // wheel scrolls, so boxes keep up with their rows; less often during play, unless the
    // game log just said a menu is about to open.
    let interval = if menu_open {
        if now.saturating_sub(local.wheel_at) <= WHEEL_WINDOW_MS {
            TRACK_SCROLL_MS
        } else {
            TRACK_MS
        }
    } else if expecting {
        TRACK_MS
    } else {
        TRACK_IDLE_MS
    };
    if local.listening && interval != local.interval {
        SetTimer(Some(hwnd), TIMER_TRACK, interval, None);
        local.interval = interval;
    }
    drop(local);

    {
        let mut sh = ctx.shared.lock().unwrap();
        sh.controller.set_game_focused(focused && client.is_some(), now);
        sh.controller.set_inventory_open(test_mode || menu_open, now);
        if moved {
            sh.controller.on_grid_motion(now);
        } else if let Some(boxes) = swap {
            // Every box here was checked against the screen this round.
            sh.controller.confirmed(boxes);
        }
    }
    stage(Stage::Paint);
    present(hwnd);
    arm_settle(hwnd);
    stage(Stage::Idle);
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

/// Works out what the controller says is visible right now and fades towards it. Each box
/// fades on its own: a box that comes or goes does not make the others blink.
unsafe fn present(hwnd: HWND) {
    let Some(ctx) = CTX.get() else { return };
    let mut local = ctx.local.lock().unwrap();
    match local.client {
        Some(client) => {
            let (boxes, style, thickness) = {
                let sh = ctx.shared.lock().unwrap();
                (sh.controller.visible(), sh.style, sh.thickness)
            };
            local.look = Some((style, thickness));
            // Boxes that slid with their rows keep their opacity: they move, not fade.
            // All at once: one box may move to where another was.
            let moves = std::mem::take(&mut local.moves);
            let targets: Vec<(usize, Rect)> =
                moves.iter().filter_map(|(from, to)| local.fading.iter().position(|f| f.boxed.rect == *from && f.wanted).map(|i| (i, *to))).collect();
            for (i, to) in targets {
                local.fading[i].boxed.rect = to;
            }
            local.painted_over = Some(client);
            for f in &mut local.fading {
                f.wanted = boxes.contains(&f.boxed);
            }
            for b in boxes {
                if !local.fading.iter().any(|f| f.boxed == b) {
                    local.fading.push(Fading { boxed: b, alpha: 0, wanted: true });
                }
            }
        }
        // No game window to draw over: nothing to fade, just go.
        None => local.fading.clear(),
    }
    fade(hwnd, &mut local);
}

/// One step of the fade, then draws. Called from `present` and from the fade timer.
unsafe fn fade(hwnd: HWND, local: &mut Local) {
    let now = now_ms();
    let elapsed = now.saturating_sub(local.faded_at).min(50) as u32;
    local.faded_at = now;
    for f in &mut local.fading {
        f.alpha = if f.wanted {
            (f.alpha as u32 + (255 * elapsed / FADE_IN_MS).max(1)).min(255) as u8
        } else {
            (f.alpha as u32).saturating_sub((255 * elapsed / FADE_OUT_MS).max(1)) as u8
        };
    }
    local.fading.retain(|f| f.wanted || f.alpha > 0);
    let canvas = local.painted_over.and_then(|client| compose(&local.fading, client, local.look.unwrap_or((BoxStyle::Outline, 2))).map(|c| (c, client)));
    match canvas {
        Some((canvas, client)) => {
            blit(hwnd, &canvas, client, 255);
            if !local.shown {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                local.shown = true;
            }
            // Stay above the game without taking focus.
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        None => {
            if local.shown {
                let _ = ShowWindow(hwnd, SW_HIDE);
                local.shown = false;
            }
        }
    }
    if local.fading.iter().any(|f| f.alpha != if f.wanted { 255 } else { 0 }) {
        SetTimer(Some(hwnd), TIMER_FADE, FADE_STEP_MS, None);
    } else {
        let _ = KillTimer(Some(hwnd), TIMER_FADE);
    }
}

/// Paints every box at its own opacity onto one canvas.
fn compose(fading: &[Fading], client: Rect, (style, thickness): (BoxStyle, u8)) -> Option<paint::Canvas> {
    let bounds = Rect { x: 0, y: 0, w: client.w, h: client.h };
    let all: Vec<HighlightBox> = fading.iter().filter(|f| f.alpha > 0).map(|f| f.boxed).collect();
    let area = paint::union(&all, bounds)?;
    let mut out = paint::Canvas { x: area.x, y: area.y, w: area.w, h: area.h, pixels: vec![0; area.w as usize * area.h as usize] };
    for f in fading.iter().filter(|f| f.alpha > 0) {
        let Some(one) = paint::render(&[f.boxed], bounds, style, thickness) else {
            continue;
        };
        let a = f.alpha as u32;
        for y in 0..one.h {
            let oy = one.y + y - area.y;
            if oy < 0 || oy >= area.h {
                continue;
            }
            for x in 0..one.w {
                let ox = one.x + x - area.x;
                let p = one.pixels[(y * one.w + x) as usize];
                if p == 0 || ox < 0 || ox >= area.w {
                    continue;
                }
                // Premultiplied colour: every channel, alpha included, scales together.
                let scaled = (0..4).fold(0u32, |acc, k| acc | ((((p >> (k * 8)) & 0xFF) * a / 255) << (k * 8)));
                let dst = &mut out.pixels[(oy * area.w + ox) as usize];
                if (scaled >> 24) >= (*dst >> 24) {
                    *dst = scaled;
                }
            }
        }
    }
    Some(out)
}

/// Puts a painted image on the overlay window at the given overall opacity.
unsafe fn blit(hwnd: HWND, canvas: &paint::Canvas, client: Rect, alpha: u8) {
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
            let size = SIZE { cx: canvas.w, cy: canvas.h };
            let src = POINT::default();
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(hwnd, Some(screen), Some(&pos), Some(&size), Some(mem), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
            SelectObject(mem, old);
        }
        let _ = DeleteObject(bitmap.into());
    }
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
}
