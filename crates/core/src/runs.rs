//! The run log: turns the game's `Player.log` into a list of city runs.
//!
//! Checked against real logs (December 2026):
//!
//! * Every log entry is preceded by a line `[2026-12-10 09:37:57.305] [frame]`
//!   in the PC's local time. Times in this module are that local time as
//!   milliseconds since 1970 ("log time"), with no time zone applied, so a
//!   whole log can be replayed after the fact and still give the right times.
//! * `[Info] Init role: citizen` is a city map load, `settler` a settlement.
//! * `[Info] Role changed: citizen -> robber` turns a city visit into a run.
//! * `[Info] Change state: ... -> ArrestFinished` is an arrest and
//!   `... -> Dead` a death (`KnockedOut -> Idle` is a revive, not a death).
//! * `[Network] NetworkStep - Changed on "<step>".` with any step other than
//!   `InBattle` means the player left the map. That is when a run ends.
//! * `WaitStartMainMenuInput` (back at the main menu) and `[Info] Game.Quit`
//!   end a run without telling whether the loot got out.
//! * `Initialize engine version: ...` is near the top of every new log: the
//!   game was started, so a new session begins.
//!
//! Crates (checked on the same logs):
//!
//! * Picking a crate up is `[Info] Use target: cargo_minimarket_name via
//!   CargoTargetProvider` (or `BuildingCargoTargetProvider`). Taking one out of
//!   a car trunk is not named.
//! * Using the Cargo Workbench is `Use target: skill_cargo_open_workbench_0_name
//!   via CargoOpenWorkbenchTargetProvider`. When `Item taken in hands: <weapon>`
//!   follows within a moment, the crate was put down: a crate is being cracked.
//! * Touching a crate on the workbench is `Use target: cargo_carparts_name via
//!   CargoOpenWorkbenchSlotTargetProvider`, which names a crate whose type was
//!   not known when it was put down.
//!
//! The log has no money figures. The value of a run comes from the bag total
//! the game prints in the inventory header, read off the screen by the app
//! and passed in with [`Tracker::on_bag_reading`].

use crate::gamelog::{parse_line, GameEvent};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Left the city for a settlement without being arrested or killed.
    Escaped,
    Arrested,
    Killed,
    /// The game closed or dropped to the main menu mid-run, so the result is unknown.
    Left,
}

/// One city run: a city visit in which the player became a robber.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// When the city finished loading. Also the run's identity.
    pub entered_ms: u64,
    /// When the player became a robber.
    pub robber_ms: u64,
    pub ended_ms: u64,
    pub outcome: Outcome,
    /// Bag total going in: the last reading before the city loaded, else the first one inside.
    #[serde(default)]
    pub bag_in: Option<u64>,
    /// Bag total coming out: the last reading before the run ended, or for an
    /// escape the first reading back in the settlement if that is higher.
    #[serde(default)]
    pub bag_out: Option<u64>,
}

impl Run {
    pub fn secs(&self) -> u64 {
        self.ended_ms.saturating_sub(self.entered_ms) / 1000
    }

    /// What the run added to the bag: extracted on an escape, lost on an arrest or
    /// death. `None` when the bag was not seen both before and during the run.
    pub fn value(&self) -> Option<u64> {
        Some(self.bag_out?.saturating_sub(self.bag_in?))
    }

    pub fn survived(&self) -> bool {
        self.outcome == Outcome::Escaped
    }
}

/// What one log line means for the run log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunEvent {
    /// A timestamp line: the time of the entry that follows.
    Time(u64),
    CityLoaded,
    /// A settlement, the prison or any other map that is not the city.
    OtherMapLoaded,
    BecameRobber,
    Arrested,
    Died,
    /// The player left the current map.
    LeftMap,
    /// Back at the main menu.
    MainMenu,
    Quit,
    /// The game started: the first lines of a fresh log.
    Launched,
}

/// Parses `[2026-12-10 09:37:57.305] [362134]` into log time.
pub fn parse_time(line: &str) -> Option<u64> {
    let b = line.as_bytes();
    if b.len() < 25 || b[0] != b'[' || b[5] != b'-' || b[8] != b'-' || b[11] != b' ' || b[14] != b':' || b[17] != b':' || b[20] != b'.' || b[24] != b']' {
        return None;
    }
    let n = |from: usize, to: usize| line.get(from..to)?.parse::<u64>().ok();
    let (y, mo, d) = (n(1, 5)?, n(6, 8)?, n(9, 11)?);
    let (h, mi, s, ms) = (n(12, 14)?, n(15, 17)?, n(18, 20)?, n(21, 24)?);
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    // Days since 1970-01-01 (Howard Hinnant's civil-date algorithm).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2 / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((((days * 24 + h) * 60 + mi) * 60 + s) * 1000 + ms)
}

pub fn parse_run_line(line: &str) -> Option<RunEvent> {
    if line.starts_with("Initialize engine version: ") {
        return Some(RunEvent::Launched);
    }
    if line.starts_with("[20") {
        return parse_time(line).map(RunEvent::Time);
    }
    if let Some(rest) = line.strip_prefix("[Info] ") {
        if let Some(role) = rest.strip_prefix("Init role: ") {
            return Some(if role.trim() == "citizen" { RunEvent::CityLoaded } else { RunEvent::OtherMapLoaded });
        }
        if let Some(change) = rest.strip_prefix("Role changed: ") {
            return (change.trim() == "citizen -> robber").then_some(RunEvent::BecameRobber);
        }
        if let Some(change) = rest.strip_prefix("Change state: ") {
            return match change.trim().rsplit_once("-> ")?.1 {
                "ArrestFinished" => Some(RunEvent::Arrested),
                "Dead" => Some(RunEvent::Died),
                _ => None,
            };
        }
        return (rest.trim() == "Game.Quit").then_some(RunEvent::Quit);
    }
    let step = line.strip_prefix("[Network] NetworkStep - Changed on \"")?.split('"').next()?;
    match step {
        "InBattle" => None,
        "WaitStartMainMenuInput" => Some(RunEvent::MainMenu),
        _ => Some(RunEvent::LeftMap),
    }
}

#[derive(Debug, Clone, Copy)]
struct Visit {
    entered_ms: u64,
    robber_ms: Option<u64>,
    /// Set by an arrest or a death; an arrest wins over an earlier death.
    outcome: Option<Outcome>,
    bag_in: Option<u64>,
    bag_out: Option<u64>,
}

/// A crate put on the Cargo Workbench to be cracked open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crack {
    /// When it was put down. Also its identity.
    pub at_ms: u64,
    /// The game's name for the crate, such as `cargo_minimarket_name`. `None`
    /// until the log names it (a crate taken from a car trunk is not named
    /// until it is touched on the workbench).
    pub kind: Option<String>,
    /// True once the crate was touched on the workbench again after it was put down.
    #[serde(default)]
    pub touched: bool,
}

/// A readable name for a crate type: `cargo_weapon_box_1_name` becomes "Weapon box".
pub fn crate_label(kind: &str) -> String {
    match kind.trim_end_matches("_name") {
        "cargo_minimarket" => "Minimarket".into(),
        "cargo_carparts" => "Car parts".into(),
        "cargo_equip" => "Equipment".into(),
        "bank_cargo_cashbag" => "Bank cash bag".into(),
        "reagent_cargo" => "Reagents".into(),
        other => {
            let words: Vec<&str> = other.split('_').filter(|w| !w.is_empty() && *w != "cargo" && !w.bytes().all(|b| b.is_ascii_digit())).collect();
            let text = words.join(" ");
            let mut chars = text.chars();
            chars.next().map_or_else(|| "Crate".into(), |c| c.to_uppercase().chain(chars).collect())
        }
    }
}

/// The crate type a `Use target` line names, when the target is a crate rather than
/// lab cargo (crystals, bushes) or a collection reward.
fn crate_kind(target: &str) -> Option<&str> {
    let lab = ["cargo_soft_crystal_", "cargo_hard_crystal_", "cargo_bush_", "collection_reward_cargo_"];
    (target.contains("cargo") && !lab.iter().any(|p| target.starts_with(p))).then_some(target)
}

/// A hands line this soon after a workbench use belongs to it.
const HANDS_AFTER_USE_MS: u64 = 2500;

/// Uses of the same kind closer together than this count as one harvest or one load.
const BURST_MS: u64 = 3 * 60 * 1000;

/// What happened in one game session (from the game starting to it closing).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Log time of the first and last entries seen.
    pub started_ms: Option<u64>,
    pub last_ms: u64,
    pub runs: Vec<Run>,
    /// Grow room harvests: bursts of grow table use.
    pub harvests: u32,
    /// Times a freezer was used (loading and collecting both count; the log cannot tell them apart).
    pub freezer_uses: u32,
    pub reactor_uses: u32,
    /// Collection reward crates picked up (`collection_reward_cargo_N_name`).
    pub crates: u32,
    /// Crates put on the Cargo Workbench, oldest first.
    pub cracks: Vec<Crack>,
    #[serde(skip)]
    last_grow_ms: Option<u64>,
}

impl Session {
    pub fn played_secs(&self) -> u64 {
        self.started_ms.map_or(0, |s| self.last_ms.saturating_sub(s) / 1000)
    }

    /// True when the session has anything worth a recap.
    pub fn has_activity(&self) -> bool {
        !self.runs.is_empty() || !self.cracks.is_empty() || self.harvests + self.freezer_uses + self.reactor_uses + self.crates > 0
    }
}

/// Follows the log line by line and reports runs as they finish.
#[derive(Debug, Default)]
pub struct Tracker {
    now_ms: u64,
    visit: Option<Visit>,
    /// A robber who left the city without an arrest or death. Where they land decides the outcome.
    pending: Option<Run>,
    /// The last escape, still waiting for a first look at the bag back in the settlement.
    last_escape: Option<Run>,
    /// The latest bag reading taken outside a city visit since the previous one ended.
    bag_outside: Option<u64>,
    /// The crate the player last picked up and may still be carrying.
    carrying: Option<String>,
    /// When the Cargo Workbench was last used, while the hands line that explains the use is awaited.
    bench_used_ms: Option<u64>,
    pub session: Session,
}

impl Tracker {
    /// Feeds one log line. Returns a run when this line finished one.
    pub fn on_line(&mut self, line: &str) -> Option<Run> {
        if let Some(event) = parse_run_line(line) {
            return self.on_event(event);
        }
        if let Some(rest) = line.strip_prefix("[Info] Item taken in hands: ") {
            // The weapon is back out: whatever was carried has been put down.
            let _ = rest;
            let carried = self.carrying.take();
            if self.bench_used_ms.take().is_some_and(|t| self.now_ms.saturating_sub(t) <= HANDS_AFTER_USE_MS) {
                self.session.cracks.push(Crack { at_ms: self.now_ms, kind: carried, touched: false });
            }
            return None;
        }
        if let Some((target, provider)) = line.strip_prefix("[Info] Use target: ").and_then(|r| r.split_once(" via ")) {
            match (crate_kind(target.trim()), provider.trim()) {
                (Some(kind), "CargoTargetProvider" | "BuildingCargoTargetProvider") => self.carrying = Some(kind.to_string()),
                (Some(kind), "CargoOpenWorkbenchSlotTargetProvider") => self.touch_crate(kind),
                _ => {}
            }
        }
        match parse_line(line) {
            Some(GameEvent::WorkbenchUsed) => self.bench_used_ms = Some(self.now_ms),
            Some(GameEvent::GrowTableUsed) => {
                if self.session.last_grow_ms.is_none_or(|t| self.now_ms.saturating_sub(t) > BURST_MS) {
                    self.session.harvests += 1;
                }
                self.session.last_grow_ms = Some(self.now_ms);
            }
            Some(GameEvent::FreezerUsed) => self.session.freezer_uses += 1,
            Some(GameEvent::ReactorUsed) => self.session.reactor_uses += 1,
            _ => {
                if line.starts_with("[Info] Use target: collection_reward_cargo_") {
                    self.session.crates += 1;
                }
            }
        }
        None
    }

    pub fn on_event(&mut self, event: RunEvent) -> Option<Run> {
        match event {
            RunEvent::Time(ms) => {
                self.now_ms = ms;
                self.session.started_ms.get_or_insert(ms);
                self.session.last_ms = ms;
                None
            }
            RunEvent::CityLoaded => {
                let done = self.end_visit(None).or_else(|| self.resolve_pending(Outcome::Escaped));
                self.last_escape = None;
                self.visit = Some(Visit { entered_ms: self.now_ms, robber_ms: None, outcome: None, bag_in: self.bag_outside.take(), bag_out: None });
                done
            }
            RunEvent::OtherMapLoaded => self.end_visit(None).or_else(|| self.resolve_pending(Outcome::Escaped)),
            RunEvent::BecameRobber => {
                if let Some(v) = self.visit.as_mut() {
                    v.robber_ms.get_or_insert(self.now_ms);
                }
                None
            }
            RunEvent::Arrested => {
                if let Some(v) = self.visit.as_mut().filter(|v| v.robber_ms.is_some()) {
                    v.outcome = Some(Outcome::Arrested);
                }
                None
            }
            RunEvent::Died => {
                if let Some(v) = self.visit.as_mut().filter(|v| v.robber_ms.is_some()) {
                    v.outcome.get_or_insert(Outcome::Killed);
                }
                None
            }
            RunEvent::LeftMap => self.end_visit(None),
            RunEvent::MainMenu | RunEvent::Quit => self.end_visit(Some(Outcome::Left)).or_else(|| self.resolve_pending(Outcome::Left)),
            RunEvent::Launched => self.end_session(),
        }
    }

    /// The game started a new log, or closed without saying so: finish what is open
    /// and start a fresh session. Returns a run that was still open.
    pub fn end_session(&mut self) -> Option<Run> {
        let done = self.end_visit(Some(Outcome::Left)).or_else(|| self.resolve_pending(Outcome::Left));
        *self = Tracker::default();
        done
    }

    /// True while the player is in the city.
    pub fn in_city(&self) -> bool {
        self.visit.is_some()
    }

    /// A bag total was read off the screen just now. Returns a run whose value this
    /// reading completed: the first look at the bag after an escape.
    pub fn on_bag_reading(&mut self, value: u64) -> Option<Run> {
        if let Some(v) = self.visit.as_mut() {
            // After an arrest or death the bag is already empty; that is not the run's value.
            if v.outcome.is_none() {
                v.bag_in.get_or_insert(value);
                v.bag_out = Some(value);
            }
            return None;
        }
        self.bag_outside = Some(value);
        let mut run = self.last_escape.take().or_else(|| {
            // Still between maps: the reading belongs to the run that is waiting for its outcome.
            let p = self.pending.as_mut()?;
            p.bag_in.get_or_insert(value);
            p.bag_out = Some(p.bag_out.map_or(value, |b| b.max(value)));
            None
        })?;
        run.bag_in.get_or_insert(value);
        run.bag_out = Some(run.bag_out.map_or(value, |b| b.max(value)));
        if let Some(r) = self.session.runs.iter_mut().find(|r| r.entered_ms == run.entered_ms) {
            *r = run;
        }
        Some(run)
    }

    /// A crate on the workbench was touched: it is one put down earlier. Prefer one
    /// already known to be of this type, else name the oldest one still unnamed.
    fn touch_crate(&mut self, kind: &str) {
        let cracks = &mut self.session.cracks;
        let found = cracks.iter().position(|c| !c.touched && c.kind.as_deref() == Some(kind)).or_else(|| cracks.iter().position(|c| !c.touched && c.kind.is_none()));
        if let Some(c) = found.map(|i| &mut cracks[i]) {
            c.kind = Some(kind.to_string());
            c.touched = true;
        }
    }

    fn end_visit(&mut self, fallback: Option<Outcome>) -> Option<Run> {
        let v = self.visit.take()?;
        let run = Run { entered_ms: v.entered_ms, robber_ms: v.robber_ms?, ended_ms: self.now_ms, outcome: Outcome::Left, bag_in: v.bag_in, bag_out: v.bag_out };
        match v.outcome.or(fallback) {
            Some(outcome) => Some(self.finish(Run { outcome, ..run })),
            None => {
                self.pending = Some(run);
                None
            }
        }
    }

    fn resolve_pending(&mut self, outcome: Outcome) -> Option<Run> {
        let run = Run { outcome, ..self.pending.take()? };
        Some(self.finish(run))
    }

    fn finish(&mut self, run: Run) -> Run {
        self.session.runs.push(run);
        self.last_escape = (run.outcome == Outcome::Escaped).then_some(run);
        run
    }
}

/// Totals over a list of runs.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct RunStats {
    pub runs: u32,
    pub escaped: u32,
    pub arrested: u32,
    pub killed: u32,
    /// Escapes as a share of runs with a known result, 0 to 100. `None` with no such runs.
    pub survival_pct: Option<u32>,
    pub avg_secs: u64,
    /// Longest row of escapes.
    pub best_streak: u32,
    /// Sum of known values of escaped runs, and of arrested or killed runs.
    pub extracted: u64,
    pub lost: u64,
}

pub fn stats(runs: &[Run]) -> RunStats {
    let mut s = RunStats { runs: runs.len() as u32, ..RunStats::default() };
    let (mut streak, mut secs) = (0u32, 0u64);
    for r in runs {
        secs += r.secs();
        match r.outcome {
            Outcome::Escaped => {
                s.escaped += 1;
                streak += 1;
                s.best_streak = s.best_streak.max(streak);
                s.extracted += r.value().unwrap_or(0);
            }
            Outcome::Arrested | Outcome::Killed => {
                if r.outcome == Outcome::Arrested {
                    s.arrested += 1;
                } else {
                    s.killed += 1;
                }
                streak = 0;
                s.lost += r.value().unwrap_or(0);
            }
            Outcome::Left => {}
        }
    }
    let known = s.escaped + s.arrested + s.killed;
    s.survival_pct = (known > 0).then(|| (100.0 * f64::from(s.escaped) / f64::from(known)).round() as u32);
    s.avg_secs = if runs.is_empty() { 0 } else { secs / runs.len() as u64 };
    s
}

/// The saved run history, oldest first.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RunHistory {
    pub runs: Vec<Run>,
    /// The last session that ended while the app was watching, for the recap.
    pub last_session: Option<Session>,
    /// Crates put on the Cargo Workbench, oldest first.
    pub cracks: Vec<Crack>,
}

pub const MAX_RUNS: usize = 1000;
pub const MAX_CRACKS: usize = 500;

impl RunHistory {
    /// Adds crates, or updates the copies already stored (a crate's type can become
    /// known after it was put down). Returns true if anything changed.
    pub fn merge_cracks(&mut self, cracks: &[Crack]) -> bool {
        let mut changed = false;
        for c in cracks {
            match self.cracks.binary_search_by_key(&c.at_ms, |x| x.at_ms) {
                Ok(i) if self.cracks[i] == *c => {}
                Ok(i) => {
                    self.cracks[i] = c.clone();
                    changed = true;
                }
                Err(i) => {
                    self.cracks.insert(i, c.clone());
                    changed = true;
                }
            }
        }
        let extra = self.cracks.len().saturating_sub(MAX_CRACKS);
        self.cracks.drain(..extra);
        changed
    }

    /// Adds a run, or replaces the copy already stored (the log is replayed on
    /// every start, and a run's value can arrive after the run). A replayed run
    /// never wipes bag values recorded live. Returns true if anything changed.
    pub fn upsert(&mut self, mut run: Run) -> bool {
        match self.runs.binary_search_by_key(&run.entered_ms, |r| r.entered_ms) {
            Ok(i) => {
                run.bag_in = run.bag_in.or(self.runs[i].bag_in);
                run.bag_out = run.bag_out.or(self.runs[i].bag_out);
                let changed = self.runs[i] != run;
                self.runs[i] = run;
                changed
            }
            Err(i) => {
                self.runs.insert(i, run);
                if self.runs.len() > MAX_RUNS {
                    self.runs.remove(0);
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_796_894_137_478; // 2026-12-10 09:15:37.478

    fn feed(t: &mut Tracker, at_s: u64, line: &str) -> Option<Run> {
        t.on_event(RunEvent::Time(T0 + at_s * 1000));
        t.on_line(line)
    }

    const CITY: &str = "[Info] Init role: citizen";
    const HOME: &str = "[Info] Init role: settler";
    const ROBBER: &str = "[Info] Role changed: citizen -> robber";
    const LEAVE: &str = "[Network] NetworkStep - Changed on \"InRealmNotInBattle\".";

    #[test]
    fn reads_log_timestamps_as_local_time() {
        assert_eq!(parse_time("[2026-12-10 09:15:37.478] [0]"), Some(T0));
        assert_eq!(parse_time("[1970-01-01 00:00:00.001] [5]"), Some(1));
        assert_eq!(parse_time("[2024-02-29 23:59:59.999] [1]"), Some(1_709_251_199_999));
        assert_eq!(parse_time("[Info] Init role: citizen"), None);
        assert_eq!(parse_time("[2026-13-10 09:15:37.478] [0]"), None);
        assert_eq!(parse_run_line("[2026-12-10 09:15:37.478] [0]"), Some(RunEvent::Time(T0)));
    }

    #[test]
    fn recognises_the_lines_that_shape_a_run() {
        let p = parse_run_line;
        assert_eq!(p(CITY), Some(RunEvent::CityLoaded));
        assert_eq!(p(HOME), Some(RunEvent::OtherMapLoaded));
        assert_eq!(p("[Info] Init role: prisoner"), Some(RunEvent::OtherMapLoaded));
        assert_eq!(p(ROBBER), Some(RunEvent::BecameRobber));
        assert_eq!(p("[Info] Role changed: citizen -> cop"), None);
        assert_eq!(p("[Info] Change state: Idle -> ArrestFinished"), Some(RunEvent::Arrested));
        assert_eq!(p("[Info] Change state: KnockedOut -> Dead"), Some(RunEvent::Died));
        assert_eq!(p("[Info] Change state: KnockedOut -> Idle"), None);
        assert_eq!(p("[Info] Change state: Dead -> Idle"), None);
        assert_eq!(p(LEAVE), Some(RunEvent::LeftMap));
        assert_eq!(p("[Network] NetworkStep - Changed on \"JoinSettlement\"."), Some(RunEvent::LeftMap));
        assert_eq!(p("[Network] NetworkStep - Changed on \"InBattle\"."), None);
        assert_eq!(p("[Network] NetworkStep - Changed on \"WaitStartMainMenuInput\"."), Some(RunEvent::MainMenu));
        assert_eq!(p("[Info] Game.Quit"), Some(RunEvent::Quit));
        assert_eq!(p("Game.Network.NetworkStateUpdater:ChangeCurrentStep(NetworkStep)"), None);
    }

    #[test]
    fn an_escape_is_known_once_the_settlement_loads() {
        let mut t = Tracker::default();
        assert_eq!(feed(&mut t, 0, CITY), None);
        assert!(t.in_city());
        assert_eq!(feed(&mut t, 30, ROBBER), None);
        assert_eq!(feed(&mut t, 80, LEAVE), None, "outcome not known yet");
        assert!(!t.in_city());
        let run = feed(&mut t, 120, HOME).unwrap();
        assert_eq!(run.outcome, Outcome::Escaped);
        assert_eq!((run.entered_ms, run.robber_ms, run.ended_ms), (T0, T0 + 30_000, T0 + 80_000));
        assert_eq!(run.secs(), 80, "a run ends when the player leaves the city, not when the next map loads");
        assert_eq!(t.session.runs, vec![run]);
    }

    #[test]
    fn a_city_visit_without_a_crime_is_not_a_run() {
        let mut t = Tracker::default();
        feed(&mut t, 0, CITY);
        // Dying as a citizen and loading straight back into the city, as seen in the real log.
        feed(&mut t, 60, "[Info] Change state: KnockedOut -> Dead");
        assert_eq!(feed(&mut t, 70, LEAVE), None);
        assert_eq!(feed(&mut t, 75, CITY), None);
        assert_eq!(feed(&mut t, 200, LEAVE), None);
        assert_eq!(feed(&mut t, 210, HOME), None);
        assert!(t.session.runs.is_empty());
    }

    #[test]
    fn arrest_beats_death_and_a_revive_is_not_a_death() {
        let mut t = Tracker::default();
        feed(&mut t, 0, CITY);
        feed(&mut t, 10, ROBBER);
        feed(&mut t, 20, "[Info] Change state: Idle -> KnockedOut");
        feed(&mut t, 25, "[Info] Change state: KnockedOut -> Idle");
        feed(&mut t, 30, "[Info] Change state: Idle -> ArrestFinished");
        let run = feed(&mut t, 33, LEAVE).unwrap();
        assert_eq!(run.outcome, Outcome::Arrested);
        assert_eq!(feed(&mut t, 33, "[Network] NetworkStep - Changed on \"JoinSettlement\"."), None);
        assert_eq!(feed(&mut t, 40, HOME), None, "the run is reported once");

        feed(&mut t, 100, CITY);
        feed(&mut t, 110, ROBBER);
        feed(&mut t, 120, "[Info] Change state: KnockedOut -> Dead");
        assert_eq!(feed(&mut t, 130, LEAVE).unwrap().outcome, Outcome::Killed);

        feed(&mut t, 200, CITY);
        feed(&mut t, 210, ROBBER);
        feed(&mut t, 220, "[Info] Change state: KnockedOut -> Dead");
        feed(&mut t, 230, "[Info] Change state: Dead -> Idle");
        feed(&mut t, 240, "[Info] Change state: Idle -> ArrestFinished");
        assert_eq!(feed(&mut t, 250, LEAVE).unwrap().outcome, Outcome::Arrested);
    }

    #[test]
    fn quitting_mid_run_leaves_the_outcome_unknown() {
        let mut t = Tracker::default();
        feed(&mut t, 0, CITY);
        feed(&mut t, 10, ROBBER);
        assert_eq!(feed(&mut t, 20, "[Info] Game.Quit").unwrap().outcome, Outcome::Left);

        feed(&mut t, 100, CITY);
        feed(&mut t, 110, ROBBER);
        feed(&mut t, 120, LEAVE);
        assert_eq!(feed(&mut t, 121, "[Network] NetworkStep - Changed on \"WaitStartMainMenuInput\".").unwrap().outcome, Outcome::Left);

        feed(&mut t, 200, CITY);
        feed(&mut t, 210, ROBBER);
        let run = t.end_session().unwrap();
        assert_eq!((run.outcome, run.ended_ms), (Outcome::Left, T0 + 210_000));
        assert_eq!(t.session, Session::default(), "a new log starts a new session");

        // The game crashed mid-run and was started again: the new log's opening lines close the old run.
        feed(&mut t, 300, CITY);
        feed(&mut t, 310, ROBBER);
        let run = t.on_line("Initialize engine version: 6000.3.29f1 (96d2fe17529c)").unwrap();
        assert_eq!(run.outcome, Outcome::Left);
        assert_eq!(t.session, Session::default());
    }

    #[test]
    fn value_is_the_bag_total_out_minus_in() {
        let mut t = Tracker::default();
        feed(&mut t, 0, HOME);
        assert_eq!(t.on_bag_reading(40_000), None);
        assert_eq!(t.on_bag_reading(12_000), None, "unloaded at home: the last reading before the city counts");
        feed(&mut t, 50, LEAVE);
        feed(&mut t, 60, CITY);
        feed(&mut t, 70, ROBBER);
        t.on_bag_reading(30_000);
        t.on_bag_reading(95_500);
        feed(&mut t, 200, LEAVE);
        let run = feed(&mut t, 210, HOME).unwrap();
        assert_eq!((run.bag_in, run.bag_out, run.value()), (Some(12_000), Some(95_500), Some(83_500)));

        // Looted more after the last look: the first look back home completes the value, once.
        let fixed = t.on_bag_reading(140_000).unwrap();
        assert_eq!((fixed.entered_ms, fixed.value()), (run.entered_ms, Some(128_000)));
        assert_eq!(t.session.runs[0], fixed);
        assert_eq!(t.on_bag_reading(5_000), None, "later readings are the bag being unloaded");

        // Next run: arrested. Readings after the arrest are ignored, and the value is what was lost.
        feed(&mut t, 300, LEAVE);
        feed(&mut t, 310, CITY);
        feed(&mut t, 320, ROBBER);
        t.on_bag_reading(60_000);
        feed(&mut t, 330, "[Info] Change state: Idle -> ArrestFinished");
        t.on_bag_reading(0);
        let lost = feed(&mut t, 340, LEAVE).unwrap();
        assert_eq!((lost.outcome, lost.bag_in, lost.value()), (Outcome::Arrested, Some(5_000), Some(55_000)));
        feed(&mut t, 350, HOME);
        assert_eq!(t.on_bag_reading(0), None, "nothing to complete after an arrest");
    }

    #[test]
    fn value_is_unknown_without_a_reading_and_uses_the_first_one_inside_as_a_fallback() {
        let mut t = Tracker::default();
        feed(&mut t, 0, CITY);
        feed(&mut t, 10, ROBBER);
        feed(&mut t, 20, LEAVE);
        let run = feed(&mut t, 30, HOME).unwrap();
        assert_eq!(run.value(), None);

        feed(&mut t, 100, LEAVE);
        feed(&mut t, 110, CITY);
        t.on_bag_reading(1_000);
        feed(&mut t, 120, ROBBER);
        t.on_bag_reading(9_000);
        feed(&mut t, 130, LEAVE);
        // Read while the next map is still loading.
        assert_eq!(t.on_bag_reading(11_000), None);
        assert_eq!(feed(&mut t, 140, HOME).unwrap().value(), Some(10_000));
    }

    #[test]
    fn counts_what_the_player_did_at_home() {
        let mut t = Tracker::default();
        let grow = "[Info] Use target: garden_bed via CargoChargeWorkbenchTargetProvider";
        feed(&mut t, 0, grow);
        feed(&mut t, 30, grow);
        feed(&mut t, 100, grow);
        feed(&mut t, 4000, grow);
        feed(&mut t, 4010, "[Info] Use target: cargo_charge_workbench_lab_freezer_2_name via CargoChargeWorkbenchTargetProvider");
        feed(&mut t, 4020, "[Info] Use target: table_cargo_production_workbench_3_name via CargoProductionWorkbenchTargetProvider");
        feed(&mut t, 4030, "[Info] Use target: collection_reward_cargo_2_name via CargoTargetProvider");
        let s = &t.session;
        assert_eq!((s.harvests, s.freezer_uses, s.reactor_uses, s.crates), (2, 1, 1, 1));
        assert_eq!(s.played_secs(), 4030);
        assert!(s.has_activity());
        assert!(!Session::default().has_activity());
    }

    /// A real sequence from a game log of 2026-12-10, 14:16 to 14:56.
    #[test]
    fn logs_the_type_of_each_crate_put_on_the_workbench() {
        let bench = "[Info] Use target: skill_cargo_open_workbench_0_name via CargoOpenWorkbenchTargetProvider";
        let out = "[Info] Item taken in hands: rc556_m2";
        let away = "[Info] Item removed from hands: rc556_m2";
        let mut t = Tracker::default();
        feed(&mut t, 0, out); // weapon out after the map loads: nothing was put down
        feed(&mut t, 30, away); // a crate taken from the car trunk: the log does not name it
        feed(&mut t, 36, bench);
        feed(&mut t, 36, out);
        feed(&mut t, 63, bench); // looked at the workbench, put nothing down
        feed(&mut t, 64, "[Info] Use target: cargo_minimarket_name via CargoTargetProvider");
        feed(&mut t, 64, away);
        feed(&mut t, 65, bench);
        feed(&mut t, 65, out);
        let kinds = |t: &Tracker| t.session.cracks.iter().map(|c| c.kind.clone()).collect::<Vec<_>>();
        assert_eq!(kinds(&t), vec![None, Some("cargo_minimarket_name".to_string())]);
        assert_eq!(t.session.cracks[1].at_ms, T0 + 65_000);

        // Forty minutes later the crates are collected, which names the first one.
        feed(&mut t, 2400, bench);
        feed(&mut t, 2401, "[Info] Use target: cargo_minimarket_name via CargoOpenWorkbenchSlotTargetProvider");
        feed(&mut t, 2406, "[Info] Use target: cargo_carparts_name via CargoOpenWorkbenchSlotTargetProvider");
        feed(&mut t, 2406, "[Info] Use target: cargo_carparts_name via CargoOpenWorkbenchSlotTargetProvider");
        assert_eq!(kinds(&t), vec![Some("cargo_carparts_name".to_string()), Some("cargo_minimarket_name".to_string())]);
        assert!(t.session.has_activity());

        // Lab cargo is not a crate, and a crate carried but put down elsewhere is not cracked.
        feed(&mut t, 3000, "[Info] Use target: cargo_soft_crystal_2_name via CargoTargetProvider");
        feed(&mut t, 3001, bench);
        feed(&mut t, 3001, out);
        assert_eq!(kinds(&t)[2], None, "crystals do not name a crate");
        feed(&mut t, 3100, "[Info] Use target: cargo_weapon_box_1_name via BuildingCargoTargetProvider");
        feed(&mut t, 3110, out);
        feed(&mut t, 3200, bench);
        feed(&mut t, 3210, out);
        assert_eq!(t.session.cracks.len(), 3, "a hands line long after the workbench use is unrelated");

        let mut h = RunHistory::default();
        assert!(h.merge_cracks(&t.session.cracks));
        assert!(!h.merge_cracks(&t.session.cracks));
        assert_eq!(h.cracks.len(), 3);
    }

    #[test]
    fn crate_types_get_readable_names() {
        assert_eq!(crate_label("cargo_minimarket_name"), "Minimarket");
        assert_eq!(crate_label("cargo_carparts_name"), "Car parts");
        assert_eq!(crate_label("cargo_weapon_box_1_name"), "Weapon box");
        assert_eq!(crate_label("cargo_drugbag_2_name"), "Drugbag");
        assert_eq!(crate_label("bank_cargo_cashbag_name"), "Bank cash bag");
        assert_eq!(crate_label("cargo_name"), "Crate");
    }

    fn run(at: u64, secs: u64, outcome: Outcome, value: Option<u64>) -> Run {
        Run { entered_ms: at, robber_ms: at, ended_ms: at + secs * 1000, outcome, bag_in: value.map(|_| 0), bag_out: value }
    }

    #[test]
    fn stats_cover_survival_streaks_and_money() {
        use Outcome::*;
        let runs = [
            run(1, 100, Escaped, Some(50_000)),
            run(2, 200, Escaped, None),
            run(3, 300, Arrested, Some(20_000)),
            run(4, 400, Escaped, Some(10_000)),
            run(5, 500, Killed, None),
            run(6, 600, Left, Some(99_000)),
        ];
        let s = stats(&runs);
        assert_eq!((s.runs, s.escaped, s.arrested, s.killed), (6, 3, 1, 1));
        assert_eq!(s.survival_pct, Some(60), "runs with an unknown result are left out of the rate");
        assert_eq!((s.avg_secs, s.best_streak, s.extracted, s.lost), (350, 2, 60_000, 20_000));
        assert_eq!(stats(&[]).survival_pct, None);
    }

    #[test]
    fn history_keeps_one_copy_per_run_and_live_values_survive_a_replay() {
        let mut h = RunHistory::default();
        assert!(h.upsert(run(20, 10, Outcome::Escaped, Some(5))));
        assert!(h.upsert(run(10, 10, Outcome::Arrested, None)));
        assert!(!h.upsert(run(20, 10, Outcome::Escaped, None)), "replayed from the log without values");
        assert_eq!(h.runs.iter().map(|r| (r.entered_ms, r.value())).collect::<Vec<_>>(), vec![(10, None), (20, Some(5))]);
        assert!(h.upsert(run(20, 10, Outcome::Escaped, Some(9))));
        assert_eq!(h.runs[1].value(), Some(9));
        let json = serde_json::to_string(&h).unwrap();
        assert_eq!(serde_json::from_str::<RunHistory>(&json).unwrap(), h);
    }
}
