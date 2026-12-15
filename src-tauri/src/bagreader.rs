//! Reads the bag total off the inventory screen with the text recogniser
//! built into Windows (Windows.Media.Ocr). Nothing is downloaded and nothing
//! leaves the PC. Only a thin strip across the top of the game window is
//! looked at, and only while the game is the window in front.

use crate::gamewin::{capture, GameView};
use rob_run_core::bag::{bag_total, Word, STRIP_BOTTOM, STRIP_TOP};
use rob_run_core::grid::Rect;

pub struct BagReader {
    #[cfg(windows)]
    engine: Option<windows::Media::Ocr::OcrEngine>,
}

/// The strip of the screen that holds the inventory headers.
fn strip(view: &GameView) -> Rect {
    let top = (f64::from(view.client.h) * STRIP_TOP) as i32;
    let bottom = (f64::from(view.client.h) * STRIP_BOTTOM) as i32;
    Rect { x: view.client.x, y: view.client.y + top, w: view.client.w, h: bottom - top }
}

#[cfg(windows)]
impl BagReader {
    /// Must be created on the thread that will use it.
    pub fn new() -> Self {
        use windows::Media::Ocr::OcrEngine;
        use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        // Fails when Windows has no recognition language installed; then values are just not read.
        Self { engine: OcrEngine::TryCreateFromUserProfileLanguages().ok() }
    }

    pub fn available(&self) -> bool {
        self.engine.is_some()
    }

    /// The bag total on screen right now, if the inventory is open and readable.
    pub fn read(&self, view: &GameView) -> Option<u64> {
        bag_total(&self.words(view)?.0)
    }

    /// Every word recognised in the header strip, plus the strip itself (width,
    /// height, BGRA bytes) for the `--probe` self-check.
    pub fn words(&self, view: &GameView) -> Option<(Vec<Word>, i32, i32, Vec<u8>)> {
        let engine = self.engine.as_ref()?;
        let area = strip(view);
        let bytes = capture(area)?;
        Some((recognise(engine, &bytes, area.w, area.h).ok()?, area.w, area.h, bytes))
    }
}

#[cfg(windows)]
pub(crate) fn recognise(engine: &windows::Media::Ocr::OcrEngine, bgra: &[u8], w: i32, h: i32) -> windows::core::Result<Vec<Word>> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Security::Cryptography::CryptographicBuffer;

    let buffer = CryptographicBuffer::CreateFromByteArray(bgra)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, w, h)?;
    let result = engine.RecognizeAsync(&bitmap)?.get()?;
    let mut words = Vec::new();
    for line in result.Lines()? {
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            words.push(Word { text: word.Text()?.to_string(), x: r.X, y: r.Y, w: r.Width, h: r.Height });
        }
    }
    Ok(words)
}

#[cfg(not(windows))]
impl BagReader {
    pub fn new() -> Self {
        Self {}
    }

    pub fn available(&self) -> bool {
        false
    }

    pub fn read(&self, view: &GameView) -> Option<u64> {
        let _ = capture(strip(view));
        bag_total(&[] as &[Word])
    }
}
