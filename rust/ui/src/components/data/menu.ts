// Context / pull-down menus of the Data and MCP tabs: one floating menu in <body>: ↑/↓ choose,
// Return runs, Esc / click outside / scrolling closes. A pull-down always opens below its button (long server lists stay visible).
import { createApp, defineComponent, h, nextTick, reactive, type VNodeChild } from "vue";
import DIcon from "./DIcon.vue";
import "./data.css";

export type MenuItem =
  | { separator: true }
  | { header: string }
  | {
      label: string;
      action?: () => void;
      disabled?: boolean;
      checked?: boolean;
      hint?: string;
      icon?: () => VNodeChild;
      tip?: string;
    };

const state = reactive({
  open: false,
  x: 0,
  y: 0,
  minWidth: 0,
  items: [] as MenuItem[],
  active: -1,
});
let mounted = false;
let onClose: (() => void) | null = null;
let menuElement: HTMLElement | null = null;

function selectable(item: MenuItem | undefined): boolean {
  return !!item && "label" in item && !item.disabled && !!item.action;
}

function run(index: number) {
  const item = state.items[index];
  if (!item || !("label" in item) || item.disabled || !item.action) return;
  const action = item.action;
  closeMenu();
  action();
}

const MenuHost = defineComponent({
  setup() {
    let el: HTMLElement | null = null;
    const place = () => {
      if (!el) return;
      const r = el.getBoundingClientRect();
      let left = state.x;
      let top = state.y;
      if (left + r.width > window.innerWidth - 4) left = Math.max(4, window.innerWidth - r.width - 4);
      if (top + r.height > window.innerHeight - 4) top = Math.max(4, window.innerHeight - r.height - 4);
      el.style.left = `${left}px`;
      el.style.top = `${top}px`;
      el.focus({ preventScroll: true });
    };
    const key = (event: KeyboardEvent) => {
      event.stopPropagation();
      if (event.key === "Escape") {
        event.preventDefault();
        closeMenu();
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const step = event.key === "ArrowDown" ? 1 : -1;
        let i = state.active;
        for (let n = 0; n < state.items.length; n++) {
          i = (i + step + state.items.length) % state.items.length;
          if (selectable(state.items[i])) break;
        }
        state.active = i;
      } else if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        run(state.active);
      }
    };
    return () =>
      state.open
        ? h(
            "div",
            {
              class: "d-float d-menu",
              tabindex: -1,
              style: { left: "-9999px", top: "0px", minWidth: state.minWidth ? `${state.minWidth}px` : undefined },
              ref: (r: unknown) => {
                el = r as HTMLElement | null;
                menuElement = el;
                if (el) void nextTick(place);
              },
              onKeydown: key,
              onMousedown: (e: MouseEvent) => e.stopPropagation(),
              onContextmenu: (e: MouseEvent) => e.preventDefault(),
            },
            state.items.map((item, index, all) => {
              if ("separator" in item) return h("div", { class: "d-menu-sep", key: `s${index}` });
              if ("header" in item) return h("div", { class: "d-menu-header", key: `h${index}` }, item.header);
              const disabled = item.disabled || !item.action;
              return h(
                "div",
                {
                  key: index,
                  class: ["d-menu-item", { "m-active": index === state.active, "m-disabled": disabled, "m-nocheck": !marks(all).check }],
                  title: item.tip,
                  onMouseenter: () => (state.active = index),
                  onMouseleave: () => (state.active = -1),
                  onClick: () => run(index),
                },
                [
                  // the check column only where an item can be ticked; items without an icon keep the icon's
                  // place when others have one (labels stay in line)
                  marks(all).check ? h("span", { class: "m-check" }, item.checked ? "✓" : "") : null,
                  item.icon ? item.icon() : marks(all).icons ? h("span", { class: "m-icon-space" }) : null,
                  h("span", { class: "m-label" }, item.label),
                  item.hint ? h("span", { class: "m-hint" }, item.hint) : null,
                ],
              );
            }),
          )
        : null;
  },
});

function ensureHost() {
  if (mounted || typeof document === "undefined") return;
  mounted = true;
  const div = document.createElement("div");
  document.body.appendChild(div);
  createApp(MenuHost).mount(div);
  window.addEventListener("mousedown", () => state.open && closeMenu());
  window.addEventListener("blur", () => state.open && closeMenu());
  window.addEventListener("resize", () => state.open && closeMenu());
  window.addEventListener(
    "scroll",
    (event) => {
      if (state.open && !(event.target instanceof Node && menuElement?.contains(event.target))) closeMenu();
    },
    true,
  );
}

/** Opens a menu at the mouse position (context menu). */
/** Which columns a menu needs: a check column (some item has `checked`) and an icon column (some item has an icon). */
function marks(items: MenuItem[]): { check: boolean; icons: boolean } {
  let check = false;
  let icons = false;
  for (const item of items) {
    if ("label" in item) {
      check ||= item.checked !== undefined;
      icons ||= item.icon !== undefined;
    }
  }
  return { check: check || !icons, icons };
}

/** A menu item's icon from the Data tab's set (user 2026-12-17: icons make context menus quicker to read). */
export function menuIcon(name: string): () => VNodeChild {
  return () => h(DIcon, { name, size: 13, class: "m-icon" });
}

export function openMenu(x: number, y: number, items: MenuItem[], close?: () => void): void {
  ensureHost();
  onClose?.();
  onClose = close ?? null;
  state.items = items;
  state.x = x;
  state.y = y;
  state.minWidth = 0;
  state.active = -1;
  state.open = true;
}

/** Opens a menu right below `anchor`, at least as wide (pull-down button). */
export function openMenuBelow(anchor: HTMLElement, items: MenuItem[], close?: () => void): void {
  const r = anchor.getBoundingClientRect();
  openMenu(r.left, r.bottom + 3, items, close);
  state.minWidth = r.width;
}

export function closeMenu(): void {
  state.open = false;
  const done = onClose;
  onClose = null;
  done?.();
}

export function menuOpen(): boolean {
  return state.open;
}
