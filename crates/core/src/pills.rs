//! The small on-screen timers ("pills") drawn over the game, on the left under
//! the minimap: icon, name, countdown and a thin progress bar. Finished timers
//! turn gold and sort to the top.
//!
//! Everything here is plain pixel work with the clock passed in, so the look is
//! tested without a window. The OS layer only uploads the painted canvas.
//!
//! Sizes come from the design mockup, drawn for a game picture 899 pixels tall:
//! pills 164 by 28, 4 apart, starting at (36, 214).

use crate::overlay::paint::Canvas;
use crate::state::{AppState, PillSize};
use crate::timers::{TimerId, TimerStatus};
use fontdue::{Font, FontSettings};
use std::sync::OnceLock;

/// Barlow Condensed SemiBold, SIL Open Font License (see `assets/BarlowCondensed-OFL.txt`).
static FONT_BYTES: &[u8] = include_bytes!("../assets/BarlowCondensed-SemiBold.ttf");

fn font() -> &'static Font {
    static FONT: OnceLock<Font> = OnceLock::new();
    FONT.get_or_init(|| Font::from_bytes(FONT_BYTES, FontSettings::default()).expect("bundled font is valid"))
}

const TEXT: u32 = 0xECEBE6;
const GOLD: u32 = 0xF2B72E;
/// Background: near-black at 50%, so the game stays visible behind it.
const BG: u32 = 0x0C0D0C;
const BG_ALPHA: f32 = 0.5;
/// At most this many pills are drawn, soonest first.
pub const MAX_PILLS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PillKind {
    Grow,
    Reactor,
    Freezer,
    Workbench,
    Tax,
    /// The next roulette bet, while the player is at the table.
    Roulette,
}

impl PillKind {
    pub const ALL: [PillKind; 6] = [PillKind::Grow, PillKind::Reactor, PillKind::Freezer, PillKind::Workbench, PillKind::Tax, PillKind::Roulette];

    /// File name (without extension) of this kind's icon in the app's icon folder.
    pub fn icon_name(self) -> &'static str {
        match self {
            PillKind::Grow => "grow",
            PillKind::Reactor => "reactor",
            PillKind::Freezer => "freezer",
            PillKind::Workbench => "workbench",
            PillKind::Tax => "tax",
            PillKind::Roulette => "roulette",
        }
    }

    /// Colour of the plain marker drawn when no icon picture is available.
    fn marker(self) -> u32 {
        match self {
            PillKind::Grow => 0x6CBF4B,
            PillKind::Reactor => 0xE0803A,
            PillKind::Freezer => 0x5FB6E8,
            PillKind::Workbench => 0xB9B6A8,
            PillKind::Tax => 0xE3C84E,
            PillKind::Roulette => 0xC5FB33,
        }
    }
}

/// One timer as it appears on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Pill {
    pub kind: PillKind,
    pub name: String,
    /// "12:34", "1:02:03" or "Ready".
    pub time: String,
    /// 0.0 to 1.0, how far along the timer is.
    pub progress: f32,
    pub done: bool,
}

/// The pills to show right now: finished ones first (longest-ready first), then
/// the rest with the soonest on top. Empty when the feature is switched off.
pub fn pills(state: &AppState, now_ms: u64) -> Vec<Pill> {
    if !state.settings.timer_pills {
        return Vec::new();
    }
    let mut ids: Vec<(TimerId, PillKind, String)> =
        state.grow_rooms.iter().map(|r| (TimerId::Grow(r.id), PillKind::Grow, r.name.clone())).collect();
    ids.push((TimerId::Reactor, PillKind::Reactor, "Reactor".into()));
    ids.push((TimerId::Freezer, PillKind::Freezer, "Freezer".into()));
    ids.push((TimerId::Workbench, PillKind::Workbench, "Workbench".into()));
    if state.settings.tax_timer {
        ids.push((TimerId::Tax, PillKind::Tax, "Tax".into()));
    }

    let mut out: Vec<(u64, Pill)> = Vec::new();
    for (id, kind, name) in ids {
        let Some(t) = state.timers.get(&id) else { continue };
        let pill = match state.timers.status(&id, now_ms) {
            TimerStatus::Idle => continue,
            TimerStatus::Done => Pill { kind, name, time: "Ready".into(), progress: 1.0, done: true },
            TimerStatus::Running { remaining_ms } => {
                let total = t.ends_ms.saturating_sub(t.started_ms).max(1) as f32;
                Pill { kind, name, time: clock(remaining_ms), progress: (1.0 - remaining_ms as f32 / total).clamp(0.0, 1.0), done: false }
            }
        };
        out.push((t.ends_ms, pill));
    }
    // Finished timers have the smallest end times, so one sort by end time does both jobs.
    out.sort_by_key(|(ends, _)| *ends);
    let mut shown: Vec<Pill> = roulette_pill(state).into_iter().collect();
    shown.extend(out.into_iter().map(|(_, p)| p));
    shown.truncate(MAX_PILLS);
    shown
}

/// The next roulette bet, on top while the player is at the table: "$50k Red" and how far
/// down the ladder it is ("3/8").
fn roulette_pill(state: &AppState) -> Option<Pill> {
    let r = &state.roulette;
    if !state.settings.roulette_page || !r.at_table {
        return None;
    }
    let s = r.summary();
    let step = s.ladder.get(s.step as usize)?;
    let target = match r.target {
        crate::roulette::Target::Red => "Red",
        crate::roulette::Target::Black => "Black",
        crate::roulette::Target::Dozen1 => "1st 12",
        crate::roulette::Target::Dozen2 => "2nd 12",
        crate::roulette::Target::Dozen3 => "3rd 12",
    };
    let spread = if step.placement.on_target { String::new() } else { format!(" ({} spots)", step.placement.spots.len()) };
    let depth = s.depth.max(1);
    Some(Pill {
        kind: PillKind::Roulette,
        name: format!("{} {target}{spread}", money(step.stake)),
        time: format!("{}/{depth}", s.step + 1),
        progress: (s.step as f32 / depth as f32).clamp(0.0, 1.0),
        done: false,
    })
}

/// "$25k", "$1.2M".
fn money(v: u64) -> String {
    if v >= 1_000_000 {
        let m = format!("{:.2}", v as f64 / 1e6);
        format!("${}M", m.trim_end_matches('0').trim_end_matches('.'))
    } else if v >= 1_000 {
        format!("${}k", v / 1_000)
    } else {
        format!("${v}")
    }
}

/// Countdown text, rounded up so a timer never reads 00:00 while still running.
pub fn clock(remaining_ms: u64) -> String {
    let s = remaining_ms.div_ceil(1000);
    let (h, m, r) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{r:02}")
    } else {
        format!("{m:02}:{r:02}")
    }
}

/// A small picture for a pill, straight (not premultiplied) RGBA, row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// Icons by kind. Kinds without one get a plain coloured marker.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Icons {
    pub grow: Option<Icon>,
    pub reactor: Option<Icon>,
    pub freezer: Option<Icon>,
    pub workbench: Option<Icon>,
    pub tax: Option<Icon>,
    pub roulette: Option<Icon>,
}

impl Icons {
    pub fn get(&self, kind: PillKind) -> Option<&Icon> {
        match kind {
            PillKind::Grow => self.grow.as_ref(),
            PillKind::Reactor => self.reactor.as_ref(),
            PillKind::Freezer => self.freezer.as_ref(),
            PillKind::Workbench => self.workbench.as_ref(),
            PillKind::Tax => self.tax.as_ref(),
            PillKind::Roulette => self.roulette.as_ref(),
        }
        .filter(|i| i.w > 0 && i.h > 0 && i.rgba.len() == (i.w * i.h * 4) as usize)
    }

    pub fn set(&mut self, kind: PillKind, icon: Icon) {
        *match kind {
            PillKind::Grow => &mut self.grow,
            PillKind::Reactor => &mut self.reactor,
            PillKind::Freezer => &mut self.freezer,
            PillKind::Workbench => &mut self.workbench,
            PillKind::Tax => &mut self.tax,
            PillKind::Roulette => &mut self.roulette,
        } = Some(icon);
    }
}

/// Paints the pills for a game picture of the given size. The canvas position is
/// relative to the game's client area. `None` when there is nothing to draw.
pub fn render(pills: &[Pill], client_w: i32, client_h: i32, size: PillSize, icons: &Icons) -> Option<Canvas> {
    if pills.is_empty() || client_w < 200 || client_h < 200 {
        return None;
    }
    let base = client_h as f32 / 899.0;
    let s = base * size.factor();
    let px = |v: f32| (v * s).round().max(1.0) as i32;
    let (pw, ph, gap) = (px(164.0), px(28.0), px(4.0));
    let n = pills.len().min(MAX_PILLS) as i32;
    let mut c = Canvas {
        x: (36.0 * base).round() as i32,
        y: (214.0 * base).round() as i32,
        w: pw,
        h: n * ph + (n - 1) * gap,
        pixels: vec![0; (pw * (n * ph + (n - 1) * gap)) as usize],
    };
    let (pad_l, pad_r, icon_box, icon_gap, bar_h) = (px(6.0), px(8.0), px(20.0), px(7.0), px(2.0));
    let radius = 3.0 * s;
    let (name_px, time_px) = (14.5 * s, 16.0 * s);

    for (i, p) in pills.iter().take(MAX_PILLS).enumerate() {
        let top = i as i32 * (ph + gap);
        // Background with rounded corners.
        for y in 0..ph {
            for x in 0..pw {
                let a = corner_coverage(x, y, pw, ph, radius) * BG_ALPHA;
                if a > 0.0 {
                    blend(&mut c, x, top + y, BG, a);
                }
            }
        }
        // Progress bar along the bottom edge, clipped to the same rounded shape.
        let bar_w = (pw as f32 * p.progress.clamp(0.0, 1.0)).round() as i32;
        for y in ph - bar_h..ph {
            for x in 0..bar_w {
                blend(&mut c, x, top + y, GOLD, corner_coverage(x, y, pw, ph, radius));
            }
        }
        // Icon, or a plain marker when there is no picture for it.
        let (ix, iy) = (pad_l, top + (ph - icon_box) / 2);
        match icons.get(p.kind) {
            Some(icon) => draw_icon(&mut c, icon, ix, iy, icon_box),
            None => {
                let m = (icon_box as f32 * 0.5).round() as i32;
                let off = (icon_box - m) / 2;
                for y in 0..m {
                    for x in 0..m {
                        blend(&mut c, ix + off + x, iy + off + y, p.kind.marker(), corner_coverage(x, y, m, m, m as f32 * 0.25));
                    }
                }
            }
        }
        // Countdown on the right, name in the space that is left.
        let color = if p.done { GOLD } else { TEXT };
        let time_w = text_width(&p.time, time_px);
        let time_x = pw - pad_r - time_w;
        let mid = top as f32 + (ph - bar_h) as f32 / 2.0;
        draw_text(&mut c, &p.time, time_x, mid, time_px, color);
        let name_x = pad_l + icon_box + icon_gap;
        let room = time_x - icon_gap - name_x;
        let name = fit(&p.name, name_px, room);
        draw_text(&mut c, &name, name_x, mid, name_px, color);
    }
    Some(c)
}

/// 1.0 inside a rounded rectangle, 0.0 outside, in between on the corner edge.
fn corner_coverage(x: i32, y: i32, w: i32, h: i32, r: f32) -> f32 {
    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
    let dx = if fx < r { r - fx } else if fx > w as f32 - r { fx - (w as f32 - r) } else { 0.0 };
    let dy = if fy < r { r - fy } else if fy > h as f32 - r { fy - (h as f32 - r) } else { 0.0 };
    if dx == 0.0 || dy == 0.0 {
        return 1.0;
    }
    (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
}

/// Draws `rgb` over the canvas pixel with the given opacity. Pixels are premultiplied ARGB.
fn blend(c: &mut Canvas, x: i32, y: i32, rgb: u32, alpha: f32) {
    if x < 0 || y < 0 || x >= c.w || y >= c.h || alpha <= 0.0 {
        return;
    }
    let a = alpha.min(1.0);
    let i = (y * c.w + x) as usize;
    let d = c.pixels[i];
    let ch = |shift: u32| {
        let src = ((rgb >> shift) & 0xFF) as f32 * a;
        let dst = ((d >> shift) & 0xFF) as f32 * (1.0 - a);
        ((src + dst).round() as u32).min(255) << shift
    };
    let da = (d >> 24) as f32 / 255.0;
    let out_a = (((a + da * (1.0 - a)) * 255.0).round() as u32).min(255);
    c.pixels[i] = (out_a << 24) | ch(16) | ch(8) | ch(0);
}

fn text_width(text: &str, px: f32) -> i32 {
    text.chars().map(|ch| font().metrics(ch, px).advance_width).sum::<f32>().ceil() as i32
}

/// Shortens a name with "…" until it fits the given width.
fn fit(name: &str, px: f32, room: i32) -> String {
    if text_width(name, px) <= room {
        return name.to_string();
    }
    let mut chars: Vec<char> = name.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let cut: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
        if text_width(&cut, px) <= room {
            return cut;
        }
    }
    String::new()
}

/// Draws text starting at `x`, vertically centred on `mid` by the height of capital letters.
fn draw_text(c: &mut Canvas, text: &str, x: i32, mid: f32, px: f32, rgb: u32) {
    let f = font();
    let cap = f.metrics('H', px).height as f32;
    let baseline = (mid + cap / 2.0).round() as i32;
    let mut pen = x as f32;
    for ch in text.chars() {
        let (m, bitmap) = f.rasterize(ch, px);
        let gx = pen.round() as i32 + m.xmin;
        let gy = baseline - m.ymin - m.height as i32;
        for row in 0..m.height {
            for col in 0..m.width {
                let a = bitmap[row * m.width + col];
                if a > 0 {
                    blend(c, gx + col as i32, gy + row as i32, rgb, a as f32 / 255.0);
                }
            }
        }
        pen += m.advance_width;
    }
}

/// Scales the icon to fit a square of `size` pixels, keeping its shape, and draws it centred.
fn draw_icon(c: &mut Canvas, icon: &Icon, x: i32, y: i32, size: i32) {
    let scale = size as f32 / icon.w.max(icon.h) as f32;
    let (dw, dh) = (((icon.w as f32 * scale).round() as i32).max(1), ((icon.h as f32 * scale).round() as i32).max(1));
    let (ox, oy) = (x + (size - dw) / 2, y + (size - dh) / 2);
    for ty in 0..dh {
        for tx in 0..dw {
            // Average the block of source pixels this target pixel covers.
            let x0 = (tx as f32 / scale) as u32;
            let y0 = (ty as f32 / scale) as u32;
            let x1 = ((((tx + 1) as f32) / scale).ceil() as u32).clamp(x0 + 1, icon.w.max(x0 + 1)).min(icon.w);
            let y1 = ((((ty + 1) as f32) / scale).ceil() as u32).clamp(y0 + 1, icon.h.max(y0 + 1)).min(icon.h);
            let (mut r, mut g, mut b, mut a, mut n) = (0f32, 0f32, 0f32, 0f32, 0f32);
            for sy in y0.min(icon.h - 1)..y1.max(y0.min(icon.h - 1) + 1).min(icon.h) {
                for sx in x0.min(icon.w - 1)..x1.max(x0.min(icon.w - 1) + 1).min(icon.w) {
                    let i = ((sy * icon.w + sx) * 4) as usize;
                    let pa = icon.rgba[i + 3] as f32;
                    r += icon.rgba[i] as f32 * pa;
                    g += icon.rgba[i + 1] as f32 * pa;
                    b += icon.rgba[i + 2] as f32 * pa;
                    a += pa;
                    n += 1.0;
                }
            }
            if a > 0.0 && n > 0.0 {
                let rgb = (((r / a).round() as u32) << 16) | (((g / a).round() as u32) << 8) | (b / a).round() as u32;
                blend(c, ox + tx, oy + ty, rgb, a / n / 255.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Balance;

    const MIN: u64 = 60_000;

    fn sample() -> AppState {
        let b = Balance { freezer_base_min: 6.0, ..Balance::default() };
        let mut s = AppState::default();
        let home = s.add_grow_room(false).unwrap();
        s.rename_grow_room(home, "Home");
        s.start_timer(&TimerId::Grow(home), 0, true, &b); // 60 min
        s.start_timer(&TimerId::Freezer, 0, true, &b); // 6 min
        s.start_timer(&TimerId::Workbench, 0, true, &b); // 30 min
        s
    }

    #[test]
    fn finished_first_then_soonest() {
        let s = sample();
        let at = |ms| pills(&s, ms).iter().map(|p| (p.name.clone(), p.time.clone(), p.done)).collect::<Vec<_>>();
        assert_eq!(
            at(MIN),
            vec![("Freezer".into(), "05:00".into(), false), ("Workbench".into(), "29:00".into(), false), ("Home".into(), "59:00".into(), false)]
        );
        let later = at(31 * MIN);
        assert_eq!(later[0], ("Freezer".into(), "Ready".into(), true), "ready longest is on top");
        assert_eq!(later[1], ("Workbench".into(), "Ready".into(), true));
        assert_eq!(later[2], ("Home".into(), "29:00".into(), false));
        assert_eq!(pills(&s, 3 * MIN)[0].progress, 0.5);
    }

    #[test]
    fn switched_off_or_idle_shows_nothing() {
        let mut s = sample();
        s.settings.timer_pills = false;
        assert!(pills(&s, MIN).is_empty());
        assert!(pills(&AppState::default(), MIN).is_empty());
        // The tax timer has a pill of its own, which goes with its switch.
        let mut s = sample();
        s.start_timer(&TimerId::Tax, 0, true, &Balance::default());
        assert_eq!(pills(&s, MIN).last().map(|p| (p.name.as_str(), p.time.as_str())), Some(("Tax", "59:00")));
        s.settings.tax_timer = false;
        assert!(pills(&s, MIN).iter().all(|p| p.kind != PillKind::Tax));
        assert!(render(&[], 2560, 1440, PillSize::Normal, &Icons::default()).is_none());
    }

    #[test]
    fn roulette_pill_only_at_the_table() {
        let mut s = sample();
        assert!(pills(&s, MIN).iter().all(|p| p.kind != PillKind::Roulette));
        s.roulette.at_table = true;
        let first = pills(&s, MIN).remove(0);
        assert_eq!((first.kind, first.name.as_str()), (PillKind::Roulette, "$25k Red"));
        assert!(first.time.starts_with("1/"));
        s.settings.roulette_page = false;
        assert!(pills(&s, MIN).iter().all(|p| p.kind != PillKind::Roulette));
        assert_eq!(money(1_250_000), "$1.25M");
    }

    #[test]
    fn clock_rounds_up_and_shows_hours() {
        assert_eq!(clock(1), "00:01");
        assert_eq!(clock(59_001), "01:00");
        assert_eq!(clock(3_723_000), "1:02:03");
    }

    #[test]
    fn paints_at_the_design_position_and_scales_with_the_game() {
        let s = sample();
        let list = pills(&s, 31 * MIN);
        let c = render(&list, 1600, 899, PillSize::Normal, &Icons::default()).unwrap();
        assert_eq!((c.x, c.y, c.w, c.h), (36, 214, 164, 3 * 28 + 2 * 4));
        // Middle of the left edge of a pill: half-black background.
        let mid = c.pixels[(14 * c.w) as usize];
        assert_eq!(mid >> 24, 128);
        // Gap between pills stays fully transparent.
        assert_eq!(c.pixels[(30 * c.w + 80) as usize], 0);
        // A finished pill has a full-width gold bar; the running one stops part way.
        let gold = 0xFF00_0000 | GOLD;
        assert_eq!(c.pixels[(27 * c.w + 150) as usize], gold);
        let third = 2 * 32 + 27;
        assert_eq!(c.pixels[(third * c.w + 20) as usize], gold);
        assert_ne!(c.pixels[(third * c.w + 150) as usize], gold);
        // Some text was drawn in the finished colour.
        assert!(c.pixels[..(24 * c.w) as usize].contains(&gold), "text above the bar is gold");

        let big = render(&list, 2560, 1440, PillSize::Normal, &Icons::default()).unwrap();
        assert_eq!((big.x, big.y, big.w), (58, 343, 263));
        let small = render(&list, 2560, 1440, PillSize::Small, &Icons::default()).unwrap();
        assert_eq!((small.x, small.y), (58, 343), "size changes the pills, not where they start");
        assert!(small.w < big.w);
    }

    #[test]
    fn long_names_are_cut_to_fit() {
        let cut = fit("Party grow room at the far end", 14.5, 70);
        assert!(cut.ends_with('…') && text_width(&cut, 14.5) <= 70);
        assert_eq!(fit("Home", 14.5, 70), "Home");
    }

    #[test]
    fn icons_are_scaled_into_their_box() {
        let icon = Icon { w: 64, h: 32, rgba: [255, 0, 0, 255].repeat(64 * 32) };
        let mut icons = Icons::default();
        icons.set(PillKind::Freezer, icon);
        let s = sample();
        let c = render(&pills(&s, MIN), 1600, 899, PillSize::Normal, &icons).unwrap();
        // Icon box is 20 px at x 6..26, vertically centred; a 2:1 icon fills its middle rows.
        assert_eq!(c.pixels[(14 * c.w + 16) as usize], 0xFFFF_0000);
        assert_ne!(c.pixels[(5 * c.w + 16) as usize], 0xFFFF_0000);
    }
}
