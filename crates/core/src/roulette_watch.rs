//! Reads roulette results off the screen, so the Roulette page moves on by itself.
//!
//! What the game shows (measured on 2560 x 1440 frames recorded at the table, 2026-12-12):
//! - While bets are open, a chip tray sits at the bottom centre: five slots (1k, 5k, 25k,
//!   50k, 100k), each a chip picture and a count, the selected slot filled lime. It is
//!   hidden while the wheel spins and the results show, and while the exchange is open.
//! - After the spin a "WINNERS" panel lists every winner as `name - $amount`, biggest
//!   first; the player's own line reads `You - $100.000` in gold.
//! - "Total Bet" at the top right is the whole table's, not the player's, so it is not used.
//! - The game log only says the table was used (`via RouletteTargetProvider`), not results.
//!
//! So a round is: tray shown (bets open), tray hidden (spin, results), tray shown again.
//! A "You" line in the winners panel while it was hidden means the round was won;
//! no such line means it was lost. Whether the player bet at all comes from the chip
//! counts in the tray: fewer chips when the tray hides than at their most during the
//! round means chips went on the table. When the counts can't be read, a bet is assumed.

use crate::bag::{parse_money, Word};

/// Chip values in the tray, left to right.
pub const TRAY_CHIPS: [u64; 5] = [1_000, 5_000, 25_000, 50_000, 100_000];

/// The tray strip, as fractions of the game picture's height (top, bottom) and, across,
/// as offsets from the picture's centre in picture heights (left, right).
pub const TRAY_TOP: f64 = 0.855;
pub const TRAY_BOTTOM: f64 = 0.905;
pub const TRAY_LEFT: f64 = -0.30;
pub const TRAY_RIGHT: f64 = 0.31;
/// Centre of the first slot's count and the distance between slots, in picture heights
/// from the picture's centre.
const COUNT_FIRST: f64 = -0.167;
const COUNT_PITCH: f64 = 0.1095;

/// Where the winners panel shows, as fractions of the picture's width and height.
pub const WINNERS_LEFT: f64 = 0.30;
pub const WINNERS_RIGHT: f64 = 0.70;
pub const WINNERS_TOP: f64 = 0.17;
pub const WINNERS_BOTTOM: f64 = 0.45;

/// The winning number's badge (a diamond, red, black or green, with the number in white)
/// shows for 2-3 s above the wheel after the spin. Inner box around the digits, as
/// offsets from the picture's centre in picture heights, and from the top.
pub const BADGE_HALF_W: f64 = 0.032;
pub const BADGE_TOP: f64 = 0.13;
pub const BADGE_BOTTOM: f64 = 0.19;

/// Colour of a pocket, or of the winning number's badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Colour {
    Red,
    Black,
    Green,
}

impl Colour {
    pub fn of(n: u8) -> Colour {
        if n == 0 {
            Colour::Green
        } else if crate::roulette::RED.contains(&n) {
            Colour::Red
        } else {
            Colour::Black
        }
    }
}

/// Near-white, unsaturated: the badge's digits.
fn digit_px(p: &[u8]) -> bool {
    let (mn, mx) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
    mn > 170 && mx - mn < 60
}

/// The badge's colour, when a badge shows in the digit box (BGRA): enough white digits
/// on a red, dark or green fill.
pub fn badge(bgra: &[u8]) -> Option<Colour> {
    let px: Vec<&[u8; 4]> = bgra.as_chunks::<4>().0.iter().collect();
    if px.is_empty() {
        return None;
    }
    let n = px.len() as f64;
    let share = |f: &dyn Fn(i32, i32, i32) -> bool| px.iter().filter(|p| f(p[2] as i32, p[1] as i32, p[0] as i32)).count() as f64 / n;
    let white = px.iter().filter(|p| digit_px(&p[..])).count() as f64 / n;
    if white < 0.04 {
        return None;
    }
    let red = share(&|r, g, b| r > 170 && g < 120 && b < 120);
    let green = share(&|r, g, b| g > 110 && g > r + 40 && g > b + 20);
    let dark = share(&|r, g, b| r.max(g).max(b) < 70);
    if red > 0.2 {
        Some(Colour::Red)
    } else if green > 0.2 {
        Some(Colour::Green)
    } else if dark > 0.2 {
        Some(Colour::Black)
    } else {
        None
    }
}

/// The badge's digits black on white, three times the size with a margin, for the text
/// recogniser.
pub fn badge_for_reading(bgra: &[u8], w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    const K: usize = 3;
    const PAD: usize = 24;
    let (w2, h2) = (w * K + 2 * PAD, h * K + 2 * PAD);
    let mut out = vec![255u8; w2 * h2 * 4];
    for y in 0..h * K {
        for x in 0..w * K {
            let i = ((y / K) * w + x / K) * 4;
            if digit_px(&bgra[i..i + 4]) {
                let o = ((y + PAD) * w2 + x + PAD) * 4;
                out[o..o + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
    }
    (out, w2, h2)
}

/// The winning number from the recognised badge text, when it is 0-36 and agrees with
/// the badge's colour.
pub fn badge_number(text: &str, colour: Colour) -> Option<u8> {
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    let n: u8 = digits.parse().ok().filter(|n| *n <= 36)?;
    (Colour::of(n) == colour).then_some(n)
}

/// What the badge showed: always its colour, the number when it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Spin {
    pub colour: Colour,
    pub number: Option<u8>,
}

/// A hide shorter than this with no winners panel was not a spin (the exchange, a
/// menu); the round goes on. The spin and results keep the tray hidden about 20 s.
pub const SPIN_HIDE_MS: u64 = 12_000;
/// A hide longer than this with no winners panel: the player left the table.
pub const AWAY_MS: u64 = 45_000;

/// Share of the tray strip that is the selected slot's lime: about 12% when the tray shows.
pub fn lime_share(bgra: &[u8]) -> f64 {
    let px = bgra.len() / 4;
    if px == 0 {
        return 0.0;
    }
    let lime = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            let (b, g, r) = (p[0] as i32, p[1] as i32, p[2] as i32);
            g > 200 && r > 150 && r < 235 && b < 110 && g - b > 120
        })
        .count();
    lime as f64 / px as f64
}

/// Lime share above which the tray counts as showing.
pub const TRAY_LIME: f64 = 0.06;

pub fn tray_showing(bgra: &[u8]) -> bool {
    lime_share(bgra) > TRAY_LIME
}

/// Makes the tray easier to read: grey, digits dark on light in every slot (the lime
/// slot has dark digits, the others light ones), and twice the size.
pub fn tray_for_reading(bgra: &[u8], w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    let lum = |p: &[u8]| (p[2] as u32 * 30 + p[1] as u32 * 59 + p[0] as u32 * 11) / 100;
    // The lime slot is bright; everything else dark. Flip the dark parts.
    let mut grey = vec![0u8; w * h];
    let slot_w = (w / 6).max(1);
    for x0 in (0..w).step_by(slot_w) {
        let x1 = (x0 + slot_w).min(w);
        let mut sum = 0u64;
        for y in 0..h {
            for x in x0..x1 {
                sum += lum(&bgra[(y * w + x) * 4..]) as u64;
            }
        }
        let bright = sum / ((x1 - x0) * h).max(1) as u64 > 120;
        for y in 0..h {
            for x in x0..x1 {
                let v = lum(&bgra[(y * w + x) * 4..]) as u8;
                grey[y * w + x] = if bright { v } else { 255 - v };
            }
        }
    }
    let (w2, h2) = (w * 2, h * 2);
    let mut out = vec![255u8; w2 * h2 * 4];
    for y in 0..h2 {
        for x in 0..w2 {
            let v = grey[(y / 2) * w + x / 2];
            out[(y * w2 + x) * 4..][..4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    (out, w2, h2)
}

/// The chip counts read in the tray, by slot. `words` are in pixels of the strip as
/// captured (not the enlarged copy); `strip_w`, `pic_h` in pixels too. Slots with no
/// number read are 0 (the game dims empty slots, which may not be read at all).
pub fn tray_counts(words: &[Word], strip_w: f32, pic_h: f32) -> Option<[u32; 5]> {
    let mut counts = [0u32; 5];
    let mut any = false;
    for w in words {
        let Ok(n) = w.text.trim().parse::<u32>() else { continue };
        // Centre of the word as picture heights from the picture's centre.
        let rel = (w.x + w.w / 2.0 - strip_w / 2.0) as f64 / pic_h as f64 + (TRAY_LEFT + TRAY_RIGHT) / 2.0;
        let slot = ((rel - COUNT_FIRST) / COUNT_PITCH).round();
        if !(0.0..5.0).contains(&slot) || (rel - (COUNT_FIRST + slot * COUNT_PITCH)).abs() > 0.04 {
            continue;
        }
        counts[slot as usize] = n;
        any = true;
    }
    any.then_some(counts)
}

pub fn tray_value(counts: &[u32; 5]) -> u64 {
    counts.iter().zip(TRAY_CHIPS).map(|(&n, v)| n as u64 * v).sum()
}

/// What the winners panel says about the player: `None` when no panel is in the text,
/// `Some(None)` when it shows without the player, `Some(Some(amount))` when the player won.
pub fn winners(lines: &[String]) -> Option<Option<u64>> {
    let entry = |l: &str| l.rsplit_once(" - ").or_else(|| l.rsplit_once(" -")).map(|(name, money)| (name.trim().to_string(), money.trim().to_string()));
    let entries: Vec<(String, String)> = lines.iter().filter_map(|l| entry(l)).filter(|(_, m)| m.starts_with('$')).collect();
    // The title alone (no entry read) says nothing about the player: the list may not
    // have been readable.
    if entries.is_empty() {
        return None;
    }
    let you = entries.iter().find(|(name, _)| name == "You").map(|(_, m)| parse_money(m.split_whitespace().next().unwrap_or("")).unwrap_or(0));
    Some(you)
}

/// Groups OCR words into lines of text, top to bottom, by how they overlap vertically.
pub fn lines(words: &[Word]) -> Vec<String> {
    let mut sorted: Vec<&Word> = words.iter().collect();
    sorted.sort_by(|a, b| (a.y + a.h / 2.0).total_cmp(&(b.y + b.h / 2.0)));
    let mut out: Vec<(f32, Vec<&Word>)> = Vec::new();
    for w in sorted {
        let mid = w.y + w.h / 2.0;
        match out.last_mut() {
            Some((y, ws)) if (mid - *y).abs() < w.h * 0.6 => ws.push(w),
            _ => out.push((mid, vec![w])),
        }
    }
    out.into_iter()
        .map(|(_, mut ws)| {
            ws.sort_by(|a, b| a.x.total_cmp(&b.x));
            ws.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
        })
        .collect()
}

/// One look at the table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    /// The chip tray shows: bets are open and the player is at the table.
    pub tray: bool,
    /// What the tray's counts add up to, when they could be read.
    pub chips: Option<u64>,
    /// The winners panel, when it shows (see `winners`).
    pub winners: Option<Option<u64>>,
    /// The winning number's badge, when it shows.
    pub spin: Option<Spin>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    /// The player was in the winners list, with the amount it showed.
    Won {
        amount: u64,
    },
    Lost,
}

#[derive(Debug, Clone, PartialEq, Default)]
enum Phase {
    #[default]
    Away,
    Betting(Chips),
    Hidden {
        since_ms: u64,
        chips: Chips,
        won: Option<u64>,
        saw_winners: bool,
        spin: Option<Spin>,
    },
}

/// Chip readings during one round's betting.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Chips {
    most: Option<u64>,
    last: Option<u64>,
    /// A reading waiting for a second, matching one before it counts.
    pending: Option<u64>,
}

impl Chips {
    fn see(&mut self, v: Option<u64>) {
        let Some(v) = v else { return };
        if self.pending == Some(v) || self.last == Some(v) {
            self.last = Some(v);
            self.most = Some(self.most.map_or(v, |m| m.max(v)));
        }
        self.pending = Some(v);
    }

    /// Whether chips went on the table: `None` when the counts were never read.
    fn bet(&self) -> Option<bool> {
        Some(self.last? < self.most?)
    }
}

/// Follows rounds from one look to the next and says how each one ended.
#[derive(Debug, Clone, Default)]
pub struct Watcher {
    phase: Phase,
    /// The badge seen in the round that ended last, until taken.
    spin: Option<Spin>,
}

impl Watcher {
    /// A short word for the log: away, betting, hidden.
    pub fn phase_name(&self) -> &'static str {
        match self.phase {
            Phase::Away => "away",
            Phase::Betting(_) => "betting",
            Phase::Hidden { .. } => "hidden",
        }
    }

    /// The winning number's badge from the round that just ended, once.
    pub fn take_spin(&mut self) -> Option<Spin> {
        self.spin.take()
    }

    pub fn at_table(&self) -> bool {
        !matches!(self.phase, Phase::Away)
    }

    /// Feeds one look; returns how a round ended when one just did, for a round the
    /// player bet on (or may have: counts not read).
    pub fn feed(&mut self, look: &Look, now_ms: u64) -> Option<Outcome> {
        let mut out = None;
        self.phase = match std::mem::take(&mut self.phase) {
            Phase::Away if look.tray => Phase::Betting(start(look)),
            Phase::Away => Phase::Away,
            Phase::Betting(mut c) if look.tray => {
                c.see(look.chips);
                Phase::Betting(c)
            }
            Phase::Betting(chips) => Phase::Hidden { since_ms: now_ms, chips, won: None, saw_winners: false, spin: None }.with(look),
            Phase::Hidden { since_ms, chips, won, saw_winners, spin } if look.tray => {
                if saw_winners || spin.is_some() || now_ms.saturating_sub(since_ms) >= SPIN_HIDE_MS {
                    self.spin = spin;
                    // A "You" line is a win whatever the chip counts said; a loss needs the
                    // counts not to say that nothing was bet.
                    // Without a readable winners list nothing is said here; the winning
                    // number, if seen, decides.
                    out = match won {
                        Some(amount) => Some(Outcome::Won { amount }),
                        None if saw_winners && chips.bet() != Some(false) => Some(Outcome::Lost),
                        None => None,
                    };
                    Phase::Betting(start(look))
                } else {
                    // Only the exchange or a menu: the same round goes on.
                    let mut c = chips;
                    c.see(look.chips);
                    Phase::Betting(c)
                }
            }
            Phase::Hidden { since_ms, .. } if now_ms.saturating_sub(since_ms) >= AWAY_MS => Phase::Away,
            hidden => hidden.with(look),
        };
        out
    }
}

fn start(look: &Look) -> Chips {
    let mut c = Chips::default();
    c.see(look.chips);
    c
}

impl Phase {
    fn with(self, look: &Look) -> Phase {
        match self {
            Phase::Hidden { since_ms, chips, won, saw_winners, spin } => Phase::Hidden {
                since_ms,
                chips,
                won: look.winners.flatten().or(won),
                saw_winners: saw_winners || look.winners.is_some(),
                // A read number beats a colour alone.
                spin: match (spin, look.spin) {
                    (Some(old), Some(new)) if old.number.is_some() && new.number.is_none() => Some(old),
                    (old, new) => new.or(old),
                },
            },
            p => p,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, x: f32, y: f32) -> Word {
        Word { text: text.into(), x, y, w: 10.0 * text.len() as f32, h: 20.0 }
    }

    #[test]
    fn reads_the_winners_panel() {
        let won = vec!["WINNERS".into(), "Big Rhonda - $400.000".into(), "UP2ME - $225.000".into(), "You - $100.000".into(), "[DMNS] phyRo - $75.000".into()];
        assert_eq!(winners(&won), Some(Some(100_000)));
        let lost = vec!["WINNERS".into(), "[Kiwi] TJJ - $2.100.000".into(), "Big Rhonda - $1.000.000".into()];
        assert_eq!(winners(&lost), Some(None));
        assert_eq!(winners(&["Total Bet".into(), "$7.046.000".into()]), None);
        assert_eq!(winners(&["WINNERS".into()]), None, "a title with no entries read says nothing");
        // Title misread, entries still there.
        assert_eq!(winners(&["WlNNERS?".into(), "al bagdadi - $60.000".into(), "You - $25.000".into()]), Some(Some(25_000)));
    }

    #[test]
    fn groups_words_into_lines() {
        let words = vec![w("-", 60.0, 101.0), w("You", 10.0, 100.0), w("$100.000", 80.0, 99.0), w("WINNERS", 30.0, 40.0)];
        assert_eq!(lines(&words), vec!["WINNERS".to_string(), "You - $100.000".to_string()]);
    }

    #[test]
    fn reads_tray_counts_by_position() {
        // A 1440 px tall picture: the strip is 0.61 * 1440 = 878 px wide, centred.
        let (strip_w, h) = (878.4f32, 1440.0f32);
        let at = |rel: f64| ((rel - (TRAY_LEFT + TRAY_RIGHT) / 2.0) * h as f64 + strip_w as f64 / 2.0) as f32;
        let words = vec![
            Word { text: "0".into(), x: at(-0.167) - 5.0, y: 10.0, w: 10.0, h: 20.0 },
            Word { text: "35".into(), x: at(0.0525) - 10.0, y: 10.0, w: 20.0, h: 20.0 },
            Word { text: "1".into(), x: at(0.162) - 5.0, y: 10.0, w: 10.0, h: 20.0 },
            Word { text: "1K".into(), x: at(-0.2), y: 10.0, w: 10.0, h: 20.0 },
        ];
        let c = tray_counts(&words, strip_w, h).unwrap();
        assert_eq!(c, [0, 0, 35, 1, 0]);
        assert_eq!(tray_value(&c), 925_000);
    }

    fn look(tray: bool, chips: Option<u64>, winners: Option<Option<u64>>) -> Look {
        Look { tray, chips, winners, spin: None }
    }

    #[test]
    fn badge_number_must_match_its_colour() {
        assert_eq!(badge_number("32", Colour::Red), Some(32));
        assert_eq!(badge_number("32", Colour::Black), None);
        assert_eq!(badge_number(" 29 ", Colour::Black), Some(29));
        assert_eq!(badge_number("0", Colour::Green), Some(0));
        assert_eq!(badge_number("52", Colour::Red), None);
    }

    #[test]
    fn spin_is_kept_for_the_round() {
        let mut wt = Watcher::default();
        wt.feed(&look(true, Some(100_000), None), 0);
        wt.feed(&look(false, None, None), 1000);
        let red32 = Spin { colour: Colour::Red, number: Some(32) };
        wt.feed(&Look { spin: Some(red32), ..Look::default() }, 9000);
        wt.feed(&Look { spin: Some(Spin { colour: Colour::Red, number: None }), ..Look::default() }, 10_000);
        // No winners list read: the round ends with only the number to go by.
        assert_eq!(wt.feed(&look(true, Some(100_000), None), 20_000), None);
        assert_eq!(wt.take_spin(), Some(red32));
        assert_eq!(wt.take_spin(), None);
    }

    #[test]
    fn a_won_round() {
        let mut wt = Watcher::default();
        let mut t = 0;
        let mut feed = |l: Look, dt: u64| {
            t += dt;
            wt.feed(&l, t)
        };
        assert_eq!(feed(look(true, Some(975_000), None), 0), None);
        assert_eq!(feed(look(true, Some(975_000), None), 1000), None);
        assert_eq!(feed(look(true, Some(925_000), None), 1000), None);
        assert_eq!(feed(look(true, Some(925_000), None), 1000), None);
        assert_eq!(feed(look(false, None, None), 1000), None);
        assert_eq!(feed(look(false, None, Some(Some(100_000))), 15_000), None);
        assert_eq!(feed(look(false, None, None), 3000), None);
        assert_eq!(feed(look(true, Some(1_025_000), None), 3000), Some(Outcome::Won { amount: 100_000 }));
    }

    #[test]
    fn a_round_with_nothing_read_is_not_guessed() {
        let mut wt = Watcher::default();
        wt.feed(&look(true, None, None), 0);
        wt.feed(&look(false, None, None), 1000);
        assert_eq!(wt.feed(&look(true, None, None), 22_000), None);
        assert_eq!(wt.take_spin(), None);
        // A readable list without the player is a loss.
        wt.feed(&look(false, None, None), 23_000);
        wt.feed(&look(false, None, Some(None)), 35_000);
        assert_eq!(wt.feed(&look(true, None, None), 44_000), Some(Outcome::Lost));
    }

    #[test]
    fn exchange_does_not_end_the_round_and_no_bet_is_not_a_loss() {
        let mut wt = Watcher::default();
        wt.feed(&look(true, Some(500_000), None), 0);
        wt.feed(&look(true, Some(500_000), None), 1000);
        // Exchange open for 6 s, then back with more chips.
        wt.feed(&look(false, None, None), 2000);
        assert_eq!(wt.feed(&look(true, Some(700_000), None), 8000), None);
        wt.feed(&look(true, Some(700_000), None), 9000);
        // Spin with no chips placed: the round ends with no outcome.
        wt.feed(&look(false, None, None), 10_000);
        wt.feed(&look(false, None, Some(None)), 25_000);
        assert_eq!(wt.feed(&look(true, Some(700_000), None), 32_000), None);
        assert!(wt.at_table());
    }

    #[test]
    fn leaving_the_table() {
        let mut wt = Watcher::default();
        wt.feed(&look(true, None, None), 0);
        wt.feed(&look(false, None, None), 1000);
        wt.feed(&look(false, None, None), 50_000);
        assert!(!wt.at_table());
    }

    #[test]
    fn lime_share_finds_the_selected_slot() {
        let mut px = vec![0u8; 100 * 4];
        for p in px.as_chunks_mut::<4>().0.iter_mut().take(12) {
            p.copy_from_slice(&[51, 251, 197, 255]);
        }
        assert!(tray_showing(&px));
        assert!(!tray_showing(&vec![40u8; 400]));
    }
}
