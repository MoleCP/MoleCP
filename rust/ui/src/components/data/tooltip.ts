// Fast, styled tooltips: one floating element in <body>, 0.1 s delay, at once
// while another tooltip is visible (moving from cell to cell), hidden by clicks, keys, scrolling. Never takes focus.
// `v-dtip="'text'"` is the directive form (own name – the app's global `v-tip` belongs to the other UI part).
import { createApp, defineComponent, h, reactive, shallowRef, type Directive, type VNodeChild } from "vue";
import { dataApi, type ColumnKind, type ColumnMarks, type FormattedValue, type StructureColumn } from "../../lib/api-data";
import { enumValues, isEnumLike, keyColor, kindClass, kindOfType, jsonSegments, noteKind } from "./dataFormat";
import { shiftClick } from "../../lib/platform";
import { TIP_DELAY } from "../../lib/tip";
import "./data.css";

const state = reactive({
  visible: false,
  x: 0,
  y: 0,
  maxWidth: 520,
  render: null as null | (() => VNodeChild),
});
let currentKey: string | null = null;
let timer: number | undefined;
let mounted = false;

const TooltipHost = defineComponent({
  setup() {
    let el: HTMLElement | null = null;
    const place = () => {
      if (!el) return;
      const r = el.getBoundingClientRect();
      let left = state.x + 12;
      let top = state.y + 18;
      if (left + r.width > window.innerWidth - 6) left = Math.max(6, window.innerWidth - r.width - 6);
      if (top + r.height > window.innerHeight - 6) top = Math.max(6, state.y - r.height - 10);
      el.style.left = `${left}px`;
      el.style.top = `${top}px`;
    };
    return () =>
      state.visible && state.render
        ? h(
            "div",
            {
              class: "d-float d-tip",
              style: { maxWidth: `${state.maxWidth}px`, left: "-9999px", top: "0px" },
              ref: (r: unknown) => {
                el = r as HTMLElement | null;
                requestAnimationFrame(place);
              },
              onVnodeUpdated: () => requestAnimationFrame(place),
            },
            [state.render()],
          )
        : null;
  },
});

function ensureHost() {
  if (mounted || typeof document === "undefined") return;
  mounted = true;
  const div = document.createElement("div");
  document.body.appendChild(div);
  createApp(TooltipHost).mount(div);
  const hide = () => hideTip();
  window.addEventListener("mousedown", hide, true);
  window.addEventListener("keydown", hide, true);
  window.addEventListener("wheel", hide, { capture: true, passive: true });
  window.addEventListener("blur", hide);
}

/** Shows `render()` near (x, y) after the delay; the same key again does nothing. */
export function showTip(key: string, x: number, y: number, render: () => VNodeChild, maxWidth = 520): void {
  ensureHost();
  if (key === currentKey) return;
  currentKey = key;
  window.clearTimeout(timer);
  timer = window.setTimeout(
    () => {
      state.x = x;
      state.y = y;
      state.maxWidth = maxWidth;
      state.render = render;
      state.visible = true;
    },
    state.visible ? 30 : TIP_DELAY,
  );
}

export function hideTip(): void {
  window.clearTimeout(timer);
  currentKey = null;
  state.visible = false;
}

// MARK: Content

/** Help text: `code` set off, shortcuts (⌘…, ⇧…, Ctrl+…, Shift-click, F9, Esc, Return) grey. */
export function tipPlain(text: string): VNodeChild {
  const parts: VNodeChild[] = [];
  text.split("`").forEach((part, index) => {
    if (index % 2 === 1) {
      parts.push(h("code", part));
      return;
    }
    const re = /[⌘⇧⌥⌃]+[^\s)·,]*|\b(?:Ctrl|Alt|Shift)\+[^\s)·,]+|\bShift-click\b|\bF9\b|\bEsc\b|↑↓/g;
    let last = 0;
    for (const m of part.matchAll(re)) {
      if (m.index > last) parts.push(part.slice(last, m.index));
      parts.push(h("span", { class: "t-hint", style: "font-size: inherit" }, m[0]));
      last = m.index + m[0].length;
    }
    if (last < part.length) parts.push(part.slice(last));
  });
  return h("span", parts);
}

/** "name  type" – type colored by kind; ENUM/SET values listed. */
export function tipHeader(name: string, type: string | null | undefined): VNodeChild[] {
  const out: VNodeChild[] = [h("span", { class: "t-title" }, name)];
  if (!type) return out;
  const cls = `t-mono ${kindClass(kindOfType(type))}`;
  if (isEnumLike(type)) {
    const values = enumValues(type);
    out.push(h("span", { class: cls }, `   ${type.toLowerCase().startsWith("enum") ? type.slice(0, 4) : type.slice(0, 3)} · ${values.length} values`));
    const list: VNodeChild[] = ["\n"];
    values.slice(0, 40).forEach((value, index) => {
      if (index > 0) list.push(h("span", { class: "t-mono d-muted" }, index % 6 === 0 ? ",\n" : ", "));
      list.push(h("span", { class: "t-mono", style: "color: var(--d-string)" }, value));
    });
    if (values.length > 40) list.push(h("span", { class: "t-mono d-muted" }, `, … ${values.length - 40} more`));
    out.push(...list);
  } else {
    out.push(h("span", { class: cls }, `   ${type}`));
  }
  return out;
}

const MAX_LINES = 30;

/** Values up to this size are formatted for the tooltip (the engine's limit for the viewer is larger; the tooltip
 *  shows 30 lines anyway). */
const MAX_FORMAT = 200_000;

/** Shows the tooltip of a grid value. JSON / XML are formatted by the engine – the same `ValueFormatter` as the value
 *  viewer (keeps key order and numbers exactly) – and JSON gets the viewer's colors. */
export function showValueTip(key: string, x: number, y: number, column: string, type: string | null | undefined, kind: ColumnKind, value: string | null): void {
  if (key === currentKey) return;
  const formatted = shallowRef<FormattedValue | null>(null);
  if (value !== null && value.length <= MAX_FORMAT && /^\s*[[{<]/.test(value)) {
    dataApi
      .formatValue(value)
      .then((answer) => (formatted.value = answer))
      .catch(() => undefined);
  }
  showTip(key, x, y, () => tipValue(column, type, kind, value, formatted.value));
}

/** A grid value: header, the value (JSON formatted and colored, XML formatted), NULL grey, hint to open it. */
export function tipValue(column: string, type: string | null | undefined, kind: ColumnKind, value: string | null, formatted: FormattedValue | null = null): VNodeChild {
  const out = tipHeader(column, type);
  out.push("\n");
  if (value === null) {
    out.push(h("span", { class: "t-mono k-null" }, "NULL"));
    return h("div", out);
  }
  const format = formatted?.format === "json" || formatted?.format === "xml" ? formatted.format : null;
  let lines = (format && formatted ? formatted.text : value).split("\n");
  let cut = 0;
  if (lines.length > MAX_LINES) {
    cut = lines.length - MAX_LINES;
    lines = lines.slice(0, MAX_LINES);
  }
  let shown = lines.join("\n");
  if (shown.length > 3000) shown = shown.slice(0, 3000) + "…";
  if (format === "json") {
    // base color like the viewer (labelColor), keys/strings/numbers/keywords colored
    const parts = jsonSegments(shown).map((s) => (s.color ? h("span", { style: { color: s.color } }, s.text) : s.text));
    out.push(h("span", { class: "t-mono k-other" }, parts));
  } else {
    out.push(h("span", { class: `t-mono ${kindClass(kind)}` }, shown));
  }
  let hint = "Double-click to open";
  if (cut > 0) hint = `… ${cut} more lines – double-click to open`;
  hint += ` · ${value.length.toLocaleString("en-US")} characters`;
  out.push("\n", h("span", { class: "t-hint" }, hint));
  return h("div", out);
}

/** A column header: name and type, keys with their colors, sort help. */
export function tipColumn(name: string, type: string | null | undefined, mark: ColumnMarks | undefined, sortable: boolean): VNodeChild {
  const out = name ? tipHeader(name, type) : [];
  for (const note of mark?.notes ?? []) {
    const kind = noteKind(note);
    if (out.length) out.push("\n");
    out.push(h("span", { style: { color: kind ? keyColor(kind) : "var(--d-fk)" } }, kind ? "● " : "⛓ "), note);
  }
  if (sortable) out.push("\n", h("span", { class: "t-hint" }, `Click: sort (again: descending, third: off) · ${shiftClick()}: add to the sort`));
  return h("div", out);
}

/** Structure pane: everything about one column. */
export function tipStructureColumn(column: StructureColumn, mark: ColumnMarks | undefined): VNodeChild {
  const out = tipHeader(column.name, column.type);
  const row = (label: string, value: VNodeChild) => out.push("\n", h("span", { class: "d-muted" }, `${label}  `), value);
  row("Null", column.nullable ? "YES" : "NO");
  row("Default", column.defaultValue === null ? h("span", { class: "t-mono k-null" }, "NULL") : h("span", { class: `t-mono ${kindClass(kindOfType(column.type))}` }, column.defaultValue));
  if (column.collation) row("Collation", h("span", { class: "t-mono", style: column.collationDiffers ? "color: var(--d-warn)" : "" }, column.collation));
  if (column.extra) row("Extra", h("span", { style: "color: var(--d-keyword)" }, column.extra));
  if (column.comment) row("Comment", column.comment);
  if (mark?.notes.length) out.push("\n", tipColumn("", null, mark, false));
  return h("div", out);
}

// MARK: Directive

const texts = new WeakMap<HTMLElement, string>();

function enter(this: HTMLElement, event: MouseEvent) {
  const text = texts.get(this);
  if (text) showTip(`tip ${text}`, event.clientX, event.clientY, () => tipPlain(text), 360);
}
function leave() {
  hideTip();
}

export const vDtip: Directive<HTMLElement, string | null | undefined> = {
  mounted(el, binding) {
    texts.set(el, binding.value ?? "");
    el.addEventListener("mouseenter", enter);
    el.addEventListener("mouseleave", leave);
  },
  updated(el, binding) {
    texts.set(el, binding.value ?? "");
  },
  beforeUnmount(el) {
    el.removeEventListener("mouseenter", enter);
    el.removeEventListener("mouseleave", leave);
    hideTip();
  },
};
