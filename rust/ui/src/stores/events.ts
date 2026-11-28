// One engine event subscription per window; stores register callbacks here.
import { api, onEngineEvent, type EngineEvent } from "../lib/api";

type Handler = (e: EngineEvent) => void;
const handlers = new Set<Handler>();
let started = false;

export function onEvent(handler: Handler): () => void {
  handlers.add(handler);
  if (!started) {
    started = true;
    void onEngineEvent((e) => handlers.forEach((h) => h(e)));
  }
  return () => handlers.delete(handler);
}

/** Calls `fn` at most every `ms` (trailing call guaranteed) – events can come in bursts (≤ 10/s per sender). */
export function throttle(fn: () => void, ms: number): () => void {
  let timer: number | undefined;
  let last = 0;
  return () => {
    if (timer !== undefined) return;
    const wait = Math.max(0, last + ms - Date.now());
    timer = window.setTimeout(() => {
      timer = undefined;
      last = Date.now();
      fn();
    }, wait);
  };
}

export { api };
