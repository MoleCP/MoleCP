// Settings (applied immediately via settings_patch) + derived status; UI-only state lives in `settings.ui`.
import { defineStore } from "pinia";
import { ref } from "vue";
import { api, type PathField, type Settings, type SettingsStatus, type UiState } from "../lib/api";
import { onEvent, throttle } from "./events";

export const useSettings = defineStore("settings", () => {
  const settings = ref<Settings | null>(null);
  const status = ref<SettingsStatus | null>(null);
  const error = ref<string | null>(null);

  async function load() {
    try {
      const [s, st] = await Promise.all([api.settingsGet(), api.settingsStatus()]);
      settings.value = s;
      status.value = st;
    } catch (e) {
      error.value = String(e);
    }
  }
  const reload = throttle(() => void load(), 250);
  let started = false;
  function start() {
    if (started) return;
    started = true;
    void load();
    onEvent((e) => {
      if (e.kind === "stateChanged") reload();
    });
    window.addEventListener("focus", reload);
  }

  async function patch(p: Partial<Settings>) {
    if (settings.value) Object.assign(settings.value, p); // optimistic: the field shows the typed value at once
    try {
      settings.value = await api.settingsPatch(p);
      status.value = await api.settingsStatus();
    } catch (e) {
      error.value = String(e);
    }
  }

  async function choosePath(field: PathField) {
    try {
      settings.value = await api.settingsChoosePath(field);
      status.value = await api.settingsStatus();
    } catch (e) {
      error.value = String(e);
    }
  }

  function ui<K extends keyof UiState>(key: K): UiState[K] | undefined {
    return settings.value?.ui[key] as UiState[K] | undefined;
  }
  function setUi<K extends keyof UiState>(key: K, value: UiState[K]) {
    if (settings.value) settings.value.ui = { ...settings.value.ui, [key]: value };
    void api.settingsPatch({ ui: { [key]: value } }).catch(() => undefined);
  }

  return { settings, status, error, start, load, patch, choosePath, ui, setUi };
});
