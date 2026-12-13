//! Runs item recognition on screenshots: `cargo run --release -p rob-run-core --example detect -- shot.png ...`
//! Prints what the app would see in each picture.

use rob_run_core::vision::{find_tiles, measure_panel, panel_share, tile_rarity, Detector, Frame, MENU_OPEN_SHARE};

fn main() {
    let templates = std::fs::read(std::env::var_os("ROB_RUN_TEMPLATES").expect("set ROB_RUN_TEMPLATES to a templates.bin built by the game_icons example")).expect("templates file reads");
    let mut detector = Detector::new(&templates).expect("templates load");
    for path in std::env::args().skip(1) {
        let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).expect("file opens"))).read_info().expect("png reads");
        let mut buf = vec![0; reader.output_buffer_size().expect("picture fits in memory")];
        let info = reader.next_frame(&mut buf).expect("png decodes");
        let step = match info.color_type {
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            other => panic!("{path}: unsupported colour type {other:?}"),
        };
        let bgrx: Vec<u8> = buf[..info.buffer_size()].chunks_exact(step).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        let mut frame = Frame::new(info.width, info.height, &bgrx).expect("frame size");
        // As the app does: read with the panel colour measured on this screen.
        if let Some(p) = measure_panel(&frame, info.height) {
            frame = frame.with_panel(p);
        }
        let share = panel_share(&frame, 4);
        let started = std::time::Instant::now();
        let tiles = find_tiles(&frame).map(|g| (g.tiles.len(), g.slot, g.panel));
        let t0 = std::time::Instant::now();
        let measured = measure_panel(&frame, info.height);
        let measure_ms = t0.elapsed().as_millis();
        // The strip the app watches while no menu is known to be open.
        let (sy, sh) = ((info.height as f64 * 0.18) as usize, (info.height as f64 * 0.18) as usize);
        let strip = Frame::new(info.width, sh as u32, &bgrx[sy * info.width as usize * 4..]).and_then(|s| measure_panel(&s, info.height));
        let found = detector.detect(&frame);
        println!(
            "{path}: {}x{}, panel share {share:.3} (menu {}), tiles {tiles:?}, {} rated, {} named, {} collection, {} ms; shape says panel {measured:?} ({measure_ms} ms), strip {strip:?}",
            info.width,
            info.height,
            if share >= MENU_OPEN_SHARE { "open" } else { "closed" },
            found.rated,
            found.items.len(),
            found.items.iter().filter(|i| i.collection).count(),
            started.elapsed().as_millis()
        );
        if std::env::var_os("TILES").is_some() {
            for t in find_tiles(&frame).map(|g| g.tiles).unwrap_or_default() {
                let count = rob_run_core::vision::stacks::read_count(&frame, t.rect, found.slot);
                println!("  tile {},{} {}x{} ({}x{} slots) {:?} count {:?}", t.rect.x, t.rect.y, t.rect.w, t.rect.h, t.cols, t.rows, tile_rarity(&frame, &t), count);
            }
        }
        for (n, p) in rob_run_core::stock::panels(&found).iter().enumerate() {
            println!("  grid {n}: {} rows", p.rows.len());
            for r in &p.rows {
                println!("    {}", r.iter().map(|c| format!("{}:{}x{}", c.col, c.item, c.count)).collect::<Vec<_>>().join(" "));
            }
        }
        for u in &found.unsure {
            println!("  ?? {:<21} {:?} at {},{} score {:.2} next {:.2}", u.guess, u.rarity, u.rect.x, u.rect.y, u.score, u.runner_up);
        }
        for i in &found.items {
            println!("  {:<24} {:?} at {},{} size {}x{} score {:.2}{}", i.id, i.rarity, i.rect.x, i.rect.y, i.rect.w, i.rect.h, i.score, if i.collection { "  [collection]" } else { "" });
        }
    }
}
