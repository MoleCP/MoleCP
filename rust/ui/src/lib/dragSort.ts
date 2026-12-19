// Sorting by drag and drop (user, 2026-12-11): favorites groups, Monitor checks, connections in a group. Pointer
// events instead of HTML5 drag and drop – the web view's native drag goes through the OS (Tauri's file drop handling,
// WebView2 on Windows swallows it), a pointer drag stays inside the page on every OS. The handle is a button: ↑ / ↓
// move the row by one step from the keyboard.
//
// Rows of one list carry `data-sort-row` and sit inside one element with `data-sort-list`; the handle calls `start`
// with its row index. The caller gets the new order as (from, to) – `to` is the final index of the moved row.
// Optional drop targets outside the list (a Monitor check onto a folder line, user 2026-12-19): while the pointer is
// over one, the row is not sorted – releasing it there hands (target, from) to the caller instead.
import { ref } from "vue";

export interface DragState {
  from: number;
  to: number;
  /** The drop target under the pointer (`DropTargets.at`), if any – then `to` stays `from`. */
  target?: string;
}

export interface DropTargets {
  /** The target under the pointer, or null to sort as usual. */
  at: (x: number, y: number) => string | null;
  drop: (target: string, from: number) => void;
}

/** `ids` → the list with the item at `from` moved to final index `to`. */
export function moved<T>(list: readonly T[], from: number, to: number): T[] {
  const next = [...list];
  const [item] = next.splice(from, 1);
  if (item === undefined) return next;
  next.splice(Math.max(0, Math.min(to, next.length)), 0, item);
  return next;
}

export function useDragSort(drop: (from: number, to: number) => void, targets?: DropTargets) {
  /** The row being moved and where it would land – for the insertion line (`lineBefore` / `lineAfter`). */
  const state = ref<DragState | null>(null);
  let mids: number[] = [];
  let startY = 0;
  let moving = false;

  function rowsOf(handle: Element): HTMLElement[] {
    const list = handle.closest("[data-sort-list]");
    return list ? [...list.querySelectorAll<HTMLElement>("[data-sort-row]")].filter((r) => r.closest("[data-sort-list]") === list) : [];
  }

  /** `reorder: false` – the row may only go onto a drop target (its list cannot be sorted right now). */
  function start(e: PointerEvent, index: number, reorder = true) {
    if (e.button !== 0) return;
    const handle = e.currentTarget as HTMLElement;
    mids = reorder
      ? rowsOf(handle).map((r) => {
          const b = r.getBoundingClientRect();
          return b.top + b.height / 2;
        })
      : [];
    if (mids.length < 2 && !targets) return;
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    startY = e.clientY;
    moving = false;
    state.value = { from: index, to: index };
    const move = (ev: PointerEvent) => {
      if (!state.value) return;
      if (!moving && Math.abs(ev.clientY - startY) < 4) return;
      moving = true;
      const target = targets?.at(ev.clientX, ev.clientY) ?? null;
      if (target !== null) {
        state.value = { from: index, to: index, target };
        return;
      }
      // final index = how many other rows lie above the pointer
      const to = mids.length < 2 ? index : mids.filter((m, i) => i !== index && m < ev.clientY).length;
      state.value = { from: index, to };
    };
    const end = (ev: PointerEvent) => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", end);
      handle.removeEventListener("pointercancel", end);
      window.removeEventListener("keydown", cancel);
      const s = state.value;
      state.value = null;
      if (ev.type !== "pointerup" || !s || !moving) return;
      if (s.target !== undefined) targets?.drop(s.target, s.from);
      else if (s.to !== s.from) drop(s.from, s.to);
    };
    const cancel = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape") return;
      moving = false;
      handle.releasePointerCapture(e.pointerId);
      state.value = null;
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", end);
    handle.addEventListener("pointercancel", end);
    window.addEventListener("keydown", cancel);
  }

  /** ↑ / ↓ on the handle: one step. */
  function key(e: KeyboardEvent, index: number, count: number) {
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    const to = index + (e.key === "ArrowUp" ? -1 : 1);
    if (to >= 0 && to < count) drop(index, to);
  }

  /** The insertion line above / below a row while dragging. */
  function lineBefore(index: number): boolean {
    const s = state.value;
    return !!s && s.to !== s.from && s.to < s.from && s.to === index;
  }
  function lineAfter(index: number): boolean {
    const s = state.value;
    return !!s && s.to !== s.from && s.to > s.from && s.to === index;
  }

  return { state, start, key, lineBefore, lineAfter };
}
