import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { pageRuns, startRecap } from "./runs";
import { onNoteInput, postIssue, saveReport, statusCard, updateBadge } from "./health";
import { pageSetup, setupGo, setupStep, SETUP_VERSION } from "./setup";
import { enableTabDrag, isDragging, loadOrder } from "./taborder";
import shipmentList from "../../crates/core/data/shipments.json";
import type { AppState, Bush, GrowRoom, GrowTable, PeekKey, RaidTarget, RunsView, SetProgress, Snapshot, TableSummary, Tier, Tiers, TimerKey } from "./types";

// The window is a thin view. All numbers come from the Rust side (crates/core);
// every change is sent with `save`, which answers with a fresh snapshot.

const TABS = ["Timers", "Grow room", "Chem Lab", "Collections", "Runs", "Raid", "Jail time", "Settings"] as const;
type Tab = (typeof TABS)[number];

let snap: Snapshot;
/// The order the tabs are shown in; dragging a tab changes it.
let tabOrder: Tab[] = loadOrder(TABS);
let tab: Tab = tabOrder[0];
let runs: RunsView | undefined;
/// Difference between the app's clock and this window's, so countdowns agree with the app.
let clockSkew = 0;
let updateNote = "";
/// The version the banner last offered, so it is offered once and can be dismissed by other messages.
let offered = "";

const $ = (id: string) => document.getElementById(id)!;
const money = (x: number) => "$" + Math.round(x).toLocaleString("en-US");
const now = () => Date.now() + clockSkew;

function clock(secs: number): string {
  const s = Math.max(0, Math.round(secs));
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60;
  const mm = String(m).padStart(2, "0"), ss = String(r).padStart(2, "0");
  return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}

function accept(s: Snapshot) {
  snap = s;
  clockSkew = s.now_ms - Date.now();
  if (s.update_available && s.update_available !== offered) {
    offered = s.update_available;
    showBanner(`Version ${offered} is available.`, { label: "Install and restart", action: "update-install" });
  }
  render();
}

async function call(cmd: string, args?: Record<string, unknown>) {
  try {
    accept(await invoke<Snapshot>(cmd, args));
  } catch (e) {
    showBanner(String(e));
  }
}

/// Apply a change to the state and save it.
function edit(change: (s: AppState) => void) {
  change(snap.state);
  void call("save", { state: snap.state });
}

function showBanner(text: string, button?: { label: string; action: string }) {
  const b = $("banner");
  b.hidden = !text;
  b.innerHTML = "";
  if (!text) return;
  b.append(Object.assign(document.createElement("span"), { textContent: text }));
  if (button) {
    const btn = Object.assign(document.createElement("button"), { className: "btn primary", textContent: button.label });
    btn.dataset.a = button.action;
    b.append(btn);
  }
}

// ---------- pieces ----------

const sw = (label: string, on: boolean, action: string, arg = "") =>
  `<button class="sw" aria-pressed="${on}" data-a="${action}" data-k="${arg}"><span>${label}</span><i></i></button>`;
const tog = (label: string, on: boolean, action: string, attrs = "") =>
  `<button class="tog" aria-pressed="${on}" data-a="${action}" ${attrs}>${label}</button>`;
const stat = (label: string, value: string, cls = "") =>
  `<div class="stat"><span class="muted">${label}</span><span class="num ${cls}">${value}</span></div>`;
/// Game pictures by name, read by the app from `icons/ui` in its config folder. May be empty.
let icons: Record<string, string> = {};
const icon = (name: string) => (icons[name] ? `<img src="${icons[name]}" alt="" draggable="false">` : "");
const art = (name: string) => (icons[name] ? `<span class="art">${icon(name)}</span>` : "");
const ROMAN = ["I", "II", "III"];
/// Tier tiles on the game's rarity backgrounds: I green, II purple, III gold.
const tiers = (current: number, action: string, kind: string, imgs: string[], notes: string[]) =>
  `<div class="tiers">${[1, 2, 3].map((n) =>
    `<button class="tier t${n}" aria-pressed="${current === n}" data-a="${action}" data-n="${n}" aria-label="${kind} ${ROMAN[n - 1]}, ${notes[n - 1]}">
      <span class="art">${icon(imgs[n - 1])}</span><span class="hd">${ROMAN[n - 1]}</span><span class="muted">${notes[n - 1]}</span></button>`).join("")}</div>`;
/// An upgrade row with its game icon. One that the chosen tier cannot take is shown locked.
const upgrade = (img: string, label: string, effect: string, on: boolean, key: string, fits = true, needs = "") =>
  `<button class="sw up" aria-pressed="${on && fits}" data-a="lab-up" data-k="${key}" ${fits ? "" : "disabled"}>
    ${art(img)}<span class="grow"><b>${label}</b><span class="muted">${fits ? effect : needs}</span></span>${fits ? "<i></i>" : ""}</button>`;
/// One step of the cook chain: a picture, what it is and a number under it.
const node = (pic: string, top: string, bottom: string, tier = "", value = false) =>
  `<div class="node"><span class="pic ${tier}">${pic}</span><b>${top}</b><span class="${value ? "num gold" : "muted"}">${bottom}</span></div>`;
const stepper = (label: string, value: number, key: string, img: string) =>
  `<div class="row field">${art(img)}<span class="grow">${label}</span><span class="step">
    <button class="btn" aria-label="Fewer ${label}" data-a="lab-step" data-k="${key}" data-n="-1">−</button><span class="num">${value}</span>
    <button class="btn" aria-label="More ${label}" data-a="lab-step" data-k="${key}" data-n="1">+</button></span></div>`;

// ---------- pages ----------

interface TimerView { key: TimerKey; title: string; idle: string; secs: number; room?: number; extra?: string }

function timerCard(t: TimerView): string {
  const run = snap.state.timers[t.key];
  const left = run ? (run.ends_ms - now()) / 1000 : 0;
  const done = !!run && left <= 0;
  const total = run ? (run.ends_ms - run.started_ms) / 1000 : t.secs;
  const pct = run ? Math.min(100, Math.max(0, 100 * (1 - left / (total || 1)))) : 0;
  const label = run ? (done ? "Finished" : "Time left") : t.idle;
  const readout = run ? (done ? "Ready" : clock(left)) : clock(total);
  const title = t.room === undefined
    ? `<h2>${t.title}</h2>`
    : `<input class="name hd" aria-label="Grow room name" maxlength="40" data-c="room-name" data-n="${t.room}">`;
  return `<section class="card">
    <div class="row timer-head">${title}${run?.auto ? '<span class="pill">Started automatically</span>' : ""}</div>
    <div class="muted">${label}</div>
    <div class="num big ${done ? "gold" : ""}">${readout}</div>
    <div class="bar"><div style="width:${pct}%"></div></div>
    ${t.extra ?? ""}
    <div class="wrap">
      <button class="btn primary" data-a="timer-start" data-k="${t.key}">${run ? "Restart" : "Start now"}</button>
      ${run ? `<button class="btn" data-a="timer-reset" data-k="${t.key}">Reset</button>` : ""}
      ${t.room === undefined ? "" : `<button class="btn" data-a="room-remove" data-n="${t.room}">Remove</button>`}
    </div>
  </section>`;
}

function pageTimers(): string {
  const d = snap.durations;
  const rooms: TimerView[] = snap.state.grow_rooms.map((r) => ({ key: `grow-${r.id}`, title: r.name, idle: "Next harvest takes",
    secs: snap.summary.grow.rooms.find((g) => g.id === r.id)?.grow_secs ?? d.grow, room: r.id }));
  const showLab = snap.state.settings.chem_lab_timers;
  const lab: TimerView[] = [
    { key: "reactor", title: "Reactor", idle: "One reagent takes", secs: d.reactor },
    { key: "freezer", title: "Freezer", idle: "One load takes", secs: d.freezer },
    { key: "workbench", title: "Cargo Workbench", idle: "Opening takes", secs: d.workbench, extra: `<div class="wrap">${
      [30, 60].map((m) => tog(m + " min", snap.state.workbench_minutes === m, "workbench-min", `data-n="${m}"`)).join("")}</div>` },
  ];
  if (snap.state.settings.tax_timer) {
    const m = snap.state.tax_minutes;
    lab.push({ key: "tax", title: "Settlement tax", idle: "Next collection in", secs: d.tax, extra: `<div class="row"><span>Wait between collections</span><span class="step">
      <button class="btn" aria-label="Shorter wait" data-a="tax-min" data-n="-5">−</button><span class="num" style="white-space:nowrap">${m} min</span>
      <button class="btn" aria-label="Longer wait" data-a="tax-min" data-n="5">+</button></span></div>` });
  }
  const hint = rooms.length ? "" : `<p class="muted">A grow room timer appears the first time you harvest. A harvest in another settlement while that timer is still counting adds a second one.</p>`;
  const shown = showLab ? lab : lab.filter((t) => t.key === "workbench");
  return `<div class="grid">${[...rooms, ...shown].map(timerCard).join("")}</div>${hint}
    <div class="row foot"><button class="btn" data-a="room-add">Add a grow room timer</button>
      <span class="narrow">${sw("Chem Lab timers", showLab, "set", "chem_lab_timers")}</span></div>`;
}

/// Names are typed by the user, so they are set as values, never as HTML.
function fillNames() {
  for (const el of document.querySelectorAll<HTMLInputElement>('input[data-c="container-name"]')) {
    el.value = snap.collections.containers.find((k) => k.id === Number(el.dataset.n))?.name ?? "";
  }
  for (const el of document.querySelectorAll<HTMLInputElement>('input[data-c="room-name"]')) {
    el.value = snap.state.grow_rooms.find((r) => r.id === Number(el.dataset.n))?.name ?? "";
  }
}

const BUSH_LABEL: Record<Bush, string> = { uncommon: "Uncommon", epic: "Epic", legendary: "Legendary" };

/// Mirrors MAX_GROW_ROOMS and MAX_TABLES_PER_ROOM in crates/core/src/state.rs.
const MAX_ROOMS = 8, MAX_TABLES = 6;

const GROW_UPS: ["fan" | "water_pump" | "uv_lamp", string, string, string][] = [["fan", "Fan", "fan", "Fan"], ["water_pump", "Water Pump", "water-pump", "Pump"], ["uv_lamp", "UV Lamp", "uv-lamp", "UV"]];

/// The room tile's remove button asks once more before removing, so one stray click does not lose a room.
let armedRemove = 0;
let armedTimer = 0;

function tableCard(room: GrowRoom, i: number, s: TableSummary): string {
  const t = room.tables[i];
  const at = `data-r="${room.id}" data-n="${i}"`;
  const pots = t.pots.map((p, j) =>
    `<button class="pot ${p ?? ""}" data-a="pot" ${at} data-k="${j}" aria-label="Table ${i + 1} pot ${j + 1}, ${p ? BUSH_LABEL[p] : "empty"}">${p ? icon("bush") || BUSH_LABEL[p] : ""}</button>`).join("");
  const ups = GROW_UPS.map(([k, label, img, short]) =>
    `<button class="upb" aria-pressed="${t[k]}" aria-label="${label}" title="${label}" data-a="table-up" ${at} data-k="${k}">${icon(img) || short}</button>`).join("");
  return `<section class="table">
    <div class="head"><h3>Table ${i + 1}</h3><span class="num gold">${money(s.harvest_value)}</span>
      <button class="x" data-a="table-remove" ${at} aria-label="Remove table ${i + 1}" title="Remove table">×</button></div>
    <div class="pots">${pots}</div>
    <div class="ups">${ups}</div>
  </section>`;
}

function roomTile(room: GrowRoom): string {
  const s = snap.summary.grow.rooms.find((r) => r.id === room.id);
  const full = room.tables.length >= MAX_TABLES;
  const armed = armedRemove === room.id;
  const tables = room.tables.length
    ? `<div class="tables">${room.tables.map((_, i) => tableCard(room, i, s!.tables[i])).join("")}</div>`
    : `<p class="muted">No tables yet. Until you add some, this room's timer runs ${clock(snap.durations.grow)}.</p>`;
  return `<section class="card room">
    <div class="room-head">
      <input class="name hd" aria-label="Grow room name" maxlength="40" data-c="room-name" data-n="${room.id}">
      <button class="btn" data-a="table-add" data-r="${room.id}" ${full ? "disabled" : ""}>Add a table <span class="muted">${room.tables.length}/${MAX_TABLES}</span></button>
      <button class="btn ${armed ? "danger" : ""}" data-a="room-remove" data-n="${room.id}" data-confirm="1">${armed ? "Click again to remove" : "Remove room"}</button>
    </div>
    <div class="room-stats">
      <span><span class="muted">Ready after harvest</span> <span class="num">${clock(s?.grow_secs ?? snap.durations.grow)}</span></span>
      <span><span class="muted">Per harvest</span> <span class="num gold">${money(s?.harvest_value ?? 0)}</span></span>
    </div>
    ${tables}
  </section>`;
}

/// The Add button and a tile per grow room. Also shown in quick setup.
function growRooms(): string {
  const rooms = snap.state.grow_rooms;
  const empty = rooms.length ? "" : `<p class="muted">No grow rooms yet. Add one here, or harvest in game and one appears.</p>`;
  return `<div class="wrap"><button class="btn primary" data-a="room-add" data-k="table" ${rooms.length >= MAX_ROOMS ? "disabled" : ""}>Add a grow room</button></div>
      ${empty}${rooms.map(roomTile).join("")}`;
}

function pageGrow(): string {
  const g = snap.summary.grow;
  return `<div class="split">
    <div class="main">
      ${growRooms()}
    </div>
    <section class="card side">
      <div class="muted">Per hour, all grow rooms</div>
      <div class="num big gold">${money(g.per_hour)}</div>
      ${stat("Per harvest", money(g.harvest_value))}
      ${stat("Bushes growing", String(g.bushes))}
      <div class="muted">Click a pot to change its bush. Click an upgrade to fit it to that table.</div>
    </section>
  </div>`;
}

function pageLab(): string {
  const l = snap.state.lab, s = snap.summary.lab;
  const names = ["Uncommon", "Epic", "Legendary"], cls = ["c-uncommon", "c-epic", "c-legendary"];
  const n = (x: number) => Math.round(x).toLocaleString("en-US");
  const freezeInfo = `${s.freezer_loads} ${s.freezer_loads === 1 ? "load" : "loads"} × ${clock(s.freezer_secs_per_load)}`;
  const chain = [
    node(icon("reagent"), `${s.reagents} ${s.reagents === 1 ? "reagent" : "reagents"}`, `${l.quality_reagents} quality`),
    node(icon(["reactor-1", "reactor-2", "reactor-3"][l.reactor_tier - 1]), "Reactor", clock(s.reactor_secs), `t${l.reactor_tier}`),
    node(icon("concentrate"), `${s.units} concentrate`, money(s.concentrate_value), "", true),
    node(icon(["freezer-1", "freezer-2", "freezer-2"][l.freezer_tier - 1]), "Freezer", freezeInfo, `t${l.freezer_tier}`),
    node(icon("crystal-1"), `${s.units} crystals`, money(s.crystal_value), "", true),
    node(icon("lab-table"), "Lab Table", "crushes each into 10"),
    node(icon("powder"), `${n(s.powder_units)} powder`, money(s.powder_value), "", true),
  ].join('<span class="arrow" aria-hidden="true"></span>');
  const out = s.expected.map((e, i) => `<div class="out">${art("crystal-" + (i + 1))}<span class="num">${e.toFixed(1)}</span><span class="${cls[i]}">${names[i]}</span></div>`).join("");
  return `<div class="split">
    <section class="card main">
      <h2>What you cook</h2>
      <div class="wrap">
        ${stepper("Regular reagents", l.regular_reagents, "regular_reagents", "reagent")}
        ${stepper("Quality reagents", l.quality_reagents, "quality_reagents", "reagent-quality")}
      </div>
    </section>
    <section class="card side">
      <div class="muted">Expected value per batch</div>
      <div class="num big gold">${money(Math.max(s.crystal_value, s.powder_value))}</div>
      <div class="muted">Average over the rarity odds above, sold as ${s.powder_value > s.crystal_value ? "powder" : "crystals"}</div>
      ${stat("Batch time", clock(s.batch_secs))}
      ${stat("Per hour", money(s.per_hour))}
    </section>
  </div>
  <section class="card foot">
    <h2>The cook</h2>
    <div class="chain">${chain}</div>
  </section>
  <section class="card foot">
    <h2>What comes out</h2>
    <div class="bar odds thick" role="img" aria-label="Rarity odds: ${s.odds.map((o, i) => `${names[i]} ${Math.round(o)}%`).join(", ")}">${s.odds.map((o) => `<div style="width:${o}%"></div>`).join("")}</div>
    <div class="outs">${out}</div>
    <div class="muted">Expected crystals from ${s.units} concentrate at ${s.odds.map((o) => `${Math.round(o)}%`).join(" / ")} odds.</div>
  </section>
  ${labGear()}
  <p class="muted">Times are community figures and add-on odds are estimates.</p>`;
}

/// Reactor, freezer and lab table cards: tiers and upgrades. Also shown in quick setup.
function labGear(): string {
  const l = snap.state.lab, s = snap.summary.lab, f = s.fits, b = s.tiers;
  const pct = (x: number) => `${(Math.round(x * 1000) / 10).toLocaleString("en-US")}% faster`;
  const need = (kind: string, min: number) => `Needs ${kind} ${ROMAN[min - 1]}${min < 3 ? " or better" : ""}`;
  return `<div class="grid">
    <section class="card">
      <h2>Reactor</h2>
      ${tiers(l.reactor_tier, "reactor-tier", "Reactor", ["reactor-1", "reactor-2", "reactor-3"], b.concentrate_per_reagent.map((n) => `Makes ${n}`))}
      ${stat("One reagent takes", clock(s.reactor_secs_per_reagent))}
      ${upgrade("engine", "Industrial Engine", "Slightly better odds", l.mixing_engine, "mixing_engine", f.mixing_engine, need("Reactor", b.reactor_addon_min_tier[0]))}
      ${upgrade("thermometer", "Industrial Thermometer", "Noticeably better odds", l.thermometer, "thermometer", f.thermometer, need("Reactor", b.reactor_addon_min_tier[1]))}
      ${upgrade("converter", "Chemical Converter", "Greatly better odds", l.converter, "converter", f.converter, need("Reactor", b.reactor_addon_min_tier[2]))}
    </section>
    <section class="card">
      <h2>Freezer</h2>
      ${tiers(l.freezer_tier, "freezer-tier", "Freezer", ["freezer-1", "freezer-2", "freezer-2"], b.freezer_slots.map((n) => `${n} slots`))}
      ${stat("Loads for this batch", String(s.freezer_loads))}
      ${stat("One load takes", clock(s.freezer_secs_per_load))}
      ${upgrade("evaporator", "Improved Evaporator", pct(b.evaporator_bonus), l.evaporator, "evaporator", f.evaporator, need("Freezer", b.freezer_upgrade_min_tier[0]))}
      ${upgrade("refrigerant", "Quality Refrigerant", pct(b.refrigerant_bonus), l.refrigerant, "refrigerant", f.refrigerant, need("Freezer", b.freezer_upgrade_min_tier[1]))}
    </section>
    <section class="card">
      <h2>Lab Table</h2>
      ${upgrade("scales", "Laboratory Scales", "Effect not known yet", l.scales, "scales")}
    </section>
  </div>`;
}

const TIERS: [Tier, string][] = [["basic", "Basic"], ["additional", "Additional"], ["special", "Special"], ["top", "Top tier"]];
/// Which tier of sets the Collections page shows: the one picked, or until then the
/// shown tier holding the set closest to done. Not saved.
let collPicked: Tier | null = null;
/// Whether the Containers list also lists containers holding no collection items.
let showEmptyContainers = false;
/// Pictures of the collection items by item id, from the app's own thumbnails.
let itemIcons: Record<string, string> = {};
const esc = (t: string) => t.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);

function ago(ms: number): string {
  const mins = Math.max(0, Math.round((now() - ms) / 60000));
  if (mins < 1) return "just now";
  if (mins < 60) return `${mins} min ago`;
  if (mins < 48 * 60) return `${Math.round(mins / 60)} h ago`;
  return `${Math.round(mins / 1440)} days ago`;
}

function setCard(s: SetProgress): string {
  const done = s.packs > 0, have = s.items.length - s.missing;
  const rows = s.items.map((i) => {
    const short = i.have < i.need;
    const where = esc(i.places.join(", "));
    const sub = !short ? where : i.have === 0 ? "Missing" : `${where}, ${i.need - i.have} short`;
    const img = itemIcons[i.id] ? `<img src="${itemIcons[i.id]}" alt="" draggable="false">` : "";
    return `<div class="item ${i.have === 0 ? "none" : ""}"><span class="art">${img}</span>
      <span class="grow"><span>${esc(i.name)}</span><span class="muted ${short ? "warn" : ""}">${sub}</span></span>
      <span class="num ${short ? "warn" : ""}">${i.have}/${i.need}</span></div>`;
  }).join("");
  return `<section class="card set">
    <div class="row"><h2 class="${done ? "gold" : ""}">${done ? `Can pack ×${s.packs}` : `${s.missing} missing`}</h2>
      <span class="wrap"><span class="muted">${have} of ${s.items.length} items</span><button class="btn" data-a="set-hide" data-n="${s.index}" aria-label="Hide this set">Hide</button></span></div>
    <div class="bar ${done ? "" : "plain"}"><div style="width:${Math.round(100 * have / s.items.length)}%"></div></div>
    ${rows}
  </section>`;
}

/// A set the player hid on its own: one line with its items and a button to bring it back.
const hiddenSet = (s: SetProgress) => `<div class="row field"><span class="muted">${s.items.map((i) => esc(i.name)).join(", ")}</span>
  <button class="btn" data-a="set-show" data-n="${s.index}">Show</button></div>`;

function pageCollections(): string {
  const st = snap.state.settings, h = st.highlight, c = snap.collections;
  const collTier: Tier = collPicked ?? c.sets.find((s) => !s.hidden && !st.hidden_tiers.includes(s.tier))?.tier ?? "basic";
  // Chosen once there is something counted, so the page does not jump while being read.
  if (c.containers.length) collPicked = collTier;
  const tierButtons = TIERS.map(([key, label]) => {
    const packs = c.sets.filter((s) => s.tier === key && !s.hidden).reduce((n, s) => n + s.packs, 0);
    const off = st.hidden_tiers.includes(key);
    return `<button class="tog ctier ${off ? "off" : ""}" aria-pressed="${collTier === key}" data-a="coll-tier" data-k="${key}"><span>${label}${off ? " (hidden)" : ""}</span><span class="num ${packs && !off ? "gold" : ""}">${off ? "" : packs}</span></button>`;
  }).join("");
  const tierHidden = st.hidden_tiers.includes(collTier);
  const tierName = TIERS.find(([k]) => k === collTier)![1];
  const inTier = c.sets.filter((s) => s.tier === collTier);
  const hiddenSets = inTier.filter((s) => s.hidden);
  const empty = c.containers.filter((k) => k.items === 0 && k.kind !== "bag").length;
  const listed = c.containers.filter((k) => showEmptyContainers || k.items > 0 || k.kind === "bag");
  const containers = listed.map((k) => `<div class="row field">
      <span class="grow"><input class="name" aria-label="Container name" maxlength="40" placeholder="${esc(k.label)}" data-c="container-name" data-n="${k.id}">
        <span class="muted">${k.items} collection ${k.items === 1 ? "item" : "items"}, seen ${ago(k.seen_ms)}</span></span>
      <button class="btn" data-a="container-forget" data-n="${k.id}" aria-label="Forget ${esc(k.label)}">Forget</button></div>`).join("");
  return `<div class="split">
    <div class="main">
      <div class="row"><h2>Your sets, closest first</h2><span class="muted">Counted from each container the last time you opened it</span></div>
      <div class="ctiers">${tierButtons}</div>
      ${c.containers.length ? "" : '<div class="muted">Nothing counted yet. Open your bag, or a storage or car trunk in your settlement, and scroll through it once.</div>'}
      ${tierHidden
        ? `<div class="row field"><span class="muted">${tierName} sets are hidden: no boxes and no peek for them, unless a set you still show needs the item.</span><button class="btn" data-a="tier-show" data-k="${collTier}">Show ${tierName}</button></div>`
        : `<div class="sets">${inTier.filter((s) => !s.hidden).map(setCard).join("")}</div>
      ${hiddenSets.length ? `<section class="card"><h2>Hidden sets</h2>${hiddenSets.map(hiddenSet).join("")}</section>` : ""}`}
    </div>
    <div class="side stack">
      <section class="card">
        <h2>Highlight</h2>
        ${sw('<span class="c-uncommon">Uncommon</span>', h.uncommon, "rarity", "uncommon")}
        ${sw('<span class="c-epic">Epic</span>', h.epic, "rarity", "epic")}
        ${sw('<span class="c-legendary">Legendary</span>', h.legendary, "rarity", "legendary")}
        <div class="row"><span>Box style</span><span class="wrap">
          ${tog("Outline", st.box_style === "outline", "box-style", 'data-k="outline"')}${tog("Corners", st.box_style === "corners", "box-style", 'data-k="corners"')}</span></div>
        <div class="row"><span>Thickness</span><span class="wrap">
          ${[1, 2, 3].map((n) => tog(n + " px", st.box_thickness === n, "box-thick", `data-n="${n}"`)).join("")}</span></div>
        <div class="muted">Sets to box</div>
        ${TIERS.map(([k, label]) => sw(label, !st.hidden_tiers.includes(k), "tier-toggle", k)).join("")}
        ${st.hotkeys ? `<div>${snap.boxes_hidden ? "Boxes are hidden. " : ""}Show or hide all boxes ${key("Alt")}+${key("F")}</div>` : ""}
      </section>
      ${c.containers.length ? `<section class="card"><h2>Containers</h2>${containers}
        ${empty ? `<button class="btn" data-a="containers-empty">${showEmptyContainers ? "Hide" : "Show"} ${empty} with no collection items</button>` : ""}</section>` : ""}
      <section class="card">
        <h2>Overlay test</h2>
        <div class="muted">Draws sample boxes on the bag grid instead of real items, to check that clicks pass through and that boxes vanish the moment you scroll.</div>
        ${sw("Show test boxes over the game", snap.overlay_test, "overlay-test")}
        <div class="muted">${snap.game_running ? "Rob Run is running. Switch to the game to see the boxes." : "Start Rob Run first; the test turns off when the game closes."}</div>
      </section>
    </div>
  </div>`;
}

interface Shipment { id: string; name: string; branch: string; research: number; buy: number; level: number; sentence?: number; requires?: string; owned?: string; tile: string }
const SHIPMENTS = shipmentList as Shipment[];
const SHIP = new Map(SHIPMENTS.map((x) => [x.id, x]));
/// Branches in the order the game's shipments screen shows them, left to right.
const BRANCHES = ["Documents", "Vehicles", "Construction", "Furnishings", "Weapons", "Production", "Gear", "Gadgets"];
/// Groups of owned things, in the order of `summary.jail.parts` from its fourth entry.
const OWNED: [string, string][] = [["base", "Base"], ["security", "Fuses and alarms"], ["cars", "Cars"], ["car_parts", "Car parts"],
  ["titles", "Land and settlement titles"], ["production", "Grow room and lab"], ["furniture", "Furniture"]];
/// Colours and names of the jail time sources, in the order of `summary.jail.parts`.
const JAIL_COLOURS = ["#F2B72E", "#ECEBE6", "#60DC80", "#C48CFF", "#E07F7F", "#7FB0E0", "#5C8FC2", "#D9A25F", "#9FD39F", "#B9A0D9", "#A9A89F"];
const JAIL_NAMES = ["Shipments", "Cash", "Grow room bushes", ...OWNED.map((o) => o[1]), "Other"];
const CARS = ["fukurou_tensa", "longhorn_van", "royal_e", "longhorn_titan", "longhorn_wild", "royal_j", "buletti_soltempra"];
/// Car upgrade slots: label, picture, parts from the cheapest to the best.
const CAR_UPS: [string, string, string[]][] = [
  ["ECU", "car-ecu", ["ecu", "improved_ecu", "high_performance_ecu"]], ["Turbo", "car-turbo", ["turbo_kit", "improved_turbo_kit"]],
  ["Intercooler", "car-cooling", ["intercooler", "improved_intercooler"]], ["Steering", "car-steering", ["steering_rack", "reinforced_steering_rack"]],
  ["Racing rotor", "car-rotor", ["racing_rotor"]], ["Cargo rack", "car-cargo", ["cargo_rack", "reinforced_cargo_rack"]],
  ["Trunk bags", "car-trunk", ["trunk_bags", "large_trunk_bags", "spacious_trunk_bags"]], ["Police radio", "car-radio", ["police_radio_car"]],
];
/// Trunk bag and cargo rack places per car (metaforge.app vehicle guide).
const CAR_SLOTS: Record<string, { trunk: number; cargo: number }> = {
  fukurou_tensa: { trunk: 1, cargo: 1 }, longhorn_van: { trunk: 2, cargo: 3 }, royal_e: { trunk: 1, cargo: 1 }, longhorn_titan: { trunk: 2, cargo: 1 },
  longhorn_wild: { trunk: 1, cargo: 1 }, royal_j: { trunk: 3, cargo: 2 }, buletti_soltempra: { trunk: 1, cargo: 0 },
};
/// How many of a part the car takes: every trunk bag and cargo rack place is filled.
function carCount(car: string | undefined, slot: string): number {
  const c = car ? CAR_SLOTS[car] : undefined;
  if (!c) return 0;
  return slot === "Trunk bags" ? c.trunk : slot === "Cargo rack" ? c.cargo : 1;
}
/// Keeps parts in step with the car: right counts, nothing without a car.
function fitCarParts(o: Record<string, number>) {
  const car = CARS.find((id) => (o[id] ?? 0) > 0);
  for (const [slot, , ids] of CAR_UPS) for (const id of ids) {
    if (!o[id]) continue;
    const n = carCount(car, slot);
    if (n) o[id] = n; else delete o[id];
  }
}
const RARITY = ["Uncommon", "Epic", "Legendary"];
const REACTORS = ["chemical_reactor_uncommon", "chemical_reactor_epic", "chemical_reactor_legendary"];
const FREEZERS = ["industrial_freezer_uncommon", "industrial_freezer_epic", "industrial_freezer_legendary"];
const TIER_LABEL: Record<string, string> = Object.fromEntries([...REACTORS, ...FREEZERS].map((id, i) => [id, RARITY[i % 3]]));
/// Raid target behind each owned building, for its fuse places (Raid page numbers).
const FUSE_HOLDERS: Record<string, string> = {
  trailer: "home_1", small_house: "home_2", mesh_fence: "wall_2", metal_fence: "wall_3", concrete_fence: "wall_4",
  car_garage: "car_garage_1", large_car_garage: "car_garage_2", warehouse: "storage_building_1", workshop: "workshop_building_1",
  grow_room: "narco_farm_1", chemical_laboratory: "meth_lab_1",
};
/// The most fuses the owned buildings take: home, one fence panel, garage and the other buildings.
function fuseMax(o: Record<string, number>): number {
  const n = Object.entries(FUSE_HOLDERS).reduce((a, [id, t]) => a + ((o[id] ?? 0) > 0 ? findTarget(t)?.fuse_slots ?? 0 : 0), 0);
  return Math.max(1, n);
}
let carMenu = "";
const FUSES = ["electronic_fuse_uncommon", "electronic_fuse_epic", "electronic_fuse_legendary"];
/// Pick-one groups: owning one of them means owning none of the others.
const OWN_GROUPS: Record<string, string[]> = {
  home: ["trailer", "small_house"], fence: ["mesh_fence", "metal_fence", "concrete_fence"], fuse: FUSES,
  alarm: ["alarm_system_whole_location", "alarm_system_owner_only", "clan_alarm_system"], garage: ["car_lift", "car_garage", "large_car_garage"],
  land: ["land_plot_title_district_1", "land_plot_title_district_2", "land_plot_title_district_3"],
  settle: ["settlement_title_district_1", "settlement_title_district_2", "settlement_title_district_3"],
  car: CARS,
  reactor: REACTORS,
  freezer: FREEZERS,
};
/// Game pictures for owned things, by shipment id (file names in the app's game-art folder).
const OWN_ART: Record<string, string> = {
  trailer: "home-1", small_house: "home-2", mesh_fence: "wall-2", metal_fence: "wall-3", concrete_fence: "wall-4",
  electronic_fuse_uncommon: "fuse", electronic_fuse_epic: "fuse-2", electronic_fuse_legendary: "fuse-3",
  alarm_system_whole_location: "location-alarm-1", alarm_system_owner_only: "personal-alarm-1", clan_alarm_system: "clan-alarm-1",
  car_lift: "carlift-1", car_garage: "car-garage-1", large_car_garage: "car-garage-2", workshop: "workshop-building-1", warehouse: "storage-building-1", helipad: "helicopter-garage-1",
  land_plot_title_district_1: "plot-sale-1", land_plot_title_district_2: "plot-sale-2", land_plot_title_district_3: "plot-sale-3",
  settlement_title_district_1: "settlement-sale-1", settlement_title_district_2: "settlement-sale-2", settlement_title_district_3: "settlement-sale-3",
  fukurou_tensa: "fukurou-tensa", royal_e: "royal-e", longhorn_wild: "longhorn-wild", buletti_soltempra: "buletti-soltempra",
  longhorn_van: "longhorn-van", longhorn_titan: "longhorn-titan", royal_j: "royal-j", romanov_r8: "romanov-r8",
};

/// Shipments researched, with what each needs; or not, with everything that needs it.
function research(j: AppState["jail"], id: string, on: boolean) {
  const set = new Set(j.researched);
  const add = (i?: string) => { for (let x = i ? SHIP.get(i) : undefined; x && !set.has(x.id); x = x.requires ? SHIP.get(x.requires) : undefined) set.add(x.id); };
  const drop = (i: string) => { if (set.delete(i)) SHIPMENTS.filter((x) => x.requires === i).forEach((x) => drop(x.id)); };
  if (on) add(id); else drop(id);
  j.researched = [...set];
}

/// The shipments screen as the game draws it, at the game's own spots (2560x1440 view).
const SHIP_TOP = 40, SHIP_H = 1330;
const tileXY = (t: string) => {
  const r = t.charCodeAt(0), col = Number(t.slice(1));
  const y = r >= 97 ? 88 + 96 * (r - 97) : 856 + 96 * (r - 65);
  return [10 + 32 * col, y - SHIP_TOP] as const;
};
/// Branch picture spots on the middle line, for when the game's own picture is not saved yet.
const BRANCH_X: Record<string, number> = { Documents: 202, Vehicles: 392, Construction: 616, Furnishings: 1128, Weapons: 1416, Production: 1768, Gear: 2056, Gadgets: 2344 };
let shipZoom = 1;
let shipTiles: Record<string, string> = {};
let shipTilesAt = -1;

function shipMap(done: Set<string>): string {
  const mid = 660 - SHIP_TOP;
  const lines = SHIPMENTS.map((x) => {
    const [cx, cy] = tileXY(x.tile);
    const up = cy < mid;
    if (!x.requires) return `M${cx} ${cy + (up ? 27 : -27)}V${up ? 520 - SHIP_TOP : 800 - SHIP_TOP}`;
    const [px, py] = tileXY(SHIP.get(x.requires)!.tile);
    const turn = up ? cy + 48 : cy - 48;
    return `M${px} ${py + (up ? -27 : 27)}V${turn}H${cx}V${cy + (up ? 27 : -27)}`;
  }).join("");
  const middle = shipTiles.middle
    ? `<img class="smid" src="${shipTiles.middle}" alt="" draggable="false">`
    : `<div class="smid plain"></div>${Object.entries(BRANCH_X).map(([b, x]) => `<span class="slab" style="left:${x - 80}px">${b}</span>`).join("")}`;
  const tiles = SHIPMENTS.map((x) => {
    const [cx, cy] = tileXY(x.tile);
    const state = done.has(x.id) ? "done" : !x.requires || done.has(x.requires) ? "next" : "locked";
    // The game's own picture for it; else the tile cut from the last screen read; else its name.
    const art = icons[`ship-${x.id.replace(/_/g, "-")}`], crop = !art && shipTiles[x.id];
    const pic = art ? `<img class="ico" src="${art}" alt="" draggable="false"><i>${ROMAN[x.level - 1] ?? ""}</i>`
      : crop ? `<img src="${crop}" alt="" draggable="false">` : `<span>${x.name.replace(/ · /, " ")}</span>`;
    return `<button class="stile ${state}${crop ? " pic" : ""}" style="left:${cx - 27}px;top:${cy - 27}px" aria-pressed="${state === "done"}" data-a="jail-ship" data-k="${x.id}"
      title="${x.name} · ${x.research ? money(x.research) : "free"}${x.sentence ? ` · needs ${x.sentence} years` : ""}">${pic}</button>`;
  }).join("");
  return `<div class="shipview"><div class="shipcanvas"><div class="shipinner">${middle}<svg class="slines" viewBox="0 0 2560 ${SHIP_H}" aria-hidden="true"><path d="${lines}"/></svg>${tiles}</div></div></div>`;
}

/// Sizes the shipments map to its box: zoom 1 fits the whole tree, higher zooms in.
function fitShip() {
  const view = document.querySelector<HTMLElement>(".shipview");
  if (!view) return;
  const scale = (view.clientWidth / 2560) * shipZoom;
  const canvas = view.firstElementChild as HTMLElement, inner = canvas.firstElementChild as HTMLElement;
  canvas.style.width = `${2560 * scale}px`;
  canvas.style.height = `${SHIP_H * scale}px`;
  inner.style.transform = `scale(${scale})`;
}

/// Wheel zooms around the cursor; dragging the map pans it like the game's screen.
function zoomShipAt(view: HTMLElement, next: number, cx: number, cy: number) {
  const old = shipZoom;
  shipZoom = Math.min(4, Math.max(1, next));
  const k = shipZoom / old, r = view.getBoundingClientRect();
  const x = view.scrollLeft + cx - r.left, y = view.scrollTop + cy - r.top;
  fitShip();
  view.scrollLeft = x * k - (cx - r.left);
  view.scrollTop = y * k - (cy - r.top);
}
document.addEventListener("wheel", (e) => {
  const view = (e.target as HTMLElement).closest?.<HTMLElement>(".shipview");
  if (!view) return;
  e.preventDefault();
  zoomShipAt(view, shipZoom * (e.deltaY < 0 ? 1.2 : 1 / 1.2), e.clientX, e.clientY);
}, { passive: false });
let shipDrag: { view: HTMLElement; x: number; y: number; moved: boolean } | null = null;
document.addEventListener("pointerdown", (e) => {
  const view = (e.target as HTMLElement).closest?.<HTMLElement>(".shipview");
  if (view && e.button === 0) shipDrag = { view, x: e.clientX, y: e.clientY, moved: false };
});
document.addEventListener("pointermove", (e) => {
  if (!shipDrag) return;
  const dx = e.clientX - shipDrag.x, dy = e.clientY - shipDrag.y;
  if (!shipDrag.moved && Math.abs(dx) + Math.abs(dy) < 5) return;
  shipDrag.moved = true;
  shipDrag.view.classList.add("dragging");
  shipDrag.view.scrollLeft -= dx;
  shipDrag.view.scrollTop -= dy;
  shipDrag.x = e.clientX;
  shipDrag.y = e.clientY;
});
document.addEventListener("pointerup", () => {
  if (shipDrag?.moved) {
    shipDrag.view.classList.remove("dragging");
    // swallow the click that ends a drag so it does not toggle a tile
    document.addEventListener("click", (e) => { e.stopPropagation(); e.preventDefault(); }, { capture: true, once: true });
  }
  shipDrag = null;
});

document.addEventListener("keydown", (e) => { if (e.key === "Escape" && carMenu) { carMenu = ""; render(); } });

function loadShipTiles() {
  if (shipTilesAt === snap.state.jail.read_ms) return;
  shipTilesAt = snap.state.jail.read_ms;
  void invoke<Record<string, string>>("ship_tiles").then((m) => { shipTiles = m; if (tab === "Jail time") render(); }, () => {});
}

function pageJail(): string {
  const j = snap.state.jail, s = snap.summary.jail, done = new Set(j.researched);
  const dot = (i: number) => `<span class="dot" aria-hidden="true" style="background:${JAIL_COLOURS[i]}"></span>`;
  const reads = snap.state.settings.read_shipments;
  const status = !reads ? "Tick what you have researched." : j.read_ms ? `Read from the game ${ago(j.read_ms)}.` : "Open the shipments screen in game and this fills itself in.";
  const branchStats = BRANCHES.map((b) => {
    const all = SHIPMENTS.filter((x) => x.branch === b), n = all.filter((x) => done.has(x.id)).length;
    return `<span class="bstat"><span>${b}</span><span class="num">${n}/${all.length}</span></span>`;
  }).join("");
  const has = (id: string) => (j.owned[id] ?? 0) > 0;
  const name = (id: string) => SHIP.get(id)?.name.replace(/ · /, " ") ?? id;
  /// A picture tile that is on or off. `one` names the pick-one group it belongs to.
  const tile = (id: string, label: string, one = "", cls = "") =>
    `<button class="tier own ${cls}" aria-pressed="${has(id)}" data-a="jail-pick" data-k="${id}" data-g="${one}" title="${name(id)} · ${money(SHIP.get(id)?.buy ?? 0)}">
      <span class="art">${icon(OWN_ART[id] ?? `ship-${id.replace(/_/g, "-")}`)}${(j.owned[id] ?? 0) > 1 ? `<span class="cnt">×${j.owned[id]}</span>` : ""}</span><span>${label}</span></button>`;
  const section = (title: string, ids: string[], body: (ids: string[]) => string, part = -1) => {
    const shown = ids;
    const value = part >= 0 ? s.parts[part] : shown.reduce((a, id) => a + (j.owned[id] ?? 0) * (SHIP.get(id)?.buy ?? 0) * 0.4, 0);
    return `<div class="osec"><div class="row"><span class="hd">${title}</span><span class="muted num">${value ? money(value) : ""}</span></div>${body(shown)}</div>`;
  };
  const pick = (ids: string[], labels: Record<string, string>, group: string, rar = false) =>
    `<div class="otiles">${ids.map((id, i) => tile(id, labels[id] ?? name(id), group, rar ? `t${i + 1}` : "")).join("")}</div>`;
  const many = (ids: string[], short: (id: string) => string = name) => `<div class="otiles">${ids.map((id) => tile(id, short(id))).join("")}</div>`;
  const fuseLevel = FUSES.find(has);
  const fuses = section("Fuses", FUSES, (ids) => pick(ids, { electronic_fuse_uncommon: "Uncommon", electronic_fuse_epic: "Epic", electronic_fuse_legendary: "Legendary" }, "fuse", true) +
    (fuseLevel ? `<div class="row"><span>How many</span><span class="step">
      <button class="btn" aria-label="Fewer fuses" data-a="jail-own" data-k="${fuseLevel}" data-n="-1">−</button><span class="num">${j.owned[fuseLevel]}</span>
      <button class="btn" aria-label="More fuses" data-a="jail-own" data-k="${fuseLevel}" data-n="1">+</button></span></div>` : ""));
  const groups = [
    section("Home", ["trailer", "small_house"], (ids) => pick(ids, {}, "home")),
    section("Fence", ["mesh_fence", "metal_fence", "concrete_fence"], (ids) => pick(ids, { mesh_fence: "Mesh", metal_fence: "Metal", concrete_fence: "Concrete" }, "fence")),
    fuses,
    section("Alarm", ["alarm_system_whole_location", "alarm_system_owner_only", "clan_alarm_system"], (ids) => pick(ids, { alarm_system_whole_location: "Whole location", alarm_system_owner_only: "Owner only", clan_alarm_system: "Clan" }, "alarm")),
    section("Garage", ["car_lift", "car_garage", "large_car_garage"], (ids) => pick(ids, {}, "garage")),
    section("Buildings", ["workshop", "warehouse", "helipad"], (ids) => many(ids)),
    // The Romanov R8 is the helicopter: it goes with the helipad, not in the car slot.
    section("Helicopter", ["romanov_r8"], (ids) => many(ids)),
    section("Land plot", ["land_plot_title_district_1", "land_plot_title_district_2", "land_plot_title_district_3"], (ids) => pick(ids, Object.fromEntries(ids.map((id) => [id, `District ${id.slice(-1)}`])), "land")),
    section("Reactor", REACTORS, (ids) => pick(ids, TIER_LABEL, "reactor", true)),
    section("Freezer", FREEZERS, (ids) => pick(ids, TIER_LABEL, "freezer", true)),
    section("Settlement title", ["settlement_title_district_1", "settlement_title_district_2", "settlement_title_district_3"], (ids) => pick(ids, Object.fromEntries(ids.map((id) => [id, `District ${id.slice(-1)}`])), "settle")),
  ].filter(Boolean).join("");
  const carId = CARS.find(has);
  const lvOf = (id?: string) => (id ? SHIP.get(id)?.level ?? 1 : 0);
  /// A slot tile: picture on its tier colour, opens its picker.
  const slot = (key: string, art: string, label: string, sub: string, lv: number, extra = "") =>
    `<button class="tier own slot ${lv ? `t${lv}` : "none"}" aria-pressed="${carMenu === key}" aria-expanded="${carMenu === key}" data-a="car-menu" data-k="${key}" title="${label}">
      <span class="art">${icon(art)}${extra}</span><span>${label}</span><span class="sub">${sub}</span></button>`;
  const opt = (action: string, group: string, id: string, art: string, label: string, sub: string, lv: number, on: boolean) =>
    `<button class="tier own ${lv ? `t${lv}` : "none"}" aria-pressed="${on}" data-a="${action}" data-k="${id}" data-g="${group}">
      <span class="art">${icon(art)}</span><span>${label}</span><span class="sub">${sub}</span></button>`;
  const ups = carId ? CAR_UPS.filter(([lbl]) => carCount(carId, lbl) > 0) : [];
  const tiles = [slot("car", OWN_ART[carId ?? ""] ?? "", carId ? name(carId) : "Pick a car", carId ? money((SHIP.get(carId)?.buy ?? 0)) : "", 0)]
    .concat(ups.map(([lbl, art, ids]) => {
      const on = ids.find(has), n = carCount(carId, lbl);
      return slot(lbl, art, lbl, on ? RARITY[lvOf(on) - 1] : "None", lvOf(on), n > 1 ? `<span class="cnt">×${n}</span>` : "");
    })).join("");
  let menu = "";
  if (carMenu === "car") {
    menu = [opt("jail-car", "", "", "", "No car", "", 0, !carId)].concat(CARS.map((id) => opt("jail-car", "", id, OWN_ART[id] ?? "", name(id), money(SHIP.get(id)?.buy ?? 0), 0, id === carId))).join("");
  } else if (carId) {
    const u = ups.find((x) => x[0] === carMenu);
    if (u) {
      const [lbl, art, ids] = u, n = carCount(carId, lbl);
      menu = [opt("jail-up", lbl, "", art, "None", "", 0, !ids.some(has))]
        .concat(ids.map((id) => opt("jail-up", lbl, id, art, RARITY[lvOf(id) - 1], `${name(id)} · ${money((SHIP.get(id)?.buy ?? 0) * n)}${n > 1 ? ` for ${n}` : ""}`, lvOf(id), has(id)))).join("");
    }
  }
  const car = `<div class="osec"><div class="row"><span class="hd">Car</span><span class="muted num">${s.parts[5] + s.parts[6] ? money(s.parts[5] + s.parts[6]) : ""}</span></div>
    <div class="otiles carslots">${tiles}</div>
    ${menu ? `<div class="carmenu otiles">${menu}</div>` : ""}</div>`;
  const wide = [
    car,
    section("Grow room", ["grow_room", "grow_table", "fan", "water_pump", "uv_lamp"], (ids) => many(ids)),
    section("Chem lab", ["chemical_laboratory", "lab_table", "laboratory_scales", "industrial_engine", "industrial_thermometer", "chemical_converter", "improved_evaporator", "quality_refrigerant"], (ids) => many(ids)),
    `<div><button class="btn" data-a="jail-fill-prod">Copy from Grow room and Chem Lab pages</button></div>`,
  ].filter(Boolean).join("");
  const next = s.capped ? "At the 40 year cap." : `${money(s.to_next_year ?? 0)} more adds a year.`;
  const total = s.parts.reduce((a, b) => a + b, 0) || 1;
  const bar = s.parts.map((v, i) => v > 0 ? `<div style="width:${(100 * v) / total}%;background:${JAIL_COLOURS[i]}" title="${JAIL_NAMES[i]} ${money(v)}"></div>` : "").join("");
  const legend = s.parts.map((v, i) => v > 0 ? `<div class="row"><span class="mid wrap">${dot(i)}<span>${JAIL_NAMES[i]}</span></span><span class="num">${money(v)}</span></div>` : "").join("");
  return `<div class="split">
    <div class="main">
      <section class="card"><div class="row"><h2>Shipments researched</h2><span class="wrap mid"><span class="muted">${status}</span>
          <span class="step"><button class="btn" aria-label="Zoom out" data-a="ship-zoom" data-n="-1">−</button><button class="btn" aria-label="Fit" data-a="ship-zoom" data-n="0">Fit</button><button class="btn" aria-label="Zoom in" data-a="ship-zoom" data-n="1">+</button></span></span></div>
        ${shipMap(done)}
        <div class="wrap bstats">${branchStats}</div></section>
      <section class="card"><h2>Property <span class="muted">counts at 40% of price</span></h2>
        <div class="osecs">${groups}</div>${wide}</section>
      <section class="card"><h2>Cash and the rest</h2>
        <label class="row"><span class="mid wrap">${dot(1)}<span>Cash <span class="muted">in full</span></span></span>
          <input type="number" min="0" step="10000" value="${j.cash}" data-c="jail" data-k="cash"></label>
        <label class="row"><span class="mid wrap">${dot(10)}<span>Anything else bought <span class="muted">at 40%</span></span></span>
          <input type="number" min="0" step="10000" value="${j.other}" data-c="jail" data-k="other"></label>
        ${sw(`<span class="mid wrap">${dot(2)}<span>Add grow room bushes <span class="muted">in full, ${money(snap.summary.grow.bush_value)}</span></span></span>`, j.include_grow_room, "jail-grow")}</section>
    </div>
    <section class="card side">
      <div class="muted">Jail time if caught</div>
      <div class="num big gold">${s.years} ${s.years === 1 ? "year" : "years"}</div>
      ${s.counted > 0 ? `<div class="bar jail" role="img" aria-label="Share of counted value by source: ${s.parts.map((v, i) => v > 0 ? `${JAIL_NAMES[i]} ${Math.round((100 * v) / total)}%` : "").filter(Boolean).join(", ")}">${bar}</div>` : ""}
      ${legend}
      ${stat("Counted value", money(s.counted))}
      <div>${next}</div>
      <div class="muted">Community formula and prices, not confirmed by the game: 1 year per $500,000, 40 year cap per state.</div>
    </section>
  </div>`;
}

/// Sets the grow room and lab counts from the Grow room and Chem Lab pages.
function fillProduction(st: AppState) {
  const own = st.jail.owned, set = (id: string, n: number) => { if (n > 0) own[id] = n; else delete own[id]; };
  const tables = st.grow_rooms.flatMap((r) => r.tables), l = st.lab;
  set("grow_room", st.grow_rooms.filter((r) => r.tables.length).length);
  set("grow_table", tables.length);
  set("fan", tables.filter((t) => t.fan).length);
  set("water_pump", tables.filter((t) => t.water_pump).length);
  set("uv_lamp", tables.filter((t) => t.uv_lamp).length);
  const tier = ["uncommon", "epic", "legendary"];
  tier.forEach((t, i) => { set(`chemical_reactor_${t}`, l.reactor_tier === i + 1 ? 1 : 0); set(`industrial_freezer_${t}`, l.freezer_tier === i + 1 ? 1 : 0); });
  set("chemical_laboratory", 1); set("lab_table", 1);
  set("industrial_engine", l.mixing_engine ? 1 : 0); set("industrial_thermometer", l.thermometer ? 1 : 0); set("chemical_converter", l.converter ? 1 : 0);
  set("laboratory_scales", l.scales ? 1 : 0); set("improved_evaporator", l.evaporator ? 1 : 0); set("quality_refrigerant", l.refrigerant ? 1 : 0);
}

// ---------- raid ----------

const RAR = ["Uncommon", "Epic", "Legendary"];
const RCLS = ["uncommon", "epic", "legendary"];
/// The page's name for a target's picture: the game item id with dashes (`home_2` -> `home-2`).
const targetPic = (id: string) => icon(id.replace(/_/g, "-"));
/// A decoder or fuse picture on its rarity's background, with a count beside it.
const rarityPic = (pic: string, k: number) => `<span class="rpic ${RCLS[k]}">${icon(pic)}</span>`;
const nf = (x: number) => x.toLocaleString("en-US");
const findTarget = (id: string): RaidTarget | undefined => snap.summary.raid.targets.find((t) => t.id === id);

function decoderLine(n: Tiers, label: (k: number) => string = (k) => RAR[k]): string {
  return `<div class="dline">${n.map((c, k) => `<span class="dcount" title="${RAR[k]} decoders">${rarityPic(`decoder-${k + 1}`, k)}
    <span class="num">${nf(c)}</span><span class="muted c-${RCLS[k]}">${label(k)}</span></span>`).join("")}</div>`;
}

function pageRaid(): string {
  const r = snap.summary.raid, plan = snap.state.raid.plan;
  const picker = r.targets.map((t) => `<button class="rtile" data-a="raid-add" data-k="${t.id}" aria-label="Add ${t.name} to the raid">
      <span class="art">${targetPic(t.id)}</span><b>${t.name}</b>
      <span class="muted">Defense ${t.base_defense} · ${t.fuse_slots} fuse slots${t.source === "disputed" ? " · disputed" : ""}</span></button>`).join("");
  const rows = plan.map((p, i) => {
    const t = findTarget(p.target), row = r.rows[i];
    if (!t || !row) return "";
    const used = p.fuses.reduce((a, b) => a + b, 0);
    const fuses = p.fuses.map((f, k) => `<span class="fuse">${rarityPic("fuse", k)}
      <button class="btn" aria-label="Fewer ${RAR[k]} fuses on ${t.name}" data-a="fuse-step" data-n="${i}" data-k="${k}" data-d="-1">−</button>
      <span class="num">${f}</span>
      <button class="btn" aria-label="More ${RAR[k]} fuses on ${t.name}" data-a="fuse-step" data-n="${i}" data-k="${k}" data-d="1" ${used >= t.fuse_slots ? "disabled" : ""}>+</button></span>`).join("");
    const own = snap.state.raid.owned.some((n) => n > 0)
      ? row.from_owned ? `<span class="muted">From yours: ${row.from_owned.map((n, k) => n ? `${n} ${RAR[k].toLowerCase()}` : "").filter(Boolean).join(", ") || "none"}</span>`
        : `<span class="muted warn">Your decoders run out here</span>` : "";
    return `<section class="card rrow">
      <div class="row"><span class="mid wrap"><span class="art rart">${targetPic(t.id)}</span><span class="grow"><h2>${t.name}</h2>
        <span class="muted">${used} of ${t.fuse_slots} fuse slots used</span></span></span>
        <span class="grow right"><span class="muted">Defense</span><span class="num big2 gold">${row.defense}</span></span></div>
      <div class="fuses">${fuses}</div>
      <div class="row"><span class="wrap">
        <button class="tog" data-a="fuse-fill" data-n="${i}" data-k="-1">No fuses</button>
        <button class="tog" data-a="fuse-fill" data-n="${i}" data-k="2">All legendary</button></span>
        <button class="btn" data-a="raid-remove" data-n="${i}">Remove</button></div>
      ${decoderLine(row.single, () => "or")}
      ${own}
    </section>`;
  }).join("");
  const owned = snap.state.raid.owned.map((n, k) => `<label class="row field">${rarityPic(`decoder-${k + 1}`, k)}
      <span class="grow c-${RCLS[k]}">${RAR[k]} <span class="muted">removes ${r.decoder_breach[k]}</span></span>
      <input type="number" min="0" max="9999" step="1" value="${n}" data-c="raid-owned" data-k="${k}" aria-label="${RAR[k]} decoders you have"></label>`).join("");
  const has = r.owned_power > 0;
  const verdict = !plan.length ? "" : !has ? "" : r.owned_use
    ? `<div class="gold">Enough for this raid. It uses</div>${decoderLine(r.owned_use, () => "")}${stat("At the panels", clock(r.owned_secs))}`
    : `<div class="warn">Short by ${nf(r.short_by)} defense.</div>`;
  const reach = r.reach.map((x) => {
    const t = findTarget(x.target)!;
    const what = x.opens_full ? `<span class="gold">Fully fused</span>` : x.opens_unfused ? `${x.opens_unfused}${x.opens_unfused >= 99 ? "+" : ""} unfused` : `<span class="muted">No</span>`;
    return `<div class="item ${x.opens_unfused ? "" : "none"}" title="Defense ${x.base_defense} with no fuses, ${x.max_defense} fully fused"><span class="art">${targetPic(t.id)}</span>
      <span class="grow">${t.name}</span><span class="nowrap">${what}</span></div>`;
  }).join("");
  const legSecs = r.total_single[2] * r.decoder_secs;
  return `<div class="split">
    <div class="main">
      ${plan.length ? rows : '<div class="muted">Pick what you want to break below.</div>'}
      <section class="card"><h2>Add a target</h2><div class="rtiles">${picker}</div></section>
    </div>
    <div class="side stack">
      <section class="card">
        <div class="muted">Decoders needed${plan.length > 1 ? `, ${plan.length} panels` : ""}</div>
        <div class="num big gold">${nf(r.total_defense)} <span class="muted">defense</span></div>
        ${decoderLine(r.total_single, () => "or")}
        <div class="muted">Using one rarity only. Each decoder takes ${r.decoder_secs} s at the panel${legSecs ? `, so ${clock(legSecs)} with legendary` : ""}.</div>
      </section>
      <section class="card">
        <h2>Your decoders</h2>
        ${owned}
        ${stat("Raid power", nf(r.owned_power), "gold")}
        ${verdict}
      </section>
      ${has ? `<section class="card reach"><h2>What yours open</h2>${reach}</section>` : ""}
    </div>
  </div>
  <p class="muted">Community numbers, not confirmed by the game: decoders remove ${r.decoder_breach.join(" / ")} defense, fuses add ${r.fuse_defense.join(" / ")}.
    Car Garage and Warehouse bases are disputed; the higher figure is used. Each building's panel is hacked on its own.</p>`;
}

const key = (k: string) => `<kbd>${k}</kbd>`;

const START_MODES = [["game", "With Rob Run"], ["windows", "With Windows"], ["manual", "Never"]] as const;
const START_NOTES: Record<AppState["settings"]["start_mode"], string> = {
  game: "Opens in the tray when the game starts and closes after it. A tiny watcher waits for the game in the meantime.",
  windows: "Starts when you sign in to Windows and stays in the tray.",
  manual: "Only runs when you open it.",
};

function pageSettings(): string {
  const st = snap.state.settings;
  const hidden = [snap.boxes_hidden ? `Boxes are hidden. Press ${key("Alt")}+${key("F")} in game to bring them back.` : "",
    snap.pills_hidden ? `On-screen timers are hidden. Press ${key("Alt")}+${key("G")} in game to bring them back.` : ""].filter(Boolean);
  return `<div class="grid">
    <section class="card">
      <h2>Features</h2>
      ${sw("On-screen timers in game", st.timer_pills, "set", "timer_pills")}
      ${sw("Hotkey peek", st.hotkey_peek, "set", "hotkey_peek")}
      ${sw("Run log", st.run_log, "set", "run_log")}
      ${sw("Session recap when the game closes", st.session_recap, "set", "session_recap")}
      ${sw("Notify me when a timer is ready", st.notify_on_finish, "set", "notify_on_finish")}
      ${sw("Sound when a timer is ready", st.sound_on_finish, "set", "sound_on_finish")}
      ${sw("Chem Lab timers", st.chem_lab_timers, "set", "chem_lab_timers")}
      ${sw("Settlement tax timer", st.tax_timer, "set", "tax_timer")}
      ${sw("Raid page (decoder calculator)", st.raid_page, "set", "raid_page")}
      ${sw("Read researched shipments from the game", st.read_shipments, "set", "read_shipments")}
      ${sw(`${key("Alt")}+${key("F")} hides boxes, ${key("Alt")}+${key("G")} hides timers`, st.hotkeys, "set", "hotkeys")}
      ${hidden.map((h) => `<div class="muted">${h}</div>`).join("")}
    </section>
    <section class="card">
      <h2>General</h2>
      <div class="row"><span>Start by itself</span><span class="wrap">
        ${startModes()}</span></div>
      <div class="muted">${START_NOTES[st.start_mode]}</div>
      ${sw("Start timers automatically when possible", st.auto_timers, "set", "auto_timers")}
      ${st.run_log ? sw("Read the bag value for the run log", st.run_value, "set", "run_value") : ""}
      <div class="row"><span>Quick setup</span><button class="btn" data-a="setup-open">Run it again</button></div>
    </section>
    ${st.timer_pills ? `<section class="card">
      <h2>On-screen timers</h2>
      <div class="row"><span>Size</span><span class="wrap">
        ${(["small", "normal", "large"] as const).map((k) => tog(k[0].toUpperCase() + k.slice(1), st.pill_size === k, "pill-size", `data-k="${k}"`)).join("")}</span></div>
    </section>` : ""}
    ${st.hotkey_peek ? `<section class="card">
      <h2>Peek key</h2>
      <div class="muted">Hold it in game to see timers and the sets closest to done.</div>
      <div class="wrap">${peekKeys()}</div>
    </section>` : ""}
    ${statusCard(snap)}
    <section class="card">
      <h2>Updates</h2>
      ${sw("Update automatically", st.auto_update, "set", "auto_update")}
      <div class="row"><span>Version ${snap.app_version}</span><button class="btn" data-a="update-check">Check for updates</button></div>
      <div class="muted" id="update-note">${updateNote}</div>
    </section>
  </div>`;
}

const startModes = () => START_MODES.map(([k, label]) => tog(label, snap.state.settings.start_mode === k, "start-mode", `data-k="${k}"`)).join("");
const peekKeys = () => PEEK_KEYS.map(([k, label]) => tog(label, snap.state.settings.peek_key === k, "peek-key", `data-k="${k}"`)).join("");

const PEEK_KEYS: [PeekKey, string][] = [
  ["left_alt", "Left Alt"], ["right_alt", "Right Alt"], ["caps_lock", "Caps Lock"], ["grave", "` (under Esc)"],
  ["f2", "F2"], ["f3", "F3"], ["f4", "F4"], ["mouse4", "Mouse 4"], ["mouse5", "Mouse 5"],
];

const PAGES: Record<Tab, () => string> = {
  "Runs": () => pageRuns(runs, snap.state.settings.run_log, snap.state.settings.run_value),
  "Timers": pageTimers, "Grow room": pageGrow, "Chem Lab": pageLab, "Collections": pageCollections, "Raid": pageRaid, "Jail time": pageJail, "Settings": pageSettings,
};

/// Quick setup opens by itself on a fresh install or after an update that adds steps,
/// and from Settings. While it is open the tabs are hidden.
let setupOpen = false;
const setupDue = () => snap.state.setup_seen < SETUP_VERSION;
const SETUP_PARTS = { sw, tog, icon, key, rooms: growRooms, lab: labGear, peekKeys, startModes };

let tabsHtml = "";
let shownStep = -1;

/// Tabs whose feature is switched off are left out of the bar.
const shownTabs = () => tabOrder.filter((t) => t !== "Raid" || snap.state.settings.raid_page);

function render() {
  const setup = setupOpen || setupDue();
  $("tabs").hidden = setup;
  if (!shownTabs().includes(tab)) tab = shownTabs()[0];
  if (!isDragging()) {
    const tabs = shownTabs().map((t) => `<button role="tab" aria-selected="${t === tab}" data-a="tab" data-k="${t}">${t}</button>`).join("");
    // Only rebuilt when something changed, so a press on a tab is not lost to the once-a-second redraw.
    if (tabs !== tabsHtml) $("tabs").innerHTML = tabsHtml = tabs;
  }
  const g = $("game");
  g.textContent = snap.exclusive_fullscreen
    ? "Rob Run is in exclusive fullscreen. Set it to Borderless or Windowed to see highlights and timers."
    : snap.game_running ? "Rob Run is running" : "Rob Run is not running";
  g.classList.toggle("on", snap.game_running && !snap.exclusive_fullscreen);
  g.classList.toggle("warn", snap.exclusive_fullscreen);
  updateBadge($("health"), snap);
  // Do not rebuild the page under a field that is being typed in.
  const active = document.activeElement;
  if ((active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement) && $("page").contains(active)) return;
  const at = setupStep();
  const sv = document.querySelector<HTMLElement>(".shipview"), keep = sv ? [sv.scrollLeft, sv.scrollTop] : null, pageY = window.scrollY;
  if (!setup && tab === "Jail time") loadShipTiles();
  $("page").innerHTML = setup ? pageSetup(snap, SETUP_PARTS) : PAGES[tab]();
  fitShip();
  const nv = document.querySelector<HTMLElement>(".shipview");
  if (nv && keep) [nv.scrollLeft, nv.scrollTop] = keep;
  // The new page is briefly shorter while the map sizes itself, which would drop the window to the top.
  if (!setup) window.scrollTo(0, pageY);
  // A new step starts at the top, not where the last one was scrolled to.
  if (setup && at !== shownStep) window.scrollTo(0, 0);
  shownStep = setup ? at : -1;
  fillNames();
}

// ---------- actions ----------

const NEXT_BUSH: Record<string, Bush | null> = { "": "uncommon", uncommon: "epic", epic: "legendary", legendary: null };
type BoolKey<T> = { [K in keyof T]: T[K] extends boolean ? K : never }[keyof T];

/// Changes one grow room's tables; `data-r` names the room.
function editRoom(d: DOMStringMap, change: (r: GrowRoom) => void) {
  edit((s) => { const r = s.grow_rooms.find((x) => x.id === Number(d.r)); if (r) change(r); });
}
const editTable = (d: DOMStringMap, change: (t: GrowTable) => void) =>
  editRoom(d, (r) => { const t = r.tables[Number(d.n)]; if (t) change(t); });

const actions: Record<string, (d: DOMStringMap) => void> = {
  "tab": (d) => { tab = d.k as Tab; render(); },
  "timer-start": (d) => void call("timer_start", { key: d.k }),
  "timer-reset": (d) => void call("timer_reset", { key: d.k }),
  "room-add": (d) => void call("grow_room_add", { table: d.k === "table" }),
  "room-remove": (d) => {
    const id = Number(d.n);
    if (d.confirm && armedRemove !== id) {
      armedRemove = id;
      clearTimeout(armedTimer);
      armedTimer = window.setTimeout(() => { armedRemove = 0; render(); }, 4000);
      render();
      return;
    }
    armedRemove = 0;
    void call("grow_room_remove", { id });
  },
  "workbench-min": (d) => edit((s) => { s.workbench_minutes = Number(d.n); }),
  "tax-min": (d) => edit((s) => { s.tax_minutes = Math.min(600, Math.max(5, s.tax_minutes + Number(d.n))); }),
  "table-add": (d) => editRoom(d, (r) => { if (r.tables.length < MAX_TABLES) r.tables.push({ pots: Array(6).fill(null), fan: false, water_pump: false, uv_lamp: false }); }),
  "table-remove": (d) => editRoom(d, (r) => { r.tables.splice(Number(d.n), 1); }),
  "table-up": (d) => editTable(d, (t) => { const k = d.k as "fan" | "water_pump" | "uv_lamp"; t[k] = !t[k]; }),
  "pot": (d) => editTable(d, (t) => { const j = Number(d.k); t.pots[j] = NEXT_BUSH[t.pots[j] ?? ""]; }),
  "reactor-tier": (d) => edit((s) => { s.lab.reactor_tier = Number(d.n); }),
  "freezer-tier": (d) => edit((s) => { s.lab.freezer_tier = Number(d.n); }),
  "lab-step": (d) => edit((s) => { const k = d.k as "regular_reagents" | "quality_reagents"; s.lab[k] = Math.max(0, Math.min(99, s.lab[k] + Number(d.n))); }),
  "lab-up": (d) => edit((s) => { const k = d.k as BoolKey<AppState["lab"]>; s.lab[k] = !s.lab[k]; }),
  "set": (d) => edit((s) => { const k = d.k as BoolKey<AppState["settings"]>; s.settings[k] = !s.settings[k]; }),
  "rarity": (d) => edit((s) => { const k = d.k as keyof AppState["settings"]["highlight"]; s.settings.highlight[k] = !s.settings.highlight[k]; }),
  "box-style": (d) => edit((s) => { s.settings.box_style = d.k as "outline" | "corners"; }),
  "start-mode": (d) => edit((s) => { s.settings.start_mode = d.k as AppState["settings"]["start_mode"]; }),
  "pill-size": (d) => edit((s) => { s.settings.pill_size = d.k as "small" | "normal" | "large"; }),
  "box-thick": (d) => edit((s) => { s.settings.box_thickness = Number(d.n); }),
  "raid-add": (d) => edit((s) => { if (s.raid.plan.length < 12) s.raid.plan.push({ target: d.k!, fuses: [0, 0, 0] }); }),
  "raid-remove": (d) => edit((s) => { s.raid.plan.splice(Number(d.n), 1); }),
  "fuse-step": (d) => edit((s) => {
    const p = s.raid.plan[Number(d.n)], k = Number(d.k), slots = findTarget(p.target)?.fuse_slots ?? 0;
    const used = p.fuses.reduce((a, b) => a + b, 0);
    p.fuses[k] = Math.max(0, p.fuses[k] + (Number(d.d) > 0 && used >= slots ? 0 : Number(d.d)));
  }),
  "fuse-fill": (d) => edit((s) => {
    const p = s.raid.plan[Number(d.n)], k = Number(d.k);
    p.fuses = [0, 0, 0];
    if (k >= 0) p.fuses[k] = findTarget(p.target)?.fuse_slots ?? 0;
  }),
  "jail-grow": () => edit((s) => { s.jail.include_grow_room = !s.jail.include_grow_room; }),
  "jail-ship": (d) => edit((s) => research(s.jail, d.k!, !s.jail.researched.includes(d.k!))),
  "jail-own": (d) => edit((s) => {
    const o = s.jail.owned, cur = o[d.k!] ?? 0, up = Number(d.n) > 0;
    // Shift-click jumps to the most fuses your buildings take, or down to one.
    const n = d.shift ? (up ? Math.max(cur, fuseMax(o)) : Math.min(cur, 1)) : Math.max(0, Math.min(999, cur + Number(d.n)));
    if (n) o[d.k!] = n; else delete o[d.k!];
  }),
  "jail-pick": (d) => edit((s) => {
    const o = s.jail.owned, id = d.k!, on = (o[id] ?? 0) > 0;
    const count = Object.values(o).length ? Math.max(...FUSES.map((f) => o[f] ?? 0)) : 0;
    for (const other of OWN_GROUPS[d.g ?? ""] ?? []) delete o[other];
    if (on && !d.shift) delete o[id];
    // A new fuse level keeps the count; shift-click fills every fuse place.
    else o[id] = FUSES.includes(id) ? (d.shift ? fuseMax(o) : Math.max(1, count)) : 1;
    fitCarParts(o);
  }),
  "jail-fill-prod": () => edit(fillProduction),
  "jail-up": (d) => { carMenu = ""; edit((s) => {
    const ids = CAR_UPS.find((u) => u[0] === d.g)?.[2] ?? [];
    for (const id of ids) delete s.jail.owned[id];
    if (d.k) s.jail.owned[d.k] = 1;
    fitCarParts(s.jail.owned);
  }); },
  "jail-car": (d) => { carMenu = ""; edit((s) => {
    for (const id of CARS) delete s.jail.owned[id];
    if (d.k) s.jail.owned[d.k] = 1;
    fitCarParts(s.jail.owned);
  }); },
  "car-menu": (d) => { carMenu = carMenu === d.k ? "" : d.k!; render(); },
  "ship-zoom": (d) => {
    const n = Number(d.n), view = document.querySelector<HTMLElement>(".shipview");
    if (!view) return;
    const r = view.getBoundingClientRect();
    zoomShipAt(view, n === 0 ? 1 : shipZoom * (n > 0 ? 1.5 : 1 / 1.5), r.left + r.width / 2, r.top + r.height / 2);
  },
  "tier-toggle": (d) => edit((s) => { const t = d.k as Tier, h = s.settings.hidden_tiers; s.settings.hidden_tiers = h.includes(t) ? h.filter((x) => x !== t) : [...h, t]; }),
  "tier-show": (d) => edit((s) => { s.settings.hidden_tiers = s.settings.hidden_tiers.filter((x) => x !== d.k); }),
  "set-hide": (d) => edit((s) => { const n = Number(d.n); if (!s.settings.hidden_sets.includes(n)) s.settings.hidden_sets.push(n); }),
  "set-show": (d) => edit((s) => { s.settings.hidden_sets = s.settings.hidden_sets.filter((x) => x !== Number(d.n)); }),
  "coll-tier": (d) => { collPicked = d.k as Tier; render(); },
  "containers-empty": () => { showEmptyContainers = !showEmptyContainers; render(); },
  "container-forget": (d) => void call("container_forget", { id: Number(d.n) }),
  "overlay-test": () => void call("overlay_test", { on: !snap.overlay_test }),
  "setup-open": () => { setupOpen = true; setupGo(0); render(); },
  "setup-go": (d) => { setupGo(Number(d.n)); render(); },
  "setup-next": () => { setupGo(setupStep() + 1); render(); },
  "setup-back": () => { setupGo(setupStep() - 1); render(); },
  "setup-done": () => { setupOpen = false; edit((s) => { s.setup_seen = SETUP_VERSION; s.welcomed = true; }); },
  "peek-key": (d) => edit((s) => { s.settings.peek_key = d.k as PeekKey; }),
  "recap-show": () => void invoke("recap_show"),
  "runs-clear": () => void invoke<RunsView>("runs_clear").then((v) => { runs = v; render(); }),
  "update-check": () => void checkUpdate(),
  "update-install": () => void installUpdate(),
  "status": () => { tab = "Settings"; render(); $("status").scrollIntoView({ behavior: "smooth", block: "start" }); },
  "report-save": () => void saveReport(render),
  "report-issue": () => void postIssue(render),
};

async function checkUpdate() {
  updateNote = "Checking…";
  render();
  try {
    const v = await invoke<string | null>("check_update");
    updateNote = v ? `Version ${v} is available.` : "You have the latest version.";
    if (v) showBanner(`Version ${v} is available.`, { label: "Install and restart", action: "update-install" });
  } catch (e) {
    updateNote = "Could not check for updates: " + String(e);
  }
  render();
}

async function installUpdate() {
  showBanner("Downloading the update…");
  try {
    await invoke("install_update");
  } catch (e) {
    showBanner("Update failed: " + String(e));
  }
}

document.addEventListener("click", (e) => {
  const el = (e.target as HTMLElement).closest<HTMLElement>("[data-a]");
  if (el) actions[el.dataset.a!]?.({ ...el.dataset, shift: e.shiftKey ? "1" : "" });
});

document.addEventListener("input", (e) => {
  const el = e.target as HTMLTextAreaElement;
  if (el.dataset?.c === "report-note") onNoteInput(el.value);
});

document.addEventListener("change", (e) => {
  const el = e.target as HTMLInputElement;
  if (el.dataset?.c === "room-name") {
    el.blur();
    void call("grow_room_rename", { id: Number(el.dataset.n), name: el.value });
  } else if (el.dataset?.c === "container-name") {
    el.blur();
    void call("container_rename", { id: Number(el.dataset.n), name: el.value });
  } else if (el.dataset?.c === "raid-owned") {
    const k = Number(el.dataset.k);
    el.blur();
    edit((s) => { s.raid.owned[k] = Math.min(9999, Math.max(0, Math.floor(Number(el.value) || 0))); });
  } else if (el.dataset?.c === "jail") {
    const k = el.dataset.k as "cash" | "other";
    el.blur();
    edit((s) => { s.jail[k] = Math.max(0, Number(el.value) || 0); });
  }
});

async function loadRuns() {
  try {
    runs = await invoke<RunsView>("runs_load");
    if (snap && tab === "Runs") render();
  } catch (e) {
    showBanner(String(e));
  }
}

/// The recap can ask this window to open on a page.
async function followGoto() {
  const page = await invoke<string | null>("take_goto");
  if (page && (TABS as readonly string[]).includes(page)) {
    tab = page as Tab;
    if (snap) render();
  }
}

// The session recap is the same page loaded in its own small window.
if (!startRecap()) {
  // Countdowns tick here; the app itself decides when a timer is finished.
  setInterval(() => { if (snap && tab === "Timers" && Object.keys(snap.state.timers).length) render(); }, 1000);

  enableTabDrag($("tabs"), (order) => { tabOrder = order as Tab[]; tabsHtml = ""; render(); });

  void listen("changed", () => void call("load"));
  void listen("runs-changed", () => void loadRuns());
  void listen("goto", () => void followGoto());
  void invoke<Record<string, string>>("item_icons").then((m) => { itemIcons = m; if (snap) render(); }, () => {});
  void invoke<Record<string, string>>("ui_icons").then((m) => { icons = m; }, () => {}).then(() => call("load"));
  void loadRuns();
  void followGoto();
}
