//! Follows the game's `Player.log` and turns new lines into events.
//!
//! The log is only ever read. Unity rewrites the file from the start on each
//! game launch, so a file that got shorter means a new session.
//!
//! The game writes `[Info] Use target: <name> via <Provider>` each time the
//! player uses something. Those lines carry no timestamp, so the caller
//! stamps the time when it reads them. They also do not say whether the
//! player loaded or collected, so an event only means "used".
//! Checked on a live game: the lines reach the file within a few seconds.
//!
//! Settlement tax: each cash pile taken from the collectors' van writes
//! `Use target: cash_loot_node_1 via TaxCashPileTargetProvider` (one line per pile,
//! seen in real logs on 2026-12-11 and 12). An earlier log had
//! `tax_point via TaxPointTargetProvider` once, for a visit to the van.
//!
//! Which settlement: every map load asks for a token for its room,
//! `[EOS] battle-42da4e4c - Requesting token for room.`, a few lines before `Init role`.
//! In real logs each settlement kept the same room id across game restarts and server
//! address changes, while every city load had a new one. So the id names a settlement.
//!
//! What tells loading from collecting (seen in a real log, 2026-12-10): cargo is
//! carried in the hands, so the game puts the held weapon away and takes it out
//! again. Right after a station use, `Item taken in hands` means the cargo was
//! put down on the station, and `Item removed from hands` means cargo was picked
//! up from it. With nothing held there is no such line and the use stays ambiguous.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameEvent {
    /// A grow table (`garden_bed`) was used: planted or harvested.
    GrowTableUsed,
    /// The reactor (`table_cargo_production_workbench_N_name`) was used.
    ReactorUsed,
    /// A freezer (`cargo_charge_workbench_lab_freezer_N_name`) was used.
    FreezerUsed,
    /// The Cargo Workbench (`skill_cargo_open_workbench_N_name` or `cargo_open_workbench_N_name`)
    /// was used. The Lab Table shares the provider but is not a timed station.
    WorkbenchUsed,
    /// A finished product was touched in a reactor slot (`cargo_soft_crystal_N_name via
    /// CargoProductionWorkbenchSlotTargetProvider`): the player is collecting.
    ReactorSlotUsed,
    /// Cargo in a Cargo Workbench slot was touched (`cargo_carparts_name via
    /// CargoOpenWorkbenchSlotTargetProvider`). Lab Table slots hold `cargo_hard_crystal_N_name`
    /// and do not count.
    WorkbenchSlotUsed,
    /// `Item taken in hands`: the held item is back out, so the hands just became free of cargo.
    HandsFreed,
    /// `Item removed from hands`: the held item was put away, as happens when cargo is picked up.
    HandsTaken,
    /// A cash pile was taken from the Debt Collectors' Van (`cash_loot_node_1 via
    /// TaxCashPileTargetProvider`): tax was waiting and was collected. No amount.
    TaxCollected,
    /// The van itself was used (`tax_point via TaxPointTargetProvider`). Seen once in an
    /// older log; it does not say whether there was anything to take.
    TaxPointUsed,
    /// The map being loaded has this room id (`[EOS] battle-<8 hex digits>`), stable per
    /// settlement. Comes just before `MapLoaded`.
    Room(u32),
    /// A map finished loading (`Init role: settler` for a settlement, `citizen` for the city).
    /// The log does not say which settlement, only that the player moved.
    MapLoaded,
}

/// Maps one log line to an event, or `None` for lines the app does not care about.
pub fn parse_line(line: &str) -> Option<GameEvent> {
    if let Some(rest) = line.split_once("[EOS] battle-").map(|p| p.1) {
        let hex = rest.get(..8)?;
        return u32::from_str_radix(hex, 16).ok().filter(|_| rest[8..].starts_with(' ')).map(GameEvent::Room);
    }
    if line.contains("Init role: ") {
        return Some(GameEvent::MapLoaded);
    }
    if line.contains("Item taken in hands: ") {
        return Some(GameEvent::HandsFreed);
    }
    if line.contains("Item removed from hands: ") {
        return Some(GameEvent::HandsTaken);
    }
    let rest = line.split_once("Use target: ")?.1;
    let (target, provider) = rest.split_once(" via ")?;
    match (target.trim(), provider.trim()) {
        ("garden_bed", _) => Some(GameEvent::GrowTableUsed),
        (_, "TaxCashPileTargetProvider") => Some(GameEvent::TaxCollected),
        ("tax_point", _) | (_, "TaxPointTargetProvider") => Some(GameEvent::TaxPointUsed),
        (t, "CargoChargeWorkbenchTargetProvider") if t.starts_with("cargo_charge_workbench_lab_freezer_") => Some(GameEvent::FreezerUsed),
        (t, "CargoProductionWorkbenchTargetProvider") if t.starts_with("table_cargo_production_workbench_") => Some(GameEvent::ReactorUsed),
        (t, "CargoOpenWorkbenchTargetProvider") if t.contains("cargo_open_workbench_") && !t.contains("lab_table") => Some(GameEvent::WorkbenchUsed),
        (_, "CargoProductionWorkbenchSlotTargetProvider") => Some(GameEvent::ReactorSlotUsed),
        (t, "CargoOpenWorkbenchSlotTargetProvider") if !t.starts_with("cargo_hard_crystal_") => Some(GameEvent::WorkbenchSlotUsed),
        _ => None,
    }
}

/// Reads the time from a stamp line such as `[2026-12-10 16:58:52.967] [5798410]`, which
/// the game writes on its own line before each entry. The result is milliseconds since
/// 1970 as if the stamp were UTC; the game writes local time, see `zone_offset_ms`.
pub fn parse_stamp(line: &str) -> Option<u64> {
    let b = line.as_bytes();
    if b.len() < 25 || b[0] != b'[' || b[5] != b'-' || b[8] != b'-' || b[11] != b' ' || b[14] != b':' || b[17] != b':' || b[20] != b'.' || b[24] != b']' {
        return None;
    }
    let num = |from: usize, to: usize| line.get(from..to)?.parse::<u64>().ok();
    let (y, mo, d) = (num(1, 5)?, num(6, 8)?, num(9, 11)?);
    let (h, mi, sec, ms) = (num(12, 14)?, num(15, 17)?, num(18, 20)?, num(21, 24)?);
    if y < 1970 || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    // Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2 / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = (era * 146_097 + doe).checked_sub(719_468)?;
    Some((((days * 24 + h) * 60 + mi) * 60 + sec) * 1000 + ms)
}

/// The events in a stretch of log, each with the stamp that came before it (as read by
/// `parse_stamp`). Events before the first stamp are dropped.
pub fn stamped_events<S: AsRef<str>>(lines: &[S]) -> Vec<(u64, GameEvent)> {
    let mut stamp = None;
    let mut out = Vec::new();
    for line in lines {
        let line = line.as_ref();
        if let Some(t) = parse_stamp(line) {
            stamp = Some(t);
        } else if let (Some(t), Some(e)) = (stamp, parse_line(line)) {
            out.push((t, e));
        }
    }
    out
}

/// How far the log's local-time stamps are ahead of UTC, in milliseconds, worked out
/// from the newest stamp and the time the file was last written (the two are moments
/// apart). Time zones are whole quarter hours, so the difference is rounded to one.
pub fn zone_offset_ms(newest_stamp_ms: u64, file_written_ms: u64) -> i64 {
    const QUARTER: i64 = 15 * 60 * 1000;
    let diff = newest_stamp_ms as i64 - file_written_ms as i64;
    (diff + QUARTER / 2).div_euclid(QUARTER) * QUARTER
}

/// Incremental reader for a log file that another program keeps appending to.
#[derive(Debug)]
pub struct LogTail {
    path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
}

impl LogTail {
    /// Starts at the current end of the file, so old lines are not replayed.
    pub fn from_end(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref().to_path_buf();
        let offset = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self { path, offset, partial: Vec::new() }
    }

    pub fn from_start(path: impl AsRef<Path>) -> Self {
        Self { path: path.as_ref().to_path_buf(), offset: 0, partial: Vec::new() }
    }

    /// Continues from a byte offset, for a caller that has already read the file up to there.
    pub fn from_offset(path: impl AsRef<Path>, offset: u64) -> Self {
        Self { path: path.as_ref().to_path_buf(), offset, partial: Vec::new() }
    }

    /// Returns the complete lines written since the last call. A missing file yields no lines.
    pub fn read_new_lines(&mut self) -> io::Result<Vec<String>> {
        let mut f = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.offset = 0;
                self.partial.clear();
                return Ok(Vec::new());
            }
            Err(e) => return Err(e),
        };
        let len = f.metadata()?.len();
        if len < self.offset {
            // Truncated: the game started a new log.
            self.offset = 0;
            self.partial.clear();
        }
        if len == self.offset {
            return Ok(Vec::new());
        }
        f.seek(SeekFrom::Start(self.offset))?;
        let mut buf = Vec::with_capacity((len - self.offset) as usize);
        f.take(len - self.offset).read_to_end(&mut buf)?;
        self.offset += buf.len() as u64;
        self.partial.extend_from_slice(&buf);

        // Split in one pass and remove the used bytes once at the end: taking lines off the
        // front one at a time moves the rest of the buffer each time, which took seconds
        // on a whole day's log.
        let mut lines = Vec::new();
        let mut start = 0;
        while let Some(len) = self.partial[start..].iter().position(|&b| b == b'\n') {
            let line = String::from_utf8_lossy(&self.partial[start..start + len]);
            lines.push(line.trim_end_matches('\r').to_string());
            start += len + 1;
        }
        self.partial.drain(..start);
        Ok(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("rrh-{}-{}.log", name, std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn recognises_grow_reactor_and_freezer_lines() {
        let p = parse_line;
        assert_eq!(p("[Info] Use target: garden_bed via CargoChargeWorkbenchTargetProvider"), Some(GameEvent::GrowTableUsed));
        assert_eq!(p("[Info] Use target: cargo_charge_workbench_lab_freezer_2_name via CargoChargeWorkbenchTargetProvider"), Some(GameEvent::FreezerUsed));
        assert_eq!(p("[Info] Use target: table_cargo_production_workbench_3_name via CargoProductionWorkbenchTargetProvider\r"), Some(GameEvent::ReactorUsed));
        // Taking a crystal out of a slot, the lab table and unrelated lines are not timer events.
        assert_eq!(p("[Info] Use target: cargo_soft_crystal_1_name via CargoProductionWorkbenchSlotTargetProvider"), Some(GameEvent::ReactorSlotUsed));
        assert_eq!(p("[Info] Use target: cargo_hard_crystal_2_name via CargoOpenWorkbenchSlotTargetProvider"), None);
        assert_eq!(p("[Info] Use target: cargo_soft_crystal_1_name via CargoTargetProvider"), None);
        assert_eq!(p("[Info] Item taken in hands: rc556_m2"), Some(GameEvent::HandsFreed));
        assert_eq!(p("[Info] Item removed from hands: rc556_m2"), Some(GameEvent::HandsTaken));
        assert_eq!(p("[Info] Use target: cargo_open_workbench_lab_table_1_name via CargoOpenWorkbenchTargetProvider"), None);
        assert_eq!(p("[Info] Use target: skill_cargo_open_workbench_0_name via CargoOpenWorkbenchTargetProvider"), Some(GameEvent::WorkbenchUsed));
        assert_eq!(p("[Info] Use target: cargo_open_workbench_1_name via CargoOpenWorkbenchTargetProvider"), Some(GameEvent::WorkbenchUsed));
        assert_eq!(p("[Info] Use target: cargo_carparts_name via CargoOpenWorkbenchSlotTargetProvider"), Some(GameEvent::WorkbenchSlotUsed));
        assert_eq!(p("[Info] Use target: tax_point via TaxPointTargetProvider"), Some(GameEvent::TaxPointUsed));
        assert_eq!(p("[Info] Use target: cash_loot_node_1 via TaxCashPileTargetProvider"), Some(GameEvent::TaxCollected));
        // Selling at the Black Market uses a cash pile too, with another provider.
        assert_eq!(p("[Info] Use target: cash_loot_node_1 via BuyerCashLootPointTargetProvider"), None);
        assert_eq!(p("[EOS] battle-42da4e4c - Requesting token for room."), Some(GameEvent::Room(0x42da4e4c)));
        assert_eq!(p("[EOS] battle-a780e7e4 - Requesting token for room.\r"), Some(GameEvent::Room(0xa780e7e4)));
        assert_eq!(p("[EOS] battle-zz - Requesting token for room."), None);
        assert_eq!(p("[Info] Init role: settler"), Some(GameEvent::MapLoaded));
        assert_eq!(p("[Info] Init role: citizen"), Some(GameEvent::MapLoaded));
        assert_eq!(p("[Network] ConnectUpdater.PeerConnect complete id=battle"), None);
        assert_eq!(p(""), None);
    }

    #[test]
    fn reads_stamps_and_pairs_them_with_events() {
        assert_eq!(parse_stamp("[1970-01-02 00:00:01.500] [12]"), Some(86_401_500));
        // 2026-12-10 16:58:52.967 as if UTC.
        assert_eq!(parse_stamp("[2026-12-10 16:58:52.967] [5798410]"), Some(1_796_921_932_967));
        assert_eq!(parse_stamp("[2024-02-29 00:00:00.000] [1]"), Some(1_709_164_800_000));
        assert_eq!(parse_stamp("[Info] Init role: settler"), None);
        assert_eq!(parse_stamp("[2026-13-10 16:58:52.967] [1]"), None);
        assert_eq!(parse_stamp(""), None);

        let lines = [
            "[Info] Use target: garden_bed via CargoChargeWorkbenchTargetProvider",
            "[2026-12-10 16:58:52.625] [1]",
            "[Info] Use target: skill_cargo_open_workbench_0_name via CargoOpenWorkbenchTargetProvider",
            "Utils.CustomLoggers.Logger:Log(String, ValueTuple`2[])",
            "[2026-12-10 16:58:52.665] [2]",
            "[Info] Item taken in hands: kl545_m1",
        ];
        assert_eq!(
            stamped_events(&lines),
            vec![(1_796_921_932_625, GameEvent::WorkbenchUsed), (1_796_921_932_665, GameEvent::HandsFreed)]
        );
    }

    #[test]
    fn works_out_the_time_zone_from_the_file_time() {
        const H: i64 = 3_600_000;
        // Stamp says 16:58:52 local; the file was written at 21:58:55 UTC: five hours behind.
        assert_eq!(zone_offset_ms(1_796_921_932_000, 1_796_939_935_000), -5 * H);
        assert_eq!(zone_offset_ms(1_796_921_932_000, 1_796_921_933_000), 0);
        // India, five and a half hours ahead, with the file written a minute later.
        assert_eq!(zone_offset_ms(1_796_921_932_000, (1_796_921_932_000 - 5 * H - H / 2 + 60_000) as u64), 5 * H + H / 2);
    }

    #[test]
    fn yields_only_complete_new_lines() {
        let p = temp("tail");
        std::fs::write(&p, "old line\n").unwrap();
        let mut t = LogTail::from_end(&p);
        assert!(t.read_new_lines().unwrap().is_empty());
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        write!(f, "first\r\nsec").unwrap();
        assert_eq!(t.read_new_lines().unwrap(), vec!["first"]);
        writeln!(f, "ond").unwrap();
        assert_eq!(t.read_new_lines().unwrap(), vec!["second"]);
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn reads_a_whole_days_log_quickly() {
        let p = temp("big");
        let line = "Game.Battle.Logs.TargetLogUpdater:Update() some ordinary line of log text\r\n";
        std::fs::write(&p, line.repeat(120_000)).unwrap();
        let started = std::time::Instant::now();
        let lines = LogTail::from_start(&p).read_new_lines().unwrap();
        assert_eq!(lines.len(), 120_000);
        assert_eq!(lines[119_999], line.trim_end());
        assert!(started.elapsed().as_secs() < 2, "took {:?}", started.elapsed());
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn restarts_when_the_game_rewrites_the_log() {
        let p = temp("trunc");
        std::fs::write(&p, "a long first session line\n").unwrap();
        let mut t = LogTail::from_end(&p);
        std::fs::write(&p, "new\n").unwrap();
        assert_eq!(t.read_new_lines().unwrap(), vec!["new"]);
        std::fs::remove_file(&p).unwrap();
        assert!(t.read_new_lines().unwrap().is_empty());
    }
}
