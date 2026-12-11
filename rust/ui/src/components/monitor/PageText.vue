<script setup lang="ts">
// The visible text of a check's last request – what the rules and (with "Status + page text") AI assistants see.
import { onMounted, ref } from "vue";
import { api, type MonitorCheckView } from "../../lib/api";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";

const props = defineProps<{ check: MonitorCheckView; canOpen: boolean }>();
const emit = defineEmits<{ close: []; open: [] }>();
const text = ref<string | null>(null);
const loaded = ref(false);
onMounted(async () => {
  try {
    text.value = await api.monitorPageText(props.check.id);
  } finally {
    loaded.value = true;
  }
});
</script>

<template>
  <Modal :title="`Page Text – ${check.name}`" :width="640" escape @close="emit('close')">
    <p class="url">
      <button
        v-if="canOpen"
        class="link mono"
        v-tip="check.dependency ? `Open in the browser – {port} is the local port of ${check.dependency} (needs its tunnel)` : 'Open in the browser'"
        @click="emit('open')"
      ><Icon name="openExternal" /><span class="ellipsis">{{ check.url }}</span></button>
      <span v-else class="selectable mono ellipsis">{{ check.url }}</span>
    </p>
    <p class="result selectable">{{ check.summary }}</p>
    <p class="muted small">Visible text of the last check (no scripts, styles or tags) – what the rules match against.</p>
    <pre v-if="text" class="page selectable">{{ text }}</pre>
    <p v-else-if="loaded" class="muted">No text kept yet – the check has not answered since MoleCP started.</p>
    <template #footer>
      <button class="btn" @click="api.copyText(text ?? '')">Copy</button>
      <button class="btn primary" @click="emit('close')">Close</button>
    </template>
  </Modal>
</template>

<style scoped>
.url { display: flex; min-width: 0; margin: 0 0 6px; }
.url .link { padding: 0; text-align: left; min-width: 0; display: inline-flex; align-items: center; gap: 4px; }
.result { margin: 0 0 8px; }
.page { white-space: pre-wrap; word-break: break-word; font-family: var(--mono); font-size: 11.5px; max-height: 420px; overflow: auto; background: var(--field); border: 0.5px solid var(--line); border-radius: 6px; padding: 8px; margin: 6px 0 0; }
</style>
