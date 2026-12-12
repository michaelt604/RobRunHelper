//! Hotkey peek: while a key is held in the game, a small panel shows the
//! timers and a line about the session, and vanishes when the key is let go.
//!
//! This module decides when the panel shows, what it says and where
//! everything goes. The app only polls the key state (it installs no hooks),
//! and draws the shapes and text listed by [`layout`].

use crate::collections::{SetProgress, Tier};
use crate::grid::Rect;
use crate::runs::{stats, Session};
use crate::state::AppState;
use crate::timers::{TimerId, TimerStatus};
use serde::{Deserialize, Serialize};

/// The keys offered for the peek. A short list of keys that are safe to hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeekKey {
    LeftAlt,
    RightAlt,
    CapsLock,
    /// The key under Esc (` and ~ on a US keyboard). The default: Alt is taken by too
    /// much in games and Windows.
    #[default]
    Grave,
    F2,
    F3,
    F4,
    Mouse4,
    Mouse5,
}

impl PeekKey {
    pub const ALL: [PeekKey; 9] =
        [PeekKey::LeftAlt, PeekKey::RightAlt, PeekKey::CapsLock, PeekKey::Grave, PeekKey::F2, PeekKey::F3, PeekKey::F4, PeekKey::Mouse4, PeekKey::Mouse5];

    /// The Windows virtual-key code.
    pub fn vk(self) -> u16 {
        match self {
            PeekKey::LeftAlt => 0xA4,
            PeekKey::RightAlt => 0xA5,
            PeekKey::CapsLock => 0x14,
            PeekKey::Grave => 0xC0,
            PeekKey::F2 => 0x71,
            PeekKey::F3 => 0x72,
            PeekKey::F4 => 0x73,
            PeekKey::Mouse4 => 0x05,
            PeekKey::Mouse5 => 0x06,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PeekKey::LeftAlt => "Left Alt",
            PeekKey::RightAlt => "Right Alt",
            PeekKey::CapsLock => "Caps Lock",
            PeekKey::Grave => "` (under Esc)",
            PeekKey::F2 => "F2",
            PeekKey::F3 => "F3",
            PeekKey::F4 => "F4",
            PeekKey::Mouse4 => "Mouse 4",
            PeekKey::Mouse5 => "Mouse 5",
        }
    }
}

/// How long the key must be held before the panel shows, so a quick tap
/// (or Alt+Tab) does not flash it.
pub const HOLD_MS: u64 = 180;

/// Tracks the key and decides whether the panel is showing.
#[derive(Debug, Default)]
pub struct Hold {
    down_since: Option<u64>,
}

impl Hold {
    /// Call on every poll. Returns true while the panel should be visible.
    pub fn update(&mut self, key_down: bool, game_focused: bool, now_ms: u64) -> bool {
        if !key_down || !game_focused {
            self.down_since = None;
            return false;
        }
        now_ms.saturating_sub(*self.down_since.get_or_insert(now_ms)) >= HOLD_MS
    }
}

/// The `+F and `+G switches (` being the key under Esc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chord {
    /// `+F: hide or show the highlight boxes.
    Boxes,
    /// `+G: hide or show the on-screen timers.
    Timers,
}

/// The key held for the chords: the key under Esc. `VK_OEM_3` on a US layout; the app
/// asks Windows which key sits under Esc on the player's own layout.
pub const VK_UNDER_ESC: u16 = 0xC0;
/// Scan code of the key under Esc, the same on every layout.
pub const SCAN_UNDER_ESC: u32 = 0x29;
pub const VK_F: u16 = 0x46;
pub const VK_G: u16 = 0x47;

/// Notices `+F and `+G from polled key states. A chord counts once per press of the
/// letter. While the chord key is held for a chord the peek must not open on that same
/// key, so `used_mod` stays true until it is let go.
#[derive(Debug, Default)]
pub struct Chords {
    f_down: bool,
    g_down: bool,
    pub used_mod: bool,
}

impl Chords {
    pub fn update(&mut self, held: bool, f: bool, g: bool) -> Option<Chord> {
        let fired = match (held, f && !self.f_down, g && !self.g_down) {
            (true, true, _) => Some(Chord::Boxes),
            (true, _, true) => Some(Chord::Timers),
            _ => None,
        };
        self.f_down = f;
        self.g_down = g;
        if fired.is_some() {
            self.used_mod = true;
        } else if !held {
            self.used_mod = false;
        }
        fired
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    /// 0.0 to 1.0.
    pub progress: f32,
    pub done: bool,
}

/// One collection set that is complete or nearly so.
#[derive(Debug, Clone, PartialEq)]
pub struct SetRow {
    /// "Can pack ×2" or "1 missing".
    pub head: String,
    /// The tier, and what is still needed.
    pub detail: String,
    pub ready: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Content {
    pub timers: Vec<Row>,
    /// The sets closest to done, at most `MAX_SETS`. Empty until something was counted.
    pub sets: Vec<SetRow>,
    pub footer: String,
}

/// Most sets the panel lists.
pub const MAX_SETS: usize = 4;
/// Longest detail line, in characters; longer ones end in an ellipsis.
const DETAIL_CHARS: usize = 46;

/// The sets closest to done out of `sets`, which is already ordered that way. A set
/// counts once the player holds at least one of its items.
pub fn closest_sets(sets: &[SetProgress]) -> Vec<SetRow> {
    sets.iter()
        .filter(|s| !s.hidden && s.items.iter().any(|i| i.have > 0))
        .take(MAX_SETS)
        .map(|s| {
            let tier = match s.tier {
                Tier::Basic => "Basic",
                Tier::Additional => "Additional",
                Tier::Special => "Special",
                Tier::Top => "Top tier",
            };
            let ready = s.packs > 0;
            let names: Vec<String> = s
                .items
                .iter()
                .filter(|i| ready || i.have < i.need)
                .map(|i| if !ready && i.need - i.have > 1 { format!("{} ×{}", i.name, i.need - i.have) } else { i.name.clone() })
                .collect();
            let mut detail = format!("{tier}: {}{}", if ready { "" } else { "needs " }, names.join(", "));
            if detail.chars().count() > DETAIL_CHARS {
                detail = detail.chars().take(DETAIL_CHARS - 1).collect::<String>().trim_end().to_string() + "…";
            }
            SetRow { head: if ready { format!("Can pack ×{}", s.packs) } else { format!("{} missing", s.missing) }, detail, ready }
        })
        .collect()
}

fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn duration_words(secs: u64) -> String {
    let (h, m) = (secs / 3600, secs / 60 % 60);
    if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

/// What the panel says right now. `wall_ms` is the clock the timers run on.
/// Timers that are ready come first, then the ones closest to done.
pub fn content(state: &AppState, session: &Session, sets: &[SetProgress], wall_ms: u64) -> Content {
    let ids = state.grow_rooms.iter().map(|r| (TimerId::Grow(r.id), r.name.clone())).chain([
        (TimerId::Reactor, "Reactor".to_string()),
        (TimerId::Freezer, "Freezer".to_string()),
        (TimerId::Workbench, "Cargo Workbench".to_string()),
        (TimerId::Tax, "Settlement tax".to_string()),
    ]);
    let mut rows: Vec<(u64, Row)> = ids
        .filter_map(|(id, label)| {
            let t = state.timers.get(&id)?;
            let total = t.ends_ms.saturating_sub(t.started_ms).max(1) as f32;
            Some(match state.timers.status(&id, wall_ms) {
                TimerStatus::Running { remaining_ms } => {
                    (remaining_ms, Row { label, value: clock(remaining_ms.div_ceil(1000)), progress: 1.0 - remaining_ms as f32 / total, done: false })
                }
                _ => (0, Row { label, value: "Ready".into(), progress: 1.0, done: true }),
            })
        })
        .collect();
    rows.sort_by_key(|(left, _)| *left);

    let mut footer = format!("This session: {}", duration_words(session.played_secs()));
    let s = stats(&session.runs);
    if s.runs > 0 {
        footer += &format!(", {} {}", s.runs, if s.runs == 1 { "run" } else { "runs" });
        if let Some(pct) = s.survival_pct {
            footer += &format!(", {pct}% survived");
        }
    }
    Content { timers: rows.into_iter().map(|(_, r)| r).collect(), sets: closest_sets(sets), footer }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// Condensed italic capitals, like the game's headings.
    Heading,
    /// Condensed digits for countdowns.
    Number,
    Body,
}

/// One thing to draw, in pixels relative to the panel's top-left corner.
/// Colours are 0xAARRGGBB, not premultiplied.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Fill { rect: Rect, argb: u32 },
    /// `x` is the left edge, right edge or centre depending on `align`; `y` is the top of the text.
    Text { x: i32, y: i32, px: i32, face: Face, align: Align, argb: u32, text: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    /// Where the panel goes, relative to the game's client area.
    pub rect: Rect,
    pub ops: Vec<Op>,
}

const CARD: u32 = 0xF01E_1F1C;
const TEXT: u32 = 0xFFEC_EBE6;
const MUTED: u32 = 0xFFA9_A89F;
const GOLD: u32 = 0xFFF2_B72E;
const TRACK: u32 = 0xFF3A_3B37;

/// Lays the panel out in the middle of a game window of the given size.
/// Sizes scale with the window height (designed at 1080).
pub fn layout(c: &Content, client_w: i32, client_h: i32) -> Panel {
    let k = (f64::from(client_h) / 1080.0).clamp(0.6, 3.0);
    let s = |v: f64| (v * k).round() as i32;
    let (card_w, pad, row_h) = (s(420.0).min(client_w.max(1)), s(22.0), s(50.0));
    let rows = c.timers.len().max(1) as i32;
    let timers_h = pad + s(30.0) + rows * row_h + pad - s(8.0);
    // With sets to show, a second card stands beside the timers.
    let gap = s(16.0);
    let two = !c.sets.is_empty() && 2 * card_w + gap <= client_w;
    let set_h = s(46.0);
    let sets_h = pad + s(30.0) + c.sets.len() as i32 * set_h + pad - s(8.0);
    let w = if two { 2 * card_w + gap } else { card_w };
    let card_h = if two { timers_h.max(sets_h) } else { timers_h };
    let h = card_h + s(6.0) + s(28.0);
    let mut ops = vec![Op::Fill { rect: Rect { x: 0, y: 0, w: card_w, h: timers_h }, argb: CARD }];
    ops.push(Op::Text { x: pad, y: pad - s(4.0), px: s(22.0), face: Face::Heading, align: Align::Left, argb: TEXT, text: "TIMERS".into() });
    let mut y = pad + s(30.0);
    if c.timers.is_empty() {
        ops.push(Op::Text { x: pad, y: y + s(10.0), px: s(16.0), face: Face::Body, align: Align::Left, argb: MUTED, text: "No timers running".into() });
    }
    for r in &c.timers {
        ops.push(Op::Text { x: pad, y: y + s(8.0), px: s(17.0), face: Face::Body, align: Align::Left, argb: TEXT, text: r.label.clone() });
        ops.push(Op::Text { x: card_w - pad, y, px: s(28.0), face: Face::Number, align: Align::Right, argb: if r.done { GOLD } else { TEXT }, text: r.value.clone() });
        let bar = Rect { x: pad, y: y + s(36.0), w: card_w - 2 * pad, h: s(4.0).max(2) };
        ops.push(Op::Fill { rect: bar, argb: TRACK });
        let filled = (f64::from(bar.w) * f64::from(r.progress.clamp(0.0, 1.0))).round() as i32;
        if filled > 0 {
            ops.push(Op::Fill { rect: Rect { w: filled, ..bar }, argb: GOLD });
        }
        y += row_h;
    }
    if two {
        let x0 = card_w + gap;
        ops.push(Op::Fill { rect: Rect { x: x0, y: 0, w: card_w, h: sets_h }, argb: CARD });
        ops.push(Op::Text { x: x0 + pad, y: pad - s(4.0), px: s(22.0), face: Face::Heading, align: Align::Left, argb: TEXT, text: "SETS CLOSEST TO DONE".into() });
        let mut y = pad + s(30.0);
        for r in &c.sets {
            ops.push(Op::Text { x: x0 + pad, y, px: s(20.0), face: Face::Number, align: Align::Left, argb: if r.ready { GOLD } else { TEXT }, text: r.head.clone() });
            ops.push(Op::Text { x: x0 + pad, y: y + s(22.0), px: s(13.0), face: Face::Body, align: Align::Left, argb: MUTED, text: r.detail.clone() });
            y += set_h;
        }
    }
    // The footer sits under the cards on its own dark strip so it reads over any scene.
    ops.push(Op::Fill { rect: Rect { x: 0, y: card_h + s(6.0), w, h: s(28.0) }, argb: 0xB000_0000 });
    ops.push(Op::Text { x: w / 2, y: card_h + s(10.0), px: s(14.0), face: Face::Body, align: Align::Center, argb: TEXT, text: c.footer.clone() });
    Panel { rect: Rect { x: (client_w - w) / 2, y: (client_h - h) / 2, w, h }, ops }
}

/// Fills `rect` in a premultiplied 0xAARRGGBB canvas `w` pixels wide, replacing what was there.
pub fn fill(pixels: &mut [u32], w: i32, rect: Rect, argb: u32) {
    if w <= 0 {
        return;
    }
    let h = pixels.len() as i32 / w;
    let a = argb >> 24;
    let ch = |shift: u32| ((argb >> shift & 0xFF) * a + 127) / 255;
    let pre = a << 24 | ch(16) << 16 | ch(8) << 8 | ch(0);
    for y in rect.y.max(0)..(rect.y + rect.h).min(h) {
        let row = (y * w) as usize;
        pixels[row + rect.x.max(0) as usize..row + (rect.x + rect.w).clamp(0, w) as usize].fill(pre);
    }
}

/// Blends a text pixel over a premultiplied canvas pixel. `coverage` is 0 to 255
/// from the text mask; `argb` is the text colour.
pub fn blend(dst: u32, argb: u32, coverage: u32) -> u32 {
    let a = (argb >> 24) * coverage / 255;
    let mix = |shift: u32| {
        let (s, d) = (argb >> shift & 0xFF, dst >> shift & 0xFF);
        (s * a + d * (255 - a) + 127) / 255
    };
    let alpha = a + (dst >> 24) * (255 - a) / 255;
    alpha.min(255) << 24 | mix(16) << 16 | mix(8) << 8 | mix(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runs::{Outcome, Run};
    use crate::Balance;

    #[test]
    fn shows_only_after_a_short_hold_and_only_over_the_game() {
        let mut h = Hold::default();
        assert!(!h.update(true, true, 1000));
        assert!(!h.update(true, true, 1100), "a tap does not flash the panel");
        assert!(h.update(true, true, 1180));
        assert!(h.update(true, true, 5000));
        assert!(!h.update(false, true, 5040), "gone as soon as the key is let go");
        assert!(!h.update(true, true, 5080), "a new press starts a new hold");
        assert!(h.update(true, true, 5300));
        assert!(!h.update(true, false, 5340), "hidden when the game is not in front");
        assert!(!h.update(true, true, 5380));
    }

    #[test]
    fn chords_fire_once_per_press_and_keep_the_peek_shut() {
        let mut c = Chords::default();
        assert_eq!(c.update(false, true, false), None, "F alone is just F");
        assert_eq!(c.update(false, false, false), None);
        assert_eq!(c.update(true, false, false), None);
        assert!(!c.used_mod);
        assert_eq!(c.update(true, true, false), Some(Chord::Boxes));
        assert_eq!(c.update(true, true, false), None, "held F does not repeat");
        assert!(c.used_mod, "this hold of the chord key belongs to the chord");
        assert_eq!(c.update(true, false, true), Some(Chord::Timers));
        assert_eq!(c.update(false, false, false), None);
        assert!(!c.used_mod);
        // F pressed first and the chord key after it is not a chord.
        assert_eq!(c.update(false, true, false), None);
        assert_eq!(c.update(true, true, false), None);
    }

    #[test]
    fn lists_running_timers_ready_first_with_a_session_line() {
        let b = Balance::default();
        let mut s = AppState::default();
        let mut session = Session::default();
        assert_eq!(content(&s, &session, &[], 0), Content { timers: vec![], sets: vec![], footer: "This session: 0 min".into() });

        let home = s.add_grow_room(false).unwrap();
        s.start_timer(&TimerId::Grow(home), 0, true, &b); // 60 min
        s.start_timer(&TimerId::Freezer, 0, true, &b); // 30 min
        s.rename_grow_room(home, "Home");
        session.started_ms = Some(0);
        session.last_ms = (2 * 3600 + 10 * 60) * 1000;
        let run = |n: u64, outcome| Run { entered_ms: n, robber_ms: n, ended_ms: n + 1000, outcome, bag_in: None, bag_out: None };
        session.runs = vec![run(1, Outcome::Escaped), run(2, Outcome::Escaped), run(3, Outcome::Arrested), run(4, Outcome::Escaped)];

        let c = content(&s, &session, &[], 31 * 60_000);
        assert_eq!(c.footer, "This session: 2 h 10 min, 4 runs, 75% survived");
        assert_eq!(c.timers.len(), 2, "the reactor is idle and left out");
        assert_eq!((c.timers[0].label.as_str(), c.timers[0].value.as_str(), c.timers[0].done), ("Freezer", "Ready", true));
        assert_eq!((c.timers[1].label.as_str(), c.timers[1].value.as_str(), c.timers[1].done), ("Home", "29:00", false));
        assert!((c.timers[1].progress - 31.0 / 60.0).abs() < 0.001);
    }

    #[test]
    fn panel_is_centred_scales_with_the_window_and_stays_inside_itself() {
        let c = Content {
            timers: vec![
                Row { label: "Home".into(), value: "53:00".into(), progress: 0.5, done: false },
                Row { label: "Freezer".into(), value: "Ready".into(), progress: 1.0, done: true },
            ],
            sets: vec![],
            footer: "This session: 10 min".into(),
        };
        let small = layout(&c, 1920, 1080);
        let big = layout(&c, 3840, 2160);
        assert_eq!(small.rect.w, 420);
        assert_eq!(big.rect.w, 840);
        assert_eq!(small.rect.x, (1920 - 420) / 2);
        assert_eq!(small.rect.y, (1080 - small.rect.h) / 2);
        for p in [&small, &big, &layout(&Content::default(), 800, 600)] {
            for op in &p.ops {
                if let Op::Fill { rect, .. } = op {
                    assert!(rect.x >= 0 && rect.y >= 0 && rect.x + rect.w <= p.rect.w && rect.y + rect.h <= p.rect.h, "{rect:?} outside {:?}", p.rect);
                }
            }
        }
        let texts = |p: &Panel| p.ops.iter().filter_map(|op| if let Op::Text { text, .. } = op { Some(text.clone()) } else { None }).collect::<Vec<_>>();
        assert_eq!(texts(&small), ["TIMERS", "Home", "53:00", "Freezer", "Ready", "This session: 10 min"]);
        assert!(texts(&layout(&Content::default(), 800, 600)).contains(&"No timers running".to_string()));
    }

    #[test]
    fn lists_the_sets_closest_to_done_in_a_second_card() {
        use crate::collections::ItemProgress;
        let item = |name: &str, need, have| ItemProgress { id: name.to_lowercase(), name: name.into(), need, have, places: vec![] };
        let set = |tier, items: Vec<ItemProgress>| {
            let packs = items.iter().map(|i| i.have / i.need).min().unwrap();
            let missing = items.iter().filter(|i| i.have < i.need).count() as u32;
            SetProgress { index: 0, hidden: false, tier, items, packs, missing }
        };
        let sets = [
            set(Tier::Special, vec![item("ZTX Console", 1, 2), item("MAFFI Ring", 1, 6)]),
            set(Tier::Basic, vec![item("Alcohol", 10, 3), item("Severka Bottle", 1, 1)]),
            set(Tier::Top, vec![item("POLEX Watch", 1, 0), item("PRIDE Ring", 1, 0)]),
        ];
        let rows = closest_sets(&sets);
        assert_eq!(rows.len(), 2, "a set with none of its items is left out");
        assert_eq!((rows[0].head.as_str(), rows[0].detail.as_str(), rows[0].ready), ("Can pack ×2", "Special: ZTX Console, MAFFI Ring", true));
        assert_eq!((rows[1].head.as_str(), rows[1].detail.as_str(), rows[1].ready), ("1 missing", "Basic: needs Alcohol ×7", false));

        let c = Content { timers: vec![], sets: rows, footer: String::new() };
        let p = layout(&c, 1920, 1080);
        assert_eq!(p.rect.w, 420 * 2 + 16);
        assert_eq!(p.rect.x, (1920 - p.rect.w) / 2);
        for op in &p.ops {
            if let Op::Fill { rect, .. } = op {
                assert!(rect.x >= 0 && rect.y >= 0 && rect.x + rect.w <= p.rect.w && rect.y + rect.h <= p.rect.h, "{rect:?} outside {:?}", p.rect);
            }
        }
        // A window too narrow for two cards keeps the timers alone.
        assert_eq!(layout(&c, 700, 1080).rect.w, 420);
    }

    #[test]
    fn fills_and_blends_premultiplied_pixels() {
        let mut px = vec![0u32; 4 * 2];
        fill(&mut px, 4, Rect { x: 1, y: 0, w: 9, h: 1 }, 0x80FF_0000);
        assert_eq!(px, [0, 0x8080_0000, 0x8080_0000, 0x8080_0000, 0, 0, 0, 0], "clipped to the canvas");
        assert_eq!(blend(0xFF00_0000, 0xFFFF_FFFF, 255), 0xFFFF_FFFF);
        assert_eq!(blend(0xFF00_0000, 0xFFFF_FFFF, 0), 0xFF00_0000);
        assert_eq!(blend(0, 0xFFFF_FFFF, 128), 0x8080_8080, "text over nothing stays premultiplied");
    }
}
