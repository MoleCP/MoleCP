<script setup lang="ts">
// Monitor folders (ADR 0058 addendum 2026-12-19): add / edit one folder – name, which checks stay visible while it is
// collapsed ("always show"), how it shows in the menu bar panel, what its line shows and its notifications. Rust
// checks everything again on save (`FolderView::to_folder`).
import { computed, ref } from "vue";
import { api, type MonitorFolderView, type MonitorFolderNotify, type MonitorPanelMode } from "../../lib/api";
import { SHOW_FROM_TITLE } from "../../lib/monitorFolders";
import { useMonitor } from "../../stores/monitor";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";

const props = defineProps<{ id: string | null }>();
const emit = defineEmits<{ close: []; saved: [id: string] }>();

const mon = useMonitor();
const existing = mon.view?.folders.find((f) => f.id === props.id) ?? null;
const draft = ref<MonitorFolderView>(
  existing ? { ...existing } : { id: "", name: "", showFrom: "warning", panel: "dropdown", counts: true, history: true, color: true, notify: "checks" },
);
const error = ref<string | null>(null);
const saving = ref(false);
const count = computed(() => mon.checks.filter((c) => props.id && c.folder === props.id).length);

const SHOW: MonitorFolderView["showFrom"][] = ["never", "notice", "warning", "failure", "blocker"];
const PANEL: { value: MonitorPanelMode; label: string }[] = [
  { value: "expanded", label: "Expanded – every check" },
  { value: "dropdown", label: "Drop-down, collapsed" },
  { value: "line", label: "Only the folder line" },
  { value: "hidden", label: "Hidden" },
];
const NOTIFY: { value: MonitorFolderNotify; label: string; tip: string }[] = [
  { value: "checks", label: "As set per check", tip: "Each check's own notification settings" },
  { value: "off", label: "Off for all checks in this folder", tip: "No notification for any check of the folder" },
  { value: "bundled", label: "One notification per folder", tip: "A newer notification of the folder replaces the previous one" },
];

const problem = computed(() => {
  const name = draft.value.name.trim();
  if (!name) return "Give the folder a name.";
  if (mon.view?.folders.some((f) => f.id !== draft.value.id && f.name.toLowerCase() === name.toLowerCase())) return `A folder “${name}” exists already.`;
  return null;
});

async function save() {
  if (problem.value) return;
  saving.value = true;
  error.value = null;
  try {
    emit("saved", await api.monitorFolderSave(draft.value));
  } catch (e) {
    error.value = String(e);
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <Modal :title="id ? 'Folder Settings' : 'New Folder'" :width="500" escape @close="emit('close')">
    <div class="grid">
      <span class="lbl">Name</span>
      <input v-model="draft.name" placeholder="e.g. Production" />

      <span class="lbl">Always show</span>
      <div class="col">
        <select v-model="draft.showFrom">
          <option v-for="v in SHOW" :key="v" :value="v">{{ v === "never" ? "Never – collapsed means collapsed" : SHOW_FROM_TITLE[v] }}</option>
        </select>
        <span class="muted small">Checks at this level or higher stay visible under the folder line while it is collapsed. A check can set its own level (Edit → Folder).</span>
      </div>

      <span class="lbl">Menu bar panel</span>
      <div class="col">
        <select v-model="draft.panel">
          <option v-for="p in PANEL" :key="p.value" :value="p.value">{{ p.label }}</option>
        </select>
        <span class="muted small">The “always show” checks appear under a collapsed drop-down too.</span>
      </div>

      <span class="lbl">Folder line</span>
      <div class="col">
        <label class="check"><input v-model="draft.counts" type="checkbox" />Counts per level</label>
        <label class="check"><input v-model="draft.history" type="checkbox" />Combined history (worst result per check run)</label>
        <label class="check"><input v-model="draft.color" type="checkbox" />Color the folder icon by the worst level</label>
      </div>

      <span class="lbl">Notifications</span>
      <div class="col">
        <label v-for="n in NOTIFY" :key="n.value" class="check" v-tip="n.tip"><input v-model="draft.notify" type="radio" :value="n.value" />{{ n.label }}</label>
      </div>

      <template v-if="id">
        <span class="lbl">Checks</span>
        <span class="muted">{{ count }} check{{ count === 1 ? "" : "s" }} · move checks with Edit → Folder or the right-click menu</span>
      </template>
    </div>
    <p v-if="problem && (draft.name || id)" class="red small">{{ problem }}</p>
    <p v-if="error" class="red small selectable">{{ error }}</p>
    <template #footer>
      <span class="spacer" />
      <button class="btn" @click="emit('close')">Cancel</button>
      <button class="btn primary" :disabled="!!problem || saving" @click="save"><Icon :name="id ? 'check' : 'folderPlus'" />{{ id ? "Save" : "Add" }}</button>
    </template>
  </Modal>
</template>

<style scoped>
.grid { display: grid; grid-template-columns: 104px 1fr; gap: 10px 12px; align-items: baseline; }
.lbl { text-align: right; }
.col { display: flex; flex-direction: column; gap: 5px; align-items: flex-start; min-width: 0; }
.check { display: inline-flex; align-items: center; gap: 6px; }
</style>
