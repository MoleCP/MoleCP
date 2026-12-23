// `v-tip="'text'"`: fast styled tooltip (0.1 s) instead of the native `title` (≈1.5 s).
// One shared floating element; multi-line text with "\n", or lines with a status dot and a grey detail (`TipLine`).
// Empty = no tooltip. It opens below the element, or below the surrounding `data-tip-anchor` (a tile's buttons stay
// visible).
import type { Directive } from "vue";

export interface TipLine {
  /** A bold line of its own (a connection's name); "" = a gap. */
  title?: string;
  /** Color class of `.dot` ("" = grey). */
  dot?: string;
  text?: string;
  detail?: string;
}
type Tip = string | TipLine[];

/** Also the Data tab's (`components/data/tooltip.ts`). */
export const TIP_DELAY = 100;
let box: HTMLDivElement | null = null;
let timer: number | undefined;
const texts = new WeakMap<HTMLElement, Tip>();

function element(): HTMLDivElement {
  if (!box) {
    box = document.createElement("div");
    box.className = "rich-tip";
    box.setAttribute("role", "tooltip");
    document.body.appendChild(box);
  }
  return box;
}

function hide() {
  window.clearTimeout(timer);
  if (box) box.style.display = "none";
}

function part(className: string, text = ""): HTMLElement {
  const el = document.createElement("span");
  el.className = className;
  el.textContent = text;
  return el;
}

function lineElement(l: TipLine): HTMLElement {
  if (l.title !== undefined) return part("tip-title", l.title);
  const row = part("tip-line");
  if (l.dot !== undefined) row.append(part(`dot ${l.dot}`));
  row.append(part("tip-text", l.text), part("tip-detail", l.detail));
  return row;
}

function show(el: HTMLElement) {
  const text = texts.get(el);
  if (!text?.length || !el.isConnected) return;
  const tip = element();
  if (typeof text === "string") tip.textContent = text;
  else tip.replaceChildren(...text.map(lineElement));
  tip.style.display = "block";
  tip.style.left = "0px";
  tip.style.top = "0px";
  const r = (el.closest("[data-tip-anchor]") ?? el).getBoundingClientRect();
  const t = tip.getBoundingClientRect();
  let left = r.left + r.width / 2 - t.width / 2;
  left = Math.max(6, Math.min(left, window.innerWidth - t.width - 6));
  let top = r.bottom + 6;
  if (top + t.height > window.innerHeight - 4) top = r.top - t.height - 6;
  tip.style.left = `${Math.round(left)}px`;
  tip.style.top = `${Math.round(Math.max(4, top))}px`;
}

function enter(this: HTMLElement) {
  window.clearTimeout(timer);
  timer = window.setTimeout(() => show(this), TIP_DELAY);
}

export const vTip: Directive<HTMLElement, Tip | null | undefined> = {
  mounted(el, binding) {
    texts.set(el, binding.value ?? "");
    el.addEventListener("mouseenter", enter);
    el.addEventListener("mouseleave", hide);
    el.addEventListener("mousedown", hide);
  },
  updated(el, binding) {
    texts.set(el, binding.value ?? "");
  },
  beforeUnmount(el) {
    el.removeEventListener("mouseenter", enter);
    el.removeEventListener("mouseleave", hide);
    el.removeEventListener("mousedown", hide);
    hide();
  },
};

window.addEventListener("scroll", hide, true);
window.addEventListener("blur", hide);
