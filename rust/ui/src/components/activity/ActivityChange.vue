<script setup lang="ts">
// An applied configuration change in an opened row of the Activity page (ADR 0087): every value before and after, and
// Undo for this one change. Whether it can be undone is decided in Rust against the stored item each time – a value
// changed since is never overwritten.
import { computed, ref, watch } from "vue";
import { api, type ActivityChange, type DiffField, type McpLogEntry } from "../../lib/api";
import { errorText } from "../../lib/api-data";
import { goTo, showConnection } from "../../stores/navigation";
import { useConnections } from "../../stores/connections";
import { useMcpActivity } from "../../stores/mcpActivity";
import Icon from "../ui/Icon.vue";
import Segmented from "../ui/Segmented.vue";
import YamlDiff from "../ui/YamlDiff.vue";

const props = defineProps<{ entry: McpLogEntry }>();
const act = useMcpActivity();
const change = ref<ActivityChange | null>(null);
const failed = ref<string | null>(null);
const view = ref<"summary" | "yaml">("summary");
const asking = ref(false);
const busy = ref(false);

const day = () => (act.view === "live" ? null : act.view);
async function load() {
  try {
    change.value = await api.mcpLogChange(props.entry.id, day());
    failed.value = null;
  } catch (e) {
    failed.value = errorText(e);
  }
}
// also after an undo of the same change in another window
watch(() => [props.entry.id, act.undone.has(props.entry.id)] as const, load, { immediate: true });

const name = computed(() => (props.entry.target ?? "").split(" · ").slice(1).join(" · ") || "this item");
/** One flat table: the item's own fields, then those of its modules / rules. */
const rows = computed(() => {
  const c = change.value;
  if (!c) return [];
  const row = (f: DiffField, prefix = "") => ({ key: `${prefix}${f.field}`, field: prefix ? `${prefix} · ${f.field}` : f.field, before: f.before, after: f.after });
  const out = c.fields.filter((f) => f.state !== "same").map((f) => row(f));
  for (const i of c.items) {
    if (i.state === "changed") out.push(...i.fields.filter((f) => f.state !== "same").map((f) => row(f, i.label)));
    else if (i.state === "added") out.push({ key: `+${i.label}`, field: i.label, before: null, after: i.detail || "added" });
    else if (i.state === "removed") out.push({ key: `-${i.label}`, field: i.label, before: i.detail || "was there", after: null });
  }
  return out;
});

async function run(again: boolean) {
  busy.value = true;
  try {
    change.value = await api.mcpLogUndo(props.entry.id, day(), again);
    asking.value = false;
  } catch (e) {
    act.error = errorText(e);
    await load();
  } finally {
    busy.value = false;
  }
}
function openVersions() {
  useConnections().versionsWanted = true;
  goTo("connections");
}
</script>

<template>
  <div v-if="failed" class="d-caption d-muted">{{ failed }}</div>
  <template v-else-if="change">
    <div class="d-row"><strong class="d-grow d-ellipsis">{{ entry.target }}</strong>
      <Segmented v-model="view" :options="[{ value: 'summary', label: 'Summary' }, { value: 'yaml', label: 'YAML' }]" />
    </div>
    <YamlDiff v-if="view === 'yaml'" class="box" :lines="change.lines" />
    <table v-else class="box selectable">
      <thead><tr><th>Field</th><th>Before</th><th>After</th></tr></thead>
      <tbody>
        <tr v-for="r in rows" :key="r.key">
          <td class="d-muted">{{ r.field }}</td>
          <td :class="{ was: r.before !== null }">{{ r.before ?? "–" }}</td>
          <td :class="{ now: r.after !== null }">{{ r.after ?? "–" }}</td>
        </tr>
      </tbody>
    </table>

    <div v-if="asking" class="ask">
      <strong>Undo this change of “{{ name }}”?</strong>
      <span>{{ change.kind === "add" ? "The connection is removed again." : "Only the values above go back. What you changed elsewhere in this connection stays." }} The state before the undo is kept in Connections → Versions.</span>
      <div class="d-row">
        <button class="d-btn d-primary" :disabled="busy" @click="run(false)"><Icon name="undo" :size="12" />Undo Change</button>
        <button class="d-btn" :disabled="busy" @click="asking = false">Cancel</button>
      </div>
    </div>
    <template v-else>
      <div v-if="change.state === 'undone'" class="note"><Icon name="undo" :size="14" class="good" /><span>The change is not in the connection any more: “{{ name }}” has the values from before.</span></div>
      <div v-else-if="change.state === 'changed'" class="note">
        <Icon name="warning" :size="14" class="warn" /><span><strong>The same part was changed again after this.</strong> Undo would overwrite that edit<template v-if="change.since.length"> (since then: {{ change.since.join(", ") }})</template>. Compare the versions instead.</span>
      </div>
      <div v-else-if="change.state === 'gone'" class="note"><Icon name="info" :size="14" /><span>This connection no longer exists.</span></div>
      <div v-else-if="change.state === 'fixed'" class="note"><Icon name="info" :size="14" /><span>{{ change.area === "monitor" ? "Changes of Monitor checks" : "Changes of glossary terms" }} cannot be undone here yet – the former values are listed above.</span></div>
      <div class="d-row">
        <button v-if="change.state === 'applied'" class="d-btn" @click="asking = true"><Icon name="undo" :size="12" />Undo…</button>
        <button v-if="change.state === 'undone'" class="d-btn" :disabled="busy" @click="run(true)"><Icon name="check" :size="12" />Apply Again</button>
        <button v-if="change.state === 'changed' || change.state === 'gone'" class="d-btn" @click="openVersions"><Icon name="history" :size="12" />Compare in Versions…</button>
        <button v-if="change.connection" class="d-btn" @click="showConnection(change.connection)"><Icon name="rack" :size="12" />Open Connection</button>
        <button v-if="change.area !== 'connections'" class="d-btn" @click="goTo(change.area === 'monitor' ? 'monitor' : 'glossary')"><Icon :name="change.area === 'monitor' ? 'heartbeat' : 'book'" :size="12" />{{ change.area === "monitor" ? "Open Monitor" : "Open Glossary" }}</button>
      </div>
    </template>
  </template>
</template>

<style scoped>
.box { border: 1px solid var(--d-line); border-radius: 7px; overflow: hidden; }
table { width: 100%; border-collapse: separate; border-spacing: 0; font-size: 12px; table-layout: fixed; }
th { text-align: left; font-weight: 500; font-size: 11px; color: var(--d-muted); background: var(--d-side); padding: 4px 9px; }
th:first-child { width: 28%; }
td { padding: 4px 9px; border-top: 1px solid var(--d-line-soft); vertical-align: top; overflow-wrap: anywhere; white-space: pre-line; }
.was { background: color-mix(in srgb, var(--d-error) 11%, transparent); }
.now { background: color-mix(in srgb, var(--d-ok) 13%, transparent); }
.ask { display: flex; flex-direction: column; gap: 7px; border: 1px solid var(--d-accent); border-radius: 7px; padding: 9px 11px; line-height: 1.45; }
.note { display: flex; gap: 8px; align-items: flex-start; background: var(--d-side); border-radius: 7px; padding: 8px 10px; line-height: 1.45; }
.note :deep(svg) { margin-top: 2px; }
.good { color: var(--d-ok); }
.warn { color: var(--d-orange); }
</style>
