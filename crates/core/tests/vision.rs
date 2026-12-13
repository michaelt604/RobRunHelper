//! Runs the detector on a real screenshot: the two inventory grids from a 2560x1440 game
//! window (a safe on the left, the bag on the right), cropped to the panels.

use rob_run_core::vision::{find_tiles, measure_panel, panel_share, Detector, Frame, GuardState, PanelProfile, MENU_OPEN_SHARE};
use rob_run_core::Rarity;

/// The screenshots and the item pictures are the game's art, so they are not in the
/// repository. Point `ROB_RUN_TEST_DATA` at a folder holding the fixtures and a
/// `templates.bin` built from your own install (`cargo run --release -p rob-run-core
/// --example game_icons -- <bundles folder> <folder>/templates.bin`); without it these
/// tests pass without checking anything.
fn data_dir() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("ROB_RUN_TEST_DATA")?);
    dir.is_dir().then_some(dir)
}

fn load(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let Some(dir) = data_dir() else {
        eprintln!("skipped: ROB_RUN_TEST_DATA is not set");
        return None;
    };
    let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(dir.join(name)).unwrap())).read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().expect("picture fits in memory")];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgb);
    // PNG is RGB; the detector takes B, G, R, X like a Windows screen capture.
    let bgrx = buf[..info.buffer_size()].as_chunks::<3>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    Some((info.width, info.height, bgrx))
}

fn detector() -> Option<Detector> {
    let bytes = std::fs::read(data_dir()?.join("templates.bin")).expect("templates.bin in ROB_RUN_TEST_DATA");
    Some(Detector::new(&bytes).unwrap())
}

#[test]
fn finds_the_tiles_of_both_grids() {
    let Some((w, h, data)) = load("inventory_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let grid = find_tiles(&frame).expect("inventory is open");
    assert!((grid.slot - 99.0).abs() <= 1.0, "slot size {}", grid.slot);
    assert!(grid.tiles.len() >= 70, "found {} tiles", grid.tiles.len());
    // The bag's first row: a 1x1 book, a 2x1 pair of loupes, a 1x2 bottle.
    let at = |x: i32, y: i32| grid.tiles.iter().find(|t| (t.rect.x - x).abs() <= 2 && (t.rect.y - y).abs() <= 2).copied();
    let (book, loupes, bottle) = (at(698, 20).unwrap(), at(799, 20).unwrap(), at(1002, 20).unwrap());
    assert_eq!((book.cols, book.rows), (1, 1));
    assert_eq!((loupes.cols, loupes.rows), (2, 1));
    assert_eq!((bottle.cols, bottle.rows), (1, 2));
    assert!(panel_share(&frame, 4) >= MENU_OPEN_SHARE);
}

#[test]
fn names_the_collection_items_and_leaves_the_rest_alone() {
    let Some((w, h, data)) = load("inventory_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let Some(mut detector) = detector() else { return };
    let started = std::time::Instant::now();
    let found = detector.detect(&frame);
    let first = started.elapsed();
    assert!(found.inventory_open);

    let mut collection: Vec<(String, i32, i32)> = found.items.iter().filter(|i| i.collection).map(|i| (i.id.clone(), i.rect.x, i.rect.y)).collect();
    collection.sort();
    let ids: Vec<&str> = collection.iter().map(|c| c.0.as_str()).collect();
    // Checked by eye against the screenshot and against the boxes another companion app drew.
    assert_eq!(
        ids,
        [
            "alcohol_6", "alcohol_6", "alcohol_6", "cigar_2", "comics_5", "condoms_3", "condoms_5", "condoms_5", "console_3", "earrings_2", "laptop_3",
            "necklace_6", "pharma_tools_1", "pharma_tools_3", "pharma_tools_5", "pharma_tools_5", "pharma_tools_5", "ring_5", "ring_5", "vial_2",
        ]
    );

    // Things that are not collection items are recognised as themselves, not boxed.
    let by_id = |id: &str| found.items.iter().find(|i| i.id == id);
    assert!(!by_id("antique_2").expect("cat statue").collection);
    assert!(!by_id("graphics_card_2").expect("graphics card").collection);
    // Rarity comes from the tile background.
    assert_eq!(by_id("condoms_5").unwrap().rarity, Rarity::Legendary);
    assert_eq!(by_id("ring_5").unwrap().rarity, Rarity::Epic);
    assert_eq!(by_id("pharma_tools_1").unwrap().rarity, Rarity::Uncommon);
    assert_eq!(found.boxes().len(), 20);

    // The second look at an unchanged screen comes from the cache.
    let started = std::time::Instant::now();
    assert_eq!(detector.detect(&frame), found);
    println!("first detection {first:?}, repeat {:?}", started.elapsed());
}

#[test]
fn a_frame_without_panels_is_not_an_inventory() {
    let data = vec![120u8; 640 * 360 * 4];
    let frame = Frame::new(640, 360, &data).unwrap();
    assert!(find_tiles(&frame).is_none());
    assert!(panel_share(&frame, 4) < MENU_OPEN_SHARE);
    if let Some(mut detector) = detector() {
        assert!(!detector.detect(&frame).inventory_open);
    }
}

#[test]
fn scrolling_by_a_few_pixels_counts_as_movement_but_noise_does_not() {
    let Some((w, h, mut data)) = load("inventory_1440p.png") else { return };
    let before = PanelProfile::of(&Frame::new(w, h, &data).unwrap());
    assert!(!before.moved_since(&before.clone()));

    // Noise: recolour a scattering of pixels, as a moving 3D scene behind the panels would.
    for i in (0..data.len() / 4).step_by(997) {
        data[i * 4] = data[i * 4].wrapping_add(40);
    }
    let noisy = PanelProfile::of(&Frame::new(w, h, &data).unwrap());
    assert!(!noisy.moved_since(&before));

    // Scroll: shift the left grid (the safe) up by three pixels.
    let Some((w, h, data)) = load("inventory_1440p.png") else { return };
    let stride = w as usize * 4;
    let mut scrolled = data.clone();
    for y in 0..h as usize - 3 {
        let (dst, src) = (y * stride, (y + 3) * stride);
        scrolled[dst..dst + 640 * 4].copy_from_slice(&data[src..src + 640 * 4]);
    }
    let after = PanelProfile::of(&Frame::new(w, h, &scrolled).unwrap());
    assert!(after.moved_since(&before));
}

#[test]
fn a_shadow_in_the_game_world_is_not_a_menu() {
    // A patch of shaded sand from normal play. It is close enough to the panel colour to
    // pass the loose test used for tile edges, so the menu test has to be the strict one.
    let Some((w, h, data)) = load("world_shadow_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let loose = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|&(x, y)| frame.is_panel(x, y)).count() as f32 / (w * h) as f32;
    assert!(loose > 0.3, "the patch no longer resembles the panel ({loose})");
    assert!(panel_share(&frame, 1) < MENU_OPEN_SHARE / 5.0);
    assert!(find_tiles(&frame).is_none());
}

#[test]
fn reads_a_bag_captured_from_the_running_game() {
    // What the app itself captured in play. The panels are slightly see-through, so light
    // from the world breaks some of the lines between slots, and the can sits on a grey
    // tile whose lower part is close to the panel colour.
    let Some((w, h, data)) = load("bag_live_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let found = detector().unwrap().detect(&frame);
    let mut seen: Vec<(&str, Rarity, bool)> = found.items.iter().map(|i| (i.id.as_str(), i.rarity, i.collection)).collect();
    seen.sort_by_key(|s| s.0);
    assert_eq!(
        seen,
        [
            ("alcohol_2", Rarity::Epic, false),
            ("alcohol_7", Rarity::Uncommon, true),
            ("alcohol_8", Rarity::Uncommon, true),
            ("alcohol_9", Rarity::Uncommon, true),
            ("alcohol_box_1", Rarity::Common, true),
            ("headphones_1", Rarity::Uncommon, true),
            ("poker_cards_3", Rarity::Uncommon, false),
            ("ring_3", Rarity::Epic, false),
        ]
    );
    // Empty slots are found as tiles but have no rarity.
    assert!(found.tiles > found.rated && found.rated == 8, "{} tiles, {} rated", found.tiles, found.rated);
}

#[test]
fn a_look_stops_at_its_time_budget_and_finishes_on_the_next_one() {
    let Some((w, h, data)) = load("inventory_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let Some(mut detector) = detector() else { return };
    let first = detector.detect_within(&frame, Some(std::time::Duration::ZERO));
    assert!(!first.complete && first.items.is_empty() && first.rated > 0);
    let second = detector.detect_within(&frame, None);
    assert!(second.complete && second.items.len() > 20);
    // Everything is remembered now, so even no budget at all gives the full answer.
    let third = detector.detect_within(&frame, Some(std::time::Duration::ZERO));
    assert!(third.complete && third.items.len() == second.items.len());
}

#[test]
fn guards_hold_on_the_same_picture_and_trip_when_it_scrolls() {
    let Some((w, h, data)) = load("inventory_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let found = detector().unwrap().detect(&frame);
    let guards = found.guards(&frame);
    assert_eq!(guards.len(), 20);
    assert!(guards.iter().all(|g| g.holds(&frame)));

    // A copy of just the lower part of the picture works too, given where it starts.
    let cut = 400u32;
    let lower = &data[(cut * w * 4) as usize..];
    let part = Frame::new(w, h - cut, lower).unwrap();
    let below: Vec<_> = guards.iter().filter(|g| g.rect().y > cut as i32 + 4).collect();
    assert!(below.len() >= 5 && below.iter().all(|g| g.check_in(&part, 0, cut as i32) == GuardState::Holds));

    // The same picture two pixels further down: every box would now be off its tile.
    let row = w as usize * 4;
    let mut scrolled = data.clone();
    scrolled.copy_within(0..data.len() - 2 * row, 2 * row);
    let frame = Frame::new(w, h, &scrolled).unwrap();
    assert!(guards.iter().all(|g| !g.holds(&frame)));
}

#[test]
fn guards_ignore_a_faint_change_behind_the_panels() {
    let Some((w, h, data)) = load("bag_live_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let found = detector().unwrap().detect(&frame);
    let guards = found.guards(&frame);
    assert_eq!(guards.len(), 5);
    // The world behind got a little brighter: every pixel two levels up.
    let lighter: Vec<u8> = data.iter().map(|v| v.saturating_add(2)).collect();
    let frame = Frame::new(w, h, &lighter).unwrap();
    assert!(guards.iter().all(|g| g.holds(&frame)));
}

#[test]
fn reads_a_bag_with_a_bright_room_showing_through_the_panel() {
    // A lit wall behind the see-through panel lifts the lines between the tiles from
    // (58, 58, 55) to about (75, 70, 60), well outside the panel colour band.
    let Some((w, h, data)) = load("bag_bright_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let Some(mut detector) = detector() else { return };
    let found = detector.detect(&frame);
    let mut collection: Vec<&str> = found.items.iter().filter(|i| i.collection).map(|i| i.id.as_str()).collect();
    collection.sort();
    assert_eq!(collection, ["alcohol_10", "alcohol_6", "headphones_3"]);
    // The rifle is one tile of four by two slots, not eight.
    let rifle = found.items.iter().find(|i| i.id == "kl545_m3").expect("rifle");
    assert!(rifle.rect.w > 390 && rifle.rect.h > 190, "rifle tile {:?}", rifle.rect);
    // Their guards hold on the same picture, bright lines and all.
    for guard in found.guards(&frame) {
        assert_eq!(guard.check(&frame), GuardState::Holds, "guard at {:?}", guard.rect());
    }
}

/// The same picture as another screen would show it: each channel through `change`.
fn recoloured(data: &[u8], change: impl Fn(usize, f32) -> f32) -> Vec<u8> {
    data.as_chunks::<4>().0.iter().flat_map(|p| [0, 1, 2, 3].map(|k| if k == 3 { 255 } else { change(k, p[k] as f32).round().clamp(0.0, 255.0) as u8 })).collect()
}

/// Brightness, gamma and colour settings that move every colour on screen. Channel 0 is
/// blue and channel 2 is red.
type Recolour = Box<dyn Fn(usize, f32) -> f32>;

fn other_screens() -> Vec<(&'static str, Recolour)> {
    vec![
        ("darker", Box::new(|_, v| v * 0.85)),
        ("brighter", Box::new(|_, v| v * 1.2)),
        ("lifted blacks", Box::new(|_, v| v + 12.0)),
        ("gamma down", Box::new(|_, v| 255.0 * (v / 255.0).powf(0.8))),
        ("gamma up", Box::new(|_, v| 255.0 * (v / 255.0).powf(1.25))),
        ("warm filter", Box::new(|k, v| v * [0.92, 1.0, 1.06][k])),
        ("cool filter", Box::new(|k, v| v * [1.08, 1.0, 0.93][k])),
    ]
}

#[test]
fn reads_the_same_inventory_at_other_brightness_gamma_and_tint() {
    let Some(mut detector) = detector() else { return };
    for name in ["inventory_1440p.png", "bag_live_1440p.png", "bag_bright_1440p.png"] {
        let Some((w, h, data)) = load(name) else { return };
        let wanted = collection_ids(&mut detector, &Frame::new(w, h, &data).unwrap());
        assert!(!wanted.is_empty());
        for (screen, change) in other_screens() {
            let other = recoloured(&data, change);
            let frame = Frame::new(w, h, &other).unwrap();
            // The grid is found by its shape, and gives the colour the menu has there.
            assert!(measure_panel(&frame, 1440).is_some(), "{name}, {screen}: no row of slots found");
            let got = collection_ids(&mut detector, &frame);
            assert!(same_items(&got, &wanted), "{name}, {screen}: {got:?}");
        }
    }
}

/// The same items in the same places, give or take two pixels.
fn same_items(a: &[(String, i32, i32)], b: &[(String, i32, i32)]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.iter().any(|y| x.0 == y.0 && (x.1 - y.1).abs() <= 2 && (x.2 - y.2).abs() <= 2))
}

fn collection_ids(detector: &mut Detector, frame: &Frame) -> Vec<(String, i32, i32)> {
    let mut ids: Vec<_> = detector.detect(frame).items.iter().filter(|i| i.collection).map(|i| (i.id.clone(), i.rect.x, i.rect.y)).collect();
    ids.sort();
    ids
}

#[test]
fn reads_an_inventory_with_a_bright_scene_showing_through_unevenly() {
    let Some((w, h, data)) = load("inventory_1440p.png") else { return };
    let Some(mut detector) = detector() else { return };
    let wanted = collection_ids(&mut detector, &Frame::new(w, h, &data).unwrap());
    // 15% of a bright backdrop that changes across the screen, as see-through panels show.
    let mut other = data.clone();
    for (i, p) in other.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
        let behind = [170.0 + 60.0 * (y / 350.0 + x / 900.0).cos(), 190.0 + 50.0 * (x / 420.0).sin(), 200.0 + 50.0 * (x / 300.0 + y / 500.0).sin()];
        for k in 0..3 {
            p[k] = (p[k] as f32 * 0.85 + behind[k] * 0.15).round() as u8;
        }
    }
    let frame = Frame::new(w, h, &other).unwrap();
    let got = collection_ids(&mut detector, &frame);
    // Nothing wrong gets a box, and at most one faint item is missed.
    assert!(got.iter().all(|x| wanted.iter().any(|y| x.0 == y.0 && (x.1 - y.1).abs() <= 2 && (x.2 - y.2).abs() <= 2)), "{got:?}");
    assert!(got.len() + 1 >= wanted.len(), "{got:?}");
}

#[test]
fn sees_no_row_of_slots_in_the_game_world() {
    let Some((w, h, data)) = load("world_shadow_1440p.png") else { return };
    assert_eq!(measure_panel(&Frame::new(w, h, &data).unwrap(), 1440), None);
}

#[test]
fn reads_the_stack_counts_in_the_tile_corners() {
    let Some((w, h, data)) = load("inventory_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let found = detector().unwrap().detect(&frame);
    let count = |x: i32, y: i32| found.items.iter().find(|i| (i.rect.x - x).abs() <= 2 && (i.rect.y - y).abs() <= 2).unwrap_or_else(|| panic!("no item at {x},{y}")).count;
    // Checked by eye against the screenshot. Single items print no number.
    for (x, y, n) in [
        (22, 20, 10), (123, 20, 1), (225, 20, 3), (427, 20, 2), (427, 121, 5), (698, 121, 3), (1002, 20, 3), (1205, 223, 3), (529, 425, 10), (1103, 425, 10),
        (698, 628, 337), (799, 628, 360), (1002, 628, 5), (225, 729, 3), (427, 729, 5), (529, 729, 2), (22, 729, 1), (799, 20, 1),
    ] {
        assert_eq!(count(x, y), Some(n), "tile at {x},{y}");
    }
    // A bright scene behind the panels does not disturb the numbers.
    let Some((w, h, data)) = load("bag_bright_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let found = detector().unwrap().detect(&frame);
    let by_id = |id: &str| found.items.iter().filter(|i| i.id == id).map(|i| i.count).collect::<Vec<_>>();
    assert_eq!(by_id("rifle_ammo_1"), [Some(360)]);
    assert!(by_id("armor_plate_2").contains(&Some(4)));
}

#[test]
fn files_what_it_sees_under_the_open_container_and_counts_sets() {
    use rob_run_core::collections::set_progress;
    use rob_run_core::stock::{ContainerKind, Stock};
    let Some((w, h, data)) = load("inventory_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    let found = detector().unwrap().detect(&frame);

    // Without a container use in a settlement only the bag (the grid on the right) is filed.
    let mut stock = Stock::default();
    assert!(stock.on_look(&found, 1_000));
    assert_eq!(stock.containers.len(), 1);
    assert_eq!(stock.containers[0].kind, ContainerKind::Bag);
    assert_eq!(stock.containers[0].totals()["alcohol_6"], 6);
    assert!(!stock.on_look(&found, 2_000), "the same view again changes nothing but the time");

    let mut stock = Stock::default();
    stock.on_map_loaded(true);
    stock.on_container_used(ContainerKind::Storage, 500);
    stock.on_look(&found, 1_000);
    assert_eq!(stock.containers.len(), 2);
    let storage = stock.containers.iter().find(|c| c.kind == ContainerKind::Storage).unwrap();
    assert_eq!((storage.totals()["ring_5"], storage.totals()["alcohol_6"], storage.totals()["condoms_5"]), (3, 2, 1));
    // Closed and opened again: it is recognised as the same storage, not a second one.
    stock.on_closed();
    stock.on_container_used(ContainerKind::Storage, 60_000);
    stock.on_look(&found, 61_000);
    assert_eq!(stock.containers.len(), 2);

    let sets = set_progress(&stock, &());
    assert_eq!(sets.len(), 34);
    assert!(sets.windows(2).all(|p| p[0].packs >= p[1].packs));
    let ring = sets.iter().flat_map(|s| &s.items).find(|i| i.id == "ring_5").unwrap();
    assert_eq!(ring.have, 6);
    assert!(ring.places.len() == 2 && ring.places.contains(&"Storage".to_string()) && ring.places.contains(&"Bag".to_string()));
}

#[test]
fn brown_or_black_evenly_spaced_lines_are_not_a_menu() {
    // Planks seen in the game at 14:46 on 2026-12-11 measured (119, 84, 56); dark
    // gaps in a fence (9, 9, 11). Neither is a panel colour, so neither opens a menu.
    let (w, h) = (640u32, 200u32);
    for (line, between) in [([119u8, 84, 56], [170u8, 130, 90]), ([9, 9, 11], [90, 90, 90])] {
        let data: Vec<u8> = (0..h).flat_map(|_| (0..w).flat_map(move |x| { let c = if x % 101 < 3 { line } else { between }; [c[2], c[1], c[0], 255] })).collect();
        assert_eq!(measure_panel(&Frame::new(w, h, &data).unwrap(), 1440), None);
    }
}

#[test]
fn reads_a_trunk_with_desert_light_through_the_panel() {
    // Bright sand behind the see-through panels warms the lines between the tiles to about
    // (89, 77, 64): red over green over blue, too warm for the old neutral-grey rule, so
    // no row of slots was found and the open trunk got no boxes at all.
    let Some((w, h, data)) = load("trunk_desert_1440p.png") else { return };
    let frame = Frame::new(w, h, &data).unwrap();
    assert!(measure_panel(&frame, 1440).is_some(), "rows of slots are found");
    let grid = find_tiles(&frame).expect("trunk and bag are open");
    assert!(grid.tiles.len() >= 70, "{} tiles", grid.tiles.len());
    let Some(mut detector) = detector() else { return };
    let found = detector.detect(&frame);
    let collection = found.items.iter().filter(|i| i.collection).count();
    assert!(collection >= 6, "{collection} collection items");
}
