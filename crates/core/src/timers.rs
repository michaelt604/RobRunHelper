//! Countdown timers. Times are wall-clock milliseconds since the Unix epoch,
//! passed in by the caller, so timers survive an app restart and the logic
//! is testable without a clock.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a timer is counting down for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimerId {
    /// One grow room (one per settlement), by its id. Counted from the last harvest.
    Grow(u32),
    Reactor,
    Freezer,
    /// The Cargo Workbench, where stolen cargo is opened.
    Workbench,
    /// Settlement tax in one settlement, by its id. Counted from the last collection
    /// at the Debt Collectors' Van.
    Tax(u32),
}

impl TimerId {
    /// Stable key used in saved state and by the UI: `grow-1`, `reactor`, `freezer`.
    pub fn key(&self) -> String {
        match self {
            TimerId::Grow(id) => format!("grow-{id}"),
            TimerId::Reactor => "reactor".into(),
            TimerId::Freezer => "freezer".into(),
            TimerId::Workbench => "workbench".into(),
            TimerId::Tax(id) => format!("tax-{id}"),
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        match key {
            "reactor" => Some(TimerId::Reactor),
            "freezer" => Some(TimerId::Freezer),
            "workbench" => Some(TimerId::Workbench),
            k => match k.strip_prefix("tax-") {
                Some(id) => id.parse().ok().map(TimerId::Tax),
                None => k.strip_prefix("grow-")?.parse().ok().map(TimerId::Grow),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RunningTimer {
    pub started_ms: u64,
    pub ends_ms: u64,
    /// True when the app started it by itself (from the log or screen).
    #[serde(default)]
    pub auto: bool,
    /// True once the "finished" notification has been shown.
    #[serde(default)]
    pub notified: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerStatus {
    Idle,
    Running { remaining_ms: u64 },
    Done,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TimerBoard {
    running: BTreeMap<String, RunningTimer>,
}

impl TimerBoard {
    pub fn start(&mut self, id: &TimerId, now_ms: u64, duration_secs: f64, auto: bool) {
        let dur = (duration_secs.max(0.0) * 1000.0).round() as u64;
        self.running.insert(id.key(), RunningTimer { started_ms: now_ms, ends_ms: now_ms + dur, auto, notified: false });
    }

    pub fn reset(&mut self, id: &TimerId) {
        self.running.remove(&id.key());
    }

    /// Moves a timer saved under an old key to a new one.
    pub fn rekey(&mut self, old: &str, id: &TimerId) {
        if let Some(t) = self.running.remove(old) {
            self.running.insert(id.key(), t);
        }
    }

    pub fn has_key(&self, key: &str) -> bool {
        self.running.contains_key(key)
    }

    pub fn get(&self, id: &TimerId) -> Option<&RunningTimer> {
        self.running.get(&id.key())
    }

    pub fn status(&self, id: &TimerId, now_ms: u64) -> TimerStatus {
        match self.get(id) {
            None => TimerStatus::Idle,
            Some(t) if now_ms >= t.ends_ms => TimerStatus::Done,
            Some(t) => TimerStatus::Running { remaining_ms: t.ends_ms - now_ms },
        }
    }

    /// Timers that have finished and not been announced yet. Marks them announced.
    pub fn take_finished(&mut self, now_ms: u64) -> Vec<TimerId> {
        let mut out = Vec::new();
        for (k, t) in self.running.iter_mut() {
            if !t.notified && now_ms >= t.ends_ms {
                t.notified = true;
                if let Some(id) = TimerId::parse(k) {
                    out.push(id);
                }
            }
        }
        out
    }

    /// Earliest end time among timers still waiting to be announced.
    pub fn next_end_ms(&self) -> Option<u64> {
        self.running.values().filter(|t| !t.notified).map(|t| t.ends_ms).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_then_finishes_and_announces_once() {
        let mut b = TimerBoard::default();
        let id = TimerId::Grow(2);
        assert_eq!(b.status(&id, 0), TimerStatus::Idle);
        b.start(&id, 1_000, 60.0, false);
        assert_eq!(b.status(&id, 31_000), TimerStatus::Running { remaining_ms: 30_000 });
        assert!(b.take_finished(31_000).is_empty());
        assert_eq!(b.status(&id, 61_000), TimerStatus::Done);
        assert_eq!(b.take_finished(61_000), vec![id.clone()]);
        assert!(b.take_finished(62_000).is_empty());
        b.reset(&id);
        assert_eq!(b.status(&id, 62_000), TimerStatus::Idle);
    }

    #[test]
    fn keys_round_trip_and_survive_json() {
        for id in [TimerId::Grow(7), TimerId::Reactor, TimerId::Freezer, TimerId::Workbench, TimerId::Tax(3)] {
            assert_eq!(TimerId::parse(&id.key()), Some(id));
        }
        assert_eq!(TimerId::parse("tax"), None, "the old single tax timer is moved by AppState::sanitize");
        let mut b = TimerBoard::default();
        b.start(&TimerId::Freezer, 5, 1.0, true);
        let json = serde_json::to_string(&b).unwrap();
        let back: TimerBoard = serde_json::from_str(&json).unwrap();
        assert_eq!(back, b);
        assert_eq!(back.next_end_ms(), Some(1005));
    }
}
