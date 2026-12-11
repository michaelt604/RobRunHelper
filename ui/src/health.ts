import { invoke } from "@tauri-apps/api/core";
import type { Problem, Snapshot } from "./types";

// The Status card on the Settings page: what keeps the app from working on this PC, and
// "Report a problem". A badge next to the game status in the header counts the warnings.

/// What the user has typed into the report box, kept across redraws.
let note = "";
/// The report file saved last, so the issue page can ask for it.
let saved: string | null = null;
let reportMsg = "";

const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);

const row = (p: Problem) => `<div class="problem ${p.level}">
  <div class="hd">${esc(p.title)}</div>
  <div class="muted">${esc(p.fix)}</div>
</div>`;

export function statusCard(snap: Snapshot): string {
  const problems = snap.problems ?? [];
  return `<section class="card" id="status">
    <h2>Status</h2>
    ${problems.length ? problems.map(row).join("") : '<div class="muted">No problems found.</div>'}
    <div class="report">
      <div class="hd">Report a problem</div>
      <textarea data-c="report-note" rows="3" maxlength="2000" placeholder="What went wrong?">${esc(note)}</textarea>
      <div class="wrap">
        <button class="btn primary" data-a="report-save">Save report</button>
        <button class="btn" data-a="report-issue">Post on GitHub</button>
      </div>
      <div class="muted">${esc(reportMsg)}</div>
    </div>
  </section>`;
}

/// The header badge: the number of warnings, hidden when there are none.
export function updateBadge(el: HTMLElement, snap: Snapshot) {
  const n = (snap.problems ?? []).filter((p) => p.level === "warn").length;
  el.hidden = n === 0;
  el.textContent = n === 1 ? "1 problem" : `${n} problems`;
}

export function onNoteInput(value: string) {
  note = value;
}

export async function saveReport(redraw: () => void) {
  reportMsg = "Saving…";
  redraw();
  try {
    saved = await invoke<string>("report_save", { note });
    reportMsg = `Saved ${saved} to Downloads. Send it to whoever is helping, or post it on GitHub.`;
  } catch (e) {
    reportMsg = String(e);
  }
  redraw();
}

export async function postIssue(redraw: () => void) {
  try {
    await invoke("report_issue", { note, file: saved });
    reportMsg = saved ? `Drag ${saved} from Downloads into the GitHub page.` : "Opened GitHub. Save a report too, so the log can be attached.";
  } catch (e) {
    reportMsg = String(e);
  }
  redraw();
}
