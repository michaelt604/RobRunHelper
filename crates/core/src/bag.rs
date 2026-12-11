//! Picks the bag total out of text read off the top of the inventory screen.
//!
//! The game prints each grid's total in its header: `MEDIUM SAFE  $890.670`
//! on the left and `BAG  $405.056` on the right (a dot separates thousands).
//! Windows' text recogniser reads the money reliably but the slanted titles
//! badly: on a real screenshot "BAG" came back as "BIG" and "BIC". So the bag
//! total is the money figure right after a three-letter word that starts
//! with B, on the same line.

/// One recognised word and where it is, in pixels of the captured strip.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The strip of the game window that holds the inventory headers, as fractions
/// of the window height. On a 1437 px tall screenshot the header text sits at
/// 206 to 234 px (14% to 16%); the strip is generous around that.
pub const STRIP_TOP: f64 = 0.09;
pub const STRIP_BOTTOM: f64 = 0.22;

/// Parses `$405.056`, `$1,405,056` or `$950`. Anything not shaped exactly like
/// a money figure is rejected rather than guessed at.
pub fn parse_money(text: &str) -> Option<u64> {
    let digits = text.trim().strip_prefix('$')?;
    let mut groups = digits.split(['.', ',']);
    let first = groups.next()?;
    if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut value: u64 = first.parse().ok()?;
    for g in groups {
        if g.len() != 3 || !g.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        value = value.checked_mul(1000)?.checked_add(g.parse().ok()?)?;
    }
    // A lone "$0" with more digits after it would be a misread.
    (first.len() == 1 || !first.starts_with('0')).then_some(value)
}

fn looks_like_bag(text: &str) -> bool {
    let t = text.trim().to_ascii_uppercase();
    let b = t.as_bytes();
    b.len() == 3 && matches!(b[0], b'B' | b'8') && matches!(b[2], b'G' | b'C' | b'6')
}

/// The bag total shown in the strip, or `None` when the inventory is not open
/// (or the text could not be read cleanly).
pub fn bag_total(words: &[Word]) -> Option<u64> {
    let same_line = |a: &Word, b: &Word| ((a.y + a.h / 2.0) - (b.y + b.h / 2.0)).abs() < a.h.max(b.h) * 0.6;
    words
        .iter()
        .filter(|label| looks_like_bag(&label.text))
        .filter_map(|label| {
            // The nearest money figure to the right of the title, on its line.
            words
                .iter()
                .filter(|m| m.x > label.x && same_line(label, m))
                .filter_map(|m| parse_money(&m.text).map(|v| (m.x, v)))
                .min_by(|a, b| a.0.total_cmp(&b.0))
        })
        // With several candidates, the rightmost title is the bag.
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, x: f32, y: f32, w: f32, h: f32) -> Word {
        Word { text: text.into(), x, y, w, h }
    }

    #[test]
    fn parses_money_strictly() {
        assert_eq!(parse_money("$405.056"), Some(405_056));
        assert_eq!(parse_money("$1,405,056"), Some(1_405_056));
        assert_eq!(parse_money("$950"), Some(950));
        assert_eq!(parse_money("$0"), Some(0));
        for bad in ["405.056", "$", "$4050.56", "$405.05", "$405.O56", "$1.2.3", "S405.056", "$012.000", "$-5"] {
            assert_eq!(parse_money(bad), None, "{bad}");
        }
    }

    /// The words Windows returned for the header strip of a real 2557x1437 screenshot.
    #[test]
    fn finds_the_bag_total_next_to_a_container() {
        let words = [
            w("MEDIUM", 810.0, 36.0, 84.0, 28.0),
            w("Siff", 899.0, 36.0, 49.0, 28.0),
            w("$890.670", 1338.0, 39.0, 80.0, 21.0),
            w("BIG", 1484.0, 36.0, 42.0, 28.0),
            w("$405.056", 1980.0, 39.0, 80.0, 21.0),
            w("0", 2070.0, 40.0, 19.0, 19.0),
            w("fWIPMfNT", 2140.0, 36.0, 116.0, 34.0),
        ];
        assert_eq!(bag_total(&words), Some(405_056));
    }

    #[test]
    fn needs_the_bag_title_on_the_same_line() {
        // Money on screen without an inventory header (for example a shop price).
        assert_eq!(bag_total(&[w("$890.670", 1338.0, 39.0, 80.0, 21.0)]), None);
        // A title on another line does not count.
        assert_eq!(bag_total(&[w("BAG", 100.0, 200.0, 42.0, 28.0), w("$5.000", 600.0, 39.0, 80.0, 21.0)]), None);
        // Money to the left of the title belongs to the container.
        assert_eq!(bag_total(&[w("$890.670", 100.0, 39.0, 80.0, 21.0), w("BIC", 300.0, 36.0, 42.0, 28.0)]), None);
        // An unreadable figure is not guessed at.
        assert_eq!(bag_total(&[w("BAG", 24.0, 26.0, 42.0, 28.0), w("$4O5.056", 520.0, 29.0, 80.0, 21.0)]), None);
        assert_eq!(bag_total(&[w("BAG", 24.0, 26.0, 42.0, 28.0), w("$405.056", 520.0, 29.0, 80.0, 21.0)]), Some(405_056));
    }
}
