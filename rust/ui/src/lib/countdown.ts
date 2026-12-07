// Countdown to a time the backend sends as unix seconds (e.g. the next automatic mount attempt). The backend sends
// the target once; the seconds tick here – a timer runs only while a target is set, so a waiting row causes no event
// flood and no re-render when idle.
import { computed, onBeforeUnmount, ref, watch, type ComputedRef } from "vue";

/** Whole seconds until `at()` (unix seconds), never below 0; `null` while there is no target. */
export function useSecondsUntil(at: () => number | null | undefined): ComputedRef<number | null> {
  const now = ref(Date.now());
  let timer: ReturnType<typeof setInterval> | null = null;
  const stop = () => {
    if (timer !== null) clearInterval(timer);
    timer = null;
  };
  watch(
    at,
    (target) => {
      stop();
      now.value = Date.now();
      if (target !== null && target !== undefined) timer = setInterval(() => (now.value = Date.now()), 1000);
    },
    { immediate: true },
  );
  onBeforeUnmount(stop);
  return computed(() => {
    const target = at();
    if (target === null || target === undefined) return null;
    return Math.max(0, Math.ceil(target - now.value / 1000));
  });
}

/** "… in 7 s" / "… in 2:05" after a status text; the text alone without a countdown. */
export function withCountdown(message: string, seconds: number | null): string {
  if (seconds === null) return message;
  if (seconds === 0) return `${message} now…`;
  const text = seconds >= 60 ? `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}` : `${seconds} s`;
  return `${message} in ${text}`;
}
