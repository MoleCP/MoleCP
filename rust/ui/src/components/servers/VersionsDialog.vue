<script setup lang="ts">
// Connections → Versions… (ADR 0082): left the states of connections.yaml before each change (newest first) with what
// that change did; right what restoring the selected one would change now. Restore saves like an edit – the current
// state becomes a version itself. Unsaved edits are never dropped without asking.
import { computed, onMounted, ref } from "vue";
import { api, type ConnectionVersion, type VersionChange, type VersionComparison, type VersionReason } from "../../lib/api";
import { date, plural } from "../../lib/format";
import { useConnections } from "../../stores/connections";
import Icon, { type IconName } from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import Spinner from "../ui/Spinner.vue";
import YamlDiff from "../ui/YamlDiff.vue";

const props = defineProps<{ newest?: boolean }>();
const emit = defineEmits<{ close: [] }>();
const cs = useConnections();
const versions = ref<ConnectionVersion[] | null>(null);
const keep = ref(20);
const folder = ref("");
const selected = ref<ConnectionVersion | null>(null);
const comparison = ref<VersionComparison | null>(null);
const open = ref<Set<string>>(new Set());
const error = ref<string | null>(null);
/** The question before unsaved edits are dropped. */
const asking = ref(false);

const REASON: Record<VersionReason, { icon: IconName; text: string }> = {
  edited: { icon: "pencil", text: "Before an edit" },
  import: { icon: "download", text: "Before an import" },
  ai: { icon: "sparkles", text: "Before a change by an AI assistant" },
  merge: { icon: "mergeInto", text: "Before two connections were merged" },
  restore: { icon: "history", text: "Before a version was restored" },
  undo: { icon: "undo", text: "Before a change by an AI assistant was undone or applied again" },
  ids: { icon: "tag", text: "Before MoleCP added ids" },
};
const STATE = { added: { mark: "+", cls: "green", text: "added" }, removed: { mark: "−", cls: "red", text: "removed" }, changed: { mark: "~", cls: "orange", text: "changed" } } as const;

onMounted(load);
async function load() {
  try {
    const r = await api.connectionsVersions();
    versions.value = r.versions;
    keep.value = r.keep;
    folder.value = r.folder;
    const first = r.versions[0];
    if (first && props.newest) await select(first);
  } catch (e) {
    versions.value = [];
    error.value = String(e);
  }
}
async function select(v: ConnectionVersion) {
  selected.value = v;
  comparison.value = null;
  open.value = new Set();
  error.value = null;
  asking.value = false;
  if (v.problem) return;
  try {
    const c = await api.connectionsVersionDiff(v.id);
    // another version was selected meanwhile
    if (selected.value?.id === v.id) comparison.value = c;
  } catch (e) {
    if (selected.value?.id === v.id) error.value = String(e);
  }
}
function toggle(c: VersionChange) {
  const key = `${c.state} ${c.name}`;
  const next = new Set(open.value);
  if (!next.delete(key)) next.add(key);
  open.value = next;
}
const same = computed(() => !!comparison.value && !comparison.value.changes.length && !comparison.value.reordered);

/** "changed reports1 · added newsletter1, box" – what the change after a version did. */
function summary(c: VersionComparison | null): string {
  if (!c) return "";
  const parts = (["changed", "added", "removed"] as const).flatMap((state) => {
    const names = c.changes.filter((x) => x.state === state).map((x) => x.name);
    if (!names.length) return [];
    return [`${state} ${names.length > 3 ? `${names.slice(0, 2).join(", ")} and ${names.length - 2} more` : names.join(", ")}`];
  });
  if (c.reordered) parts.push("new order");
  return parts.join(" · ") || "the file only";
}
function labels(c: VersionChange): string {
  const list = c.renamedFrom ? [`renamed from ${c.renamedFrom}`, ...c.labels.filter((l) => l !== "name")] : c.labels;
  return list.join(", ") || (c.state === "changed" ? "order of its modules" : "");
}
async function restore() {
  const v = selected.value;
  if (!v || !comparison.value) return;
  if (cs.dirty && !asking.value) {
    asking.value = true;
    return;
  }
  error.value = null;
  try {
    await cs.restoreVersion(v.id);
    emit("close");
  } catch (e) {
    asking.value = false;
    error.value = String(e);
  }
}
</script>

<template>
  <Modal title="Versions of your connections" :width="860" escape @close="emit('close')">
    <p class="muted small intro">
      MoleCP keeps your connections as they were before each change – the newest {{ keep }}, only on this computer. Settings of this
      computer (Connect selection, identities, logins, favorites) are not part of a version.
    </p>
    <div v-if="!versions" class="row"><Spinner /><span class="muted">Loading…</span></div>
    <p v-else-if="!versions.length && !error" class="muted none">No earlier version yet – the first one appears when you change a connection.</p>
    <div v-else-if="versions.length" class="split">
      <div class="list" role="listbox" aria-label="Versions">
        <button v-for="v in versions" :key="v.id" class="version" :class="{ on: selected?.id === v.id }" role="option" :aria-selected="selected?.id === v.id" @click="select(v)">
          <Icon :name="REASON[v.reason].icon" :size="14" />
          <span class="col grow">
            <span class="row head"><b class="ellipsis grow">{{ REASON[v.reason].text }}</b></span>
            <span class="muted small">{{ date(v.time) }}<template v-if="v.connections !== null"> · {{ plural(v.connections, "connection") }}</template></span>
            <span v-if="v.problem" class="small orange">MoleCP cannot read this version</span>
            <span v-else-if="v.change" class="small sum">Then: {{ summary(v.change) }}</span>
          </span>
        </button>
      </div>
      <div class="detail">
        <p v-if="!selected" class="muted none">Select a version to see what restoring it would change.</p>
        <template v-else>
          <p v-if="selected.problem" class="orange selectable small">{{ selected.problem }} The file is in {{ folder }}/{{ selected.id }}.</p>
          <div v-else-if="!comparison && !error" class="row"><Spinner /><span class="muted">Comparing…</span></div>
          <p v-else-if="same" class="muted none">The same as your saved connections now.</p>
          <template v-else-if="comparison">
            <div class="section-title">What restoring it changes</div>
            <div v-for="c in comparison.changes" :key="`${c.state} ${c.name}`" class="change">
              <button class="chead" :aria-expanded="open.has(`${c.state} ${c.name}`)" @click="toggle(c)">
                <Icon name="chevronRight" :size="11" class="chev" :class="{ down: open.has(`${c.state} ${c.name}`) }" />
                <span class="mark" :class="STATE[c.state].cls">{{ STATE[c.state].mark }}</span>
                <b class="cname">{{ c.name }}</b>
                <span class="small" :class="STATE[c.state].cls">{{ STATE[c.state].text }}</span>
                <span class="muted small ellipsis grow">{{ labels(c) }}</span>
              </button>
              <span v-for="r in c.risks" :key="r" class="orange small row"><Icon name="shield" :size="12" />{{ r }}</span>
              <YamlDiff v-if="open.has(`${c.state} ${c.name}`)" :lines="c.lines" />
            </div>
            <p v-if="comparison.reordered" class="muted small">The order of the connections changes.</p>
          </template>
        </template>
      </div>
    </div>
    <p v-if="error" class="red selectable small">{{ error }}</p>
    <div v-if="asking" class="row ask orange"><Icon name="warning" /><span>You have unsaved changes on the Connections page. Restoring drops them – they are in no version.</span></div>

    <template #footer>
      <template v-if="asking">
        <button class="btn" @click="asking = false"><Icon name="pencil" />Keep Editing</button>
        <button class="btn" :disabled="cs.busy" @click="restore"><Icon name="trash" />Drop Changes and Restore</button>
      </template>
      <template v-else>
        <button class="btn" @click="emit('close')">Close</button>
        <button
          class="btn primary"
          :disabled="!comparison || same || cs.busy"
          v-tip="'Your connections as they are now stay as a version – you can go back'"
          @click="restore"
        ><Icon name="history" />Restore</button>
      </template>
    </template>
  </Modal>
</template>

<style scoped>
.intro { margin: 0 0 8px; }
.none { padding: 24px 8px; text-align: center; }
.split { display: flex; height: min(52vh, 460px); border: 0.5px solid var(--line-strong); border-radius: 8px; overflow: hidden; }
.list { width: 300px; flex: none; overflow: auto; border-right: 0.5px solid var(--line-strong); padding: 4px; }
.version { display: flex; align-items: flex-start; gap: 8px; width: 100%; padding: 6px 8px; border: 0; border-radius: 6px; background: none; color: inherit; font: inherit; text-align: left; }
.version:hover { background: var(--row-hover); }
.version.on { background: color-mix(in srgb, var(--accent) 16%, transparent); }
.version > :first-child { flex: none; margin-top: 1px; color: var(--accent); }
.version .col { min-width: 0; gap: 1px; }
.sum { overflow-wrap: anywhere; }
.detail { flex: 1; min-width: 0; overflow: auto; padding: 8px 10px; }
.change { border-top: 0.5px solid var(--line); }
.chead { display: flex; align-items: center; gap: 6px; width: 100%; min-width: 0; padding: 5px 2px; border: 0; background: none; color: inherit; font: inherit; text-align: left; }
.chead:hover { background: var(--row-hover); }
.chev { flex: none; transition: transform 0.1s; }
.chev.down { transform: rotate(90deg); }
.mark { flex: none; width: 10px; text-align: center; font-weight: 600; }
.cname { flex: none; max-width: 45%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.ask { margin-top: 10px; gap: 6px; align-items: flex-start; }
</style>
