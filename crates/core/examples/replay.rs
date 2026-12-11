//! Runs recognition again over pictures saved by the app's record mode and lists every one
//! whose answer changed: `cargo run --release -p rob-run-core --example replay -- <recorded folder>`
//! Needs `ROB_RUN_TEMPLATES` (a templates.bin built by the game_icons example). The folder's
//! `index.tsv` holds what the app found when it saved each picture.

use rob_run_core::vision::{Detector, Frame};

fn main() {
    let templates = std::fs::read(std::env::var_os("ROB_RUN_TEMPLATES").expect("set ROB_RUN_TEMPLATES to a templates.bin")).expect("templates file reads");
    let mut detector = Detector::new(&templates).expect("templates load");
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("give the recorded folder"));
    let index = std::fs::read_to_string(dir.join("index.tsv")).unwrap_or_default();
    let (mut same, mut changed) = (0, 0);
    for line in index.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        let (Some(file), Some(names)) = (cols.first(), cols.last()) else { continue };
        let Ok(f) = std::fs::File::open(dir.join(file)) else { continue };
        let mut reader = png::Decoder::new(std::io::BufReader::new(f)).read_info().expect("png reads");
        let mut buf = vec![0; reader.output_buffer_size().expect("picture fits in memory")];
        let info = reader.next_frame(&mut buf).expect("png decodes");
        let step = if info.color_type == png::ColorType::Rgba { 4 } else { 3 };
        let bgrx: Vec<u8> = buf[..info.buffer_size()].chunks_exact(step).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        let frame = Frame::new(info.width, info.height, &bgrx).expect("frame size");
        let found = detector.detect(&frame);
        let mut now: Vec<String> = found.items.iter().map(|i| format!("{}{}", i.id, if i.collection { "*" } else { "" })).collect();
        now.sort();
        let now = now.join(" ");
        if now == *names {
            same += 1;
        } else {
            changed += 1;
            println!("{file}\n  then: {names}\n  now:  {now}");
        }
    }
    println!("{same} pictures read the same, {changed} differently");
}
