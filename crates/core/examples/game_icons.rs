//! Builds the matcher's templates from a Rob Run install.
//!
//!     cargo run --release -p rob-run-core --example game_icons -- <bundles folder> <out file>
//!
//! With only `<out file>` the install is looked up the way the app does it: from the game's
//! log in the usual place, then from Steam's default library list.
use rob_run_core::gamefiles::{icons, locate};
use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (bundles, out) = match args.as_slice() {
        [b, o] => (PathBuf::from(b), o.clone()),
        [o] => {
            let log = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(r"AppData\LocalLow\Kefir\ROB RUN\Player.log"));
            let text = log.and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b[..b.len().min(256 * 1024)]).into_owned());
            let found = locate::candidates(text.as_deref(), &[PathBuf::from(r"C:\Program Files (x86)\Steam")]);
            println!("places looked: {found:?}");
            (found.iter().find_map(|p| locate::bundles_of(p)).expect("Rob Run not found"), o.clone())
        }
        _ => panic!("usage: game_icons [<bundles folder>] <out file>"),
    };
    println!("reading {}", bundles.display());
    let started = std::time::Instant::now();
    match icons::build_templates(Path::new(&bundles), rob_run_core::vision::CANONICAL_SLOT) {
        Ok(bytes) => {
            std::fs::write(&out, &bytes).unwrap();
            println!("{} bytes in {:?}", bytes.len(), started.elapsed());
        }
        Err(e) => {
            eprintln!("failed: {e}");
            std::process::exit(1);
        }
    }
    let t = std::time::Instant::now();
    match icons::pictures(&bundles, &["Icon_Taxes", "fan_1"], &["bush_drugs_1"]) {
        Ok(p) => println!("pictures {:?} in {:?}", p.iter().map(|(k, v)| (k.clone(), v.width, v.height)).collect::<Vec<_>>(), t.elapsed()),
        Err(e) => println!("pictures failed: {e}"),
    }
}
