<script setup lang="ts">
// Servers → SSH Export: writes ~/.ssh/conf.d/generated-servers.conf from the servers ticked
// here, independent of the Connect selection. Rust renders the preview and the warnings.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, type ExportServer, type ExportState } from "../lib/api";
import { groupServers } from "../lib/format";
import { primaryMod, shortcut } from "../lib/platform";
import { onEvent, throttle } from "../stores/events";
import ForwardPortField from "../components/connect/ForwardPortField.vue";
import Empty from "../components/ui/Empty.vue";
import Icon from "../components/ui/Icon.vue";
import Modal from "../components/ui/Modal.vue";
import TriCheckbox from "../components/ui/TriCheckbox.vue";

const state = ref<ExportState | null>(null);
const filter = ref("");
const alert = ref<{ title: string; text: string } | null>(null);

async function load() {
  try {
    state.value = await api.exportState(filter.value);
  } catch (e) {
    alert.value = { title: "Could not render the config", text: String(e) };
  }
}
const reload = throttle(() => void load(), 150);
watch(filter, reload);
const off = onEvent((e) => {
  if (e.kind === "stateChanged") reload();
});
function key(e: KeyboardEvent) {
  if (primaryMod(e) && e.key.toLowerCase() === "s") {
    e.preventDefault();
    void save();
  }
}
onMounted(() => {
  void load();
  window.addEventListener("keydown", key);
});
onBeforeUnmount(() => {
  off();
  window.removeEventListener("keydown", key);
});

const groups = computed(() => (state.value ? groupServers(state.value.groups, state.value.servers) : []));
async function select(list: ExportServer[], on: boolean) {
  await api.setExportSelection(list.map((s) => s.id), on);
  await load();
}
async function save() {
  if (!state.value?.canSave) return;
  try {
    alert.value = { title: "Saved", text: await api.exportSave() };
  } catch (e) {
    alert.value = { title: "Save failed", text: String(e) };
  }
  await load();
}
</script>

<template>
  <div class="export">
    <div v-if="state" class="summary row">
      <span>User: {{ state.summary.user || "–" }}</span><span class="muted">·</span>
      <span>IdentityFile: {{ state.summary.identityFile }}</span><span class="muted">·</span>
      <span>AddKeysToAgent: {{ state.summary.addKeysToAgent ? "yes" : "no" }}</span>
      <span class="spacer" />
      <button class="link" @click="api.openSettings('logins')"><Icon name="gear" /> Settings</button>
    </div>
    <div class="divider" />
    <div class="split">
      <div class="left">
        <div class="row bar">
          <Icon name="search" class="muted" />
          <input v-model="filter" type="search" class="grow plain" placeholder="Filter servers" />
          <span class="muted">{{ state?.selectedCount ?? 0 }} selected</span>
          <button
            class="link"
            :disabled="!state?.connectSelectionDiffers"
            v-tip="'Tick the same servers as in the Connect tab'"
            @click="api.exportUseConnectServers().then(load)"
          >Use Connect Selection</button>
        </div>
        <div class="divider" />
        <div class="bar">
          <TriCheckbox
            :states="(state?.servers ?? []).map((s) => s.selected)"
            :label="filter ? 'Select all matching' : 'Select all'"
            @change="select(state?.servers ?? [], $event)"
          />
        </div>
        <div class="divider" />
        <Empty v-if="state?.loadError" icon="warning" title="Could not load the connections" :description="state.loadError" />
        <Empty v-else-if="state && !groups.length && filter" icon="search" :title="`No results for “${filter}”`" />
        <div v-else class="list scroll">
          <section v-for="g in groups" :key="g.name">
            <div class="shead">
              <TriCheckbox :states="g.items.map((s) => s.selected)" :label="g.name.toUpperCase()" @change="select(g.items, $event)" />
            </div>
            <div v-for="s in g.items" :key="s.id" class="srow row">
              <label class="check grow">
                <input type="checkbox" :checked="s.selected" @change="select([s], !s.selected)" />
                <span class="col grow">
                  <span class="ellipsis">{{ s.displayName }}</span>
                  <span class="muted small ellipsis">{{ s.host }}{{ s.proxy ? `  via ${s.proxy}` : "" }}</span>
                </span>
              </label>
              <span v-if="s.forwards.length" class="ports">
                <ForwardPortField v-for="f in s.forwards" :key="f.index" :server="s.id" :forward="f" :disabled="!s.selected" show-reset />
              </span>
            </div>
          </section>
        </div>
      </div>
      <div class="vdivider" />
      <div class="right">
        <div class="row bar">
          <strong class="grow">Preview</strong>
          <button class="btn" @click="api.copyText(state?.preview ?? '')"><Icon name="copy" />Copy</button>
        </div>
        <div class="divider" />
        <pre class="preview selectable scroll">{{ state?.preview }}</pre>
      </div>
    </div>
    <div class="divider" />
    <div class="footer col">
      <div v-if="state && (state.errors.length || state.warnings.length)" class="msgs scroll">
        <div v-for="e in state.errors" :key="e" class="red row"><Icon name="xOctagon" /><span class="selectable">{{ e }}</span></div>
        <div v-for="w in state.warnings" :key="w" class="orange row"><Icon name="warning" /><span class="selectable">{{ w }}</span></div>
      </div>
      <div class="row">
        <div class="col grow">
          <span>Target: {{ state?.target }}</span>
          <span class="muted small">{{
            state?.includePresent ? "~/.ssh/config already includes this file" : `“${state?.includeLine}” will be added at the top of ~/.ssh/config`
          }}</span>
        </div>
        <button class="btn primary" :disabled="!state?.canSave" v-tip="`Save (${shortcut('s')})`" @click="save">Save</button>
      </div>
    </div>
    <Modal v-if="alert" :title="alert.title" :width="420" escape @close="alert = null">
      <p class="selectable pre">{{ alert.text }}</p>
      <template #footer><button class="btn primary" @click="alert = null">OK</button></template>
    </Modal>
  </div>
</template>

<style scoped>
.export { display: flex; flex-direction: column; height: 100%; min-height: 0; }
.summary { padding: 8px 16px; }
.split { flex: 1; display: flex; min-height: 0; }
.left { flex: 1.1; min-width: 380px; display: flex; flex-direction: column; min-height: 0; }
.right { flex: 1; min-width: 320px; display: flex; flex-direction: column; min-height: 0; }
.bar { padding: 6px 12px; flex: none; }
.plain { border: none; background: none; box-shadow: none !important; }
.list { flex: 1; padding: 0 12px 10px; background: var(--pane); }
.shead { padding: 10px 0 4px; border-bottom: 0.5px solid var(--line); font-size: 11px; font-weight: 600; color: var(--muted); }
.srow { padding: 4px 0; border-bottom: 0.5px solid var(--line); }
/* many ports wrap below each other instead of pushing the name out of the row */
.srow > .check { flex: 1 0 150px; }
.ports { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 4px 8px; min-width: 0; }
.preview { flex: 1; margin: 0; padding: 12px; background: var(--field); font-family: var(--mono); font-size: 11.5px; white-space: pre; }
.footer { padding: 10px 16px; gap: 8px; flex: none; }
.msgs { max-height: 110px; display: flex; flex-direction: column; gap: 4px; }
.pre { white-space: pre-line; }
</style>
