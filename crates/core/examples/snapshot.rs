//! Prints a sample of what the window receives, for UI work without the app running.
use rob_run_core::gamelog::GameEvent;
use rob_run_core::grow::{Bush, GrowTable};
use rob_run_core::{AppState, Balance};

fn main() {
    let b = Balance::default();
    let mut state = AppState::default();
    let home = state.add_grow_room(true).unwrap();
    state.rename_grow_room(home, "Home");
    let pick = [Some(Bush::Uncommon), Some(Bush::Epic), Some(Bush::Legendary), None];
    let room = &mut state.grow_rooms[0];
    for (i, ups) in [(true, true, true), (true, true, false), (true, false, false), (false, false, false)].into_iter().enumerate() {
        let mut t = GrowTable { fan: ups.0, water_pump: ups.1, uv_lamp: ups.2, ..GrowTable::empty(&b) };
        for (j, p) in t.pots.iter_mut().enumerate() {
            *p = pick[(i + j) % (4 - i.min(2))];
        }
        if i == 0 {
            room.tables[0] = t;
        } else {
            room.tables.push(t);
        }
    }
    let party = state.add_grow_room(true).unwrap();
    state.rename_grow_room(party, "Party, Sam");
    state.grow_rooms[1].tables[0].pots[0] = Some(Bush::Epic);
    state.raid.plan = vec![
        rob_run_core::raid::PlanTarget { target: "wall_4".into(), fuses: [0, 3, 0] },
        rob_run_core::raid::PlanTarget { target: "home_2".into(), fuses: [4, 6, 2] },
    ];
    state.raid.owned = [12, 20, 4];
    let now_ms = 1_800_000_000_000;
    state.on_game_event(GameEvent::GrowTableUsed, now_ms - 600_000, &b);
    state.on_game_event(GameEvent::FreezerUsed, now_ms - 400_000, &b);
    // What the Collections page shows after one look at the test screenshot's safe and bag.
    if std::env::var("HIDE_DEMO").is_ok() {
        state.settings.hidden_tiers = vec![rob_run_core::collections::Tier::Basic, rob_run_core::collections::Tier::Additional];
        state.settings.hidden_sets = vec![14];
    }
    // The Jail time page as it is after a read of the shipments screen, if that picture is there.
    if let Ok(file) = std::fs::File::open(std::path::Path::new(&std::env::var("ROB_RUN_TEST_DATA").unwrap_or_default()).join("shipments_1440p.png")) {
        let mut reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        let bgrx: Vec<u8> = buf[..info.buffer_size()].as_chunks::<3>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        if let Some(seen) = rob_run_core::shipscreen::read(&bgrx, info.width, info.height) {
            state.jail.apply_read(seen.iter().map(|(k, v)| (*k, *v)), now_ms - 120_000);
        }
    }
    for (id, n) in [("trailer", 1), ("mesh_fence", 6), ("electronic_fuse_uncommon", 4), ("electronic_fuse_epic", 2), ("alarm_system_owner_only", 1), ("small_rack", 3), ("medium_rack", 2)] {
        state.jail.owned.insert(id.into(), n);
    }
    state.jail.cash = 1_398_637.0;
    state.jail.include_grow_room = true;
    let mut stock = rob_run_core::stock::Stock::default();
    // Game screenshots and item thumbnails are not in the repository; see ROB_RUN_TEST_DATA.
    let dir = std::path::PathBuf::from(std::env::var("ROB_RUN_TEST_DATA").expect("set ROB_RUN_TEST_DATA to the test pictures folder"));
    let path = dir.join("inventory_1440p.png");
    let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap())).read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    let bgrx: Vec<u8> = buf[..info.buffer_size()].as_chunks::<3>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    let frame = rob_run_core::vision::Frame::new(info.width, info.height, &bgrx).unwrap();
    let found = rob_run_core::vision::Detector::new(&std::fs::read(dir.join("templates.bin")).unwrap()).unwrap().detect(&frame);
    stock.on_map_loaded(true);
    stock.on_container_used(rob_run_core::stock::ContainerKind::Storage, now_ms - 300_000);
    stock.on_look(&found, now_ms - 299_000);
    let ids = rob_run_core::collections::collection_item_ids();
    let containers: Vec<_> = stock
        .containers
        .iter()
        .map(|c| {
            let items: u32 = c.totals().iter().filter(|(id, _)| ids.contains(**id)).map(|(_, n)| *n).sum();
            serde_json::json!({ "id": c.id, "kind": c.kind, "label": stock.label(c.id), "name": c.name, "seen_ms": c.seen_ms, "items": items })
        })
        .collect();
    let snapshot = serde_json::json!({
        "collections": { "sets": rob_run_core::collections::set_progress(&stock, &state.settings), "containers": containers },
        "summary": state.summary(&b),
        "durations": { "grow": b.grow_base_min * 60.0, "reactor": state.lab.reactor_secs_per_reagent(&b), "freezer": state.lab.freezer_secs_per_load(&b),
            "workbench": state.workbench_minutes as f64 * 60.0, "tax": state.tax_minutes as f64 * 60.0 },
        "game_running": true, "overlay_test": false, "app_version": "0.1.0", "now_ms": now_ms,
        "update_available": null, "game_log_found": true, "exclusive_fullscreen": false,
        "state": state,
    });
    println!("{}", serde_json::to_string_pretty(&snapshot).unwrap());
}
