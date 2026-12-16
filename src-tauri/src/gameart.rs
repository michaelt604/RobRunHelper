//! The game's pictures, read from the player's own Rob Run install instead of shipping
//! inside the app: the item thumbnails that collection highlights match against, the
//! on-screen timer icons and the pictures on the window's pages.
//!
//! They are built once into `game-art/` in the app's config folder and built again when
//! the game's files change (a game update). Reading takes a second or two and is done on
//! the background thread, never while the overlay is looking at the screen.

use rob_run_core::gamefiles::{icons, locate};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// Bumped when what is built here changes, so older caches are rebuilt.
const FORMAT: u32 = 6;

static DIR: OnceLock<PathBuf> = OnceLock::new();
/// Counts finished builds, so the overlay knows to load the new thumbnails.
static BUILT: AtomicU64 = AtomicU64::new(0);

/// Timer icons: file name in `game-art/` and the game item whose icon it is.
const TIMER_ICONS: [(&str, &str); 4] = [
    ("grow", "bush_drugs_1"),
    ("reactor", "cargo_production_workbench_1"),
    ("freezer", "cargo_charge_workbench_lab_freezer_2"),
    ("workbench", "cargo_workbench_lab_table_1"),
];
/// The tax timer's icon is not an item, it is the game's tax symbol.
const TAX_ICON: (&str, &str) = ("tax", "Icon_Taxes");

/// Page pictures: file name in `game-art/ui/` and the game's own name for the picture.
const PAGE_ICONS: [(&str, &str); 17] = [
    ("bush", "marijuana_bush_2"),
    ("converter", "chemical_converter_1"),
    ("engine", "mixing_engine"),
    ("evaporator", "improved_evaporator"),
    ("fan", "fan_1"),
    ("freezer-1", "laboratory_freezer_small"),
    ("freezer-2", "laboratory_freezer_big"),
    ("reactor-1", "chemical_reactor"),
    ("reactor-2", "chemical_reactor_medium"),
    ("reactor-3", "chemical_reactor_latge"),
    ("reagent-quality", "Cargo_Reagents_02"),
    ("reagent", "Cargo_Reagents_01"),
    ("refrigerant", "refrigerating"),
    ("scales", "chemical_scales"),
    ("thermometer", "Industrial_Thermometer_1"),
    ("uv-lamp", "uv_lamp_1"),
    ("water-pump", "water_pump_1"),
];

/// Raid page pictures: item icons saved in `game-art/ui/` under the name the page asks for.
/// Every fuse rarity shares one picture in the game; the page puts it on rarity backgrounds.
const RAID_ICONS: [(&str, &str); 16] = [
    ("decoder-1", "decoder_1"),
    ("decoder-2", "decoder_2"),
    ("decoder-3", "decoder_3"),
    ("fuse", "defense_module_1"),
    ("wall-2", "wall_2"),
    ("wall-3", "wall_3"),
    ("wall-4", "wall_4"),
    ("home-1", "home_1"),
    ("home-2", "home_2"),
    ("home-3", "home_3"),
    ("car-garage-1", "car_garage_1"),
    ("car-garage-2", "car_garage_2"),
    ("storage-building-1", "storage_building_1"),
    ("workshop-building-1", "workshop_building_1"),
    ("narco-farm-1", "narco_farm_1"),
    ("meth-lab-1", "meth_lab_1"),
];

/// Jail time page pictures for owned things. Looked up both as sprite names and as item
/// ids, since the game names some pictures one way and some the other.
const JAIL_ICONS: [(&str, &str); 29] = [
    ("fuse-2", "defense_module_2"),
    ("fuse-3", "defense_module_3"),
    ("carlift-1", "carlift_1"),
    ("helicopter-garage-1", "helicopter_garage_1"),
    ("location-alarm-1", "location_alarm_1"),
    ("personal-alarm-1", "personal_alarm_1"),
    ("clan-alarm-1", "clan_alarm_1"),
    ("plot-sale-1", "plot_sale_1"),
    ("plot-sale-2", "plot_sale_2"),
    ("plot-sale-3", "plot_sale_3"),
    ("settlement-sale-1", "settlement_sale_1"),
    ("settlement-sale-2", "settlement_sale_2"),
    ("settlement-sale-3", "settlement_sale_3"),
    ("fukurou-tensa", "fukurou_tensa"),
    ("royal-e", "royal_e"),
    ("longhorn-wild", "longhorn_wild"),
    ("buletti-soltempra", "buletti_soltempra"),
    ("longhorn-van", "longhorn_van"),
    ("longhorn-titan", "longhorn_titan"),
    ("royal-j", "royal_j"),
    ("romanov-r8", "romanov_r8"),
    ("car-ecu", "car_ecu_1"),
    ("car-turbo", "car_turbocharger_1"),
    ("car-cooling", "car_engine_cooling_1"),
    ("car-steering", "car_steering_rack_1"),
    ("car-rotor", "car_suspension_1"),
    ("car-cargo", "car_cargo_1"),
    ("car-trunk", "car_inventory_1"),
    ("car-radio", "car_police_radio_1"),
];

pub fn init(config_dir: &Path) {
    let _ = DIR.set(config_dir.join("game-art"));
}

pub fn dir() -> Option<&'static Path> {
    DIR.get().map(PathBuf::as_path)
}

/// How many times the pictures have been built since the app started.
pub fn generation() -> u64 {
    BUILT.load(Ordering::Acquire)
}

/// The item thumbnails, if they have been built.
pub fn templates() -> Option<Vec<u8>> {
    std::fs::read(dir()?.join("templates.bin")).ok()
}

/// Steam's own folder: from the registry, else where Steam installs by default.
fn steam_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    #[cfg(windows)]
    if let Some(p) = steam_path_from_registry() {
        out.push(p);
    }
    for p in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
        let p = PathBuf::from(p);
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

#[cfg(windows)]
fn steam_path_from_registry() -> Option<PathBuf> {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let mut buf = [0u16; 520];
    let mut len = (buf.len() * 2) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Valve\\Steam"), w!("SteamPath"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len)).ok().ok()? };
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    (n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

/// The folder holding the game's bundles, or `None` if the game cannot be found.
pub fn find_bundles() -> Option<PathBuf> {
    let log = crate::pc::player_log().and_then(|p| read_head(&p, 256 * 1024));
    locate::candidates(log.as_deref(), &steam_roots()).iter().find_map(|install| locate::bundles_of(install))
}

fn read_head(path: &Path, max: usize) -> Option<String> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(path).ok()?.take(max as u64).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// What the cache was built from: format, folder and each source file's size and time.
fn stamp(bundles: &Path) -> String {
    let mut s = format!("format {FORMAT}\n{}\n", bundles.display());
    let mut names: Vec<_> = std::fs::read_dir(bundles)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            (n.starts_with("scriptableobjects_assets_all") || n.starts_with("space-global_assets_all") || n.contains("fullspriteatlas")).then_some(e)
        })
        .collect();
    names.sort_by_key(|e| e.file_name());
    for e in names {
        if let Ok(m) = e.metadata() {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            s += &format!("{} {} {t}\n", e.file_name().to_string_lossy(), m.len());
        }
    }
    s
}

/// Builds the pictures if they are missing or the game has changed. Returns true when
/// it built them. Quiet when there is nothing to do; writes to the log otherwise.
pub fn refresh() -> bool {
    let Some(dir) = dir() else { return false };
    let Some(bundles) = find_bundles() else {
        if !dir.join("templates.bin").exists() {
            crate::log::line("Rob Run's install was not found, so item pictures cannot be read yet; collection highlights start once the game has run once");
        }
        return false;
    };
    let stamp = stamp(&bundles);
    if std::fs::read_to_string(dir.join("stamp.txt")).ok().as_deref() == Some(stamp.as_str()) && dir.join("templates.bin").exists() {
        return false;
    }
    let started = std::time::Instant::now();
    match build(&bundles, dir) {
        Ok(()) => {
            let _ = std::fs::write(dir.join("stamp.txt"), stamp);
            BUILT.fetch_add(1, Ordering::AcqRel);
            crate::log::line(&format!("read the game's pictures from {} in {} ms", bundles.display(), started.elapsed().as_millis()));
            true
        }
        Err(e) => {
            crate::log::line(&format!("could not read the game's pictures from {}: {e}", bundles.display()));
            false
        }
    }
}

fn build(bundles: &Path, dir: &Path) -> Result<(), String> {
    let ui = dir.join("ui");
    std::fs::create_dir_all(&ui).map_err(|e| e.to_string())?;
    let templates = icons::build_templates(bundles, rob_run_core::vision::CANONICAL_SLOT)?;
    write(&dir.join("templates.bin"), &templates)?;

    let ships = rob_run_core::jail::shipments();
    let arts = || ships.iter().map(|s| s.art.as_str()).filter(|a| !a.is_empty());
    let sprites: Vec<&str> = PAGE_ICONS.iter().chain(&JAIL_ICONS).map(|p| p.1).chain([TAX_ICON.1]).chain(arts()).collect();
    let items: Vec<&str> = TIMER_ICONS.iter().chain(&RAID_ICONS).chain(&JAIL_ICONS).map(|p| p.1).chain(arts()).collect();
    let found = icons::pictures(bundles, &sprites, &items)?;
    for (file, name) in TIMER_ICONS.iter().chain([&TAX_ICON]) {
        if let Some(icon) = found.get(*name) {
            write(&dir.join(format!("{file}.png")), &png(&icons::fit(icon, 64))?)?;
        }
    }
    for (file, name) in PAGE_ICONS.iter().chain(&RAID_ICONS).chain(&JAIL_ICONS) {
        if let Some(icon) = found.get(*name) {
            write(&ui.join(format!("{file}.png")), &png(&icons::fit(icon, 128))?)?;
        }
    }
    // One small picture per shipment for the shipments map, named ship-<id with dashes>.
    for s in ships {
        if let Some(icon) = found.get(s.art.as_str()) {
            write(&ui.join(format!("ship-{}.png", s.id.replace('_', "-"))), &png(&icons::fit(icon, 64))?)?;
        }
    }
    Ok(())
}

/// Writes through a temporary file, so a half-written picture is never read.
fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| format!("cannot save {}: {e}", path.display()))
}

fn png(icon: &icons::Icon) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut enc = ::png::Encoder::new(&mut out, icon.width as u32, icon.height as u32);
    enc.set_color(::png::ColorType::Rgba);
    enc.set_depth(::png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&icon.rgba).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())?;
    Ok(out)
}
