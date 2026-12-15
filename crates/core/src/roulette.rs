//! Roulette helper: a loss-recovery progression on red, black or a dozen. After a loss
//! the next bet is sized to win back the whole round plus one first bet; after a win the
//! round is over. On red or black that is plain doubling; on a dozen (pays 2:1) each bet
//! is about 1.5 times the last.
//!
//! The table takes at most `SPOT_CAP` on any one spot (community guide, not confirmed in
//! game), so past it the bet is spread over the target's numbers. An equal share `a` per
//! number returns 36a when one of them hits, exactly what the target returns, with the same
//! chance: a straight carries a (35:1), a split 2a (17:1), a street 3a (11:1), a six line
//! 6a (5:1). The fewest spots whose stacks stay under the cap are used. Past the cap on
//! every single number the ladder ends.
//!
//! None of this changes the house edge (1/37 of everything bet): the player wins one first
//! bet almost every round and very rarely loses the whole ladder.

use serde::{Deserialize, Serialize};

/// Most one spot on the table takes.
pub const SPOT_CAP: u64 = 200_000;
/// Smallest chip; every amount is a whole number of these.
pub const CHIP: u64 = 1_000;
/// First bet on a fresh install (Rob Run money runs high).
pub const DEFAULT_BASE: u64 = 25_000;
/// Undo steps kept.
const MAX_UNDO: usize = 50;
/// Longest ladder worked out.
const MAX_STEPS: usize = 60;

pub const RED: [u8; 18] = [1, 3, 5, 7, 9, 12, 14, 16, 18, 19, 21, 23, 25, 27, 30, 32, 34, 36];
pub const BLACK: [u8; 18] = [2, 4, 6, 8, 10, 11, 13, 15, 17, 20, 22, 24, 26, 28, 29, 31, 33, 35];

/// Which betting plan the page follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Strategy {
    /// Raise after a loss to win the round back (doubling on red or black).
    #[default]
    Recovery,
    /// Win-streak ladder: even-money and dozen bets in turn, growing with each win, with a
    /// side bet on 0 from the third step. Any loss or a 0 starts over; step 8 won banks it.
    Streak,
    /// "Modified 24 + 8" (CEG Dealer School): 10 units on the 1st and 3rd dozens and 1 on
    /// ten numbers of the 2nd. A dozen pushes, an inside number wins 6 units, 0 or the two
    /// open numbers lose all 30. After a loss the whole layout doubles until the session
    /// is back where it was.
    #[serde(rename = "24+8")]
    TwentyFourEight,
}

/// The ten 2nd-dozen numbers the 24 + 8 layout covers (23 and 24 stay open).
pub const INSIDE_24_8: [u8; 10] = [13, 14, 15, 16, 17, 18, 19, 20, 21, 22];
/// Doublings the 24 + 8 layout allows after losses.
const MAX_24_8_STEPS: usize = 8;

/// The streak ladder in first-bet units: (main bet, on a dozen rather than even money, side bet on 0).
pub const STREAK: [(u64, bool, u64); 8] =
    [(1, false, 0), (2, true, 0), (4, false, 1), (6, true, 1), (12, false, 3), (18, true, 3), (36, false, 9), (54, true, 9)];

/// Largest streak unit whose biggest side bet on 0 still fits one spot.
pub const STREAK_MAX_UNIT: u64 = SPOT_CAP / 9 / CHIP * CHIP;

/// What the progression bets on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    #[default]
    Red,
    Black,
    Dozen1,
    Dozen2,
    Dozen3,
}

impl Target {
    pub fn numbers(self) -> Vec<u8> {
        match self {
            Target::Red => RED.to_vec(),
            Target::Black => BLACK.to_vec(),
            Target::Dozen1 => (1..=12).collect(),
            Target::Dozen2 => (13..=24).collect(),
            Target::Dozen3 => (25..=36).collect(),
        }
    }

    /// Returned for each dollar on the target when it hits, stake included.
    pub fn returns(self) -> u64 {
        36 / self.numbers().len() as u64
    }

    pub fn lose_chance(self) -> f64 {
        (37 - self.numbers().len()) as f64 / 37.0
    }

    /// Ways to cover the target with fewer chips than one per number, biggest groups first.
    /// Each cover uses groups of one size and covers every number once.
    fn covers(self) -> Vec<Vec<Vec<u8>>> {
        match self {
            // Red or black numbers next to each other on the layout; the rest go on singles.
            Target::Red => vec![with_singles(&RED, &[[9, 12], [16, 19], [18, 21], [27, 30]])],
            Target::Black => vec![with_singles(&BLACK, &[[8, 11], [10, 13], [17, 20], [26, 29], [28, 31]])],
            _ => {
                let b = self.numbers()[0] - 1;
                let n = |k: u8| b + k;
                vec![
                    vec![(1..=6).map(n).collect(), (7..=12).map(n).collect()],
                    (0..4).map(|r| (1..=3).map(|k| n(r * 3 + k)).collect()).collect(),
                    [1, 2, 3, 7, 8, 9].iter().map(|&k| vec![n(k), n(k + 3)]).collect(),
                ]
            }
        }
    }
}

fn with_singles(all: &[u8], pairs: &[[u8; 2]]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = pairs.iter().map(|p| p.to_vec()).collect();
    out.extend(all.iter().filter(|n| !pairs.iter().any(|p| p.contains(n))).map(|&n| vec![n]));
    out
}

/// How long a losing streak the first bet is sized to survive, when the app picks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    /// A round is lost about 1 time in 1,000.
    Safer,
    /// About 1 in 200.
    #[default]
    Normal,
    /// About 1 in 50.
    Bolder,
}

impl Risk {
    pub fn bust_odds(self) -> f64 {
        match self {
            Risk::Safer => 1.0 / 1000.0,
            Risk::Normal => 1.0 / 200.0,
            Risk::Bolder => 1.0 / 50.0,
        }
    }
}

/// Chip values at the table, biggest first.
pub const CHIPS: [u64; 5] = [100_000, 50_000, 25_000, 5_000, 1_000];

/// Fewest chips that make `amount`, as (value, count), biggest first.
pub fn chips_for(amount: u64) -> Vec<(u64, u64)> {
    let mut left = amount;
    CHIPS
        .iter()
        .filter_map(|&c| {
            let n = left / c;
            left %= c;
            (n > 0).then_some((c, n))
        })
        .collect()
}

/// Where the session stood before a result was entered, so it can be undone.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub step: u32,
    pub profit: i64,
    pub spins: u32,
    pub wins: u32,
    pub busts: u32,
    #[serde(default)]
    pub recover_to: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RouletteInputs {
    /// First bet of each round, in dollars (whole $1k chips), when the player sets it.
    pub base: u64,
    /// The app picks the first bet from the bankroll and `risk` (the default).
    pub auto_base: bool,
    pub risk: Risk,
    pub target: Target,
    /// Money the player is working with; 0 when not set. Limits how deep the ladder goes
    /// and, with `auto_base`, sets the first bet.
    pub bankroll: u64,
    /// Where the player is now: 0 is the first bet, each loss adds one.
    pub step: u32,
    /// Session totals.
    pub profit: i64,
    pub spins: u32,
    /// Rounds that ended in a win.
    pub wins: u32,
    /// Rounds that lost every step of the ladder.
    pub busts: u32,
    pub undo: Vec<Mark>,
    pub strategy: Strategy,
    /// 24 + 8: the session profit to win back before the layout drops to one unit.
    pub recover_to: i64,
    /// The dozen the streak ladder uses (its even-money steps use `target`, red or black).
    pub streak_dozen: Target,
    /// Set while the screen reader sees the player at the table. Sent to the window, never
    /// read back from disk.
    #[serde(skip_deserializing)]
    pub at_table: bool,
    /// The last result the screen reader marked by itself: the payout it read, or `None`
    /// for a loss. Not read back from disk.
    #[serde(skip_deserializing)]
    pub last_read: Option<AutoRead>,
    /// Winning numbers seen this session, oldest first.
    pub spins_seen: Vec<crate::roulette_watch::Spin>,
    /// Each bet marked this session, oldest first.
    pub bets: Vec<BetRecord>,
    /// When a result was last marked (wall ms), to start a fresh session after a long break.
    pub last_mark_ms: u64,
}

/// One marked bet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BetRecord {
    pub stake: u64,
    pub target: Target,
    pub won: bool,
    /// Session profit after this bet.
    pub profit: i64,
}

/// History kept per session.
const MAX_HISTORY: usize = 100;

/// One result the screen reader marked.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AutoRead {
    /// Payout shown next to "You" in the winners list; `None` for a lost round.
    pub won: Option<u64>,
    pub at_ms: u64,
}

impl Default for RouletteInputs {
    fn default() -> Self {
        Self {
            base: DEFAULT_BASE,
            auto_base: true,
            risk: Risk::Normal,
            target: Target::Red,
            bankroll: 0,
            step: 0,
            profit: 0,
            spins: 0,
            wins: 0,
            busts: 0,
            undo: Vec::new(),
            strategy: Strategy::Recovery,
            recover_to: 0,
            streak_dozen: Target::Dozen2,
            at_table: false,
            last_read: None,
            spins_seen: Vec::new(),
            bets: Vec::new(),
            last_mark_ms: 0,
        }
    }
}

/// One stack on the table.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Spot {
    /// The numbers the stack covers; all of the target's numbers for a bet on the target itself.
    pub numbers: Vec<u8>,
    pub amount: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Placement {
    /// True for one stack on the target itself (red, black or the dozen box).
    pub on_target: bool,
    pub spots: Vec<Spot>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    /// Everything on the table for this bet.
    pub stake: u64,
    pub placement: Placement,
    /// Lost so far in the round if this bet loses too.
    pub down_if_lost: u64,
    /// Won for the round if this bet wins (its winnings less what the round lost before it).
    pub up_if_won: i64,
    /// Fits in the bankroll (always true when no bankroll is set).
    pub affordable: bool,
    /// What the main bet is on.
    pub on: Target,
    /// Side bet on 0 (streak ladder), 0 when none. Not part of `stake`.
    pub side: u64,
    /// Where the round stands if this bet loses: below zero is down.
    pub net_if_lost: i64,
    /// Where the round stands if 0 comes up (streak ladder with a side bet).
    pub net_if_zero: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RouletteSummary {
    /// Every bet of the ladder, first bet first, up to the last one the table caps allow.
    pub ladder: Vec<Step>,
    /// The bet to place now (index into `ladder`).
    pub step: u32,
    /// How many losses in a row end the round with everything lost.
    pub depth: u32,
    /// Chance the round now under way loses every remaining step.
    pub bust_chance: f64,
    /// What that bust would cost the round, all told.
    pub bust_cost: u64,
    /// Chips still needed to play every remaining step of this round.
    pub needed: u64,
    /// Deepest ladder the table caps allow from this first bet, ignoring the bankroll.
    pub table_depth: u32,
    pub spot_cap: u64,
    /// The first bet in use: the player's, or the one picked from the bankroll.
    pub base: u64,
    /// Chips for the bet now: per stack, fewest chips biggest first, as (value, count).
    pub chips: Vec<(u64, u64)>,
    /// Chance a single bet on the target loses.
    pub lose_chance: f64,
}

/// How at least `want` goes on `target` under the cap, or `None` when it cannot.
pub fn place(want: u64, target: Target) -> Option<Placement> {
    let want = want.div_ceil(CHIP) * CHIP;
    if want <= SPOT_CAP {
        return Some(Placement { on_target: true, spots: vec![Spot { numbers: target.numbers(), amount: want }] });
    }
    // Share per number, rounded up to whole chips so a win still covers the round.
    let k = target.numbers().len() as u64;
    let each = want.div_ceil(k).div_ceil(CHIP) * CHIP;
    if each > SPOT_CAP {
        return None;
    }
    for cover in target.covers() {
        if cover.iter().all(|g| each * g.len() as u64 <= SPOT_CAP) {
            let spots = cover.into_iter().map(|g| Spot { amount: each * g.len() as u64, numbers: g }).collect();
            return Some(Placement { on_target: false, spots });
        }
    }
    let spots = target.numbers().into_iter().map(|n| Spot { numbers: vec![n], amount: each }).collect();
    Some(Placement { on_target: false, spots })
}

fn now_on(s: &RouletteSummary) -> Target {
    s.ladder[s.step as usize].on
}

fn stake_of(p: &Placement) -> u64 {
    p.spots.iter().map(|s| s.amount).sum()
}

impl RouletteInputs {
    fn max_base(&self) -> u64 {
        self.target.numbers().len() as u64 * SPOT_CAP
    }

    pub fn sanitize(&mut self) {
        self.base = (self.base / CHIP * CHIP).clamp(CHIP, self.max_base());
        self.bankroll = self.bankroll.min(1_000_000_000_000);
        self.undo.truncate(MAX_UNDO);
        let depth = match self.strategy {
            Strategy::Streak => self.streak_summary().ladder.len(),
            Strategy::TwentyFourEight => self.summary_24_8().ladder.len(),
            Strategy::Recovery => self.ladder().len(),
        };
        if self.step as usize >= depth {
            self.step = 0;
        }
        if !matches!(self.streak_dozen, Target::Dozen1 | Target::Dozen2 | Target::Dozen3) {
            self.streak_dozen = Target::Dozen2;
        }
    }

    /// The bets of the ladder the table allows, first bet first, ignoring the bankroll.
    fn ladder(&self) -> Vec<(u64, Placement)> {
        self.ladder_from(self.first_bet())
    }

    /// The first bet in use. Picked: the biggest (in whole $1k) whose ladder the bankroll
    /// covers for as many losses in a row as `risk` asks, or as deep as the table goes
    /// when that is less. Without a bankroll, the player's own first bet.
    pub fn first_bet(&self) -> u64 {
        if !self.auto_base || self.bankroll == 0 {
            return self.base;
        }
        let want = (self.risk.bust_odds().ln() / self.target.lose_chance().ln()).ceil() as usize;
        // Deep ladders get cut short by the table cap; then as deep as the table goes will do.
        let want = want.min(self.ladder_from(CHIP).len());
        let fits = |base: u64| {
            let l = self.ladder_from(base);
            l.len() >= want && l[..want].iter().map(|(s, _)| s).sum::<u64>() <= self.bankroll
        };
        if !fits(CHIP) {
            return CHIP;
        }
        let (mut lo, mut hi) = (1u64, (self.max_base() / CHIP).min(self.bankroll / CHIP).max(1));
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if fits(mid * CHIP) {
                lo = mid
            } else {
                hi = mid - 1
            }
        }
        // Round down to an amount that takes few chips: 25k rather than 27k.
        let best = lo * CHIP;
        let step = match best {
            0..10_000 => CHIP,
            10_000..100_000 => 5_000,
            100_000..1_000_000 => 25_000,
            _ => 100_000,
        };
        (best / step * step).max(CHIP)
    }

    fn ladder_from(&self, base: u64) -> Vec<(u64, Placement)> {
        let profit_per = self.target.returns() - 1;
        let mut out = Vec::new();
        let mut want = base;
        let mut lost = 0u64;
        while let Some(p) = place(want, self.target) {
            let stake = stake_of(&p);
            lost += stake;
            out.push((stake, p));
            if out.len() >= MAX_STEPS {
                break;
            }
            // Next bet wins back everything lost this round plus one first bet.
            want = (lost + base).div_ceil(profit_per);
        }
        out
    }

    /// How many steps the bankroll pays for (all of them when no bankroll is set).
    fn depth(&self, ladder: &[(u64, Placement)]) -> u32 {
        if self.bankroll == 0 {
            return ladder.len() as u32;
        }
        let mut spent = 0;
        let mut n = 0;
        for (stake, _) in ladder {
            spent += stake;
            if spent > self.bankroll {
                break;
            }
            n += 1;
        }
        n.max(1)
    }

    /// Even-money side of the streak ladder: red or black.
    fn streak_even(&self) -> Target {
        if matches!(self.target, Target::Red | Target::Black) {
            self.target
        } else {
            Target::Red
        }
    }

    /// The streak ladder's unit: the first bet, no bigger than lets 0 take its biggest side bet.
    pub fn streak_unit(&self) -> u64 {
        self.base.clamp(CHIP, STREAK_MAX_UNIT)
    }

    fn streak_summary(&self) -> RouletteSummary {
        let u = self.streak_unit();
        let mut net = 0i64;
        let mut ladder = Vec::new();
        for (m, dozen, z) in STREAK {
            let on = if dozen { self.streak_dozen } else { self.streak_even() };
            let Some(p) = place(m * u, on) else { break };
            let stake = stake_of(&p);
            let side = z * u;
            let win = (stake * (on.returns() - 1)) as i64 - side as i64;
            ladder.push(Step {
                stake,
                placement: p,
                down_if_lost: (-(net - (stake + side) as i64)).max(0) as u64,
                up_if_won: net + win,
                affordable: true,
                on,
                side,
                net_if_lost: net - (stake + side) as i64,
                net_if_zero: net - stake as i64 + side as i64 * 35,
            });
            net += win;
        }
        let step = self.step.min(ladder.len() as u32 - 1);
        let now = &ladder[step as usize].placement;
        RouletteSummary {
            base: u,
            chips: chips_for(now.spots.iter().map(|s| s.amount).min().unwrap_or(0)),
            step,
            depth: ladder.len() as u32,
            bust_chance: 0.0,
            bust_cost: 0,
            needed: ladder.iter().map(|s| s.stake + s.side).max().unwrap_or(0),
            table_depth: ladder.len() as u32,
            spot_cap: SPOT_CAP,
            lose_chance: ladder[step as usize].on.lose_chance(),
            ladder,
        }
    }

    /// 24 + 8 unit: the first bet, so one unit fits a spot.
    pub fn unit_24_8(&self) -> u64 {
        self.base.clamp(CHIP, SPOT_CAP)
    }

    fn summary_24_8(&self) -> RouletteSummary {
        let u = self.unit_24_8();
        let mut ladder = Vec::new();
        let mut lost = 0u64;
        for k in 0..MAX_24_8_STEPS {
            let m = u << k;
            if m > SPOT_CAP {
                break;
            }
            let (Some(d1), Some(d3)) = (place(10 * m, Target::Dozen1), place(10 * m, Target::Dozen3)) else { break };
            let mut spots = d1.spots;
            spots.extend(d3.spots);
            spots.extend(INSIDE_24_8.iter().map(|&n| Spot { numbers: vec![n], amount: m }));
            let stake: u64 = spots.iter().map(|s| s.amount).sum();
            let before = lost;
            lost += stake;
            ladder.push(Step {
                stake,
                placement: Placement { on_target: false, spots },
                down_if_lost: lost,
                up_if_won: 6 * m as i64,
                affordable: self.bankroll == 0 || lost <= self.bankroll,
                on: Target::Dozen2,
                side: 0,
                net_if_lost: -(lost as i64),
                net_if_zero: -(before as i64) - stake as i64,
            });
        }
        let depth = ladder.iter().take_while(|s| s.affordable).count().max(1) as u32;
        let step = self.step.min(depth - 1);
        let lose = 3.0 / 37.0;
        RouletteSummary {
            base: u,
            chips: chips_for(u),
            step,
            depth,
            bust_chance: f64::powi(lose, (depth - step) as i32),
            bust_cost: ladder[depth as usize - 1].down_if_lost,
            needed: ladder[step as usize..depth as usize].iter().map(|s| s.stake).sum(),
            table_depth: ladder.len() as u32,
            spot_cap: SPOT_CAP,
            lose_chance: lose,
            ladder,
        }
    }

    /// 24 + 8: what a winning number does to the layout: Greater wins, Equal pushes, Less loses.
    pub fn result_24_8(n: u8) -> std::cmp::Ordering {
        use std::cmp::Ordering::*;
        if INSIDE_24_8.contains(&n) {
            Greater
        } else if (1..=12).contains(&n) || (25..=36).contains(&n) {
            Equal
        } else {
            Less
        }
    }

    /// A dozen hit under 24 + 8: the stake comes back, nothing changes.
    pub fn push(&mut self) {
        let s = self.summary();
        let stake = s.ladder[s.step as usize].stake;
        self.mark();
        self.spins += 1;
        self.record(stake, Target::Dozen1, true);
    }

    pub fn summary(&self) -> RouletteSummary {
        if self.strategy == Strategy::Streak {
            return self.streak_summary();
        }
        if self.strategy == Strategy::TwentyFourEight {
            return self.summary_24_8();
        }
        let raw = self.ladder();
        let depth = self.depth(&raw);
        let profit_per = self.target.returns() - 1;
        let mut lost = 0u64;
        let ladder: Vec<Step> = raw
            .iter()
            .enumerate()
            .map(|(i, (stake, p))| {
                let before = lost;
                lost += stake;
                Step {
                    stake: *stake,
                    placement: p.clone(),
                    down_if_lost: lost,
                    up_if_won: (stake * profit_per) as i64 - before as i64,
                    affordable: (i as u32) < depth,
                    on: self.target,
                    side: 0,
                    net_if_lost: -(lost as i64),
                    net_if_zero: -(lost as i64),
                }
            })
            .collect();
        let step = self.step.min(depth.saturating_sub(1));
        let left = depth - step;
        let needed: u64 = ladder[step as usize..depth as usize].iter().map(|s| s.stake).sum();
        let now = &ladder[step as usize].placement;
        let chips = chips_for(now.spots.iter().map(|s| s.amount).min().unwrap_or(0));
        RouletteSummary {
            base: self.first_bet(),
            chips,
            step,
            depth,
            bust_chance: self.target.lose_chance().powi(left as i32),
            bust_cost: ladder[depth as usize - 1].down_if_lost,
            needed,
            table_depth: ladder.len() as u32,
            spot_cap: SPOT_CAP,
            lose_chance: self.target.lose_chance(),
            ladder,
        }
    }

    fn mark(&mut self) {
        self.undo.push(Mark { step: self.step, profit: self.profit, spins: self.spins, wins: self.wins, busts: self.busts, recover_to: self.recover_to });
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    /// The bet now on the table won.
    pub fn won(&mut self) {
        let s = self.summary();
        let now = &s.ladder[s.step as usize];
        let (stake, side) = (now.stake, now.side);
        self.mark();
        if self.strategy == Strategy::TwentyFourEight {
            self.profit += now.up_if_won;
            self.spins += 1;
            self.wins += 1;
            if self.profit >= self.recover_to {
                self.step = 0;
            }
            self.record(stake, Target::Dozen2, true);
            return;
        }
        self.profit += (stake * (now.on.returns() - 1)) as i64 - side as i64;
        self.spins += 1;
        if self.strategy == Strategy::Streak && s.step + 1 < s.depth {
            // Climb the streak; a round only counts as won once banked.
            self.step = s.step + 1;
        } else {
            self.wins += 1;
            self.step = 0;
        }
        self.record(stake + side, now_on(&s), true);
    }

    /// The bet lost: raise (recovery), or start over.
    pub fn lost(&mut self) {
        let s = self.summary();
        let now = &s.ladder[s.step as usize];
        let (stake, side) = (now.stake, now.side);
        self.mark();
        if self.strategy == Strategy::TwentyFourEight && s.step == 0 {
            self.recover_to = self.profit;
        }
        self.profit -= (stake + side) as i64;
        self.spins += 1;
        if self.strategy == Strategy::TwentyFourEight {
            if s.step + 1 >= s.depth {
                self.busts += 1;
                self.step = 0;
            } else {
                self.step = s.step + 1;
            }
        } else if self.strategy == Strategy::Streak {
            if s.step > 0 {
                self.busts += 1;
            }
            self.step = 0;
        } else if s.step + 1 >= s.depth {
            self.busts += 1;
            self.step = 0;
        } else {
            self.step = s.step + 1;
        }
        self.record(stake + side, now_on(&s), false);
    }

    /// 0 came up: the main bet lost, the side bet on 0 (if any) paid 35 to 1. The streak
    /// starts over; on the recovery ladder it is an ordinary loss.
    pub fn zero(&mut self) {
        let s = self.summary();
        let now = &s.ladder[s.step as usize];
        if now.side == 0 {
            return self.lost();
        }
        let (stake, side) = (now.stake, now.side);
        self.mark();
        self.profit += side as i64 * 35 - stake as i64;
        self.spins += 1;
        self.wins += 1;
        self.step = 0;
        self.record(stake + side, now_on(&s), true);
    }

    fn record(&mut self, stake: u64, target: Target, won: bool) {
        self.bets.push(BetRecord { stake, target, won, profit: self.profit });
        if self.bets.len() > MAX_HISTORY {
            self.bets.remove(0);
        }
    }

    /// A winning number seen on screen.
    pub fn spun(&mut self, spin: crate::roulette_watch::Spin) {
        self.spins_seen.push(spin);
        if self.spins_seen.len() > MAX_HISTORY {
            self.spins_seen.remove(0);
        }
    }

    pub fn undo(&mut self) {
        if let Some(m) = self.undo.pop() {
            self.bets.pop();
            self.step = m.step;
            self.profit = m.profit;
            self.spins = m.spins;
            self.wins = m.wins;
            self.busts = m.busts;
            self.recover_to = m.recover_to;
        }
    }

    /// Clears the session totals and goes back to the first bet; setup stays.
    pub fn new_session(&mut self) {
        *self = Self {
            base: self.base,
            auto_base: self.auto_base,
            risk: self.risk,
            target: self.target,
            bankroll: self.bankroll,
            at_table: self.at_table,
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_four_eight_pushes_wins_and_doubles_after_a_loss() {
        let mut r = RouletteInputs { strategy: Strategy::TwentyFourEight, base: 5_000, ..RouletteInputs::default() };
        let s = r.summary();
        assert_eq!(s.ladder[0].stake, 150_000);
        assert_eq!(s.ladder[0].placement.spots.len(), 2 + 10, "a dozen of 50k fits one spot each");
        assert_eq!(s.ladder[1].stake, 300_000);
        assert!(s.ladder[3].placement.spots.len() > 2 + 10, "400k on a dozen is spread");
        assert_eq!(RouletteInputs::result_24_8(15), std::cmp::Ordering::Greater);
        assert_eq!(RouletteInputs::result_24_8(7), std::cmp::Ordering::Equal);
        assert_eq!(RouletteInputs::result_24_8(0), std::cmp::Ordering::Less);
        assert_eq!(RouletteInputs::result_24_8(24), std::cmp::Ordering::Less);
        r.won();
        assert_eq!((r.step, r.profit), (0, 30_000));
        r.push();
        assert_eq!((r.step, r.profit, r.spins), (0, 30_000, 2));
        r.lost();
        assert_eq!((r.step, r.profit, r.recover_to), (1, -120_000, 30_000));
        // At double size a win is 60k: three of them win the loss back, then one unit again.
        r.won();
        r.won();
        assert_eq!(r.step, 1);
        r.won();
        assert_eq!((r.step, r.profit), (0, 60_000));
        r.undo();
        assert_eq!((r.step, r.profit), (1, 0));
    }

    #[test]
    fn streak_ladder_climbs_on_wins_and_starts_over() {
        let mut r = RouletteInputs { strategy: Strategy::Streak, base: 10_000, ..RouletteInputs::default() };
        let s = r.summary();
        let mains: Vec<u64> = s.ladder.iter().map(|x| x.stake).collect();
        assert_eq!(mains, [10_000, 20_000, 40_000, 60_000, 120_000, 180_000, 360_000, 540_000]);
        let sides: Vec<u64> = s.ladder.iter().map(|x| x.side).collect();
        assert_eq!(sides, [0, 0, 10_000, 10_000, 30_000, 30_000, 90_000, 90_000]);
        // Units: +1 +4 +3 +11 +9 +33 +27 +99 after each win; from step 3 on a loss still leaves the round level or up.
        let ups: Vec<i64> = s.ladder.iter().map(|x| x.up_if_won / 10_000).collect();
        assert_eq!(ups, [1, 5, 8, 19, 28, 61, 88, 187]);
        let lost: Vec<i64> = s.ladder.iter().map(|x| x.net_if_lost / 10_000).collect();
        assert_eq!(lost, [-1, -1, 0, 1, 4, 7, 16, 25]);
        assert_eq!(s.ladder[1].on, Target::Dozen2);
        assert!(!s.ladder[6].placement.on_target, "360k on red spreads past the cap");
        r.won();
        r.won();
        assert_eq!((r.step, r.profit), (2, 50_000));
        r.zero();
        assert_eq!((r.step, r.profit), (0, 50_000 - 40_000 + 350_000));
        r.won();
        r.lost();
        assert_eq!(r.step, 0);
        // The unit is held down so 9 units on 0 fit one spot.
        r.base = 25_000;
        assert_eq!(r.summary().base, 22_000);
        assert_eq!(r.summary().ladder[7].side, 198_000);
    }

    fn spread(p: &Placement) -> Vec<u8> {
        let mut all: Vec<u8> = p.spots.iter().flat_map(|s| s.numbers.clone()).collect();
        all.sort();
        all
    }

    #[test]
    fn red_doubles_to_the_cap_then_spreads() {
        let s = RouletteInputs { base: 1_000, ..Default::default() }.summary();
        let stakes: Vec<u64> = s.ladder.iter().map(|x| x.stake).collect();
        assert_eq!(&stakes[..8], &[1_000, 2_000, 4_000, 8_000, 16_000, 32_000, 64_000, 128_000]);
        assert!(s.ladder[7].placement.on_target);
        // 256k: 14,223 a number, rounded up to 15k, on 4 splits and 10 singles.
        assert!(!s.ladder[8].placement.on_target);
        assert_eq!(s.ladder[8].stake, 18 * 15_000);
        assert_eq!(s.ladder[8].placement.spots.len(), 14);
        assert_eq!(s.depth, s.table_depth);
        assert!(s.table_depth >= 12);
        assert!(s.ladder.iter().all(|x| x.placement.spots.iter().all(|p| p.amount <= SPOT_CAP)));
    }

    #[test]
    fn every_win_covers_the_round() {
        for target in [Target::Red, Target::Black, Target::Dozen1, Target::Dozen3] {
            for base in [1_000, 5_000, 25_000, 1_000_000] {
                let r = RouletteInputs { base, target, ..Default::default() };
                for st in r.summary().ladder {
                    assert!(st.up_if_won >= base as i64, "{target:?} base {base} stake {}", st.stake);
                }
            }
        }
    }

    #[test]
    fn spreads_cover_each_number_once_and_pay_the_same() {
        for t in [Target::Red, Target::Black, Target::Dozen1, Target::Dozen2, Target::Dozen3] {
            let k = t.numbers().len() as u64;
            for want in [300_000, 700_000, 1_100_000, 2_000_000, k * SPOT_CAP] {
                let Some(p) = place(want, t) else { continue };
                assert_eq!(spread(&p), t.numbers(), "{t:?} {want}");
                // Every number returns 36 × its share, the same as the target would.
                let each = p.spots[0].amount / p.spots[0].numbers.len() as u64;
                for s in &p.spots {
                    assert_eq!(s.amount, each * s.numbers.len() as u64);
                    assert!(s.amount <= SPOT_CAP);
                    let n = &s.numbers;
                    let ok = match n.len() {
                        1 => true,
                        2 => n[1] == n[0] + 3,
                        3 => n[0] % 3 == 1 && n[2] == n[0] + 2,
                        6 => n[0] % 3 == 1 && n[5] == n[0] + 5,
                        _ => false,
                    };
                    assert!(ok, "{n:?} is not a bet on the layout");
                }
            }
        }
        assert!(place(18 * SPOT_CAP + 1_000, Target::Red).is_none());
        assert!(place(12 * SPOT_CAP + 1_000, Target::Dozen2).is_none());
    }

    #[test]
    fn dozen_uses_the_fewest_spots() {
        assert_eq!(place(390_000, Target::Dozen2).unwrap().spots.len(), 2);
        assert_eq!(place(780_000, Target::Dozen2).unwrap().spots.len(), 4);
        assert_eq!(place(1_190_000, Target::Dozen2).unwrap().spots.len(), 6);
        assert_eq!(place(2_400_000, Target::Dozen2).unwrap().spots.len(), 12);
    }

    #[test]
    fn dozen_ladder_wins_back_the_round() {
        let s = RouletteInputs { base: 1_000, target: Target::Dozen1, ..Default::default() }.summary();
        let stakes: Vec<u64> = s.ladder.iter().take(6).map(|x| x.stake).collect();
        assert_eq!(stakes, [1_000, 1_000, 2_000, 3_000, 4_000, 6_000]);
    }

    #[test]
    fn first_bet_is_picked_from_the_bankroll() {
        // Normal risk on red wants 8 losses in a row covered: 255 first bets.
        let r = RouletteInputs { bankroll: 10_000_000, ..Default::default() };
        let base = r.first_bet();
        let s = r.summary();
        assert_eq!(s.base, base);
        assert!(s.depth >= 8, "depth {}", s.depth);
        assert!(s.ladder[..8].iter().map(|x| x.stake).sum::<u64>() <= 10_000_000);
        assert_eq!(base, 25_000);
        // The next round amount up would not fit.
        let bigger = RouletteInputs { base: base + 5_000, auto_base: false, bankroll: 10_000_000, ..Default::default() }.summary();
        assert!(bigger.depth < 8 || bigger.ladder[..8].iter().map(|x| x.stake).sum::<u64>() > 10_000_000);
        // Safer means a smaller first bet.
        let safer = RouletteInputs { bankroll: 10_000_000, risk: Risk::Safer, ..Default::default() }.first_bet();
        assert!(safer < base);
        // The player's own first bet wins when picking is off.
        assert_eq!(RouletteInputs { bankroll: 10_000_000, auto_base: false, base: 50_000, ..Default::default() }.first_bet(), 50_000);
    }

    #[test]
    fn chips_are_fewest_biggest_first() {
        assert_eq!(chips_for(15_000), vec![(5_000, 3)]);
        assert_eq!(chips_for(256_000), vec![(100_000, 2), (50_000, 1), (5_000, 1), (1_000, 1)]);
    }

    #[test]
    fn bankroll_limits_depth() {
        let s = RouletteInputs { base: 1_000, auto_base: false, bankroll: 255_000, ..Default::default() }.summary();
        assert_eq!(s.depth, 8);
        assert_eq!(s.bust_cost, 255_000);
        assert!((s.bust_chance - (19.0f64 / 37.0).powi(8)).abs() < 1e-12);
    }

    #[test]
    fn results_move_the_ladder_and_undo() {
        let mut r = RouletteInputs { base: 1_000, auto_base: false, bankroll: 7_000, ..Default::default() };
        r.lost();
        r.lost();
        assert_eq!(r.step, 2);
        assert_eq!(r.profit, -3_000);
        r.won();
        assert_eq!((r.step, r.profit, r.wins), (0, 1_000, 1));
        r.undo();
        assert_eq!((r.step, r.profit), (2, -3_000));
        r.lost();
        assert_eq!((r.step, r.busts, r.profit), (0, 1, -7_000));
        r.new_session();
        assert_eq!((r.profit, r.spins, r.bankroll), (0, 0, 7_000));
    }
}
