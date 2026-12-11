//! Times the steps of one look on a screenshot: `cargo run --release -p rob-run-core --example bench -- shot.png`

use rob_run_core::vision::{find_tiles, measure_panel, panel_share, Detector, Frame};
use std::time::Instant;

fn main() {
    let templates = std::fs::read(std::env::var_os("ROB_RUN_TEMPLATES").expect("set ROB_RUN_TEMPLATES to a templates.bin built by the game_icons example")).expect("templates file reads");
    let mut detector = Detector::new(&templates).expect("templates load");
    if let Some(n) = std::env::var("ROB_RUN_THREADS").ok().and_then(|v| v.parse().ok()) {
        detector.set_threads(n);
    }
    for path in std::env::args().skip(1) {
        let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).expect("file opens"))).read_info().expect("png reads");
        let mut buf = vec![0; reader.output_buffer_size().expect("picture fits in memory")];
        let info = reader.next_frame(&mut buf).expect("png decodes");
        let step = if info.color_type == png::ColorType::Rgba { 4 } else { 3 };
        let bgrx: Vec<u8> = buf[..info.buffer_size()].chunks_exact(step).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        let frame = Frame::new(info.width, info.height, &bgrx).expect("frame size");
        let time = |f: &mut dyn FnMut()| {
            let t = Instant::now();
            for _ in 0..5 {
                f();
            }
            t.elapsed().as_secs_f64() * 200.0
        };
        let (sy, sh) = ((info.height as usize) * 18 / 100, info.height * 18 / 100);
        let strip = Frame::new(info.width, sh, &bgrx[sy * info.width as usize * 4..]).expect("strip");
        let t = Instant::now();
        let first = detector.detect(&frame);
        let first_ms = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "{path}: strip check {:.1} ms, whole-picture colour check {:.1} ms, measure {:.1} ms, tiles {:.1} ms, first look {first_ms:.1} ms ({} items), repeat look {:.1} ms",
            time(&mut || {
                std::hint::black_box(measure_panel(&strip, info.height));
            }),
            time(&mut || {
                std::hint::black_box(panel_share(&frame, 4));
            }),
            time(&mut || {
                std::hint::black_box(measure_panel(&frame, info.height));
            }),
            time(&mut || drop(find_tiles(&frame))),
            first.items.len(),
            time(&mut || drop(detector.detect(&frame))),
        );
        // The world behind the see-through panels shifts every pixel a little between looks.
        let shifted: Vec<u8> = bgrx.iter().enumerate().map(|(i, &v)| if i % 4 == 3 { v } else { v.saturating_add(((i / 4) % 3) as u8 + 1) }).collect();
        let shifted = Frame::new(info.width, info.height, &shifted).expect("frame size");
        let t = Instant::now();
        let again = detector.detect(&shifted);
        println!("  look after the background shifted a few levels: {:.1} ms ({} items)", t.elapsed().as_secs_f64() * 1000.0, again.items.len());
    }
}
