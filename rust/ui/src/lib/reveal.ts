/** Scrolls a marked field into view and focuses it (a refused host key led to it – ADR 0050). */
export function reveal(el: HTMLElement | null): void {
  if (!el) return;
  el.scrollIntoView({ block: "center", behavior: "smooth" });
  el.focus({ preventScroll: true });
}
