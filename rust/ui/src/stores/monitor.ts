// Monitor (ADR 0058): the checks' state for the Monitor tab and the panel line. Loaded once per window, then
// followed through the "monitor" event (a check ran or changed).
import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { api, type MonitorLevel, type MonitorState, type MonitorView } from "../lib/api";
import { onDataEvent } from "../lib/api-data";

/** Severity order of the states (the list sorts and the panel shows the worst). */
export const STATE_ORDER: MonitorState[] = ["blocker", "failure", "warning", "notice", "ok", "login", "locked", "waiting", "broken", "pending", "paused"];
export const LEVELS: Exclude<MonitorLevel, "ok">[] = ["notice", "warning", "failure", "blocker"];

export const useMonitor = defineStore("monitor", () => {
  const view = ref<MonitorView | null>(null);
  const error = ref<string | null>(null);
  let started = false;

  async function load() {
    try {
      view.value = await api.monitorState();
      error.value = null;
    } catch (e) {
      error.value = String(e);
    }
  }
  function start() {
    if (started) return;
    started = true;
    onDataEvent("monitor", (v) => {
      view.value = v;
    });
    void load();
  }

  const checks = computed(() => view.value?.checks ?? []);
  /** Active checks, those OK, and the worst level of the others (panel: "Monitor 3/5"). */
  const summary = computed(() => {
    const active = checks.value.filter((c) => c.active);
    const ok = active.filter((c) => c.state === "ok").length;
    const worst = STATE_ORDER.find((s) => s !== "ok" && active.some((c) => c.state === s)) ?? null;
    return { total: active.length, ok, worst };
  });

  /** Runs a command and keeps its error for the toast line; the event brings the new state. */
  async function run(action: () => Promise<unknown>) {
    try {
      await action();
      error.value = null;
    } catch (e) {
      error.value = String(e);
    }
  }

  return { view, error, checks, summary, start, load, run };
});
