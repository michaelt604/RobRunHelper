//! What the window can ask the app to do.

use crate::{updates, wall_ms, AppCtx, Snapshot};
use rob_run_core::timers::TimerId;
use rob_run_core::AppState;
use tauri::{AppHandle, Manager, State};

#[tauri::command]
pub fn load(app: AppHandle, ctx: State<AppCtx>) -> Snapshot {
    ctx.snapshot(&app)
}

/// Saves what the user changed on a page. Timers and the list of grow rooms are owned
/// by the app (a harvest can add a room at any moment), so the window's copy is ignored
/// for those, except for the tables it set up in rooms that still exist.
#[tauri::command]
pub fn save(app: AppHandle, ctx: State<AppCtx>, mut state: AppState) -> Snapshot {
    state.sanitize();
    let start_changed = {
        let mut cur = ctx.state.lock().unwrap();
        state.timers = cur.timers.clone();
        let mut rooms = cur.grow_rooms.clone();
        for room in &mut rooms {
            if let Some(sent) = state.grow_rooms.iter().find(|r| r.id == room.id) {
                room.tables = sent.tables.clone();
            }
        }
        state.grow_rooms = rooms;
        state.sanitize();
        state.visit_room = cur.visit_room;
        state.log_seen_ms = cur.log_seen_ms;
        state.pending_use = cur.pending_use.clone();
        state.drop_hidden_timers();
        let changed = cur.settings.start_mode != state.settings.start_mode;
        *cur = state.clone();
        changed
    };
    ctx.overlay.apply_settings(&state.settings);
    ctx.refresh_hud();
    if start_changed {
        crate::launch::apply(&app.package_info().name, state.settings.start_mode);
    }
    ctx.save();
    ctx.refresh_hud();
    ctx.snapshot(&app)
}

#[tauri::command]
pub fn timer_start(app: AppHandle, ctx: State<AppCtx>, key: String) -> Result<Snapshot, String> {
    let id = TimerId::parse(&key).ok_or_else(|| format!("unknown timer: {key}"))?;
    if !ctx.state.lock().unwrap().start_timer(&id, wall_ms(), false, &ctx.balance) {
        return Err(format!("unknown timer: {key}"));
    }
    ctx.save();
    ctx.refresh_hud();
    Ok(ctx.snapshot(&app))
}

#[tauri::command]
pub fn timer_reset(app: AppHandle, ctx: State<AppCtx>, key: String) -> Result<Snapshot, String> {
    let id = TimerId::parse(&key).ok_or_else(|| format!("unknown timer: {key}"))?;
    ctx.state.lock().unwrap().timers.reset(&id);
    ctx.save();
    ctx.refresh_hud();
    Ok(ctx.snapshot(&app))
}

/// Adds a grow room by hand (they are also added automatically on a first harvest).
/// From the Grow room page it starts with one table to fill in.
#[tauri::command]
pub fn grow_room_add(app: AppHandle, ctx: State<AppCtx>, table: Option<bool>) -> Snapshot {
    ctx.state.lock().unwrap().add_grow_room(table.unwrap_or(false));
    ctx.save();
    ctx.refresh_hud();
    ctx.snapshot(&app)
}

#[tauri::command]
pub fn grow_room_rename(app: AppHandle, ctx: State<AppCtx>, id: u32, name: String) -> Snapshot {
    ctx.state.lock().unwrap().rename_grow_room(id, &name);
    ctx.save();
    ctx.refresh_hud();
    ctx.snapshot(&app)
}

#[tauri::command]
pub fn grow_room_remove(app: AppHandle, ctx: State<AppCtx>, id: u32) -> Snapshot {
    ctx.state.lock().unwrap().remove_grow_room(id);
    ctx.save();
    ctx.refresh_hud();
    ctx.snapshot(&app)
}

/// Shows sample boxes over the bag grid while the game is in front, to try the overlay.
#[tauri::command]
pub fn overlay_test(app: AppHandle, ctx: State<AppCtx>, on: bool) -> Snapshot {
    ctx.overlay.set_test_mode(on);
    ctx.snapshot(&app)
}

/// Returns the new version number if an update is available.
#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Option<String>, String> {
    updates::check(&app).await
}

#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<bool, String> {
    updates::install(&app).await.inspect_err(|e| updates::update_failed(e))
}

/// Saves a problem report into Downloads and shows it in Explorer. Returns the file's name.
#[tauri::command]
pub fn report_save(app: AppHandle, note: String) -> Result<String, String> {
    crate::report::save(&app, &note)
}

/// Opens a new GitHub issue, filled in with the note and the PC facts.
#[tauri::command]
pub fn report_issue(app: AppHandle, note: String, file: Option<String>) -> Result<(), String> {
    crate::report::open_issue(&app, &note, file.as_deref())
}

/// Pictures for the window's pages, as `name -> data URL`: those read from the player's
/// own game (`game-art/ui`), each replaced by a PNG of the same name in `icons/ui` in the
/// app's config folder. The app ships no game art, so a page draws plain controls for any
/// picture that is in neither.
#[tauri::command]
pub fn ui_icons(app: AppHandle) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let own = app.path().app_config_dir().ok().map(|d| d.join("icons").join("ui"));
    let game = crate::gameart::dir().map(|d| d.join("ui"));
    for dir in [game, own].into_iter().flatten() {
        add_pngs(&dir, &mut out);
    }
    crate::health::set(
        crate::health::key::ICONS,
        out.is_empty(),
        crate::health::Level::Note,
        "Game pictures missing",
        "Pages show plain buttons instead of the game's pictures. Everything still works.",
    );
    out
}

fn add_pngs(dir: &std::path::Path, out: &mut std::collections::BTreeMap<String, String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for path in entries.flatten().map(|e| e.path()) {
        let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        let ok_name = !name.is_empty() && name.len() <= 40 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !ok_name || path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        match std::fs::read(&path) {
            Ok(bytes) if bytes.len() <= 512 * 1024 && bytes.starts_with(b"\x89PNG") => {
                out.insert(name, format!("data:image/png;base64,{}", base64(&bytes)));
            }
            _ => {}
        }
    }
}

/// The game's own shipment tiles (by shipment id) and the middle band of the shipments
/// screen (`middle`), cut from the last read of that screen. Empty until it has been read.
#[tauri::command]
pub fn ship_tiles() -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let Some(dir) = crate::shipwatch::tiles_dir() else { return out };
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for path in entries.flatten().map(|e| e.path()) {
        let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        let known = name == "middle" || rob_run_core::jail::shipment(&name).is_some();
        if !known || path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&path) {
            if bytes.len() <= 2 * 1024 * 1024 && bytes.starts_with(b"\x89PNG") {
                out.insert(name, format!("data:image/png;base64,{}", base64(&bytes)));
            }
        }
    }
    out
}

/// Pictures of the collection items, as `item id -> data URL`, made from the thumbnails
/// the item recogniser uses. Empty until the game's pictures have been read.
#[tauri::command]
pub fn item_icons() -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let Some(templates) = crate::gameart::templates() else { return out };
    for t in rob_run_core::vision::collection_thumbnails(&templates) {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, t.width, t.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let written = encoder.write_header().and_then(|mut w| w.write_image_data(&t.rgba));
        if written.is_ok() {
            out.insert(t.id, format!("data:image/png;base64,{}", base64(&bytes)));
        }
    }
    out
}

/// Gives a remembered container a name of the player's own.
#[tauri::command]
pub fn container_rename(app: AppHandle, ctx: State<AppCtx>, id: u32, name: String) -> Snapshot {
    ctx.stock.lock().unwrap().rename(id, &name);
    ctx.stock_dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    ctx.save_stock();
    ctx.snapshot(&app)
}

/// Forgets a container, for one that was sold or emptied without the app seeing it.
#[tauri::command]
pub fn container_forget(app: AppHandle, ctx: State<AppCtx>, id: u32) -> Snapshot {
    ctx.stock.lock().unwrap().forget(id);
    ctx.stock_dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    ctx.save_stock();
    ctx.snapshot(&app)
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_known_values() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(b"foobar"), "Zm9vYmFy");
    }
}
