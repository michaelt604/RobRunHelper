//! Counts plainly empty slots in screenshots: `cargo run --release -p rob-run-core --example empties -- shot.png`
use rob_run_core::vision::{Detector, Frame};
fn main() {
    let templates = std::fs::read(std::env::var_os("ROB_RUN_TEMPLATES").expect("set ROB_RUN_TEMPLATES")).expect("templates");
    let mut d = Detector::new(&templates).expect("templates load");
    for path in std::env::args().skip(1) {
        let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).expect("open"))).read_info().expect("png");
        let mut buf = vec![0; reader.output_buffer_size().expect("size")];
        let info = reader.next_frame(&mut buf).expect("decode");
        let step = if info.color_type == png::ColorType::Rgba { 4 } else { 3 };
        let bgrx: Vec<u8> = buf[..info.buffer_size()].chunks_exact(step).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        let f = Frame::new(info.width, info.height, &bgrx).expect("frame");
        let r = d.detect(&f);
        println!("{path}: {} tiles, {} rated, {} empty, {} unaccounted", r.tiles, r.rated, r.empty.len(), r.tiles - r.rated - r.empty.len());
    }
}
