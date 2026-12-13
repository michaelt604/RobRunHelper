// Roulette page: doubling on red or black, spread over the numbers once a bet passes the table cap.
// All the numbers come from crates/core/src/roulette.rs.

import type { Placement, RouletteInputs, RouletteStep, RouletteTarget, Snapshot } from "./types";

type Parts = { icon: (name: string) => string; tog: (label: string, on: boolean, action: string, attrs?: string) => string; stat: (label: string, value: string, cls?: string) => string };

const RED = new Set([1, 3, 5, 7, 9, 12, 14, 16, 18, 19, 21, 23, 25, 27, 30, 32, 34, 36]);

/// $1,234,000 written short for chips and fields: 1.23M, 15k.
export function short(x: number): string {
  const a = Math.abs(x), sign = x < 0 ? "−" : "";
  if (a >= 1e9) return `${sign}${+(a / 1e9).toFixed(2)}B`;
  if (a >= 1e6) return `${sign}${+(a / 1e6).toFixed(2)}M`;
  if (a >= 1e3) return `${sign}${+(a / 1e3).toFixed(1)}k`;
  return `${sign}${a}`;
}
const money = (x: number) => (x < 0 ? "−$" : "$") + Math.round(Math.abs(x)).toLocaleString("en-US");

/// Reads "250k", "1.5m", "2,000,000" or "3b" as dollars. NaN when it is not a number.
export function parseMoney(text: string): number {
  const m = text.trim().toLowerCase().replace(/[$,\s]/g, "").match(/^(\d+(?:\.\d+)?)([kmb]?)$/);
  if (!m) return NaN;
  return Math.round(Number(m[1]) * { "": 1, k: 1e3, m: 1e6, b: 1e9 }[m[2] as "" | "k" | "m" | "b"]);
}

const RISKS: [RouletteInputs["risk"], string][] = [["safer", "1 in 1,000"], ["normal", "1 in 200"], ["bolder", "1 in 50"]];

export const TARGETS: [RouletteTarget, string][] = [["red", "Red"], ["black", "Black"], ["dozen1", "1st 12"], ["dozen2", "2nd 12"], ["dozen3", "3rd 12"]];
export const targetName = (t: RouletteTarget) => TARGETS.find(([k]) => k === t)![1];

const KIND: Record<number, string> = { 1: "number", 2: "split", 3: "street", 6: "six line" };

function how(p: Placement, target: string): string {
  if (p.on_target) return `on ${target}`;
  const sizes = [...new Set(p.spots.map((s) => s.numbers.length))].sort((a, b) => b - a);
  return `${p.spots.length} spots: ` + sizes.map((n) => `${money(p.spots.find((s) => s.numbers.length === n)!.amount)} on each ${KIND[n]}`).join(", ");
}

/// The layout with the stacks to place: 0 on the left, then twelve columns of three.
/// Chips sit on the middle of what they cover; streets and six lines on the bottom edge, as on a real table.
function tableMap(p: Placement): string {
  const on = new Set(p.spots.flatMap((s) => s.numbers));
  const col = (n: number) => Math.ceil(n / 3);
  const row = (n: number) => 2 - ((n - 1) % 3);
  let cells = `<div class="rz">0</div>`;
  for (let n = 1; n <= 36; n++) {
    cells += `<div class="rn ${RED.has(n) ? "red" : "black"} ${on.has(n) ? "on" : ""}" style="grid-row:${row(n) + 1};grid-column:${col(n) + 1}">${n}</div>`;
  }
  const chips = p.spots.map((s) => {
    const x = s.numbers.reduce((a, n) => a + col(n) + 0.5, 0) / s.numbers.length / 13 * 100;
    const y = s.numbers.length >= 3 ? 100 : s.numbers.reduce((a, n) => a + row(n) + 0.5, 0) / s.numbers.length / 3 * 100;
    return `<i class="chip" style="left:${x}%;top:${y}%">${short(s.amount)}</i>`;
  }).join("");
  return `<div class="rtable" aria-label="Where the chips go">${cells}${chips}</div>`;
}

/** One line on what the screen reader is doing, when it is switched on. */
function watching(snap: Snapshot): string {
  const s = snap.state.roulette;
  if (!snap.state.settings.roulette_auto) return "";
  const read = s.last_read && snap.now_ms - s.last_read.at_ms < 10 * 60_000
    ? ` Last round: ${s.last_read.won != null ? `won (${short(s.last_read.won)} paid)` : "lost"}, marked for you.` : "";
  return `<div class="muted">${s.at_table ? "Watching the table: wins and losses are marked by themselves." : "Wins and losses are marked by themselves while you're at the table."}${read}</div>`;
}

export function pageRoulette(snap: Snapshot, p: Parts): string {
  const r = snap.summary.roulette, s = snap.state.roulette;
  const streak = s.strategy === "streak";
  const tf = s.strategy === "24+8";
  const now = r.ladder[r.step];
  const colour = targetName(now.on);
  const last = r.step + 1 >= r.depth;
  const signed = (x: number) => (x < 0 ? "−" : "+") + short(Math.abs(x));
  const ladder = r.ladder.map((x: RouletteStep, i: number) => `<div class="lrow ${i === r.step ? "now" : ""} ${x.affordable ? "" : "off"}">
      <span class="num">${i + 1}</span><span class="num grow">${money(x.stake)}</span>
      <span class="muted">${tf ? `${2 ** i}× layout · win ${short(x.up_if_won)}` : `${x.placement.on_target ? targetName(x.on) : `${targetName(x.on)} · ${x.placement.spots.length} spots`}${x.side ? ` + ${short(x.side)} on 0` : ""}`}</span>
      <span class="muted right">${streak ? `lose: ${signed(x.net_if_lost)}` : x.affordable ? `down ${short(x.down_if_lost)} if lost` : "over your chips"}</span></div>`).join("");
  const odds = r.bust_chance > 0 ? Math.round(1 / r.bust_chance) : 0;
  return `<div class="split">
    <div class="main">
      <section class="card">
        <div class="row"><span class="muted">Bet ${r.step + 1} of ${r.depth}${last ? " · last step" : ""}</span>
          <span class="muted">${tf ? `Inside hit: +${short(now.up_if_won)} · dozen: push` : streak ? (last ? `A win banks ${money(now.up_if_won)}` : `A win: ${signed(now.up_if_won)} so far`) : `A win ends the round up ${money(now.up_if_won)}`}</span></div>
        <div class="num big gold">${money(now.stake)}</div>
        <div class="hd rhow">${tf ? `${money(now.stake / 3)} on the 1st 12 and on the 3rd 12, ${money(now.stake / 30)} on each of 13 to 22` : how(now.placement, colour)}${now.side ? `, plus ${money(now.side)} on 0` : ""}</div>
        <div class="rchips"><span class="muted">${now.placement.on_target ? "Chips" : `Chips for each ${KIND[Math.min(...now.placement.spots.map((x) => x.numbers.length))]}`}</span>
          ${r.chips.map(([v, n]) => p.icon(`chip-${v}`) ? `<span class="rchipi">${p.icon(`chip-${v}`)}<b>× ${n}</b></span>` : `<span class="rchip c${v}">${n} × ${short(v)}</span>`).join("")}</div>
        ${now.placement.on_target ? "" : tableMap(now.placement)}
        <div class="row">
          <span class="wrap">
            <button class="btn primary rbig" data-a="roulette" data-k="won">Won</button>
            <button class="btn danger rbig" data-a="roulette" data-k="lost">Lost</button>
            ${now.side ? `<button class="btn rbig" data-a="roulette" data-k="zero">0 hit</button>` : ""}
            ${tf ? `<button class="btn rbig" data-a="roulette" data-k="push">Push</button>` : ""}
          </span>
          <button class="btn" data-a="roulette" data-k="undo" ${s.undo.length ? "" : "disabled"}>Undo</button>
        </div>
        ${watching(snap)}
        <div class="muted">${tf ? `Loses on 0, 23 or 24 (1 spin in 12). A loss doubles the layout until the session is back where it was${r.step ? "" : ""}; losing step ${r.depth} costs ${money(r.bust_cost)} in all.`
          : streak ? `A loss here leaves the streak at ${signed(now.net_if_lost)}${now.side ? `, a 0 at ${signed(now.net_if_zero)}` : ""}, and starts over.`
          : last ? `If this loses the round is over: ${money(r.bust_cost)} lost, back to ${money(r.base)}.`
          : `Chance this round loses every step left: 1 in ${odds.toLocaleString("en-US")}, costing ${money(r.bust_cost)}.`}</div>
      </section>
      <section class="card"><h2>Ladder</h2><div class="ladder">${ladder}</div>
        <div class="muted">${tf ? `Win = one of 13-22 (6 units). Dozens 1-12 or 25-36 hand the stake back. Dozen bets over ${short(r.spot_cap)} are spread over six lines, which pays the same.` : streak ? `Each win moves up a step; a loss or a 0 starts over, and winning step ${r.depth} banks the streak. Bets over ${short(r.spot_cap)} are spread over the numbers, which pays the same.` : `Bets over ${short(r.spot_cap)} are spread over the numbers of ${colour}, an equal share on each. Any of them hitting pays the same as ${colour} would, at the same odds.`}</div>
      </section>
    </div>
    <div class="side stack">
      <section class="card">
        <h2>Setup</h2>
        <div class="row"><span>Strategy</span><span class="wrap">
          ${p.tog("Win it back", !streak && !tf, "roulette-strategy", 'data-k="recovery"')}${p.tog("Win streak", streak, "roulette-strategy", 'data-k="streak"')}${p.tog("24 + 8", tf, "roulette-strategy", 'data-k="24+8"')}</span></div>
        ${tf ? `<label class="row field"><span>Unit</span>
          <input class="money" value="${short(s.base)}" data-c="roulette-base" aria-label="24 + 8 unit"></label>
          <label class="row field"><span>Money to work with</span>
          <input class="money" value="${s.bankroll ? short(s.bankroll) : ""}" placeholder="e.g. 10m" data-c="roulette-bankroll" aria-label="Money you are working with"></label>
          ${p.stat("Layout at one unit", money(r.ladder[0].stake))}
          ${p.stat("Doublings your money covers", `${r.depth - 1}`)}
        ` : streak ? `<label class="row field"><span>Unit (first bet)</span>
          <input class="money" value="${short(s.base)}" data-c="roulette-base" aria-label="Streak unit"></label>
          ${s.base > r.base ? `<div class="muted">Held at ${money(r.base)} so the biggest bet on 0 (9 units) fits the ${short(r.spot_cap)} cap.</div>` : ""}
          <div class="row"><span>Even money on</span><span class="wrap">
            ${TARGETS.slice(0, 2).map(([k, label]) => p.tog(label, (s.target === k) || (k === "red" && s.target.startsWith("dozen")), "roulette-target", `data-k="${k}"`)).join("")}</span></div>
          <div class="row"><span>Dozen</span><span class="wrap">
            ${TARGETS.slice(2).map(([k, label]) => p.tog(label, s.streak_dozen === k, "roulette-dozen", `data-k="${k}"`)).join("")}</span></div>
          ${p.stat("Biggest step", money(r.needed))}
        ` : `<label class="row field"><span>Money to work with</span>
          <input class="money" value="${s.bankroll ? short(s.bankroll) : ""}" placeholder="e.g. 10m" data-c="roulette-bankroll" aria-label="Money you are working with"></label>
        <div class="row"><span>First bet</span><span class="wrap">
          ${p.tog("Pick for me", s.auto_base, "roulette-auto", 'data-k="1"')}${p.tog("I'll set it", !s.auto_base, "roulette-auto", 'data-k="0"')}</span></div>
        ${s.auto_base && s.bankroll ? `${p.stat("First bet", money(r.base), "gold")}
          <div class="row"><span>Lose a round</span><span class="wrap">
            ${RISKS.map(([k, label]) => p.tog(label, s.risk === k, "roulette-risk", `data-k="${k}"`)).join("")}</span></div>`
        : `<label class="row field"><span>First bet</span>
          <input class="money" value="${short(s.base)}" data-c="roulette-base" aria-label="First bet of each round"></label>
          ${s.auto_base ? '<div class="muted">Enter your money and the first bet is picked to fit it.</div>' : ""}`}
        <div class="row"><span>Bet on</span><span class="wrap">
          ${TARGETS.map(([k, label]) => p.tog(label, s.target === k, "roulette-target", `data-k="${k}"`)).join("")}</span></div>
        <div class="muted">${s.target.startsWith("dozen") ? "A dozen pays 2:1, so each bet is about 1.5 times the last." : "Red or black pays 1:1, so each bet doubles."}</div>
        ${p.stat("Needed for this round", money(r.needed))}
        ${p.stat("Deepest the table allows", `${r.table_depth} bets`)}`}
      </section>
      <section class="card">
        <h2>Session</h2>
        ${p.stat("Profit", money(s.profit), s.profit >= 0 ? "gold" : "warn")}
        ${p.stat("Rounds won", s.wins.toLocaleString("en-US"))}
        ${p.stat("Rounds lost", s.busts.toLocaleString("en-US"), s.busts ? "warn" : "")}
        ${p.stat("Spins", s.spins.toLocaleString("en-US"))}
        ${s.spins_seen.length ? `<div class="rspins">${s.spins_seen.slice(-12).reverse().map((x) => `<span class="rspin ${x.colour}">${x.number ?? "·"}</span>`).join("")}</div>` : ""}
        ${s.bets.length ? `<div class="ladder">${s.bets.slice(-8).reverse().map((b, i, all) => {
          const prev = i + 1 < all.length ? all[i + 1].profit : (s.bets.length > all.length ? s.bets[s.bets.length - all.length - 1].profit : 0);
          const net = b.profit - prev;
          return `<div class="lrow"><span class="num grow">${money(b.stake)}</span><span class="muted">${targetName(b.target)}</span><span class="num right ${b.won ? "gold" : "warn"}">${net >= 0 ? "+" : "−"}${money(Math.abs(net))}</span></div>`;
        }).join("")}</div>` : ""}
        <button class="btn" data-a="roulette" data-k="new">New session</button>
      </section>
      <div class="muted">Raising after a loss doesn't change the odds: the house keeps 2.7% of everything bet. Table cap and payouts are from a community guide.</div>
    </div>
  </div>`;
}
