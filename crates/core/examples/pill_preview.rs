//! Paints sample on-screen timers into a PNG, to check the look without the game.
//! Usage: cargo run -p rob-run-core --example pill_preview -- out.png [icon folder] [height]

use rob_run_core::pills::{self, Icon, Icons, PillKind};
use rob_run_core::state::PillSize;
use rob_run_core::timers::TimerId;
use rob_run_core::{AppState, Balance};
use std::fs::File;

fn load(path: &std::path::Path) -> Option<Icon> {
    let mut reader = png::Decoder::new(std::io::BufReader::new(File::open(path).ok()?)).read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    (info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight)
        .then(|| Icon { w: info.width, h: info.height, rgba: buf[..info.buffer_size()].to_vec() })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).map(String::as_str).unwrap_or("pills.png");
    let h: i32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1440);
    let w = h * 16 / 9;
    let mut icons = Icons::default();
    if let Some(dir) = args.get(2) {
        for kind in PillKind::ALL {
            if let Some(icon) = load(&std::path::Path::new(dir).join(format!("{}.png", kind.icon_name()))) {
                icons.set(kind, icon);
            }
        }
    }
    let b = Balance::default();
    let mut s = AppState::default();
    let min = 60_000u64;
    for (name, started) in [("Home", 46 * min), ("Party grow room with a long name", 20 * min)] {
        let id = s.add_grow_room(false).unwrap();
        s.rename_grow_room(id, name);
        s.start_timer(&TimerId::Grow(id), started, true, &b);
    }
    s.start_timer(&TimerId::Reactor, 0, true, &b);
    s.start_timer(&TimerId::Freezer, 57 * min, true, &b);
    s.start_timer(&TimerId::Workbench, 48 * min, true, &b);
    let tax = s.add_settlement(None).unwrap();
    s.rename_settlement(tax, "Hilltop");
    s.start_timer(&TimerId::Tax(tax), 22 * min, true, &b);
    let now = 60 * min;

    // A stand-in for the game picture: dark to bright stripes, so the see-through background can be judged.
    let (pw, ph) = (w / 4, h / 2);
    let mut img = vec![0u8; (pw * ph * 3) as usize];
    for y in 0..ph {
        for x in 0..pw {
            let v = [30u8, 90, 160, 230][((y * 4) / ph) as usize];
            let i = ((y * pw + x) * 3) as usize;
            img[i..i + 3].copy_from_slice(&[v, v.saturating_sub(10), v.saturating_sub(25)]);
        }
    }
    let size = match args.get(4).map(String::as_str) {
        Some("small") => PillSize::Small,
        Some("large") => PillSize::Large,
        _ => PillSize::Normal,
    };
    if let Some(c) = pills::render(&pills::pills(&s, now), w, h, size, &icons) {
        for y in 0..c.h {
            for x in 0..c.w {
                let (tx, ty) = (c.x + x, c.y + y);
                if tx >= pw || ty >= ph {
                    continue;
                }
                let p = c.pixels[(y * c.w + x) as usize];
                let a = (p >> 24) as f32 / 255.0;
                let i = ((ty * pw + tx) * 3) as usize;
                for (k, shift) in [16u32, 8, 0].into_iter().enumerate() {
                    // Premultiplied source over the background.
                    img[i + k] = (((p >> shift) & 0xFF) as f32 + img[i + k] as f32 * (1.0 - a)).round().min(255.0) as u8;
                }
            }
        }
    }
    let mut enc = png::Encoder::new(std::io::BufWriter::new(File::create(out).unwrap()), pw as u32, ph as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&img).unwrap();
    println!("wrote {out}");
}
