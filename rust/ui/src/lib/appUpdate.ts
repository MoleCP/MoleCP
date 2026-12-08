// Update check (ADR 0057): one shared state per window – Settings → General and the panel header read it.
import { ref } from "vue";
import { api, type UpdateView } from "./api";
import { onDataEvent } from "./api-data";

export const appUpdate = ref<UpdateView | null>(null);
let started = false;

/** Loads the state once and follows the "app-update" event for the window's lifetime. */
export function useAppUpdate() {
  if (!started) {
    started = true;
    onDataEvent("app-update", (view) => {
      appUpdate.value = view;
    });
    void api
      .updateState()
      .then((view) => {
        appUpdate.value = view;
      })
      .catch(() => undefined);
  }
  return appUpdate;
}

/** Reads the state again (the setting changed – the backend's event may come before or after the patch). */
export function reloadAppUpdate() {
  void api
    .updateState()
    .then((view) => {
      appUpdate.value = view;
    })
    .catch(() => undefined);
}
