// Mirrors the Rust types in crates/core (state.rs and friends).

export type Bush = "uncommon" | "epic" | "legendary";
/** `grow-<room id>`, `reactor`, `freezer`, `workbench` or `tax`. */
export type TimerKey = string;

export interface GrowTable { pots: (Bush | null)[]; fan: boolean; water_pump: boolean; uv_lamp: boolean }
/** A grow room with its own timer and up to six tables. */
export interface GrowRoom { id: number; name: string; tables: GrowTable[] }
export interface LabSetup {
  reactor_tier: number; freezer_tier: number; regular_reagents: number; quality_reagents: number;
  mixing_engine: boolean; thermometer: boolean; converter: boolean; scales: boolean; evaporator: boolean; refrigerant: boolean;
}
export interface JailInputs { shipments: number; property: number; land: number; cars: number; fuses: number; cash: number; include_grow_room: boolean }
/** Uncommon, epic, legendary. */
export type Tiers = [number, number, number];
export interface PlanTarget { target: string; fuses: Tiers }
export interface RaidInputs { plan: PlanTarget[]; owned: Tiers }
export interface RaidTarget { id: string; name: string; kind: "fence" | "home" | "building"; base_defense: number; fuse_slots: number; source: "verified" | "reported" | "disputed" }
export interface RaidSummary {
  rows: { target: string; defense: number; single: Tiers; from_owned: Tiers | null }[];
  total_single: Tiers; total_defense: number; owned_power: number; owned_use: Tiers | null; short_by: number; owned_secs: number;
  reach: { target: string; base_defense: number; max_defense: number; opens_unfused: number; opens_full: boolean }[];
  decoder_secs: number; decoder_breach: Tiers; fuse_defense: Tiers; targets: RaidTarget[];
}
export interface RarityFilter { uncommon: boolean; epic: boolean; legendary: boolean }
export interface Settings {
  start_mode: "game" | "windows" | "manual"; overlay_enabled: boolean; highlight: RarityFilter; box_style: "outline" | "corners"; box_thickness: number;
  auto_timers: boolean; notify_on_finish: boolean; sound_on_finish: boolean; hotkeys: boolean; auto_update: boolean;
  run_log: boolean; run_value: boolean; session_recap: boolean; hotkey_peek: boolean; peek_key: PeekKey;
  timer_pills: boolean; pill_size: "small" | "normal" | "large"; chem_lab_timers: boolean; tax_timer: boolean; raid_page: boolean; roulette_page: boolean; roulette_auto: boolean;
  hidden_tiers: Tier[]; hidden_sets: number[];
}
export type PeekKey = "left_alt" | "right_alt" | "caps_lock" | "grave" | "f2" | "f3" | "f4" | "mouse4" | "mouse5";
export interface RunningTimer { started_ms: number; ends_ms: number; auto: boolean; notified: boolean }
export type RouletteTarget = "red" | "black" | "dozen1" | "dozen2" | "dozen3";
export interface RouletteInputs { base: number; auto_base: boolean; risk: "safer" | "normal" | "bolder"; target: RouletteTarget; bankroll: number; step: number; profit: number; spins: number; wins: number; busts: number; undo: unknown[]; strategy: "recovery" | "streak" | "24+8"; streak_dozen: RouletteTarget; at_table: boolean; last_read: { won: number | null; at_ms: number } | null;
  spins_seen: { colour: "red" | "black" | "green"; number: number | null }[]; bets: { stake: number; target: RouletteTarget; won: boolean; profit: number }[] }
/** One stack: the numbers it covers and what goes on it. */
export interface Spot { numbers: number[]; amount: number }
export interface Placement { on_target: boolean; spots: Spot[] }
export interface RouletteStep { stake: number; placement: Placement; down_if_lost: number; up_if_won: number; affordable: boolean; on: RouletteTarget; side: number; net_if_lost: number; net_if_zero: number }
export interface RouletteSummary {
  ladder: RouletteStep[]; step: number; depth: number; bust_chance: number; bust_cost: number; needed: number;
  table_depth: number; spot_cap: number; lose_chance: number; base: number; chips: [number, number][];
}
export interface AppState {
  version: number; settings: Settings; lab: LabSetup; jail: JailInputs; raid: RaidInputs; roulette: RouletteInputs; workbench_minutes: number; tax_minutes: number;
  grow_rooms: GrowRoom[]; log_seen_ms: number; welcomed: boolean; setup_seen: number;
  timers: Partial<Record<TimerKey, RunningTimer>>;
}
export interface TableSummary { bushes: number; grow_secs: number; harvest_value: number; per_hour: number; bush_value: number }
export interface RoomSummary { id: number; tables: TableSummary[]; grow_secs: number; bushes: number; harvest_value: number; per_hour: number }
export interface Summary {
  grow: { rooms: RoomSummary[]; bushes: number; harvest_value: number; per_hour: number; bush_value: number };
  lab: {
    reagents: number; units: number; odds: [number, number, number]; expected: [number, number, number];
    concentrate_value: number; crystal_value: number; powder_units: number; powder_value: number;
    reactor_secs_per_reagent: number; reactor_secs: number; freezer_slots: number; freezer_loads: number;
    freezer_secs_per_load: number; freezer_secs: number; batch_secs: number; per_hour: number;
    fits: { mixing_engine: boolean; thermometer: boolean; converter: boolean; evaporator: boolean; refrigerant: boolean };
    tiers: {
      concentrate_per_reagent: number[]; freezer_slots: number[]; reactor_addon_min_tier: number[]; freezer_upgrade_min_tier: number[];
      evaporator_bonus: number; refrigerant_bonus: number;
    };
  };
  jail: { counted: number; years: number; capped: boolean; to_next_year: number | null; parts: number[] };
  raid: RaidSummary;
  roulette: RouletteSummary;
}
export interface Problem { key: string; level: "warn" | "note"; title: string; fix: string }
export interface Snapshot {
  state: AppState; summary: Summary; durations: { grow: number; reactor: number; freezer: number; workbench: number; tax: number };
  game_running: boolean; overlay_test: boolean; app_version: string; now_ms: number;
  update_available: string | null; game_log_found: boolean; exclusive_fullscreen: boolean;
  collections: { sets: SetProgress[]; containers: ContainerInfo[] };
  boxes_hidden: boolean; pills_hidden: boolean;
  problems: Problem[];
}
export type Tier = "basic" | "additional" | "special" | "top";
export interface ItemProgress { id: string; name: string; need: number; have: number; places: string[] }
export interface SetProgress { index: number; hidden: boolean; tier: Tier; items: ItemProgress[]; packs: number; missing: number }
export interface ContainerInfo { id: number; kind: "bag" | "storage" | "bigstorage" | "trunk"; label: string; name: string; seen_ms: number; items: number }

// Mirrors crates/core/src/runs.rs. Times are the PC's local time from the game log, stored without a time zone.
export interface Run { entered_ms: number; robber_ms: number; ended_ms: number; outcome: "escaped" | "arrested" | "killed" | "left"; bag_in: number | null; bag_out: number | null }
export interface RunStats {
  runs: number; escaped: number; arrested: number; killed: number; survival_pct: number | null;
  avg_secs: number; best_streak: number; extracted: number; lost: number;
}
export interface Session { started_ms: number | null; last_ms: number; runs: Run[]; harvests: number; freezer_uses: number; reactor_uses: number; crates: number; cracks: Crack[] }
export interface Crack { at_ms: number; kind: string | null; touched: boolean }
export interface RunsView {
  runs: Run[]; stats: RunStats; session: Session; session_stats: RunStats;
  last_session: Session | null; last_session_stats: RunStats | null;
  cracks: Crack[]; crate_labels: Record<string, string>;
  in_city: boolean; last_bag: number | null; reader_available: boolean;
}
