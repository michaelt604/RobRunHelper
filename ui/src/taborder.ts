// Tab order: the tabs can be dragged (or moved with Alt+Left/Right) into any order,
// and the order is remembered in this window's local storage.

const KEY = "tab-order";
/// How far the pointer must travel before a press becomes a drag instead of a click.
const SLOP = 6;

/// The saved order applied to `defaults`. Names no longer offered are dropped, and a
/// tab added by a newer version goes after the tab it follows by default.
export function orderTabs<T extends string>(defaults: readonly T[], saved: unknown): T[] {
  const known = Array.isArray(saved) ? saved.filter((s): s is T => defaults.includes(s as T)) : [];
  const out = [...new Set(known)];
  defaults.forEach((t, i) => {
    if (out.includes(t)) return;
    const prev = i > 0 ? out.indexOf(defaults[i - 1]) : -1;
    out.splice(prev + 1, 0, t);
  });
  return out;
}

export function loadOrder<T extends string>(defaults: readonly T[]): T[] {
  let saved: unknown = null;
  try { saved = JSON.parse(localStorage.getItem(KEY) ?? "null"); } catch { /* fall back to the default order */ }
  return orderTabs(defaults, saved);
}

function saveOrder(order: string[]) {
  try { localStorage.setItem(KEY, JSON.stringify(order)); } catch { /* the order just lasts until the window closes */ }
}

let dragging = false;
/// True while a tab is being dragged, so the tab bar is not rebuilt under the pointer.
export const isDragging = () => dragging;

/// Makes the buttons inside `nav` reorderable. `onChange` gets the new order of their `data-k` names.
export function enableTabDrag(nav: HTMLElement, onChange: (order: string[]) => void) {
  const tabs = () => [...nav.querySelectorAll<HTMLElement>("button[data-k]")];
  const commit = () => { const o = tabs().map((b) => b.dataset.k!); saveOrder(o); onChange(o); };

  nav.addEventListener("pointerdown", (down) => {
    const el = (down.target as HTMLElement).closest<HTMLElement>("button[data-k]");
    if (!el || down.button !== 0) return;
    const r = el.getBoundingClientRect();
    const gx = down.clientX - r.left, gy = down.clientY - r.top;

    const place = (e: PointerEvent) => {
      el.style.transform = "";
      const base = el.getBoundingClientRect(), box = nav.getBoundingClientRect();
      const x = Math.min(Math.max(e.clientX - gx, box.left), box.right - base.width);
      const y = Math.min(Math.max(e.clientY - gy, box.top), box.bottom - base.height);
      el.style.transform = `translate(${x - base.left}px, ${y - base.top}px)`;
    };

    const move = (e: PointerEvent) => {
      if (!dragging) {
        if (Math.hypot(e.clientX - down.clientX, e.clientY - down.clientY) < SLOP) return;
        dragging = true;
        el.setPointerCapture(down.pointerId);
        el.classList.add("dragging");
        nav.classList.add("sorting");
      }
      place(e);
      // Step past a neighbour once the middle of the dragged tab crosses the neighbour's middle.
      const d = el.getBoundingClientRect(), cx = d.left + d.width / 2, cy = d.top + d.height / 2;
      for (const other of tabs()) {
        if (other === el) continue;
        const o = other.getBoundingClientRect();
        if (cx < o.left || cx > o.right || cy < o.top || cy > o.bottom) continue;
        const after = !!(el.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING);
        const sameRow = el.offsetTop === other.offsetTop;
        const mid = o.left + o.width / 2;
        if (sameRow && (after ? cx < mid : cx > mid)) continue;
        nav.insertBefore(el, after ? other.nextSibling : other);
        // Moving the button in the page drops the pointer capture.
        el.setPointerCapture(down.pointerId);
        place(e);
        break;
      }
    };

    const end = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
      if (!dragging) return;
      el.style.transform = "";
      el.classList.remove("dragging");
      nav.classList.remove("sorting");
      // The release would otherwise count as a click on the tab.
      const swallow = (c: Event) => { c.stopPropagation(); c.preventDefault(); };
      window.addEventListener("click", swallow, { capture: true, once: true });
      setTimeout(() => { window.removeEventListener("click", swallow, true); dragging = false; commit(); });
    };

    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
  });

  nav.addEventListener("keydown", (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("button[data-k]");
    if (!el || !e.altKey || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
    e.preventDefault();
    const all = tabs(), i = all.indexOf(el), j = i + (e.key === "ArrowLeft" ? -1 : 1);
    if (j < 0 || j >= all.length) return;
    const name = el.dataset.k!;
    nav.insertBefore(el, e.key === "ArrowLeft" ? all[j] : all[j].nextSibling);
    commit();
    nav.querySelector<HTMLElement>(`button[data-k="${CSS.escape(name)}"]`)?.focus();
  });
}
