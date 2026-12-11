//! Feeds screenshots of one storage, scrolled to different places, through the container
//! memory and prints what it ends up holding: `scrollsim look1.png look2.png REOPEN look3.png ...`.
//! `REOPEN` between pictures closes the storage and opens it again.
use rob_run_core::stock::{panels, ContainerKind, Stock};
use rob_run_core::vision::{Detector, Frame};
use std::collections::BTreeMap;

fn frame(path: &str) -> (u32, u32, Vec<u8>) {
    let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap())).read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    let step = if info.color_type == png::ColorType::Rgba { 4 } else { 3 };
    (info.width, info.height, buf[..info.buffer_size()].chunks_exact(step).flat_map(|p| [p[2], p[1], p[0], 255]).collect())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut det = Detector::new(&std::fs::read(std::env::var("ROB_RUN_TEMPLATES").unwrap()).unwrap()).unwrap();
    let mut stock = Stock::default();
    stock.on_log_line("[Info] Init role: settler", 0);
    stock.on_log_line("[Info] Use target: plot_container_small via PlotContainerTargetProvider", 1_000);
    for (n, path) in args.iter().enumerate() {
        if path == "REOPEN" {
            // Closed and opened again.
            stock.on_closed();
            stock.on_log_line("[Info] Use target: plot_container_small via PlotContainerTargetProvider", 2_000 + n as u64 * 1000);
            println!("-- closed and opened again");
            continue;
        }
        let (w, h, data) = frame(path);
        let d = det.detect(&Frame::new(w, h, &data).unwrap());
        let views = panels(&d);
        let changed = stock.on_look(&d, 2_000 + n as u64 * 1000);
        let left = stock.containers.iter().find(|c| c.kind == ContainerKind::Storage);
        let held: u32 = left.map_or(0, |c| c.totals().values().sum());
        println!("{path}: {} grids, left rows {}, changed {changed}, storages {}, storage holds {held} items in {} rows",
            views.len(), views.first().map_or(0, |v| v.rows.len()), stock.containers.iter().filter(|c| c.kind != ContainerKind::Bag).count(),
            left.map_or(0, |c| c.rows.len()));
    }
    let totals: BTreeMap<String, u32> = stock.containers.iter().filter(|c| c.kind == ContainerKind::Storage)
        .flat_map(|c| c.totals().into_iter().map(|(k, v)| (k.to_string(), v)).collect::<Vec<_>>())
        .fold(BTreeMap::new(), |mut m, (k, v)| { *m.entry(k).or_insert(0) += v; m });
    println!("{}", serde_json::to_string(&totals).unwrap());
}
