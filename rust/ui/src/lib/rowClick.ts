// A click on the free area of a Connect row shows / hides its details (user, 2026-12-22) – never one on a control, one
// that closes an open menu, or the end of a text selection (the host name is selectable).
const CONTROLS = "button, a, input, select, textarea, label, [role=menu], [data-popover]";
let closedMenu = false;
window.addEventListener("mousedown", () => (closedMenu = document.querySelector("[role=menu], [data-popover]") !== null), true);

export function isFreeAreaClick(e: MouseEvent): boolean {
  if (closedMenu || e.button !== 0 || e.ctrlKey || e.detail > 1) return false;
  if (!(e.target instanceof Element) || e.target.closest(CONTROLS)) return false;
  return !window.getSelection()?.toString();
}
