<script setup lang="ts">
// A sidebar page in its own window (`#/page/<page>`, ADR 0061 addendum): right click on a sidebar entry → Open in
// New Window, e.g. Monitor next to Connect. Links to other pages open the main window there (`stores/navigation`).
// A page that is switched off (Monitor, the AI pages while MCP access is off) says so instead of showing stale data.
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import type { MainPage } from "../lib/api";
import { api } from "../lib/api";
import { destroyCurrentWindow, guardWindowClose } from "../lib/backend";
import { useConnections } from "../stores/connections";
import { setWindowPage } from "../stores/navigation";
import { useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import PageBody from "../components/nav/PageBody.vue";
import Toasts from "../components/Toasts.vue";
import Icon from "../components/ui/Icon.vue";
import Modal from "../components/ui/Modal.vue";

const props = defineProps<{ page: MainPage }>();
setWindowPage(props.page);
const o = useOverview();
const st = useSettings();
const cs = useConnections();
o.start();
st.start();

const AI_PAGES: MainPage[] = ["activity", "glossary", "catalog", "sources"];
const off = computed(() => {
  if (!st.settings) return false;
  if (props.page === "monitor") return !st.settings.monitorEnabled;
  return AI_PAGES.includes(props.page) && !st.settings.mcpEnabled;
});

// Unsaved connections: ask before the window closes, like the main window
const confirmClose = ref(false);
let unguard: (() => void) | null = null;
onMounted(async () => {
  if (props.page !== "connections") return;
  unguard = await guardWindowClose(
    () => cs.dirty,
    () => (confirmClose.value = true),
  );
});
onBeforeUnmount(() => unguard?.());
async function saveAndClose() {
  confirmClose.value = false;
  await cs.save();
  if (!cs.dirty) void destroyCurrentWindow();
}
</script>

<template>
  <div class="page-window">
    <div v-if="off" class="off muted">
      <Icon name="info" />
      {{ page === "monitor" ? "Monitor is switched off – Settings → General → Monitor." : "AI assistant access is off – AI Assistants → Access." }}
      <button class="link" @click="page === 'monitor' ? api.openSettings('general') : api.openMainWindow('access')">Open…</button>
    </div>
    <PageBody v-else :page="page" @open-servers="api.openMainWindow('connections')" />
    <Toasts />
    <Modal v-if="confirmClose" title="Save your changes to the connections?" :width="400">
      <p class="muted" style="margin: 0; line-height: 1.45">Closing the window drops the changes you have not saved.</p>
      <template #footer>
        <button class="btn" @click="confirmClose = false">Cancel</button>
        <button class="btn" @click="(confirmClose = false), destroyCurrentWindow()"><Icon name="trash" />Discard</button>
        <button class="btn primary" :disabled="cs.problemList.length > 0 || cs.busy" @click="saveAndClose"><Icon name="check" />Save</button>
      </template>
    </Modal>
  </div>
</template>

<style scoped>
.page-window { height: 100vh; display: flex; flex-direction: column; background: var(--bg); }
.page-window > :first-child { flex: 1; min-height: 0; }
.off { flex: none !important; display: flex; align-items: center; gap: 6px; padding: 24px; }
</style>
