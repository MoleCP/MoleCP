// `v-tip="'text'"`: fast styled tooltip (0.35 s) instead of the native `title` (≈1.5 s).
// One shared floating element; multi-line text with "\n". Empty text = no tooltip.
import type { Directive } from "vue";

const DELAY = 350;
let box: HTMLDivElement | null = null;
let timer: number | undefined;
const texts = new WeakMap<HTMLElement, string>();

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

function show(el: HTMLElement) {
  const text = texts.get(el);
  if (!text || !el.isConnected) return;
  const tip = element();
  tip.textContent = text;
  tip.style.display = "block";
  tip.style.left = "0px";
  tip.style.top = "0px";
  const r = el.getBoundingClientRect();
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
  timer = window.setTimeout(() => show(this), DELAY);
}

export const vTip: Directive<HTMLElement, string | null | undefined> = {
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
