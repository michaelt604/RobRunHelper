//! Copies of the game's picture through Windows.Graphics.Capture, the API screen recorders
//! use. It hands over the game window's own frames on the graphics card, so a copy of part
//! of it costs a fraction of a GDI screen copy, the overlay can never end up in it, and a
//! game on an HDR screen comes out in the same colours as on any other.
//!
//! Only used when Windows lets the yellow "being captured" border be turned off (Windows 11);
//! anywhere else, or if anything fails, the overlay keeps using plain GDI screen copies.

use rob_run_core::grid::Rect;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use windows::core::Interface;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

struct Capture {
    hwnd: isize,
    /// Size of the game's client area. Frames of another size (a window with a frame
    /// around it) are not used, because the overlay works in client coordinates.
    client: (i32, i32),
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    /// The newest frame, copied out of the pool so it stays valid between frames.
    latest: Option<ID3D11Texture2D>,
    /// Read-back textures, one per size asked for.
    staging: Vec<(i32, i32, ID3D11Texture2D)>,
}

// The device, its context and the free-threaded pool may be used from any thread; the
// mutex around them makes sure only one does at a time.
unsafe impl Send for Capture {}

/// A waiting frame at most this old is used as it is.
const FRESH_MS: i64 = 25;
/// How long a copy waits for a newer frame than a stale one in the pool.
const WAIT_MS: u64 = 40;

/// How long ago the game showed `frame`, from its timestamp (QueryPerformanceCounter time).
fn frame_age_ms(frame: &windows::Graphics::Capture::Direct3D11CaptureFrame) -> i64 {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let Ok(at) = frame.SystemRelativeTime() else { return 0 };
    let (mut now, mut freq) = (0i64, 0i64);
    unsafe {
        if QueryPerformanceCounter(&mut now).is_err() || QueryPerformanceFrequency(&mut freq).is_err() || freq <= 0 {
            return 0;
        }
    }
    let now_100ns = (now as i128 * 10_000_000 / freq as i128) as i64;
    (now_100ns - at.Duration) / 10_000
}

static CAPTURE: Mutex<Option<Capture>> = Mutex::new(None);
/// Set once capture failed or is not allowed here: GDI from then on, for this run.
static OFF: AtomicBool = AtomicBool::new(false);
/// Said once, the first time capture is tried in this run.
static NOT_YET: Mutex<Option<&'static str>> = Mutex::new(Some("trying Windows.Graphics.Capture for screen copies"));

/// Starts capturing the game window, unless that is already running or not possible.
/// Cheap to call on every check.
pub fn start(game: isize, client: Rect) {
    if OFF.load(Ordering::Relaxed) {
        return;
    }
    if let Some(why) = NOT_YET.lock().unwrap().take() {
        crate::log::line(why);
    }
    let mut slot = CAPTURE.lock().unwrap();
    if let Some(c) = slot.as_mut().filter(|c| c.hwnd == game) {
        c.client = (client.w, client.h);
        return;
    }
    if let Some(old) = slot.take() {
        old.close();
    }
    match unsafe { Capture::new(game, (client.w, client.h)) } {
        Ok(c) => {
            crate::log::line(&format!("screen copies come from Windows.Graphics.Capture ({}x{})", c.size.Width, c.size.Height));
            *slot = Some(c);
        }
        Err(e) => {
            OFF.store(true, Ordering::Relaxed);
            crate::log::line(&format!("Windows.Graphics.Capture is not available here ({e}); screen copies use GDI"));
        }
    }
}

/// Stops capturing, when the game closes.
pub fn stop() {
    if let Some(c) = CAPTURE.lock().unwrap().take() {
        c.close();
    }
}

/// A copy of `area` of the game picture (coordinates inside the client area), as B G R X
/// rows. `None` when capture is not running or has no frame yet: the caller uses GDI.
pub fn copy(area: Rect) -> Option<Vec<u8>> {
    let mut slot = CAPTURE.lock().unwrap();
    let c = slot.as_mut()?;
    match unsafe { c.copy(area) } {
        Ok(v) => v,
        Err(e) => {
            crate::log::line(&format!("Windows.Graphics.Capture stopped working ({e}); screen copies use GDI"));
            if let Some(c) = slot.take() {
                c.close();
            }
            OFF.store(true, Ordering::Relaxed);
            None
        }
    }
}

/// Windows 11 lets a program capture without the yellow border once it has asked. For a
/// desktop program the answer comes at once; it is waited for at most 2 s, on its own thread.
fn ask_for_borderless() {
    use windows::Graphics::Capture::{GraphicsCaptureAccess, GraphicsCaptureAccessKind};
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new().name("capture-access".into()).spawn(move || {
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        }
        let answer = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless).and_then(|op| op.get());
        let _ = tx.send(answer.map(|a| a.0));
    });
    match rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(Ok(status)) => crate::log::line(&format!("borderless capture access: {status} (0 means allowed)")),
        Ok(Err(e)) => crate::log::line(&format!("borderless capture access could not be asked for: {e}")),
        Err(_) => crate::log::line("borderless capture access: no answer within 2 s"),
    }
}

impl Capture {
    unsafe fn new(game: isize, client: (i32, i32)) -> windows::core::Result<Self> {
        let mut device = None;
        let mut context = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.ok_or_else(windows::core::Error::empty)?, context.ok_or_else(windows::core::Error::empty)?);
        let dxgi: IDXGIDevice = device.cast()?;
        let d3d: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = interop.CreateForWindow(HWND(game as *mut _))?;
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&d3d, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        // Our own copies must not show the mouse pointer, and the game must not get a
        // yellow frame around it. Where the frame cannot be turned off, capture is not used.
        let _ = session.SetIsCursorCaptureEnabled(false);
        ask_for_borderless();
        let cleanup = |e: windows::core::Error| {
            let _ = session.Close();
            let _ = pool.Close();
            e
        };
        session.SetIsBorderRequired(false).map_err(cleanup)?;
        session.StartCapture().map_err(cleanup)?;
        Ok(Self { hwnd: game, client, device, context, pool, session, size, latest: None, staging: Vec::new() })
    }

    fn close(self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }

    /// Takes the newest frame out of the pool, if a new one came, and keeps a copy of it.
    ///
    /// The pool holds only two frames and Windows drops every frame that comes while both
    /// are waiting, so what waits there is from just after the previous copy, not from now.
    /// A waiting frame older than `FRESH_MS` is thrown away and the next one waited for (at
    /// most `WAIT_MS`): copies a few hundred ms old made boxes come and go as the mouse moved.
    /// An empty pool means the game showed nothing new since, so the kept copy is current.
    unsafe fn refresh(&mut self) -> windows::core::Result<()> {
        let mut newest = self.drain();
        if newest.as_ref().is_some_and(|f| frame_age_ms(f) > FRESH_MS) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(WAIT_MS);
            while std::time::Instant::now() < deadline {
                if let Some(fresh) = self.drain() {
                    if let Some(old) = newest.replace(fresh) {
                        let _ = old.Close();
                    }
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        let Some(frame) = newest else { return Ok(()) };
        let size = frame.ContentSize()?;
        if size.Width != self.size.Width || size.Height != self.size.Height {
            // The game window changed size: start again at the new size.
            let _ = frame.Close();
            let d3d: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&self.device.cast::<IDXGIDevice>()?)?.cast()?;
            self.pool.Recreate(&d3d, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
            self.size = size;
            self.latest = None;
            self.staging.clear();
            return Ok(());
        }
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        let texture: ID3D11Texture2D = access.GetInterface()?;
        if self.latest.is_none() {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_DEFAULT;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = 0;
            desc.MiscFlags = 0;
            let mut copy = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            self.latest = copy;
        }
        if let Some(latest) = &self.latest {
            self.context.CopyResource(latest, &texture);
        }
        let _ = frame.Close();
        Ok(())
    }

    /// Every frame waiting in the pool taken out; the newest kept, the rest closed.
    fn drain(&self) -> Option<windows::Graphics::Capture::Direct3D11CaptureFrame> {
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            if let Some(old) = newest.replace(frame) {
                let _ = old.Close();
            }
        }
        newest
    }

    unsafe fn copy(&mut self, area: Rect) -> windows::core::Result<Option<Vec<u8>>> {
        self.refresh()?;
        let Some(latest) = self.latest.clone() else { return Ok(None) };
        if (self.size.Width, self.size.Height) != self.client {
            return Ok(None);
        }
        let (w, h) = (area.w, area.h);
        if w <= 0 || h <= 0 || area.x < 0 || area.y < 0 || area.x + w > self.size.Width || area.y + h > self.size.Height {
            return Ok(None);
        }
        let staging = match self.staging.iter().find(|s| s.0 == w && s.1 == h) {
            Some(s) => s.2.clone(),
            None => {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: w as u32,
                    Height: h as u32,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut t = None;
                self.device.CreateTexture2D(&desc, None, Some(&mut t))?;
                let t = t.ok_or_else(windows::core::Error::empty)?;
                // The boxed area changes size as boxes come and go; keep only a handful.
                if self.staging.len() >= 8 {
                    self.staging.remove(0);
                }
                self.staging.push((w, h, t.clone()));
                t
            }
        };
        let region = D3D11_BOX { left: area.x as u32, top: area.y as u32, front: 0, right: (area.x + w) as u32, bottom: (area.y + h) as u32, back: 1 };
        self.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &latest, 0, Some(&region));
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let row = w as usize * 4;
        let mut out = vec![0u8; row * h as usize];
        let src = mapped.pData as *const u8;
        for y in 0..h as usize {
            std::ptr::copy_nonoverlapping(src.add(y * mapped.RowPitch as usize), out.as_mut_ptr().add(y * row), row);
        }
        self.context.Unmap(&staging, 0);
        Ok(Some(out))
    }
}
