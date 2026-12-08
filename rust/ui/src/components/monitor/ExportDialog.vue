<script setup lang="ts">
// Monitor export (ADR 0058): pick the checks; the file never contains login values or MCP choices.
import { ref } from "vue";
import { api, type MonitorCheckView } from "../../lib/api";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";

const props = defineProps<{ checks: MonitorCheckView[] }>();
const emit = defineEmits<{ close: []; done: [path: string] }>();
const chosen = ref<Set<string>>(new Set(props.checks.map((c) => c.id)));
const error = ref<string | null>(null);

function toggle(id: string) {
  const next = new Set(chosen.value);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  chosen.value = next;
}
async function save() {
  try {
    const path = await api.monitorExport([...chosen.value]);
    if (path) emit("done", path);
  } catch (e) {
    error.value = String(e);
  }
}
</script>

<template>
  <Modal title="Export Checks" :width="460" escape @close="emit('close')">
    <div class="row head">
      <button class="link small" @click="chosen = new Set(checks.map((c) => c.id))">Select all</button>
      <button class="link small" @click="chosen = new Set()">None</button>
    </div>
    <div class="list">
      <label v-for="c in checks" :key="c.id" class="item">
        <input type="checkbox" :checked="chosen.has(c.id)" @change="toggle(c.id)" />
        <span class="ellipsis">{{ c.name }}</span>
        <span class="muted small ellipsis">{{ c.url }}</span>
      </label>
    </div>
    <p class="muted small">Tokens, passwords and client secrets are never exported, nor what you share with AI assistants.</p>
    <p v-if="error" class="red small">{{ error }}</p>
    <template #footer>
      <span class="spacer" />
      <button class="btn" @click="emit('close')">Cancel</button>
      <button class="btn primary" :disabled="!chosen.size" @click="save"><Icon name="upload" />Export {{ chosen.size }}…</button>
    </template>
  </Modal>
</template>

<style scoped>
.head { margin-bottom: 6px; }
.list { display: flex; flex-direction: column; border: 0.5px solid var(--line); border-radius: 6px; max-height: 320px; overflow: auto; }
.item { display: grid; grid-template-columns: 18px minmax(100px, 1fr) minmax(100px, 1.4fr); gap: 8px; align-items: center; padding: 5px 8px; border-bottom: 0.5px solid var(--line); }
.item:last-child { border-bottom: none; }
</style>
