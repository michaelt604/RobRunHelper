//! The roulette panel drawn over the game while the player is at the roulette table, in
//! place of the timer pills: the next bet, session profit, the last winning numbers and
//! the last few bets. Same place, font and see-through background as the pills.

use crate::overlay::paint::Canvas;
use crate::pills::{blend, corner_coverage, draw_text, fit, text_width, BG, GOLD, TEXT};
use crate::roulette::Target;
use crate::roulette_watch::{Colour, Spin};
use crate::state::{AppState, PillSize};

const MUTED: u32 = 0xA9A69B;
const UP: u32 = 0x7BD35A;
const DOWN: u32 = 0xEE6A5A;
const POCKET_RED: u32 = 0xC8352E;
const POCKET_BLACK: u32 = 0x202020;
const POCKET_GREEN: u32 = 0x2E8B3E;
const PANEL_ALPHA: f32 = 0.7;
/// Winning numbers and bets shown.
const SPINS_SHOWN: usize = 9;
const BETS_SHOWN: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct BetLine {
    pub what: String,
    pub net: String,
    pub won: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    /// "$50k Red" or "$1.2M Red · 14 spots".
    pub bet: String,
    /// "2/8".
    pub step: String,
    pub progress: f32,
    /// "2 × 25k" chips for the bet (or for each spot).
    pub chips: String,
    pub profit: i64,
    /// "12 spins · 7 won".
    pub tally: String,
    /// Newest first.
    pub spins: Vec<Spin>,
    /// Newest first.
    pub bets: Vec<BetLine>,
}

pub fn target_name(t: Target) -> &'static str {
    match t {
        Target::Red => "Red",
        Target::Black => "Black",
        Target::Dozen1 => "1st 12",
        Target::Dozen2 => "2nd 12",
        Target::Dozen3 => "3rd 12",
    }
}

/// "$25k", "$1.25M".
pub fn money(v: u64) -> String {
    if v >= 1_000_000 {
        let m = format!("{:.2}", v as f64 / 1e6);
        format!("${}M", m.trim_end_matches('0').trim_end_matches('.'))
    } else if v >= 1_000 {
        format!("${}k", v / 1_000)
    } else {
        format!("${v}")
    }
}

fn signed(v: i64) -> String {
    if v < 0 {
        format!("−{}", money(v.unsigned_abs()))
    } else {
        format!("+{}", money(v as u64))
    }
}

/// The panel to show, while the player is at the table and the page is switched on.
pub fn panel(state: &AppState) -> Option<Panel> {
    let r = &state.roulette;
    if !state.settings.roulette_page || !r.at_table {
        return None;
    }
    let s = r.summary();
    let step = s.ladder.get(s.step as usize)?;
    let name = target_name(step.on);
    let twenty_four = r.strategy == crate::roulette::Strategy::TwentyFourEight;
    let bet = if twenty_four {
        format!("{} on 24 + 8", money(step.stake))
    } else if step.placement.on_target {
        format!("{} {name}", money(step.stake))
    } else {
        format!("{} {name} · {} spots", money(step.stake), step.placement.spots.len())
    };

    let chips = s.chips.iter().map(|(v, n)| format!("{n} × {}", money(*v).trim_start_matches('$'))).collect::<Vec<_>>().join("  ");
    let mut chips = if twenty_four {
        let m = step.stake / 30;
        format!("{} on 1st & 3rd 12, {} on 13-22", money(10 * m), money(m))
    } else if step.placement.on_target {
        chips
    } else {
        format!("each spot: {chips}")
    };
    if step.side > 0 {
        chips = format!("+ {} on 0 · {chips}", money(step.side));
    }
    let depth = s.depth.max(1);
    let mut prev = r.bets.len().checked_sub(BETS_SHOWN + 1).map_or(0, |i| r.bets[i].profit);
    let start = r.bets.len().saturating_sub(BETS_SHOWN);
    if start == 0 {
        prev = 0;
    }
    let mut bets: Vec<BetLine> = r.bets[start..]
        .iter()
        .map(|b| {
            let net = b.profit - prev;
            prev = b.profit;
            BetLine { what: format!("{} {}", money(b.stake), target_name(b.target)), net: signed(net), won: b.won }
        })
        .collect();
    bets.reverse();
    Some(Panel {
        bet,
        step: format!("{}/{depth}", s.step + 1),
        progress: (s.step as f32 / depth as f32).clamp(0.0, 1.0),
        chips,
        profit: r.profit,
        tally: format!("{} spins · {} won", r.spins, r.wins),
        spins: r.spins_seen.iter().rev().take(SPINS_SHOWN).copied().collect(),
        bets,
    })
}

/// Paints the panel at the pills' place, scaled with the game picture like they are.
pub fn render(p: &Panel, client_w: i32, client_h: i32, size: PillSize) -> Option<Canvas> {
    if client_w < 200 || client_h < 200 {
        return None;
    }
    let base = client_h as f32 / 899.0;
    let s = base * size.factor();
    let px = |v: f32| (v * s).round().max(1.0) as i32;
    let (w, pad) = (px(206.0), px(9.0));
    let (head_h, bet_h, bar_h, chips_h, spins_h, bet_line_h, tally_h) = (px(22.0), px(30.0), px(2.0), px(18.0), px(26.0), px(17.0), px(18.0));
    let bets_h = if p.bets.is_empty() { 0 } else { px(4.0) + bet_line_h * p.bets.len() as i32 };
    let spins_row = if p.spins.is_empty() { 0 } else { spins_h };
    let h = pad + head_h + bet_h + bar_h + chips_h + spins_row + bets_h + tally_h + pad / 2;
    let mut c = Canvas { x: (36.0 * base).round() as i32, y: (214.0 * base).round() as i32, w, h, pixels: vec![0; (w * h) as usize] };
    let radius = 4.0 * s;
    for y in 0..h {
        for x in 0..w {
            let a = corner_coverage(x, y, w, h, radius) * PANEL_ALPHA;
            if a > 0.0 {
                blend(&mut c, x, y, BG, a);
            }
        }
    }
    let inner = w - 2 * pad;
    let mut top = pad;

    // Header: title and session profit.
    let mid = top as f32 + head_h as f32 / 2.0;
    draw_text(&mut c, "ROULETTE", pad, mid, 12.5 * s, MUTED);
    let profit = signed(p.profit);
    let ppx = 16.0 * s;
    draw_text(&mut c, &profit, w - pad - text_width(&profit, ppx), mid, ppx, if p.profit < 0 { DOWN } else { UP });
    top += head_h;

    // Next bet and step.
    let mid = top as f32 + bet_h as f32 / 2.0;
    let step_px = 15.0 * s;
    let step_w = text_width(&p.step, step_px);
    draw_text(&mut c, &p.step, w - pad - step_w, mid, step_px, MUTED);
    let bet_px = 21.0 * s;
    let bet = fit(&p.bet, bet_px, inner - step_w - px(8.0));
    draw_text(&mut c, &bet, pad, mid, bet_px, GOLD);
    top += bet_h;
    let bar_w = (inner as f32 * p.progress).round() as i32;
    for y in top..top + bar_h {
        for x in pad..pad + inner {
            blend(&mut c, x, y, if x - pad < bar_w { GOLD } else { 0x3A3A36 }, 1.0);
        }
    }
    top += bar_h;

    // Chips.
    let mid = top as f32 + chips_h as f32 / 2.0 + px(1.0) as f32;
    let chips = fit(&p.chips, 12.5 * s, inner);
    draw_text(&mut c, &chips, pad, mid, 12.5 * s, TEXT);
    top += chips_h;

    // Last winning numbers, newest on the left.
    if !p.spins.is_empty() {
        let d = px(19.0);
        let gap = ((inner - d * SPINS_SHOWN as i32) / (SPINS_SHOWN as i32 - 1)).max(1);
        let cy = top + (spins_h - d) / 2;
        for (i, sp) in p.spins.iter().enumerate() {
            let cx = pad + i as i32 * (d + gap);
            let fill = match sp.colour {
                Colour::Red => POCKET_RED,
                Colour::Black => POCKET_BLACK,
                Colour::Green => POCKET_GREEN,
            };
            let r = d as f32 / 2.0;
            for y in 0..d {
                for x in 0..d {
                    let a = corner_coverage(x, y, d, d, r);
                    blend(&mut c, cx + x, cy + y, if sp.colour == Colour::Black { 0x5A5A55 } else { fill }, a);
                    let (fx, fy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
                    if (fx * fx + fy * fy).sqrt() < r - 1.2 * s {
                        blend(&mut c, cx + x, cy + y, fill, 1.0);
                    }
                }
            }
            let label = sp.number.map_or("·".to_string(), |n| n.to_string());
            let lpx = 11.5 * s;
            let lw = text_width(&label, lpx);
            draw_text(&mut c, &label, cx + (d - lw) / 2, cy as f32 + d as f32 / 2.0, lpx, 0xFFFFFF);
        }
        top += spins_h;
    }

    // Last bets, newest on top.
    if !p.bets.is_empty() {
        top += px(4.0);
        for b in &p.bets {
            let mid = top as f32 + bet_line_h as f32 / 2.0;
            let lpx = 12.5 * s;
            let nw = text_width(&b.net, lpx);
            draw_text(&mut c, &b.net, w - pad - nw, mid, lpx, if b.won { UP } else { DOWN });
            draw_text(&mut c, &fit(&b.what, lpx, inner - nw - px(6.0)), pad, mid, lpx, MUTED);
            top += bet_line_h;
        }
    }

    let mid = top as f32 + tally_h as f32 / 2.0;
    draw_text(&mut c, &p.tally, pad, mid, 11.5 * s, MUTED);
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_only_at_the_table_and_lists_newest_first() {
        let mut st = AppState::default();
        assert!(panel(&st).is_none());
        st.roulette.at_table = true;
        st.roulette.lost();
        st.roulette.won();
        st.roulette.spun(Spin { colour: Colour::Black, number: Some(29) });
        st.roulette.spun(Spin { colour: Colour::Red, number: Some(32) });
        let p = panel(&st).unwrap();
        assert_eq!(p.bet, "$25k Red");
        assert!(p.step.starts_with("1/"));
        assert_eq!(p.spins[0].number, Some(32));
        assert_eq!(p.bets[0], BetLine { what: "$50k Red".into(), net: "+$50k".into(), won: true });
        assert_eq!(p.bets[1], BetLine { what: "$25k Red".into(), net: "−$25k".into(), won: false });
        assert_eq!(p.profit, 25_000);
        let c = render(&p, 2560, 1440, PillSize::Normal).unwrap();
        assert!(c.pixels.iter().any(|&px| px >> 24 > 0));
        st.settings.roulette_page = false;
        assert!(panel(&st).is_none());
    }
}
