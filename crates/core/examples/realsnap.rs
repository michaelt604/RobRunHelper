//! Builds what the window receives from a saved state.json and stock.json, for UI checks
//! with real data: `cargo run -p rob-run-core --example realsnap -- state.json stock.json`.
use rob_run_core::{AppState, Balance};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let b = Balance::default();
    let mut state: AppState = serde_json::from_str(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    state.sanitize();
    let stock: rob_run_core::stock::Stock = args.get(2).map(|p| serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()).unwrap_or_default();
    let now_ms: u64 = std::env::var("NOW_MS").ok().and_then(|s| s.parse().ok()).unwrap_or(state.log_seen_ms);
    let ids = rob_run_core::collections::collection_item_ids();
    let containers: Vec<_> = stock.containers.iter().map(|c| {
        let items: u32 = c.totals().iter().filter(|(id, _)| ids.contains(**id)).map(|(_, n)| *n).sum();
        serde_json::json!({ "id": c.id, "kind": c.kind, "label": stock.label(c.id), "name": c.name, "seen_ms": c.seen_ms, "items": items })
    }).collect();
    let dur = |id| state.timer_duration_secs(&id, &b).unwrap_or(0.0);
    use rob_run_core::timers::TimerId;
    let snapshot = serde_json::json!({
        "collections": { "sets": rob_run_core::collections::set_progress(&stock, &state.settings), "containers": containers },
        "summary": state.summary(&b),
        "durations": { "grow": b.grow_base_min * 60.0, "reactor": dur(TimerId::Reactor), "freezer": dur(TimerId::Freezer), "workbench": dur(TimerId::Workbench), "tax": state.tax_minutes as f64 * 60.0 },
        "game_running": std::env::var("GAME").is_ok(), "overlay_test": false, "app_version": "0.1.4", "now_ms": now_ms,
        "update_available": std::env::var("UPDATE").ok(), "game_log_found": std::env::var("NOLOG").is_err(), "exclusive_fullscreen": false,
        "boxes_hidden": false, "pills_hidden": false, "problems": [],
        "state": state,
    });
    println!("{}", serde_json::to_string_pretty(&snapshot).unwrap());
}
