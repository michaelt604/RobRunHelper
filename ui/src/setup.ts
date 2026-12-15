import type { Snapshot } from "./types";

// Quick setup: a few short steps through the settings a new player is most likely to
// change. It opens by itself while `state.setup_seen` is below SETUP_VERSION (a fresh
// install, or an update that adds steps) and can be opened again from Settings.
// Every change is saved the moment it is made, so leaving early keeps what was set.

/// Raise this when a release adds a step everyone should see once.
export const SETUP_VERSION = 1;

/// The pieces of the main page that the steps reuse, so a switch here looks and acts
/// exactly like the same switch on its own page.
export interface SetupParts {
  sw: (label: string, on: boolean, action: string, arg?: string) => string;
  tog: (label: string, on: boolean, action: string, attrs?: string) => string;
  icon: (name: string) => string;
  key: (k: string) => string;
  /// Grow room tiles with their tables, and the Add button.
  rooms: () => string;
  /// Reactor and freezer tier tiles with their upgrades.
  lab: () => string;
  peekKeys: () => string;
  startModes: () => string;
}

interface Step { title: string; pic: string; body: (s: Snapshot, p: SetupParts) => string }

/// `ok` null: cannot be told yet (the game is not running), shown as a plain note.
const check = (ok: boolean | null, title: string, fix: string) =>
  `<div class="check ${ok === null ? "unknown" : ok ? "ok" : "bad"}"><span class="mark" aria-hidden="true">${ok === null ? "i" : ok ? "✓" : "!"}</span>
    <span class="grow"><span>${title}</span>${ok ? "" : `<span class="muted">${fix}</span>`}</span></div>`;

const TIER_NAMES: [string, string][] = [["basic", "Basic"], ["additional", "Additional"], ["special", "Special"], ["top", "Top tier"]];

const STEPS: Step[] = [
  {
    title: "Your game",
    pic: "",
    body: (s, p) => {
      const st = s.state.settings;
      const pics = p.icon("bush") !== "";
      return `<div class="checks">
        ${check(s.game_log_found, "Rob Run found", "Start Rob Run once, then come back. The helper reads the game's log to start timers.")}
        ${check(pics, "Game pictures read", "Icons show once Rob Run has been found.")}
        ${check(s.game_running ? !s.exclusive_fullscreen : null, s.game_running ? "Borderless or Windowed" : "Set Rob Run to Borderless or Windowed",
          "Exclusive fullscreen hides boxes and timers. Change Display mode in the game's settings.")}
      </div>
      <div class="row"><span>Start the helper</span><span class="wrap">${p.startModes()}</span></div>
      ${st.start_mode === "game" ? '<div class="muted">It opens in the tray when Rob Run starts and closes after.</div>' : ""}
      ${p.sw("Update automatically", st.auto_update, "set", "auto_update")}`;
    },
  },
  {
    title: "Item boxes",
    pic: "",
    body: (s, p) => {
      const st = s.state.settings, h = st.highlight;
      return `<div class="muted">Items your sets need get a box when you open a bag, storage or trunk.</div>
      <div class="cols">
        <div class="stack-s"><div class="hd">Sets to box</div>
          ${TIER_NAMES.map(([k, label]) => p.sw(label, !st.hidden_tiers.includes(k as never), "tier-toggle", k)).join("")}</div>
        <div class="stack-s"><div class="hd">Rarities to box</div>
          ${p.sw('<span class="c-uncommon">Uncommon</span>', h.uncommon, "rarity", "uncommon")}
          ${p.sw('<span class="c-epic">Epic</span>', h.epic, "rarity", "epic")}
          ${p.sw('<span class="c-legendary">Legendary</span>', h.legendary, "rarity", "legendary")}</div>
      </div>
      <div class="row"><span>Box style</span><span class="wrap">
        ${p.tog("Outline", st.box_style === "outline", "box-style", 'data-k="outline"')}${p.tog("Corners", st.box_style === "corners", "box-style", 'data-k="corners"')}
        ${[1, 2, 3].map((n) => p.tog(n + " px", st.box_thickness === n, "box-thick", `data-n="${n}"`)).join("")}</span></div>`;
    },
  },
  {
    title: "Grow rooms",
    pic: "bush",
    body: (_s, p) => `<div class="muted">Add your tables so the grow timer knows your upgrades. Skip this and a room appears the first time you harvest.</div>
      ${p.rooms()}`,
  },
  {
    title: "Chem Lab",
    pic: "reactor-1",
    body: (s, p) => {
      const on = s.state.settings.chem_lab_timers;
      return `${p.sw("I run a chem lab", on, "set", "chem_lab_timers")}
      ${on ? p.lab() : '<div class="muted">Reactor and freezer timers stay hidden. Turn this on later under Timers.</div>'}`;
    },
  },
  {
    title: "Timers",
    pic: "",
    body: (s, p) => {
      const st = s.state.settings;
      return `${p.sw("Start timers automatically", st.auto_timers, "set", "auto_timers")}
      ${p.sw("On-screen timers in game", st.timer_pills, "set", "timer_pills")}
      ${st.timer_pills ? `<div class="row"><span>Size</span><span class="wrap">
        ${(["small", "normal", "large"] as const).map((k) => p.tog(k[0].toUpperCase() + k.slice(1), st.pill_size === k, "pill-size", `data-k="${k}"`)).join("")}</span></div>` : ""}
      ${p.sw("Notify me when a timer is ready", st.notify_on_finish, "set", "notify_on_finish")}
      ${p.sw("Sound when a timer is ready", st.sound_on_finish, "set", "sound_on_finish")}
      ${p.sw("Settlement tax timer", st.tax_timer, "set", "tax_timer")}`;
    },
  },
  {
    title: "Extras",
    pic: "",
    body: (s, p) => {
      const st = s.state.settings;
      return `${p.sw("Hotkey peek", st.hotkey_peek, "set", "hotkey_peek")}
      ${st.hotkey_peek ? `<div class="muted">Hold it in game to see timers and the sets closest to done.</div><div class="wrap">${p.peekKeys()}</div>` : ""}
      ${p.sw("Run log", st.run_log, "set", "run_log")}
      ${p.sw("Session recap when the game closes", st.session_recap, "set", "session_recap")}
      ${p.sw("Raid page (decoder calculator)", st.raid_page, "set", "raid_page")}
      ${p.sw("Roulette page (betting helper)", st.roulette_page, "set", "roulette_page")}
      ${p.sw("Roulette: read wins and losses off the screen", st.roulette_auto, "set", "roulette_auto")}
      ${p.sw(`${p.key("Alt")}+${p.key("F")} hides boxes, ${p.key("Alt")}+${p.key("G")} hides timers`, st.hotkeys, "set", "hotkeys")}`;
    },
  },
];

let step = 0;

export const setupStep = () => step;
export function setupGo(n: number) {
  step = Math.max(0, Math.min(STEPS.length - 1, n));
}
export const setupLast = () => step === STEPS.length - 1;

export function pageSetup(s: Snapshot, p: SetupParts): string {
  const cur = STEPS[step];
  const dots = STEPS.map((x, i) =>
    `<button class="sdot" aria-current="${i === step ? "step" : "false"}" data-a="setup-go" data-n="${i}"><span class="num">${i + 1}</span><span>${x.title}</span></button>`).join("");
  const last = setupLast();
  return `<section class="setup">
    <div class="setup-top"><h1>Quick setup</h1><button class="btn" data-a="setup-done">Skip setup</button></div>
    <nav class="sdots" aria-label="Setup steps">${dots}</nav>
    <section class="card setup-body">
      <div class="row"><h2>${cur.title}</h2>${cur.pic ? `<span class="art spic">${p.icon(cur.pic)}</span>` : ""}</div>
      ${cur.body(s, p)}
    </section>
    <div class="row setup-foot">
      ${step > 0 ? '<button class="btn" data-a="setup-back">Back</button>' : "<span></span>"}
      <span class="wrap"><span class="muted mid">Change any of this later in Settings.</span>
        <button class="btn primary" data-a="${last ? "setup-done" : "setup-next"}">${last ? "Done" : "Next"}</button></span>
    </div>
  </section>`;
}
