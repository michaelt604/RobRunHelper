//! Reads a real shipments screen. The screenshot is the game's art, so it is not in the
//! repository: put `shipments_1440p.png` (the whole tree at 2560x1440, as Michael's
//! account looked on 2026-12-15) in the folder `ROB_RUN_TEST_DATA` names; without it
//! this test passes without checking anything.

use rob_run_core::shipscreen::{band, band_looks_right, layout, read};

#[test]
fn reads_the_researched_shipments_off_a_real_screen() {
    let Some(dir) = std::env::var_os("ROB_RUN_TEST_DATA").map(std::path::PathBuf::from) else {
        eprintln!("skipped: ROB_RUN_TEST_DATA is not set");
        return;
    };
    let Ok(file) = std::fs::File::open(dir.join("shipments_1440p.png")) else {
        eprintln!("skipped: no shipments_1440p.png");
        return;
    };
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .unwrap();
    let mut buf = vec![0; reader.output_buffer_size().expect("picture fits in memory")];
    let info = reader.next_frame(&mut buf).unwrap();
    let bgrx: Vec<u8> = buf[..info.buffer_size()]
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0], 255])
        .collect();
    let (top, rows) = band(info.height);
    let row_bytes = info.width as usize * 4;
    assert!(band_looks_right(
        &bgrx[top as usize * row_bytes..(top + rows) as usize * row_bytes],
        info.width,
        info.height
    ));
    let got = read(&bgrx, info.width, info.height).expect("shipments tree found");
    let on: Vec<&str> = got.iter().filter(|(_, r)| **r).map(|(id, _)| *id).collect();
    eprintln!(
        "{} of {} tiles read; researched: {on:?}",
        got.len(),
        layout().len()
    );
    for id in [
        "kl_545_mk1",
        "rc_5_56_mk1",
        "sr_reaper_mk2",
        "heavy_body_armor",
        "lockpick",
        "mini_drill",
        "electronic_fuse_epic",
        "small_nightstand",
        "cargo_workbench",
        "locksmith_tools",
    ] {
        assert_eq!(got.get(id), Some(&true), "{id}");
    }
    for id in [
        "afak",
        "dp_9_mk1",
        "fukurou_tensa",
        "grow_room",
        "chemical_laboratory",
        "rc_5_56_mk3",
        "master_key",
        "first_aid_cabinet",
        "steel_plate_legendary",
        "car_lift",
    ] {
        assert_eq!(got.get(id), Some(&false), "{id}");
    }
}
