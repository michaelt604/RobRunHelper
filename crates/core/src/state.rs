//! Everything the app remembers between runs, saved as one JSON file.

use crate::gamelog::GameEvent;
use crate::grow::{self, GrowSummary, GrowTable};
use crate::jail::{self, JailInputs, JailSummary};
use crate::lab::{LabSetup, LabSummary};
use crate::peek::PeekKey;
use crate::raid::{self, RaidInputs, RaidSummary};
use crate::rarity::RarityFilter;
use crate::timers::{TimerBoard, TimerId, TimerStatus};
use crate::Balance;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoxStyle {
    Outline,
    Corners,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// When the app starts by itself: with the game (the default), with Windows, or never.
    pub start_mode: StartMode,
    /// The old on/off switch for starting with Windows, read from files written before
    /// `start_mode` existed and turned into it by `sanitize`. Never written back.
    #[serde(skip_serializing)]
    pub start_with_windows: Option<bool>,
    /// Draw highlight boxes over the game. Always on: there is no switch for it
    /// (a design decision); the rarity filters decide what gets a box.
    pub overlay_enabled: bool,
    pub highlight: RarityFilter,
    pub box_style: BoxStyle,
    /// Box border thickness in pixels (1 to 3).
    pub box_thickness: u8,
    /// Keep a log of city runs (from the game's log file).
    pub run_log: bool,
    /// Read the bag total off the inventory screen to put a value on each run.
    pub run_value: bool,
    /// Show a recap window when the game closes.
    pub session_recap: bool,
    /// Show timers over the game while the peek key is held.
    pub hotkey_peek: bool,
    pub peek_key: PeekKey,
    /// Start timers automatically when the app can tell a harvest or cook happened.
    pub auto_timers: bool,
    /// Show a Windows notification when a timer finishes.
    pub notify_on_finish: bool,
    /// Play a sound when a timer finishes. Windows can hold notifications back while a
    /// game is in front; the sound still plays.
    pub sound_on_finish: bool,
    /// Alt+F hides or shows the highlight boxes, Alt+G the on-screen timers, while the game is in front.
    pub hotkeys: bool,
    /// Check for a new version when the app starts.
    pub auto_update: bool,
    /// Show small timer pills over the game, on the left under the minimap.
    pub timer_pills: bool,
    pub pill_size: PillSize,
    /// Show and run the reactor and freezer timers. Off for players with no chem lab.
    pub chem_lab_timers: bool,
    /// Keep a timer for the next settlement tax collection. For settlement owners;
    /// when off the timer is neither started nor shown.
    pub tax_timer: bool,
    /// Show the Raid page (decoder calculator).
    pub raid_page: bool,
    /// Collection tiers the player has hidden: left out of the set summary and the peek,
    /// and their items get no box unless a set still shown needs them.
    pub hidden_tiers: Vec<crate::collections::Tier>,
    /// Single sets hidden the same way, by their place in the built-in list.
    pub hidden_sets: Vec<u32>,
}

/// When the app starts without being opened by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum StartMode {
    /// A tiny watcher starts with Windows and opens the app when Rob Run starts; the app
    /// closes again when the game closes and its window is not open.
    #[default]
    Game,
    /// The app itself starts with Windows and stays in the tray.
    Windows,
    /// Only when the user opens it.
    Manual,
}

/// How big the on-screen timer pills are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PillSize {
    Small,
    Normal,
    Large,
}

impl PillSize {
    pub fn factor(self) -> f32 {
        match self {
            PillSize::Small => 0.8,
            PillSize::Normal => 1.0,
            PillSize::Large => 1.25,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_mode: StartMode::Game,
            start_with_windows: None,
            overlay_enabled: true,
            highlight: RarityFilter::default(),
            box_style: BoxStyle::Outline,
            box_thickness: 1,
            run_log: true,
            run_value: true,
            session_recap: true,
            hotkey_peek: true,
            peek_key: PeekKey::default(),
            auto_timers: true,
            notify_on_finish: true,
            sound_on_finish: true,
            hotkeys: true,
            auto_update: true,
            timer_pills: true,
            chem_lab_timers: false,
            pill_size: PillSize::Normal,
            tax_timer: true,
            raid_page: true,
            hidden_tiers: vec![crate::collections::Tier::Basic, crate::collections::Tier::Additional],
            hidden_sets: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    /// Bumped when the saved format changes in a way that needs migrating.
    pub version: u32,
    pub settings: Settings,
    /// Grow tables from before they belonged to a grow room (state version 1). Read
    /// once and moved into the grow rooms by `sanitize`; never written back.
    #[serde(rename = "tables", skip_serializing)]
    pub legacy_tables: Vec<GrowTable>,
    pub lab: LabSetup,
    pub jail: JailInputs,
    /// Raid plan and owned decoders for the Raid page.
    pub raid: RaidInputs,
    /// How long the Cargo Workbench timer runs, in minutes. Opening time depends on the
    /// cargo (community figures: 30 minutes for most, 60 for safes) and on tools whose
    /// bonuses are not known, so the user sets it.
    pub workbench_minutes: u32,
    /// How long after a collection the next settlement tax is expected, in minutes.
    /// The game publishes no interval; owners report a new batch about once an hour
    /// (one timed 59 minutes), so the user can adjust it.
    pub tax_minutes: u32,
    /// Grow rooms, one per settlement the player grows in. Each has one timer and
    /// up to `MAX_TABLES_PER_ROOM` tables.
    pub grow_rooms: Vec<GrowRoom>,
    pub timers: TimerBoard,
    /// Time of the newest game log event already acted on. Lets the app pick up what
    /// it missed while it was closed without acting twice on what it already saw.
    pub log_seen_ms: u64,
    /// True once the user has closed the short note shown the first time the window opens.
    pub welcomed: bool,
    /// The newest quick setup the user has finished or skipped. The window opens the
    /// setup while this is lower than the app's own setup version.
    pub setup_seen: u32,
    /// The grow room being harvested during the current settlement visit. Not saved:
    /// after a restart the app cannot know which settlement the player is in.
    #[serde(skip)]
    pub visit_room: Option<u32>,
    /// A station use whose meaning (loaded or collected) is not known yet. Not saved.
    #[serde(skip)]
    pub pending_use: Option<PendingUse>,
    /// True while the log says the player holds a weapon or tool (the last hands line was
    /// "Item taken in hands"). Not saved.
    #[serde(skip)]
    pub holding: bool,
}

/// A reactor, freezer or workbench use waiting for the hands line that says what it was.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingUse {
    pub id: TimerId,
    pub at_ms: u64,
    /// Whether the player held a weapon or tool at the time. Loading or collecting
    /// cargo then always writes a hands line, so a use without one was only a look.
    pub held: bool,
}

/// What a station use turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UseKind {
    /// Cargo was put on the station.
    Loaded,
    /// Cargo was picked up from the station.
    Collected,
    /// Nothing was held, so the log does not say.
    Unknown,
    /// The station was opened with a weapon in hand and nothing was put in or taken out.
    Looked,
}

/// A grow room the player harvests, in their own or a party member's settlement.
/// The game log does not name settlements, so the player names each room once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GrowRoom {
    pub id: u32,
    pub name: String,
    /// The room's tables, as entered on the Grow room page. Empty for a room nobody set
    /// up (often a party member's), which then times with the base grow time.
    #[serde(default)]
    pub tables: Vec<GrowTable>,
}

pub const MAX_GROW_ROOMS: usize = 8;
/// How far through its run a grow timer must be for a harvest to count as that room's
/// next harvest. Our time is an estimate from the upgrades entered, and a harvest a few
/// minutes ahead of it used to be taken for a second grow room.
pub const GROW_NEARLY_DONE: f64 = 0.8;

pub const STATE_VERSION: u32 = 2;
pub const MAX_TABLES_PER_ROOM: usize = 6;

impl Default for AppState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            settings: Settings::default(),
            legacy_tables: Vec::new(),
            lab: LabSetup::default(),
            jail: JailInputs::default(),
            raid: RaidInputs::default(),
            workbench_minutes: 30,
            tax_minutes: 60,
            grow_rooms: Vec::new(),
            timers: TimerBoard::default(),
            log_seen_ms: 0,
            welcomed: false,
            setup_seen: 0,
            visit_room: None,
            pending_use: None,
            holding: false,
        }
    }
}

/// Everything the pages show that is calculated rather than typed in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    pub grow: GrowSummary,
    pub lab: LabSummary,
    pub jail: JailSummary,
    pub raid: RaidSummary,
}

impl AppState {
    /// Loads saved state. Unknown fields are ignored and missing ones take their defaults,
    /// so older and newer files both load.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut s: AppState = serde_json::from_str(json)?;
        s.sanitize();
        Ok(s)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("state is always serialisable")
    }

    /// Clamps values that a hand-edited or damaged file could have pushed out of range.
    pub fn sanitize(&mut self) {
        let b = Balance::default();
        self.version = STATE_VERSION;
        self.move_legacy_tables(&b);
        self.lab.reactor_tier = self.lab.reactor_tier.clamp(1, 3);
        self.lab.freezer_tier = self.lab.freezer_tier.clamp(1, 3);
        self.lab.regular_reagents = self.lab.regular_reagents.min(99);
        self.lab.quality_reagents = self.lab.quality_reagents.min(99);
        self.settings.box_thickness = self.settings.box_thickness.clamp(1, 3);
        self.settings.overlay_enabled = true;
        // Files from before the start choice existed: whoever had turned off starting with
        // Windows wanted no automatic start; everyone else now starts with the game.
        if self.settings.start_with_windows.take() == Some(false) {
            self.settings.start_mode = StartMode::Manual;
        }
        self.workbench_minutes = self.workbench_minutes.clamp(1, 600);
        self.tax_minutes = self.tax_minutes.clamp(5, 600);
        if !self.settings.tax_timer {
            self.timers.reset(&TimerId::Tax);
        }
        self.raid.sanitize(&b);
        self.grow_rooms.truncate(MAX_GROW_ROOMS);
        for r in &mut self.grow_rooms {
            r.name = clean_name(&r.name).unwrap_or_else(|| format!("Grow room {}", r.id));
            r.tables.truncate(MAX_TABLES_PER_ROOM);
            for t in &mut r.tables {
                t.pots.resize(b.pots_per_table, None);
            }
        }
    }

    /// Moves tables saved before grow rooms had their own (one list for everything)
    /// into the grow rooms, six to a room, starting with the first room. Makes rooms
    /// when there are not enough. A lone untouched table (the old default) is dropped.
    fn move_legacy_tables(&mut self, b: &Balance) {
        let legacy = std::mem::take(&mut self.legacy_tables);
        let untouched = |t: &GrowTable| t.pots.iter().all(Option::is_none) && !t.fan && !t.water_pump && !t.uv_lamp;
        if legacy.iter().all(untouched) {
            return;
        }
        for (i, chunk) in legacy.chunks(MAX_TABLES_PER_ROOM).enumerate() {
            let id = match self.grow_rooms.get(i) {
                Some(r) => r.id,
                None => match self.add_grow_room(false) {
                    Some(id) => id,
                    None => return,
                },
            };
            let room = self.grow_rooms.iter_mut().find(|r| r.id == id).expect("room just found or added");
            if room.tables.is_empty() {
                room.tables = chunk.to_vec();
                for t in &mut room.tables {
                    t.pots.resize(b.pots_per_table, None);
                }
            }
        }
    }

    /// Adds a grow room named "Grow room N", with one empty table when `with_table`
    /// (added by hand on the Grow room page). Returns `None` when the list is full.
    pub fn add_grow_room(&mut self, with_table: bool) -> Option<u32> {
        if self.grow_rooms.len() >= MAX_GROW_ROOMS {
            return None;
        }
        let id = self.grow_rooms.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        let tables = if with_table { vec![GrowTable::empty(&Balance::default())] } else { Vec::new() };
        self.grow_rooms.push(GrowRoom { id, name: format!("Grow room {id}"), tables });
        Some(id)
    }

    pub fn rename_grow_room(&mut self, id: u32, name: &str) -> bool {
        match (self.grow_rooms.iter_mut().find(|r| r.id == id), clean_name(name)) {
            (Some(room), Some(name)) => {
                room.name = name;
                true
            }
            _ => false,
        }
    }

    pub fn remove_grow_room(&mut self, id: u32) {
        self.grow_rooms.retain(|r| r.id != id);
        self.timers.reset(&TimerId::Grow(id));
        if self.visit_room == Some(id) {
            self.visit_room = None;
        }
    }

    pub fn grow_room_name(&self, id: u32) -> Option<&str> {
        self.grow_rooms.iter().find(|r| r.id == id).map(|r| r.name.as_str())
    }

    pub fn summary(&self, b: &Balance) -> Summary {
        let grow = grow::summarize(self.grow_rooms.iter().map(|r| (r.id, r.tables.as_slice())), b);
        let jail = jail::summarize(&self.jail, grow.bush_value, b);
        Summary { lab: self.lab.summary(b), jail, grow, raid: raid::summarize(&self.raid, b) }
    }

    /// Time from a harvest until the given grow room is ready again (see `grow::room_secs`).
    pub fn grow_room_secs(&self, id: u32, b: &Balance) -> Option<f64> {
        self.grow_rooms.iter().find(|r| r.id == id).map(|r| grow::room_secs(&r.tables, b))
    }

    /// How long the given timer should run with the current upgrades, in seconds.
    /// Clears the reactor and freezer timers when the chem lab timers are switched off,
    /// so nothing keeps counting or notifies out of sight. True if anything changed.
    pub fn drop_hidden_timers(&mut self) -> bool {
        if self.settings.chem_lab_timers {
            return false;
        }
        let had = self.timers.get(&TimerId::Reactor).is_some() || self.timers.get(&TimerId::Freezer).is_some();
        self.timers.reset(&TimerId::Reactor);
        self.timers.reset(&TimerId::Freezer);
        if matches!(self.pending_use, Some(PendingUse { id: TimerId::Reactor | TimerId::Freezer, .. })) {
            self.pending_use = None;
        }
        had
    }

    pub fn timer_duration_secs(&self, id: &TimerId, b: &Balance) -> Option<f64> {
        match id {
            TimerId::Grow(id) => self.grow_room_secs(*id, b),
            TimerId::Reactor => Some(self.lab.reactor_secs_per_reagent(b)),
            TimerId::Freezer => Some(self.lab.freezer_secs_per_load(b)),
            TimerId::Workbench => Some(self.workbench_minutes as f64 * 60.0),
            TimerId::Tax => Some(self.tax_minutes as f64 * 60.0),
        }
    }

    /// Starts a timer using the current upgrades. Returns false for a grow room that does not exist.
    pub fn start_timer(&mut self, id: &TimerId, now_ms: u64, auto: bool, b: &Balance) -> bool {
        match self.timer_duration_secs(id, b) {
            Some(secs) => {
                self.timers.start(id, now_ms, secs, auto);
                true
            }
            None => false,
        }
    }

    /// Reacts to something the player did in the game. Returns true if anything changed.
    ///
    /// Grow tables: the log cannot tell planting from harvesting, so a use starts the
    /// room's timer when it is idle or finished, and restarts it when it was started
    /// less than `AUTO_RESTART_WINDOW_MS` ago (harvesting a room takes several uses in
    /// a row, and the timer should count from the last one). A use in the middle of a
    /// run changes nothing, but one near its end (`GROW_NEARLY_DONE` of the way) is a
    /// harvest a few minutes ahead of our estimate and starts the next run.
    ///
    /// Grow rooms: the log marks each map load but not which settlement it is.
    /// So the first harvest after a map load picks the room: a grow timer that
    /// is ready or nearly ready is restarted (the player came back to that room).
    /// Only if every grow timer still has a long way to go is this a different
    /// room that gets a new timer. Later harvests in the same visit belong to
    /// that room.
    ///
    /// Reactor, freezer and workbench: a use is held back for a moment (`pending_use`)
    /// because the next hands line says what it was. Cargo put down starts the timer;
    /// cargo picked up does not, and clears a finished timer. With a weapon in hand,
    /// moving cargo always writes a hands line, so a use without one was only a look
    /// and changes nothing. Empty-handed there is no hands line at all and the grow
    /// table rule applies. Call `tick` regularly so a held use is not left waiting.
    ///
    /// Settlement tax: the log has one line per visit to the collectors' van and does
    /// not say whether there was anything to take. So it follows the grow table rule:
    /// a visit starts the timer when it is idle or finished, and a visit in the middle
    /// of a run (checking an empty van) changes nothing. It needs both its own switch
    /// (`tax_timer`) and `auto_timers` to be on.
    pub fn on_game_event(&mut self, event: GameEvent, now_ms: u64, b: &Balance) -> bool {
        self.log_seen_ms = self.log_seen_ms.max(now_ms);
        let mut changed = false;
        let hands = matches!(event, GameEvent::HandsFreed | GameEvent::HandsTaken);
        if let Some(p) = self.pending_use.take() {
            let fresh = now_ms.saturating_sub(p.at_ms) <= HANDS_WINDOW_MS;
            let kind = match event {
                GameEvent::HandsFreed if fresh => UseKind::Loaded,
                GameEvent::HandsTaken if fresh => UseKind::Collected,
                _ if p.held => UseKind::Looked,
                _ => UseKind::Unknown,
            };
            changed |= self.settle_use(&p.id, p.at_ms, kind, b);
        }
        match event {
            GameEvent::HandsFreed => self.holding = true,
            GameEvent::HandsTaken => self.holding = false,
            _ => {}
        }
        if event == GameEvent::MapLoaded {
            self.visit_room = None;
            return changed;
        }
        if hands || !self.settings.auto_timers {
            return changed;
        }
        let lab = matches!(event, GameEvent::ReactorUsed | GameEvent::FreezerUsed | GameEvent::ReactorSlotUsed);
        if lab && !self.settings.chem_lab_timers {
            return changed;
        }
        match event {
            GameEvent::GrowTableUsed => {
                let id = match self.visit_room.filter(|id| self.grow_room_name(*id).is_some()) {
                    Some(id) => id,
                    None => {
                        let Some(id) = self.room_for_new_visit(now_ms) else { return changed };
                        self.visit_room = Some(id);
                        id
                    }
                };
                changed |= self.settle_use(&TimerId::Grow(id), now_ms, UseKind::Unknown, b);
            }
            GameEvent::ReactorUsed => self.pending_use = Some(PendingUse { id: TimerId::Reactor, at_ms: now_ms, held: self.holding }),
            GameEvent::FreezerUsed => self.pending_use = Some(PendingUse { id: TimerId::Freezer, at_ms: now_ms, held: self.holding }),
            GameEvent::WorkbenchUsed => self.pending_use = Some(PendingUse { id: TimerId::Workbench, at_ms: now_ms, held: self.holding }),
            // Touching what a finished station made means it is being emptied.
            GameEvent::ReactorSlotUsed => changed |= self.clear_if_done(&TimerId::Reactor, now_ms),
            GameEvent::WorkbenchSlotUsed => changed |= self.clear_if_done(&TimerId::Workbench, now_ms),
            GameEvent::TaxCollected if self.settings.tax_timer => changed |= self.settle_use(&TimerId::Tax, now_ms, UseKind::Unknown, b),
            GameEvent::TaxCollected => {}
            GameEvent::MapLoaded | GameEvent::HandsFreed | GameEvent::HandsTaken => {}
        }
        changed
    }

    /// Settles a held station use once no hands line can still arrive for it.
    /// Returns true if a timer changed.
    pub fn tick(&mut self, now_ms: u64, b: &Balance) -> bool {
        match &self.pending_use {
            Some(p) if now_ms.saturating_sub(p.at_ms) > HANDS_WINDOW_MS => {
                let p = self.pending_use.take().expect("checked above");
                let kind = if p.held { UseKind::Looked } else { UseKind::Unknown };
                self.settle_use(&p.id, p.at_ms, kind, b)
            }
            _ => false,
        }
    }

    /// Acts on what the game log recorded while the app was not running (it was closed,
    /// updated or had crashed). `events` are in log order with real times. Only events
    /// newer than the last one already seen count, and nothing older than
    /// `CATCH_UP_WINDOW_MS`: whatever a station did before that has long finished and
    /// may have been emptied since. Returns true if a timer changed.
    pub fn catch_up(&mut self, events: &[(u64, GameEvent)], now_ms: u64, b: &Balance) -> bool {
        let from = self.log_seen_ms.max(now_ms.saturating_sub(CATCH_UP_WINDOW_MS));
        let mut changed = false;
        for (at, event) in events.iter().filter(|(at, _)| *at > from && *at <= now_ms) {
            changed |= self.on_game_event(*event, *at, b);
        }
        changed | self.tick(now_ms, b)
    }

    fn clear_if_done(&mut self, id: &TimerId, now_ms: u64) -> bool {
        let done = self.timers.status(id, now_ms) == TimerStatus::Done;
        if done {
            self.timers.reset(id);
        }
        done
    }

    fn settle_use(&mut self, id: &TimerId, at_ms: u64, kind: UseKind, b: &Balance) -> bool {
        let status = self.timers.status(id, at_ms);
        let recent = self.timers.get(id).is_some_and(|t| at_ms.saturating_sub(t.started_ms) <= AUTO_RESTART_WINDOW_MS);
        let start = match (kind, status) {
            (UseKind::Looked, _) => false,
            (UseKind::Collected, TimerStatus::Done) => {
                self.timers.reset(id);
                return true;
            }
            (UseKind::Collected, _) => false,
            (_, TimerStatus::Idle | TimerStatus::Done) => true,
            // A freezer has several slots: something loaded later needs the full time again.
            (UseKind::Loaded, TimerStatus::Running { .. }) if *id == TimerId::Freezer => true,
            (_, TimerStatus::Running { .. }) => recent || (matches!(id, TimerId::Grow(_)) && self.nearly_done(id, at_ms)),
        };
        start && self.start_timer(id, at_ms, true, b)
    }

    /// True when a running timer is at least `GROW_NEARLY_DONE` of the way through.
    fn nearly_done(&self, id: &TimerId, now_ms: u64) -> bool {
        self.timers.get(id).is_some_and(|t| {
            let (run, gone) = (t.ends_ms.saturating_sub(t.started_ms), now_ms.saturating_sub(t.started_ms));
            gone as f64 >= run as f64 * GROW_NEARLY_DONE
        })
    }

    /// Which grow room a first harvest of a visit belongs to: the room whose timer has
    /// been ready the longest, else one that is nearly ready, else one that never ran,
    /// else a new room.
    fn room_for_new_visit(&mut self, now_ms: u64) -> Option<u32> {
        let ready = self
            .grow_rooms
            .iter()
            .filter_map(|r| match self.timers.status(&TimerId::Grow(r.id), now_ms) {
                TimerStatus::Done => self.timers.get(&TimerId::Grow(r.id)).map(|t| (t.ends_ms, r.id)),
                TimerStatus::Idle => Some((u64::MAX, r.id)),
                // Harvested a little before our timer ran out: still that room, not a new one.
                TimerStatus::Running { .. } => self.nearly_done(&TimerId::Grow(r.id), now_ms).then(|| self.timers.get(&TimerId::Grow(r.id)).map(|t| (t.ends_ms, r.id))).flatten(),
            })
            .min();
        match ready {
            Some((_, id)) => Some(id),
            None => self.add_grow_room(false),
        }
    }
}

fn clean_name(name: &str) -> Option<String> {
    let n: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
    (!n.is_empty()).then_some(n)
}

/// How long after an automatic start another use of the same station still restarts the timer.
pub const AUTO_RESTART_WINDOW_MS: u64 = 3 * 60 * 1000;

/// How far back the app looks in the game log when it starts.
pub const CATCH_UP_WINDOW_MS: u64 = 2 * 60 * 60 * 1000;

/// How long after a station use the hands line that explains it can arrive. In the log
/// the two are under a second apart; the app reads the log once a second.
pub const HANDS_WINDOW_MS: u64 = 2500;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_setup_shows_once_after_updating() {
        // A file from before quick setup existed, from someone who closed the old welcome note.
        let old = AppState::from_json(r#"{"welcomed":true}"#).unwrap();
        assert_eq!(old.setup_seen, 0);
        let mut done = old;
        done.setup_seen = 1;
        assert_eq!(AppState::from_json(&done.to_json()).unwrap().setup_seen, 1);
    }

    #[test]
    fn old_start_switch_becomes_a_start_mode() {
        let on = AppState::from_json(r#"{"settings":{"start_with_windows":true}}"#).unwrap();
        assert_eq!(on.settings.start_mode, StartMode::Game);
        let off = AppState::from_json(r#"{"settings":{"start_with_windows":false}}"#).unwrap();
        assert_eq!(off.settings.start_mode, StartMode::Manual);
        assert!(!off.to_json().contains("start_with_windows"));
        let new = AppState::from_json(r#"{"settings":{"start_mode":"windows"}}"#).unwrap();
        assert_eq!(new.settings.start_mode, StartMode::Windows);
        assert_eq!(AppState::from_json(&new.to_json()).unwrap().settings.start_mode, StartMode::Windows);
    }

    const MIN: u64 = 60_000;

    #[test]
    fn harvest_bursts_count_from_the_last_use() {
        let b = Balance::default();
        let mut s = AppState::default();
        assert!(s.on_game_event(GameEvent::GrowTableUsed, 0, &b));
        assert_eq!(s.grow_rooms.len(), 1, "first harvest creates a grow room");
        let id = TimerId::Grow(s.grow_rooms[0].id);
        assert!(s.timers.get(&id).unwrap().auto);
        assert!(s.on_game_event(GameEvent::GrowTableUsed, 2 * MIN, &b), "still harvesting: count from the last table");
        assert_eq!(s.timers.get(&id).unwrap().started_ms, 2 * MIN);
        assert!(!s.on_game_event(GameEvent::GrowTableUsed, 30 * MIN, &b), "mid-grow use does not reset the timer");
        assert!(s.on_game_event(GameEvent::GrowTableUsed, 70 * MIN, &b), "finished: next use starts a new run");
        assert_eq!(s.grow_rooms.len(), 1);
        s.settings.auto_timers = false;
        assert!(!s.on_game_event(GameEvent::ReactorUsed, 0, &b));
        assert!(!s.tick(10 * MIN, &b));
        assert_eq!(s.timers.status(&TimerId::Reactor, 10 * MIN), TimerStatus::Idle);
    }

    #[test]
    fn hands_lines_tell_loading_from_collecting() {
        use GameEvent::*;
        // A short freezer so a load finishes inside the test's timeline.
        let b = Balance { freezer_base_min: 6.0, ..Balance::default() };
        let mut s = AppState::default();
        s.settings.chem_lab_timers = true; // a new install has no lab
        let wb = TimerId::Workbench;

        // A real case: cargo put on the workbench, weapon comes back out 40 ms later.
        assert!(!s.on_game_event(WorkbenchUsed, 1_000, &b), "held until the hands line");
        assert!(s.on_game_event(HandsFreed, 1_040, &b));
        let t = *s.timers.get(&wb).unwrap();
        assert_eq!((t.started_ms, t.ends_ms), (1_000, 1_000 + 30 * MIN));

        // Finished: touching the cargo in the slot clears the timer.
        assert!(!s.on_game_event(WorkbenchSlotUsed, 10 * MIN, &b), "still opening: nothing to clear");
        assert!(s.on_game_event(WorkbenchSlotUsed, 40 * MIN, &b));
        assert_eq!(s.timers.status(&wb, 40 * MIN), TimerStatus::Idle);

        // Freezer: taking a crystal out (weapon put away) must not start a timer.
        s.on_game_event(FreezerUsed, 50 * MIN, &b);
        assert!(!s.on_game_event(HandsTaken, 50 * MIN + 900, &b));
        assert_eq!(s.timers.status(&TimerId::Freezer, 51 * MIN), TimerStatus::Idle);

        // Putting one in starts it; a later load restarts it; taking out when done clears it.
        s.on_game_event(FreezerUsed, 60 * MIN, &b);
        assert!(s.on_game_event(HandsFreed, 60 * MIN + 500, &b));
        s.on_game_event(FreezerUsed, 64 * MIN, &b);
        assert!(s.on_game_event(HandsFreed, 64 * MIN + 500, &b));
        assert_eq!(s.timers.get(&TimerId::Freezer).unwrap().started_ms, 64 * MIN);
        s.on_game_event(FreezerUsed, 80 * MIN, &b);
        assert!(s.on_game_event(HandsTaken, 80 * MIN + 500, &b));
        assert_eq!(s.timers.status(&TimerId::Freezer, 80 * MIN), TimerStatus::Idle);

        // Nothing held: no hands line, so the use starts the timer once the wait is over.
        s.on_game_event(ReactorUsed, 90 * MIN, &b);
        assert!(!s.tick(90 * MIN + 1_000, &b));
        assert!(s.tick(90 * MIN + 3_000, &b));
        assert_eq!(s.timers.get(&TimerId::Reactor).unwrap().started_ms, 90 * MIN);
        // A hands line long after a use is unrelated to it.
        s.timers.reset(&TimerId::Reactor);
        s.on_game_event(ReactorUsed, 100 * MIN, &b);
        assert!(s.on_game_event(HandsTaken, 101 * MIN, &b), "late line: the use counts as a plain use");
        assert!(matches!(s.timers.status(&TimerId::Reactor, 101 * MIN), TimerStatus::Running { .. }));
        // Collecting concentrate from a finished reactor clears it.
        assert!(s.on_game_event(ReactorSlotUsed, 400 * MIN, &b));
        assert_eq!(s.timers.status(&TimerId::Reactor, 400 * MIN), TimerStatus::Idle);
    }

    /// Michael's Player.log, 2026-12-12 (local time): he refilled a tier III freezer at
    /// 11:06 to 11:07, then opened it at 11:41 only to look (it showed 7/10). The look
    /// must not restart the timer, and the timer must not be done by then.
    #[test]
    fn a_look_into_the_freezer_is_not_a_load() {
        use GameEvent::*;
        let b = Balance::default();
        let mut s = AppState::default();
        s.settings.chem_lab_timers = true;
        s.lab.freezer_tier = 3;
        let at = |m: u64, sec: u64| (11 * 60 + m) * MIN + sec * 1000;
        let log = [
            (at(5, 54), HandsFreed), // rifle out after the map load
            (at(7, 21), ReactorSlotUsed),
            (at(7, 22), HandsTaken), // carrying concentrate
            (at(7, 24), FreezerUsed),
            (at(7, 24) + 300, HandsFreed), // put in: rifle back out
            (at(7, 25), ReactorSlotUsed),
            (at(7, 25) + 500, HandsTaken),
            (at(7, 27), FreezerUsed),
            (at(7, 27) + 300, HandsFreed),
            (at(40, 52), MapLoaded),
            (at(40, 52) + 3000, HandsFreed),
            (at(41, 16), FreezerUsed), // only a look: no hands line follows
        ];
        for (t, e) in log {
            s.on_game_event(e, t, &b);
            s.tick(t, &b);
        }
        assert!(!s.tick(at(41, 30), &b), "the look changes nothing");
        let t = *s.timers.get(&TimerId::Freezer).unwrap();
        assert_eq!(t.started_ms, at(7, 27), "still counting from the last load");
        assert!(matches!(s.timers.status(&TimerId::Freezer, at(41, 16)), TimerStatus::Running { .. }), "7/10 is not done");

        // Empty-handed there are no hands lines at all, so a use still starts an idle timer.
        let mut s = AppState::default();
        s.settings.chem_lab_timers = true;
        s.on_game_event(HandsTaken, 0, &b);
        s.on_game_event(FreezerUsed, MIN, &b);
        assert!(s.tick(MIN + 3_000, &b));
    }

    #[test]
    fn catches_up_on_what_happened_while_the_app_was_closed() {
        use GameEvent::*;
        let b = Balance::default();
        let mut s = AppState::default();
        s.settings.chem_lab_timers = true; // a new install has no lab
        let day = 24 * 60 * MIN;
        // Saw the log up to 16:00. Closed until 17:06. Cargo went on the bench at 16:58.
        s.log_seen_ms = day + 16 * 60 * MIN;
        let at = |h: u64, m: u64| day + (h * 60 + m) * MIN;
        let events = [
            (at(9, 0), FreezerUsed), // this morning: far too old
            (at(9, 0) + 40, HandsFreed),
            (at(15, 50), ReactorUsed), // already seen before the app closed
            (at(15, 50) + 40, HandsFreed),
            (at(16, 58), WorkbenchUsed),
            (at(16, 58) + 40, HandsFreed),
            (at(17, 0), MapLoaded),
        ];
        let now = at(17, 6);
        assert!(s.catch_up(&events, now, &b));
        assert_eq!(s.timers.status(&TimerId::Workbench, now), TimerStatus::Running { remaining_ms: 22 * MIN });
        assert_eq!(s.timers.status(&TimerId::Freezer, now), TimerStatus::Idle);
        assert_eq!(s.timers.status(&TimerId::Reactor, now), TimerStatus::Idle);
        assert_eq!(s.log_seen_ms, at(17, 0));
        // Running it again changes nothing.
        let before = s.clone();
        assert!(!s.catch_up(&events, now + MIN, &b));
        assert_eq!(s, before);
        // A use right at the end of the log with no hands line is settled as a plain use.
        let mut s = AppState::default();
        s.settings.chem_lab_timers = true;
        assert!(s.catch_up(&[(now - 10_000, ReactorUsed)], now, &b));
        assert_eq!(s.timers.get(&TimerId::Reactor).unwrap().started_ms, now - 10_000);
        // First run ever: only the last two hours count.
        let mut s = AppState::default();
        s.settings.chem_lab_timers = true;
        assert!(s.catch_up(&events, now, &b));
        assert_eq!(s.timers.status(&TimerId::Freezer, now), TimerStatus::Idle);
        assert_eq!(s.timers.get(&TimerId::Reactor).unwrap().started_ms, at(15, 50), "inside the window, so it counts");
    }

    #[test]
    fn a_harvest_a_few_minutes_early_restarts_the_room_and_adds_no_second_timer() {
        let b = Balance::default();
        let mut s = AppState::default();
        s.on_game_event(GameEvent::MapLoaded, 0, &b);
        s.on_game_event(GameEvent::GrowTableUsed, 3 * MIN, &b);
        let run = *s.timers.get(&TimerId::Grow(s.grow_rooms[0].id)).unwrap();
        let run_ms = run.ends_ms - run.started_ms;
        // Back in the settlement with 7% of the run still to go, as in a real log
        // (harvests at 12:03 AM and 12:59 AM against a one-hour timer).
        let early = run.started_ms + run_ms * 93 / 100;
        s.on_game_event(GameEvent::MapLoaded, early - MIN, &b);
        assert!(s.on_game_event(GameEvent::GrowTableUsed, early, &b));
        assert_eq!(s.grow_rooms.len(), 1, "no second grow room");
        assert_eq!(s.timers.get(&TimerId::Grow(s.grow_rooms[0].id)).unwrap().started_ms, early, "the next run starts now");
        // The other tables in the same visit keep counting from the last one.
        assert!(s.on_game_event(GameEvent::GrowTableUsed, early + MIN, &b));
        assert_eq!(s.grow_rooms.len(), 1);
    }

    #[test]
    fn a_harvest_after_a_settlement_switch_while_timers_run_is_a_new_room() {
        let b = Balance::default();
        let mut s = AppState::default();
        s.on_game_event(GameEvent::MapLoaded, 0, &b);
        s.on_game_event(GameEvent::GrowTableUsed, 0, &b);
        let home = s.grow_rooms[0].id;
        assert!(s.rename_grow_room(home, "  Home  "));
        assert_eq!(s.grow_room_name(home), Some("Home"));

        // Ten minutes later in a friend's settlement: Home is still counting, so this is another room.
        s.on_game_event(GameEvent::MapLoaded, 9 * MIN, &b);
        assert!(s.on_game_event(GameEvent::GrowTableUsed, 10 * MIN, &b));
        assert_eq!(s.grow_rooms.len(), 2);
        let friend = s.grow_rooms[1].id;
        assert_eq!(s.timers.get(&TimerId::Grow(home)).unwrap().started_ms, 0, "Home is untouched");
        assert_eq!(s.timers.get(&TimerId::Grow(friend)).unwrap().started_ms, 10 * MIN);

        // Back home after Home is ready (friend's room still has 5 minutes left): Home restarts, no third room.
        s.on_game_event(GameEvent::MapLoaded, 64 * MIN, &b);
        assert!(s.on_game_event(GameEvent::GrowTableUsed, 65 * MIN, &b));
        assert_eq!(s.grow_rooms.len(), 2);
        assert_eq!(s.timers.get(&TimerId::Grow(home)).unwrap().started_ms, 65 * MIN);
        assert_eq!(s.timers.get(&TimerId::Grow(friend)).unwrap().started_ms, 10 * MIN);

        // Both ready: the one that has been waiting longest is picked.
        s.on_game_event(GameEvent::MapLoaded, 200 * MIN, &b);
        s.on_game_event(GameEvent::GrowTableUsed, 200 * MIN, &b);
        assert_eq!(s.timers.get(&TimerId::Grow(friend)).unwrap().started_ms, 200 * MIN);
    }

    #[test]
    fn collecting_tax_starts_the_tax_timer() {
        let b = Balance::default();
        let mut s = AppState::default();
        assert!(s.on_game_event(GameEvent::TaxCollected, 0, &b));
        let t = *s.timers.get(&TimerId::Tax).unwrap();
        assert_eq!((t.started_ms, t.ends_ms, t.auto), (0, 60 * MIN, true));
        assert!(!s.on_game_event(GameEvent::TaxCollected, 40 * MIN, &b), "checking the van early does not reset the wait");
        assert!(s.on_game_event(GameEvent::TaxCollected, 61 * MIN, &b), "ready: collecting starts the next wait");
        assert_eq!(s.timers.get(&TimerId::Tax).unwrap().started_ms, 61 * MIN);

        // The wait is the user's to set.
        s.tax_minutes = 45;
        assert!(s.start_timer(&TimerId::Tax, 0, false, &b));
        assert_eq!(s.timers.get(&TimerId::Tax).unwrap().ends_ms, 45 * MIN);

        // Switched off: the running timer goes and collections are ignored.
        s.settings.tax_timer = false;
        s.sanitize();
        assert_eq!(s.timers.status(&TimerId::Tax, MIN), TimerStatus::Idle);
        assert!(!s.on_game_event(GameEvent::TaxCollected, 200 * MIN, &b));
        assert_eq!(s.timers.status(&TimerId::Tax, 200 * MIN), TimerStatus::Idle);
        // Automatic timers off: nothing starts by itself, tax included.
        let mut s = AppState::default();
        s.settings.auto_timers = false;
        assert!(!s.on_game_event(GameEvent::TaxCollected, 0, &b));
    }

    #[test]
    fn removing_a_room_clears_its_timer_and_the_list_is_capped() {
        let b = Balance::default();
        let mut s = AppState::default();
        s.on_game_event(GameEvent::GrowTableUsed, 0, &b);
        let id = s.grow_rooms[0].id;
        s.remove_grow_room(id);
        assert!(s.grow_rooms.is_empty());
        assert_eq!(s.timers.status(&TimerId::Grow(id), 0), TimerStatus::Idle);
        assert!(!s.start_timer(&TimerId::Grow(id), 0, false, &b), "no timer for a room that is gone");
        for _ in 0..20 {
            s.add_grow_room(false);
        }
        assert_eq!(s.grow_rooms.len(), MAX_GROW_ROOMS);
        assert!(!s.rename_grow_room(s.grow_rooms[0].id, "   "));
    }

    #[test]
    fn default_state_round_trips() {
        let s = AppState::default();
        assert_eq!(AppState::from_json(&s.to_json()).unwrap(), s);
    }

    #[test]
    fn partial_and_out_of_range_files_load_safely() {
        let s = AppState::from_json(r#"{"lab":{"reactor_tier":9},"settings":{"box_thickness":0,"some_future_field":1},"tables":[{"pots":["epic"],"fan":true}]}"#).unwrap();
        assert_eq!(s.lab.reactor_tier, 3);
        assert_eq!(s.settings.box_thickness, 1);
        assert!(s.settings.overlay_enabled);
        assert_eq!(s.grow_rooms.len(), 1, "old tables get a grow room");
        assert_eq!(s.grow_rooms[0].tables[0].pots.len(), 6);
        assert!(s.grow_rooms[0].tables[0].fan);
    }

    #[test]
    fn old_tables_move_into_the_grow_rooms_six_to_a_room() {
        let t = r#"{"pots":["epic"],"uv_lamp":true}"#;
        let tables = [t; 8].join(",");
        let json = format!(r#"{{"version":1,"grow_rooms":[{{"id":3,"name":"Home"}}],"tables":[{tables}]}}"#);
        let s = AppState::from_json(&json).unwrap();
        assert_eq!(s.grow_rooms.len(), 2);
        assert_eq!((s.grow_rooms[0].id, s.grow_rooms[0].tables.len()), (3, 6), "the first room gets the first six");
        assert_eq!(s.grow_rooms[1].tables.len(), 2);
        let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
        assert!(saved.get("tables").is_none(), "the old list is not written back");
        let again = AppState::from_json(&s.to_json()).unwrap();
        assert_eq!(again, s, "moving happens once");
        // The old default (one empty table) makes no room.
        let s = AppState::from_json(r#"{"tables":[{"pots":[null,null,null,null,null,null]}]}"#).unwrap();
        assert!(s.grow_rooms.is_empty());
    }

    #[test]
    fn grow_timer_waits_for_the_slowest_planted_table() {
        use crate::grow::Bush;
        let b = Balance::default();
        let mut s = AppState::default();
        let room = s.add_grow_room(true).unwrap();
        assert_eq!(s.grow_room_secs(room, &b), Some(3600.0), "nothing planted: base time");
        // Table 0: empty, no upgrades. Table 1: planted with a UV lamp. Table 2: planted, all upgrades.
        let mut uv = GrowTable { uv_lamp: true, ..GrowTable::empty(&b) };
        uv.pots[0] = Some(Bush::Epic);
        let mut all = GrowTable { fan: true, water_pump: true, uv_lamp: true, ..GrowTable::empty(&b) };
        all.pots[0] = Some(Bush::Uncommon);
        s.grow_rooms[0].tables.push(uv);
        s.grow_rooms[0].tables.push(all);
        let id = TimerId::Grow(room);
        assert!(s.start_timer(&id, 0, true, &b));
        let ends = s.timers.get(&id).unwrap().ends_ms;
        assert_eq!(ends, (3600.0 / 1.24 * 1000.0_f64).round() as u64);
        assert_eq!(s.timers.status(&TimerId::Reactor, 0), TimerStatus::Idle);
    }

    #[test]
    fn chem_lab_timers_off_ignores_the_lab_and_clears_its_timers() {
        use GameEvent::*;
        let b = Balance::default();
        let mut s = AppState::default();
        s.settings.chem_lab_timers = true; // a new install has no lab
        s.on_game_event(ReactorUsed, 0, &b);
        s.on_game_event(HandsFreed, 100, &b);
        assert!(s.timers.get(&TimerId::Reactor).is_some());
        s.settings.chem_lab_timers = false;
        assert!(s.drop_hidden_timers());
        assert!(s.timers.get(&TimerId::Reactor).is_none());
        s.on_game_event(FreezerUsed, MIN, &b);
        s.on_game_event(HandsFreed, MIN + 100, &b);
        assert!(s.timers.get(&TimerId::Freezer).is_none());
        // The workbench is not part of the lab and still starts.
        s.on_game_event(WorkbenchUsed, 2 * MIN, &b);
        s.on_game_event(HandsFreed, 2 * MIN + 100, &b);
        assert!(s.timers.get(&TimerId::Workbench).is_some());
    }
}

#[cfg(test)]
mod default_tier_tests {
    use super::*;
    use crate::collections::Tier;

    #[test]
    fn a_new_install_hides_basic_and_additional_sets_but_an_existing_choice_is_kept() {
        let fresh = AppState::default();
        assert_eq!(fresh.settings.hidden_tiers, vec![Tier::Basic, Tier::Additional]);
        let saved = AppState::from_json(r#"{"settings":{"hidden_tiers":[]}}"#).unwrap();
        assert!(saved.settings.hidden_tiers.is_empty(), "a player who showed every tier keeps that");
        assert!(AppState::default().to_json().contains("hidden_tiers"));
    }

    #[test]
    fn a_new_install_starts_with_no_grow_room_and_no_chem_lab() {
        let fresh = AppState::default();
        assert!(fresh.grow_rooms.is_empty());
        assert!(!fresh.settings.chem_lab_timers);
        let saved = AppState::from_json(r#"{"settings":{"chem_lab_timers":true},"lab":{"regular_reagents":6}}"#).unwrap();
        assert!(saved.settings.chem_lab_timers && saved.lab.regular_reagents == 6, "a set-up lab is kept");
    }
}
