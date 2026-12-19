<script setup lang="ts">
// The menu bar panel's global shortcut (ADR 0071): "Record" listens for one key combination in this field only (no
// global key handler) and saves it as a Tauri accelerator; Rust checks and registers it.
import { computed, nextTick, ref } from "vue";
import { api } from "../../lib/api";
import { isMac } from "../../lib/platform";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";

const st = useSettings();
const current = computed(() => st.settings?.panel?.hotkey ?? "");
const recording = ref(false);
const error = ref<string | null>(null);
const field = ref<HTMLButtonElement | null>(null);

/** "Alt+CommandOrControl+KeyM" → "⌥⌘M" (macOS) / "Alt+Ctrl+M". */
function pretty(accelerator: string): string {
  const mac = isMac();
  const names: Record<string, string> = mac
    ? { commandorcontrol: "⌘", command: "⌘", cmd: "⌘", super: "⌘", control: "⌃", ctrl: "⌃", alt: "⌥", option: "⌥", shift: "⇧" }
    : { commandorcontrol: "Ctrl", control: "Ctrl", ctrl: "Ctrl", command: "Super", super: "Super", alt: "Alt", shift: "Shift" };
  const parts = accelerator.split("+").map((p) => {
    const name = names[p.toLowerCase()];
    if (name) return name;
    return p.replace(/^Key(?=[A-Z]$)/, "").replace(/^Digit(?=\d$)/, "").replace(/^Arrow/, "");
  });
  return parts.join(mac ? "" : "+");
}

async function record() {
  error.value = null;
  recording.value = true;
  await nextTick();
  field.value?.focus();
}
async function save(text: string) {
  recording.value = false;
  error.value = null;
  const panel = st.settings?.panel;
  if (!panel) return;
  try {
    // not st.patch: a refused shortcut must not show as saved for a moment
    st.settings = await api.settingsPatch({ panel: { ...panel, hotkey: text } });
  } catch (e) {
    error.value = String(e);
  }
}
const MODIFIER_CODES = new Set(["MetaLeft", "MetaRight", "ControlLeft", "ControlRight", "AltLeft", "AltRight", "ShiftLeft", "ShiftRight", "CapsLock", "Fn"]);
function onKey(e: KeyboardEvent) {
  if (!recording.value) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.code === "Escape" && !e.metaKey && !e.ctrlKey && !e.altKey) {
    recording.value = false;
    return;
  }
  if (MODIFIER_CODES.has(e.code)) return; // wait for the key itself
  const mods: string[] = [];
  if (isMac()) {
    if (e.ctrlKey) mods.push("Control");
    if (e.altKey) mods.push("Alt");
    if (e.shiftKey) mods.push("Shift");
    if (e.metaKey) mods.push("Command");
  } else {
    if (e.ctrlKey) mods.push("Ctrl");
    if (e.altKey) mods.push("Alt");
    if (e.shiftKey) mods.push("Shift");
    if (e.metaKey) mods.push("Super");
  }
  void save([...mods, e.code].join("+"));
}
</script>

<template>
  <div class="row">
    <button
      ref="field"
      class="btn hotkey"
      :class="{ recording }"
      :aria-label="recording ? 'Press the shortcut – Escape cancels' : 'Record a shortcut'"
      @click="recording ? (recording = false) : record()"
      @keydown="onKey"
      @blur="recording = false"
    >
      <Icon name="key" />
      <span v-if="recording">Press the keys…</span>
      <span v-else-if="current" class="keys">{{ pretty(current) }}</span>
      <span v-else>Record Shortcut…</span>
    </button>
    <button v-if="current && !recording" class="link" @click="save('')">Remove</button>
    <span v-if="recording" class="muted">Escape cancels</span>
  </div>
  <span v-if="error" class="red">{{ error }}</span>
</template>

<style scoped>
.hotkey { min-width: 130px; display: inline-flex; align-items: center; gap: 6px; }
.hotkey.recording { box-shadow: 0 0 0 2px var(--accent); }
.keys { font-variant-numeric: tabular-nums; letter-spacing: 0.04em; }
</style>
