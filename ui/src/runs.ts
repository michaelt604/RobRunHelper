import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Crack, Run, RunStats, RunsView, Session, Snapshot } from "./types";

// The Runs page and the session recap window. Everything shown here is worked
// out on the Rust side (crates/core/src/runs.rs).

const money = (x: number) => "$" + Math.round(x).toLocaleString("en-US");
const stat = (label: string, value: string, cls = "") =>
  `<div class="stat"><span class="muted">${label}</span><span class="num ${cls}">${value}</span></div>`;

// Run times are the PC's local time as written in the game log, stored without
// a time zone, so they are formatted as if they were UTC.
const TIME = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", hour: "numeric", minute: "2-digit" });
const DAY = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", weekday: "long", month: "long", day: "numeric" });

function length(secs: number): string {
  const m = Math.floor(secs / 60), s = secs % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

function words(secs: number): string {
  const h = Math.floor(secs / 3600), m = Math.floor((secs % 3600) / 60);
  return h > 0 ? `${h} h ${m} min` : `${m} min`;
}

const OUTCOME: Record<Run["outcome"], [string, string]> = {
  escaped: ["Escaped", "c-uncommon"], arrested: ["Arrested", "c-warn"], killed: ["Killed", "c-warn"], left: ["Left game", "muted"],
};

function runValue(r: Run): string {
  if (r.bag_in === null || r.bag_out === null) return `<span class="muted">not seen</span>`;
  const v = Math.max(0, r.bag_out - r.bag_in);
  if (r.outcome === "escaped") return `<span class="gold">+${money(v)}</span>`;
  if (r.outcome === "left") return `<span class="muted">${money(v)}</span>`;
  return `<span class="c-warn">−${money(v)}</span>`;
}

function runRows(runs: Run[]): string {
  let day = "";
  return runs.map((r) => {
    const d = DAY.format(r.entered_ms);
    const head = d === day ? "" : `<div class="run-day muted">${d}</div>`;
    day = d;
    const [label, cls] = OUTCOME[r.outcome];
    return `${head}<div class="run">
      <span class="muted">${TIME.format(r.entered_ms)}</span>
      <span class="muted">${length(Math.floor((r.ended_ms - r.entered_ms) / 1000))}</span>
      <span class="num run-value">${runValue(r)}</span>
      <span class="run-outcome ${cls}">${label}</span>
    </div>`;
  }).join("");
}

const SHORT_DAY = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", month: "short", day: "numeric" });
const crateName = (c: Crack, labels: Record<string, string>) => (c.kind === null ? "Not named yet" : labels[c.kind] ?? c.kind);

function crateRows(cracks: Crack[], labels: Record<string, string>): string {
  return cracks.map((c) => `<div class="stat"><span class="muted">${SHORT_DAY.format(c.at_ms)}, ${TIME.format(c.at_ms)}</span>
    <span class="${c.kind === null ? "muted" : ""}">${crateName(c, labels)}</span></div>`).join("");
}

/// "2 Minimarket, 1 Car parts" for a session's crates.
function crateSummary(cracks: Crack[], labels: Record<string, string>): string {
  const counts = new Map<string, number>();
  for (const c of cracks) counts.set(crateName(c, labels), (counts.get(crateName(c, labels)) ?? 0) + 1);
  return [...counts].map(([name, n]) => `${n} ${name}`).join(", ");
}

const pct = (s: RunStats) => (s.survival_pct === null ? "–" : s.survival_pct + "%");

export function pageRuns(v: RunsView | undefined, on: boolean, valueOn: boolean): string {
  if (!on) {
    return `<div class="grid"><section class="card"><h2>Run log</h2>
      <button class="sw" aria-pressed="false" data-a="set" data-k="run_log"><span>Keep a log of city runs</span><i></i></button></section></div>`;
  }
  if (!v) return "";
  const s = v.stats;
  const known = s.escaped + s.arrested + s.killed;
  const list = v.runs.length
    ? runRows(v.runs)
    : `<div class="muted">No runs yet. A run is logged each time you commit a crime in the city and leave, get arrested or die.</div>`;
  const bag = !valueOn ? "Reading the bag value is switched off in Settings."
    : !v.reader_available ? "Windows has no text recognition language installed, so the bag value cannot be read."
    : v.last_bag === null ? "Not read yet this session. It is read whenever the bag is open on screen."
    : `Last read: ${money(v.last_bag)}`;
  const ses = v.session, ss = v.session_stats;
  return `<div class="runs">
    <section class="card run-list">
      <div class="row"><h2>Runs</h2>${v.in_city ? '<span class="pill on">In the city now</span>' : ""}</div>
      <div class="run run-head muted"><span>Entered</span><span>Length</span><span class="run-value">Value</span><span class="run-outcome">Outcome</span></div>
      ${list}
    </section>
    <div class="run-side">
      <section class="card">
        <h2>Survival</h2>
        <div class="num big gold">${pct(s)}</div>
        <div class="bar"><div style="width:${s.survival_pct ?? 0}%"></div></div>
        ${stat("Extracted", money(s.extracted), "gold")}
        ${stat("Lost to arrests and deaths", money(s.lost))}
        ${stat("Runs", String(s.runs))}
        ${stat("Escaped", String(s.escaped))}
        ${stat("Arrested", String(s.arrested))}
        ${stat("Killed", String(s.killed))}
        ${stat("Average length", length(s.avg_secs))}
        ${stat("Longest streak", `${s.best_streak} ${s.best_streak === 1 ? "run" : "runs"}`)}
        ${known < s.runs ? `<div class="muted">${s.runs - known} with an unknown result (the game closed mid-run) are left out of the rate.</div>` : ""}
      </section>
      <section class="card">
        <h2>This session</h2>
        ${stat("Played", words(ses.started_ms === null ? 0 : Math.floor((ses.last_ms - ses.started_ms) / 1000)))}
        ${stat("Runs", String(ss.runs))}
        ${stat("Survived", pct(ss))}
        ${v.last_session ? `<button class="btn" data-a="recap-show">Show last session recap</button>` : ""}
      </section>
      <section class="card">
        <h2>Crates cracked</h2>
        ${v.cracks.length ? crateRows(v.cracks, v.crate_labels) : `<div class="muted">None yet. A crate is logged when you put it on the Cargo Workbench.</div>`}
        ${v.cracks.some((c) => c.kind === null) ? `<div class="muted">A crate taken from a car trunk is named once you collect it from the workbench.</div>` : ""}
      </section>
      <section class="card">
        <h2>Bag value</h2>
        <div>${bag}</div>
        <div class="muted">A run's value is the bag total when it ended minus the total going in. Loot left in a car trunk is not counted.</div>
        ${v.runs.length ? `<button class="btn" data-a="runs-clear">Clear the run log</button>` : ""}
      </section>
    </div>
  </div>`;
}

// ---------- session recap window ----------

function clock(secs: number): string {
  const s = Math.max(0, Math.round(secs));
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60;
  const mm = String(m).padStart(2, "0"), ss = String(r).padStart(2, "0");
  return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}

function recapTimers(snap: Snapshot, skew: number): string {
  const names: Record<string, string> = { reactor: "Reactor", freezer: "Freezer", workbench: "Cargo Workbench" };
  for (const r of snap.state.grow_rooms) names[`grow-${r.id}`] = r.name;
  const rows = Object.entries(snap.state.timers).map(([key, t]) => {
    const left = (t!.ends_ms - (Date.now() + skew)) / 1000;
    const total = (t!.ends_ms - t!.started_ms) / 1000 || 1;
    const done = left <= 0;
    const row = document.createElement("div");
    row.className = "recap-timer";
    // Room names are typed by the user, so they are set as text, never as HTML.
    row.append(Object.assign(document.createElement("span"), { textContent: names[key] ?? key }));
    row.append(Object.assign(document.createElement("span"), { className: "num" + (done ? " gold" : ""), textContent: done ? "Ready" : clock(left) }));
    return `<div>${row.outerHTML}<div class="bar"><div style="width:${Math.min(100, Math.max(0, 100 * (1 - left / total)))}%"></div></div></div>`;
  });
  return rows.length ? rows.join("") : `<div class="muted">No timers running.</div>`;
}

function recapHtml(s: Session, st: RunStats, snap: Snapshot, skew: number, labels: Record<string, string>): string {
  const from = s.started_ms ?? s.last_ms;
  const did = [
    stat("Escaped", String(st.escaped)), stat("Arrested", String(st.arrested)), stat("Killed", String(st.killed)),
    st.runs ? stat("Longest streak", `${st.best_streak} ${st.best_streak === 1 ? "run" : "runs"}`) : "",
    st.extracted ? stat("Extracted", money(st.extracted), "gold") : "",
    st.lost ? stat("Lost to arrests and deaths", money(st.lost)) : "",
    stat("Grow room harvests", String(s.harvests)), stat("Freezer uses", String(s.freezer_uses)), stat("Reactor uses", String(s.reactor_uses)),
    s.cracks.length ? `<div class="stat"><span class="muted">Crates cracked</span><span>${crateSummary(s.cracks, labels)}</span></div>` : "",
    s.crates ? stat("Collection crates picked up", String(s.crates)) : "",
  ].join("");
  return `<div class="recap">
    <div class="row"><h1>Session recap</h1><span class="muted">${DAY.format(from)}, ${TIME.format(from)} to ${TIME.format(s.last_ms)}</span></div>
    <div class="recap-tiles">
      <section class="card"><span class="muted">Played</span><span class="num big">${words(Math.floor((s.last_ms - from) / 1000))}</span></section>
      <section class="card"><span class="muted">City runs</span><span class="num big">${st.runs}</span></section>
      <section class="card"><span class="muted">Survived</span><span class="num big gold">${pct(st)}</span></section>
    </div>
    <div class="grid">
      <section class="card"><h2>What you did</h2>${did}</section>
      <section class="card"><h2>Still running</h2>${recapTimers(snap, skew)}</section>
    </div>
    <div class="row recap-actions"><span></span><span class="wrap">
      <button class="btn" data-a="open-runs">Open run log</button><button class="btn primary" data-a="close">Close</button></span></div>
  </div>`;
}

/// Takes over the page when this window is the recap. Returns false in the main window.
export function startRecap(): boolean {
  if ((window as unknown as { __RRH_VIEW?: string }).__RRH_VIEW !== "recap") return false;
  document.body.classList.add("recap-window");
  let view: RunsView | undefined, snap: Snapshot | undefined, skew = 0;
  const draw = () => {
    if (!view || !snap) return;
    document.body.innerHTML = view.last_session && view.last_session_stats
      ? recapHtml(view.last_session, view.last_session_stats, snap, skew, view.crate_labels)
      : `<div class="recap"><h1>Session recap</h1><div class="muted">No finished session yet.</div></div>`;
  };
  const load = async () => {
    [view, snap] = await Promise.all([invoke<RunsView>("runs_load"), invoke<Snapshot>("load")]);
    skew = snap.now_ms - Date.now();
    draw();
  };
  document.addEventListener("click", (e) => {
    const a = (e.target as HTMLElement).closest<HTMLElement>("[data-a]")?.dataset.a;
    if (a === "open-runs") void invoke("open_runs").then(() => invoke("window_close"));
    else if (a === "close") void invoke("window_close");
  });
  setInterval(draw, 1000);
  void listen("runs-changed", () => void load());
  void listen("changed", () => void load());
  void load();
  return true;
}
