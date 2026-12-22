// Dragging a module onto a favorite (ADR 0073): from its chip or button on the Connect page to a tile (two drop zones:
// connect only / connect + its window), to "New favorite", or into the list of the favorite being edited. Pointer
// events like `dragSort.ts` – no HTML5 drag, which Tauri and WebView2 take over. A press without movement stays a click.
//
// Targets are found by attribute: `data-fav-tile="<group>"` (tile with its zones), `data-fav-zone="plain|open"` inside
// it, `data-fav-new`, `data-fav-list="<group>"` with `[data-sort-row]` cards.
import { shallowRef } from "vue";
import type { IconName } from "../components/ui/Icon.vue";
import { addToFavorite, newFavorite } from "./favoriteEdit";
import type { WindowKind } from "./favorites";

export interface FavItem {
  entry: string;
  server: string;
  label: string;
  icon: IconName;
  meta?: string;
  window: WindowKind | null;
  always: boolean;
}

export type FavTarget =
  | { kind: "tile"; group: string; open: boolean }
  | { kind: "new" }
  | { kind: "list"; group: string; index: number };

export interface FavDrag {
  item: FavItem;
  x: number;
  y: number;
  target: FavTarget | null;
}
export const favDrag = shallowRef<FavDrag | null>(null);

const START = 5;

function targetAt(x: number, y: number): FavTarget | null {
  const el = document.elementFromPoint(x, y);
  const tile = el?.closest("[data-fav-tile]")?.getAttribute("data-fav-tile");
  if (tile) return { kind: "tile", group: tile, open: el?.closest("[data-fav-zone]")?.getAttribute("data-fav-zone") === "open" };
  if (el?.closest("[data-fav-new]")) return { kind: "new" };
  const list = el?.closest("[data-fav-list]");
  const group = list?.getAttribute("data-fav-list");
  if (!list || !group) return null;
  const cards = [...list.querySelectorAll("[data-sort-row]")].map((c) => c.getBoundingClientRect());
  return { kind: "list", group, index: cards.filter((r) => r.top + r.height / 2 < y).length };
}

function drop(item: FavItem, target: FavTarget) {
  if (target.kind === "tile") void addToFavorite(target.group, item, { open: target.open });
  else if (target.kind === "new") void newFavorite(item);
  // the card says what opens and can be changed right there
  else void addToFavorite(target.group, item, { open: item.window !== null, index: target.index });
}

/** `@pointerdown` of anything that stands for a module. */
export function dragFavorite(e: PointerEvent, item: FavItem | undefined): void {
  if (e.button !== 0 || !item) return;
  const source = e.currentTarget as HTMLElement;
  const { clientX, clientY, pointerId } = e;
  const move = (ev: PointerEvent) => {
    if (ev.pointerId !== pointerId) return;
    if (!favDrag.value) {
      if (Math.hypot(ev.clientX - clientX, ev.clientY - clientY) < START) return;
      source.setPointerCapture(pointerId);
      document.body.classList.add("fav-dragging");
    }
    favDrag.value = { item, x: ev.clientX, y: ev.clientY, target: targetAt(ev.clientX, ev.clientY) };
  };
  const stop = () => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", stop);
    window.removeEventListener("keydown", key, true);
    document.body.classList.remove("fav-dragging");
    favDrag.value = null;
  };
  const up = (ev: PointerEvent) => {
    if (ev.pointerId !== pointerId) return;
    const d = favDrag.value;
    stop();
    if (!d) return;
    swallowClick();
    if (d.target) drop(d.item, d.target);
  };
  const key = (ev: KeyboardEvent) => {
    if (ev.key !== "Escape" || !favDrag.value) return;
    ev.stopPropagation();
    // the button is still down: its release would click the chip
    window.addEventListener("pointerup", swallowClick, { once: true });
    stop();
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", stop);
  window.addEventListener("keydown", key, true);
}

/** The click the browser sends after a drag must not connect the chip it started on. */
export function swallowClick(): void {
  const eat = (e: MouseEvent) => {
    e.stopPropagation();
    e.preventDefault();
  };
  window.addEventListener("click", eat, { capture: true, once: true });
  window.setTimeout(() => window.removeEventListener("click", eat, true), 0);
}
