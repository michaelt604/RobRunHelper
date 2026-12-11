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
const TIMER_TRACK: usize = 1;
const TIMER_SETTLE: usize = 2;
/// How often the boxes are checked against the screen while a menu is open.
const TRACK_MS: u32 = 50;
/// A full look for new items runs on every this many checks (about once a second).
const LOOK_EVERY: u32 = 20;
/// Checks in a row a tile may look slightly changed before its box goes. The world moving
/// behind the see-through panels does this for a moment and should not make boxes blink.
const DOUBTS_ALLOWED: u8 = 6;
/// For this long after the mouse wheel turns, a changed tile loses its box at once.
const WHEEL_WINDOW_MS: u64 = 400;
const TIMER_NUDGE: usize = 4;
/// The same while no menu is open, when all there is to notice is one opening.
const TRACK_IDLE_MS: u32 = 180;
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
}

#[derive(Default)]
struct Local {
    game_hwnd: isize,
    client: Option<Rect>,
    listening: bool,
    shown: bool,
    /// Loaded the first time an inventory shows up, dropped when the game closes.
    detector: Option<Detector>,
    /// Which build of the game's pictures the detector was loaded from.
    detector_built: u64,
    /// The missing-pictures note has been written since the game started.
    told_no_pictures: bool,
    /// Collection items the last look found. An item gets a box once two looks in a row
    /// find it in the same place, so nothing is boxed while a panel slides in.
    prev: Vec<(Rect, String)>,
    /// Everything the last look named, with stack counts. A look is passed on to the
    /// container memory once two in a row agree, so a half-scrolled list is never filed.
    seen: Vec<(Rect, String, Option<u32>)>,
    /// The boxes on screen, each with a guard that is checked several times a second.
    kept: Vec<Kept>,
    /// True once the first look after a movement has run; boxes are added from then on.
    settled: bool,
    /// Looks still to run on consecutive checks, to bring boxes up quickly.
    fast_looks: u8,
    /// What the last log line about a look said, so the same result is not written twice.
    logged: Option<(usize, usize, bool)>,
    /// The last list of names written to the log.
    detail: Option<String>,
    /// Counts the regular checks, so a full look can run on every few.
    ticks: u32,
    /// When the mouse wheel last turned.
    wheel_at: u64,
    /// Whether a menu with inventory panels was on screen at the last look.
    menu_open: bool,
    /// Checks in a row that saw no menu while one was up. One miss does not close it.
    misses: u8,
    /// The colour the menu panels have on this screen, once it has been measured from the
    /// lines between item slots. Brightness, gamma and colour filters all change it.
    panel: Option<[u8; 3]>,
    /// The boxes as last painted, with the game area they belong to. Kept while fading out.
    canvas: Option<(paint::Canvas, Rect)>,
    /// How opaque the boxes are now, and where the fade is heading.
    alpha: u8,
    target: u8,
    faded_at: u64,
}

/// One box on screen.
struct Kept {
    boxed: HighlightBox,
    guard: Guard,
    /// Checks in a row that found the tile slightly changed.
    doubts: u8,
    /// Checks in a row that found it changed a lot.
    breaks: u8,
}

const TIMER_FADE: usize = 3;
const FADE_STEP_MS: u32 = 15;
/// Boxes come in a little slower than they go: a box that lingers is a box in the wrong place.
const FADE_IN_MS: u32 = 110;
const FADE_OUT_MS: u32 = 50;

/// Longest one look may spend naming tiles. The rest carries over to the next look.
const LOOK_BUDGET: std::time::Duration = std::time::Duration::from_millis(150);

/// A picture of part of the screen: 4 bytes per pixel, B G R X, top row first.
struct Shot {
    w: i32,
    h: i32,
    data: Vec<u8>,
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
        ok.then(|| Shot { w: dw, h: dh, data: std::slice::from_raw_parts(s.bits, dw as usize * dh as usize * 4).to_vec() })
    });
    ReleaseDC(None, screen);
    shot
}

static CTX: OnceLock<Ctx> = OnceLock::new();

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
            let _ = CTX.set(Ctx { shared, local: Mutex::new(Local::default()) });
            spawn_watchdog();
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
                    local.fast_looks = local.fast_looks.max(6);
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

/// Called once the grid may have come to rest after a movement: clears the old boxes for
/// good and takes the first look. The regular checks in `track` add the boxes from there.
unsafe fn settle(hwnd: HWND) {
    let Some(ctx) = CTX.get() else { return };
    let now = now_ms();
    {
        // `local` belongs to this thread alone. `shared` is also taken by the app's main
        // thread, so it is held only for the moments around the look, never during it.
        let mut local = ctx.local.lock().unwrap();
        let (req, test_mode) = {
            let mut sh = ctx.shared.lock().unwrap();
            (sh.controller.poll(now), sh.test_mode)
        };
        if let (Some(client), Some(req)) = (local.client, req) {
            // Whatever was boxed before the movement is gone. Start from nothing; the
            // regular checks add boxes as soon as two looks agree on an item.
            local.kept.clear();
            local.prev.clear();
            let boxes = if test_mode {
                test_boxes(client)
            } else {
                stage(Stage::Grab);
                if let Some(shot) = grab(client, client.w, client.h) {
                    stage(Stage::Look);
                    look(&mut local, &shot);
                }
                local.settled = true;
                local.fast_looks = 4;
                Vec::new()
            };
            ctx.shared.lock().unwrap().controller.on_detection(req, boxes);
        }
    }
    stage(Stage::Paint);
    present(hwnd);
    arm_settle(hwnd);
    stage(Stage::Idle);
}

/// Finds the collection items in a full picture of the game and adds a box for each one
/// that the previous look also found in the same place. Returns true if boxes were added,
/// or dropped because sets were hidden.
fn look(local: &mut Local, shot: &Shot) -> bool {
    let Some(frame) = shot.frame() else { return false };
    let frame = local.panel.map_or(frame, |p| frame.with_panel(p));
    if local.detector.is_some() && local.detector_built != crate::gameart::generation() {
        local.detector = None;
    }
    if local.detector.is_none() {
        let started = std::time::Instant::now();
        let Some(templates) = crate::gameart::templates() else {
            if !local.told_no_pictures {
                crate::log::line("item pictures have not been read from the game yet, so items cannot be named");
                local.told_no_pictures = true;
            }
            return false;
        };
        local.detector_built = crate::gameart::generation();
        match Detector::new(&templates) {
            Ok(d) => {
                crate::log::line(&format!("item pictures loaded in {} ms", started.elapsed().as_millis()));
                crate::health::clear(crate::health::key::RECOGNITION);
                local.detector = Some(d);
                // A new detector boxes every set; hand it the player's hidden sets again.
                if let Some(ctx) = CTX.get() {
                    let mut sh = ctx.shared.lock().unwrap();
                    sh.boxed = sh.boxed_now.clone();
                }
            }
            Err(e) => {
                crate::log::line(&format!("item recognition is unavailable: {e}"));
                crate::health::raise(crate::health::key::RECOGNITION, crate::health::Level::Warn, "Item pictures missing", "Collection items can't be recognised, so nothing gets a box. Restarting the app may help.");
                return false;
            }
        }
    }
    // Sets hidden or shown again since the last look: boxes already up are dropped and
    // come back on the next looks for the items that still get one.
    let boxed = CTX.get().and_then(|ctx| ctx.shared.lock().unwrap().boxed.take());
    let mut added = false;
    if let (Some(ids), Some(d)) = (boxed, local.detector.as_mut()) {
        d.set_collection(ids);
        added = !local.kept.is_empty();
        local.kept.clear();
        local.prev.clear();
    }
    let started = std::time::Instant::now();
    let Some(detector) = local.detector.as_mut() else { return false };
    let found = detector.detect_within(&frame, Some(LOOK_BUDGET));
    let collection: Vec<_> = found.items.iter().filter(|i| i.collection).collect();
    crate::health::watch::look(found.inventory_open && found.tiles > 0);
    if found.inventory_open && found.panel != frame.panel {
        learn_panel(local, found.panel);
    }
    let frame = frame.with_panel(found.panel);
    // Looks repeat while a menu is open; write down only the ones that found something new.
    let summary = (found.items.len(), collection.len(), found.inventory_open);
    if local.logged != Some(summary) {
        local.logged = Some(summary);
        crate::log::line(&format!(
            "looked at {}x{}: inventory {}, {} tiles ({} with a rarity, slot {:.1}), {} items recognised, {} collection, {} ms{}",
            shot.w,
            shot.h,
            if found.inventory_open { "open" } else { "not found" },
            found.tiles,
            found.rated,
            found.slot,
            found.items.len(),
            collection.len(),
            started.elapsed().as_millis(),
            if found.complete { "" } else { ", out of time, continuing on the next look" }
        ));
        // What the picture is made of, so a PC where menus are not recognised can be understood.
        let colours: Vec<String> = common_colours(&frame, 8, 4).iter().map(|(c, share)| format!("{},{},{} {:.0}%", c[0], c[1], c[2], share * 100.0)).collect();
        crate::log::line(&format!("  panel colour covers {:.1}%; most common colours: {}", panel_share(&frame, 8) * 100.0, colours.join("; ")));
    }
    // What exactly was seen, once per distinct answer: collection items are starred, and
    // tiles that could not be named are listed with the closest guess.
    let mut names: Vec<String> = found.items.iter().map(|i| format!("{}{}", i.id, if i.collection { "*" } else { "" })).collect();
    names.sort();
    let mut doubts: Vec<String> = found.unsure.iter().map(|u| format!("{}? {:.2}/{:.2} {:?} at {},{}", u.guess, u.score, u.runner_up, u.rarity, u.rect.x, u.rect.y)).collect();
    doubts.sort();
    let detail = format!("  named: {}\n  unsure: {}", names.join(" "), doubts.join("; "));
    if !found.items.is_empty() && local.detail.as_deref() != Some(&detail) {
        crate::log::line(&detail);
        local.detail = Some(detail);
    }
    crate::log::debug_frame(shot.w, shot.h, &shot.data);

    for item in &collection {
        let seen_before = local.prev.iter().any(|(rect, id)| *rect == item.rect && *id == item.id);
        let boxed_already = local.kept.iter().any(|k| overlaps(k.boxed.rect, item.rect));
        if seen_before && !boxed_already {
            if let Some(guard) = Guard::of(&frame, item.rect) {
                local.kept.push(Kept { boxed: HighlightBox { rect: item.rect, rarity: item.rarity }, guard, doubts: 0, breaks: 0 });
                added = true;
            }
        }
    }
    local.prev = collection.iter().map(|i| (i.rect, i.id.clone())).collect();
    let seen: Vec<_> = found.items.iter().map(|i| (i.rect, i.id.clone(), i.count)).collect();
    if found.inventory_open && found.complete && seen == local.seen {
        // The lock is held only to copy the handle out, never while the look is filed.
        let sink = CTX.get().and_then(|ctx| ctx.shared.lock().unwrap().on_look.clone());
        if let Some(sink) = sink {
            sink(Some(&found));
        }
    }
    local.seen = seen;
    added
}

/// Remembers the colour the menu panels have on this screen.
fn learn_panel(local: &mut Local, colour: [u8; 3]) {
    let known = local.panel.unwrap_or(rob_run_core::vision::PANEL_RGB);
    if (0..3).any(|k| known[k].abs_diff(colour[k]) > 2) {
        crate::log::line(&format!("menu colour on this screen is {},{},{}", colour[0], colour[1], colour[2]));
    }
    local.panel = Some(colour);
}

/// The part of the game area that holds every box, with a small margin for the lines
/// around the tiles. `None` when there are no boxes.
fn boxed_area(kept: &[Kept], client: Rect) -> Option<Rect> {
    let first = kept.first()?.boxed.rect;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x + first.w, first.y + first.h);
    for k in kept {
        let r = k.boxed.rect;
        (x0, y0, x1, y1) = (x0.min(r.x), y0.min(r.y), x1.max(r.x + r.w), y1.max(r.y + r.h));
    }
    let (x0, y0, x1, y1) = ((x0 - 4).max(0), (y0 - 4).max(0), (x1 + 4).min(client.w), (y1 + 4).min(client.h));
    (x1 > x0 && y1 > y0).then_some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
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
    let (pid, test_mode) = {
        let sh = ctx.shared.lock().unwrap();
        (sh.game_pid, sh.test_mode)
    };
    let now = now_ms();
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
        local.game_hwnd = 0;
        local.client = None;
        local.detector = None;
        local.told_no_pictures = false;
        local.prev.clear();
        local.kept.clear();
        local.settled = false;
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

    // Look at the screen only while the game is in front.
    let mut menu_open = false;
    // Set when single boxes were added or dropped without the grid moving.
    let mut swap: Option<Vec<HighlightBox>> = None;
    if let (true, Some(c)) = (focused && !test_mode, client) {
        local.ticks = local.ticks.wrapping_add(1);
        // With a menu up, the menu itself is re-checked on every other round only: the boxed
        // tiles are checked every time, and they all change the moment a menu closes.
        menu_open = if local.menu_open && local.settled && local.ticks % 2 == 1 {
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
                None if !local.menu_open && local.ticks % 3 != 0 => false,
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
            seen || (local.menu_open && local.misses < 2)
        };
        if menu_open && local.menu_open && local.settled {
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
                        // Several tiles changing together, or one right after the wheel
                        // turned, is a grid moving: those boxes go at once. A single tile on
                        // its own gets one more check, so a one-frame flash does not blink it.
                        let at_once = broken >= 2 || wheel;
                        let mut states = states.into_iter();
                        local.kept.retain_mut(|k| match states.next().unwrap_or(GuardState::Broken) {
                            GuardState::Holds => {
                                (k.doubts, k.breaks) = (0, 0);
                                true
                            }
                            GuardState::Doubtful => {
                                k.doubts += 1;
                                k.breaks = 0;
                                k.doubts < DOUBTS_ALLOWED
                            }
                            GuardState::Broken => {
                                k.breaks += 1;
                                !at_once && k.breaks < 2
                            }
                        });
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
                let dropped = local.kept.len() != before;
                if dropped {
                    local.fast_looks = local.fast_looks.max(2);
                }
                // Look for anything new: on the next few checks after a change, and about
                // once a second otherwise. This is the only step that copies the whole screen.
                let mut added = false;
                // Fast looks run on every other check, so two of them are 100 ms apart and a
                // panel that is still sliding does not look settled.
                let fast = local.fast_looks > 0 && local.ticks % 2 == 0;
                // Not while boxes are fading in or out: a look takes longer than one step
                // of the fade and would make it stutter.
                let fading = local.alpha != local.target;
                if !fading && (fast || local.ticks % LOOK_EVERY == 0) {
                    local.fast_looks = local.fast_looks.saturating_sub(1);
                    stage(Stage::Grab);
                    if let Some(shot) = grab(c, c.w, c.h) {
                        stage(Stage::Look);
                        added = look(&mut local, &shot);
                    }
                }
                if dropped || added {
                    swap = Some(local.kept.iter().map(|k| k.boxed).collect());
                }
            }
        }
        if !menu_open || moved {
            local.kept.clear();
            local.prev.clear();
            local.settled = false;
        }
    }
    if menu_open != local.menu_open {
        crate::log::line(if menu_open { "inventory panels appeared" } else { "inventory panels gone" });
        if !menu_open {
            local.seen.clear();
            let sink = ctx.shared.lock().unwrap().on_look.clone();
            if let Some(sink) = sink {
                sink(None);
            }
        }
        // The mouse wheel only matters while boxes can be up. Listening all the time would
        // wake this thread on every mouse movement for as long as the game runs.
        listen_for_wheel(hwnd, menu_open);
        // Check often while a menu is up, so boxes react quickly; less often during play.
        SetTimer(Some(hwnd), TIMER_TRACK, if menu_open { TRACK_MS } else { TRACK_IDLE_MS }, None);
    }
    local.menu_open = menu_open;
    drop(local);

    {
        let mut sh = ctx.shared.lock().unwrap();
        if moved {
            sh.controller.on_grid_motion(now);
        } else if let Some(boxes) = swap {
            sh.controller.replace_boxes(boxes);
        }
        sh.controller.set_game_focused(focused && client.is_some(), now);
        sh.controller.set_inventory_open(test_mode || menu_open, now);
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

/// Works out what the controller says is visible right now and fades towards it: new boxes
/// fade in, and boxes that are no longer wanted fade out quickly from where they were.
unsafe fn present(hwnd: HWND) {
    let Some(ctx) = CTX.get() else { return };
    let mut local = ctx.local.lock().unwrap();
    let canvas = match local.client {
        Some(client) => {
            let sh = ctx.shared.lock().unwrap();
            let boxes = sh.controller.visible();
            // Boxes are relative to the game's client area; the canvas is too.
            paint::render(&boxes, Rect { x: 0, y: 0, w: client.w, h: client.h }, sh.style, sh.thickness).map(|c| (c, client))
        }
        None => {
            // No game window to draw over: nothing to fade, just go.
            local.canvas = None;
            local.alpha = 0;
            None
        }
    };
    match canvas {
        Some(new) => {
            local.canvas = Some(new);
            local.target = 255;
        }
        None => local.target = 0,
    }
    fade(hwnd, &mut local);
}

/// One step of the fade, then draws. Called from `present` and from the fade timer.
unsafe fn fade(hwnd: HWND, local: &mut Local) {
    let now = now_ms();
    let elapsed = now.saturating_sub(local.faded_at).min(50) as u32;
    local.faded_at = now;
    if local.alpha < local.target {
        local.alpha = (local.alpha as u32 + (255 * elapsed / FADE_IN_MS).max(1)).min(255) as u8;
    } else if local.alpha > local.target {
        local.alpha = (local.alpha as u32).saturating_sub((255 * elapsed / FADE_OUT_MS).max(1)) as u8;
    }
    if local.alpha == 0 && local.target == 0 {
        local.canvas = None;
    }
    match &local.canvas {
        Some((canvas, client)) => {
            blit(hwnd, canvas, *client, local.alpha);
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
    if local.canvas.is_some() && local.alpha != local.target {
        SetTimer(Some(hwnd), TIMER_FADE, FADE_STEP_MS, None);
    } else {
        let _ = KillTimer(Some(hwnd), TIMER_FADE);
    }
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
