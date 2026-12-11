//! Tray icon and the main window. The window is created only when asked for
//! and destroyed when closed, so the app uses very little memory while it
//! waits in the tray.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Rob Run Helper", true, None::<&str>)?;
    let logs = MenuItem::with_id(app, "logs", "Open log folder", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &logs, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Rob Run Helper")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => open_main(app),
            "logs" => crate::log::show_folder(),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                open_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

pub fn open_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    crate::log::line("opening the window");
    // Built on a thread of its own. Windows' web view can deadlock when a window is created
    // straight from a tray or menu handler, which runs on the main thread: the app then
    // stops responding for good. (Tauri documents this for `WebviewWindowBuilder::new`.)
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("open-window".into()).spawn(move || {
        if app.get_webview_window("main").is_some() {
            return;
        }
        let (w, h) = window_size(&app);
        let built = WebviewWindowBuilder::new(&app, "main", WebviewUrl::App("index.html".into()))
            .title("Rob Run Helper")
            .inner_size(w, h)
            .min_inner_size(w.min(720.0), h.min(520.0))
            .center()
            .build();
        if let Err(e) = built {
            crate::log::line(&format!("could not open the window: {e}"));
            explain_no_window();
        }
    });
    if let Err(e) = spawned {
        crate::log::line(&format!("could not open the window: {e}"));
    }
}

/// The window's size: 1120 by 760 where that fits, smaller on a small or heavily scaled
/// screen (a 1366x768 laptop, or 1080p at 150%), so it never opens taller than the screen.
fn window_size(app: &AppHandle) -> (f64, f64) {
    let (want_w, want_h) = (1120.0, 760.0);
    let Ok(Some(screen)) = app.primary_monitor() else { return (want_w, want_h) };
    let scale = screen.scale_factor().max(0.5);
    let (screen_w, screen_h) = (screen.size().width as f64 / scale, screen.size().height as f64 / scale);
    // Room is left for the window's title bar and the taskbar.
    (want_w.min(screen_w - 40.0).max(480.0), want_h.min(screen_h - 110.0).max(360.0))
}

/// Tells the user, once, why clicking the tray icon did nothing. The window is a web view;
/// on Windows 10 that component can be missing or broken, and a silent failure would look
/// like the whole app is dead when timers and highlights are in fact still running.
fn explain_no_window() {
    #[cfg(windows)]
    {
        use std::sync::atomic::{AtomicBool, Ordering};
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND};
        static TOLD: AtomicBool = AtomicBool::new(false);
        if TOLD.swap(true, Ordering::Relaxed) {
            return;
        }
        unsafe {
            MessageBoxW(
                None,
                w!("Rob Run Helper could not open its window.\n\nThis usually means Microsoft Edge WebView2 is missing or damaged. Installing \"WebView2 Runtime\" from Microsoft's website (search for \"WebView2 Runtime download\") fixes it.\n\nTimers and highlights keep working in the meantime."),
                w!("Rob Run Helper"),
                MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
            );
        }
    }
}
