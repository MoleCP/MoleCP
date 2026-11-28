// Right-click menus: `showContextMenu(event, items)`; rendered by ContextMenuHost (App.vue). Flat, no submenus.
import { shallowRef } from "vue";
import type { MenuItem } from "../components/ui/MenuButton.vue";

export const contextMenu = shallowRef<{ x: number; y: number; items: MenuItem[] } | null>(null);

export function showContextMenu(e: MouseEvent, items: MenuItem[]) {
  e.preventDefault();
  e.stopPropagation();
  if (!items.length) return;
  contextMenu.value = { x: e.clientX, y: e.clientY, items };
}
