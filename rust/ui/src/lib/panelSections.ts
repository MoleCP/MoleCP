// Sections of the menu bar panel (ADR 0071 addendum 2026-12-21): the user folds them and sorts them by dragging their
// title – both remembered in the settings (`ui.panelSectionOrder`, `ui.panelSectionsFolded`). The search results are
// no section: they replace the list while a search runs.
import { moved } from "./dragSort";

export type PanelSection = "attention" | "monitor" | "ai" | "recent" | "favorites" | "active" | "connections";

export const PANEL_SECTIONS: readonly PanelSection[] = ["attention", "monitor", "ai", "recent", "favorites", "active", "connections"];

const known = (id: string): id is PanelSection => (PANEL_SECTIONS as readonly string[]).includes(id);

/** The saved order as a complete list: unknown and repeated ids are dropped (the file is edited by newer / older
 *  builds too), a section the saved order lacks goes behind the section it follows by default – a section added by a
 *  later build lands where it belongs instead of at the end. */
export function sectionOrder(saved: readonly string[] | undefined): PanelSection[] {
  const order: PanelSection[] = [];
  for (const id of saved ?? []) if (known(id) && !order.includes(id)) order.push(id);
  PANEL_SECTIONS.forEach((id, i) => {
    if (order.includes(id)) return;
    const before = PANEL_SECTIONS.slice(0, i).reverse().find((p) => order.includes(p));
    order.splice(before ? order.indexOf(before) + 1 : 0, 0, id);
  });
  return order;
}

/** A drag among the shown sections (`from` / `to` index into `shown`) applied to the whole order: the sections that
 *  are hidden right now (nothing to show) keep their place relative to their neighbours. */
export function reorderShown(order: readonly PanelSection[], shown: readonly PanelSection[], from: number, to: number): PanelSection[] {
  const id = shown[from];
  if (id === undefined || from === to) return [...order];
  const next = moved(shown, from, to);
  const at = next.indexOf(id);
  const rest = order.filter((s) => s !== id);
  const after = next[at + 1];
  if (after !== undefined) {
    rest.splice(rest.indexOf(after), 0, id);
    return rest;
  }
  const before = next[at - 1];
  rest.splice(before !== undefined ? rest.indexOf(before) + 1 : rest.length, 0, id);
  return rest;
}

export const SECTION_TITLE: Record<PanelSection, string> = {
  attention: "Attention",
  monitor: "Monitor",
  ai: "AI Assistants · running",
  recent: "Recent",
  favorites: "Favorites",
  active: "Running now",
  connections: "Connections",
};
