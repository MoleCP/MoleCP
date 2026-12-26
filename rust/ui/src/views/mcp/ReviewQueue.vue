<script setup lang="ts">
// AI Assistants → Sources → To Review: everything waiting for the user's review across the remote MCP servers and the
// API modules in one list – the new / changed tools and operations only, with the same rules as the cards
// (lib/review.ts: open tools need a choice, the connections file's exclusions stay locked). Lists the sources the
// sidebar badge counts (`counted`: in use); waiting items of other sources are only mentioned. Confirm sends one review
// per source through the same commands as the cards.
import { computed, onMounted, ref, watch } from "vue";
import { api, type ApiAccess, type ApiModuleView, type ApiOperationView, type DataRulesPending, type DataRulesView, type RemoteServerView, type RemoteToolView, type ToolAccess } from "../../lib/api";
import { operationChoice, operationDecisions, toolChoice, toolDecisions } from "../../lib/review";
import { thisDevice } from "../../lib/platform";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import { goTo } from "../../stores/navigation";
import { useSettings } from "../../stores/settings";
import Empty from "../../components/ui/Empty.vue";
import Icon from "../../components/ui/Icon.vue";
import Spinner from "../../components/ui/Spinner.vue";
import DataRulesReview from "../../components/mcp/DataRulesReview.vue";

const st = useSettings();
const mcp = useMcpCatalog();
const remote = ref<RemoteServerView[]>([]);
const apis = ref<ApiModuleView[]>([]);
/** Databases with new columns waiting (ADR 0083) – decided in a dialog of their own. */
const data = ref<DataRulesView[]>([]);
const dataReview = ref<{ view: DataRulesView; pending: DataRulesPending } | null>(null);
const loaded = ref(false);
const busy = ref(false);
const error = ref<string | null>(null);
/** Pending choices per source key (tool / operation → access) until "Confirm". */
const toolChoices = ref<Record<string, Record<string, ToolAccess>>>({});
const opChoices = ref<Record<string, Record<string, ApiAccess>>>({});

async function load() {
  try {
    const [r, a, d] = await Promise.all([api.remoteMcpList(), api.apiModules(), api.dataRulesWaiting()]);
    data.value = d;
    remote.value = r;
    apis.value = a;
    error.value = null;
  } catch (e) {
    error.value = String(e);
  } finally {
    loaded.value = true;
  }
}
onMounted(load);
// reviewed elsewhere meanwhile (a card, the Data tab's tool review): the badge's numbers change – load again
watch(
  () => (st.status ? st.status.reviews.remote + st.status.reviews.apis + st.status.reviews.data : 0),
  () => {
    if (!busy.value) void load();
  },
);

const waitingTools = (s: RemoteServerView): RemoteToolView[] => s.tools.filter((t) => t.state !== "confirmed");
const waitingOps = (m: ApiModuleView): ApiOperationView[] => m.operations.filter((o) => o.pending && !o.locked);
const shownRemote = computed(() => remote.value.filter((s) => s.counted && waitingTools(s).length));
const shownApis = computed(() => apis.value.filter((m) => m.counted && waitingOps(m).length));
/** Waiting in sources the badge does not count (not in Connect, switched off, AI access off). */
const elsewhere = computed(
  () =>
    remote.value.filter((s) => !s.counted).reduce((n, s) => n + waitingTools(s).length, 0) +
    apis.value.filter((m) => !m.counted).reduce((n, m) => n + waitingOps(m).length, 0),
);

const tChoices = (key: string) => toolChoices.value[key] ?? {};
const oChoices = (key: string) => opChoices.value[key] ?? {};
function chooseTool(key: string, tool: string, access: ToolAccess) {
  toolChoices.value = { ...toolChoices.value, [key]: { ...tChoices(key), [tool]: access } };
}
function chooseOp(key: string, op: string, access: ApiAccess) {
  opChoices.value = { ...opChoices.value, [key]: { ...oChoices(key), [op]: access } };
}
/** Bulk choice for every waiting item of one source. */
function chooseAll(kind: "remote" | "api", key: string, access: ToolAccess) {
  if (kind === "remote") {
    const s = remote.value.find((x) => x.key === key);
    const next = { ...tChoices(key) };
    for (const t of s ? waitingTools(s) : []) next[t.name] = access;
    toolChoices.value = { ...toolChoices.value, [key]: next };
  } else {
    const m = apis.value.find((x) => x.key === key);
    const next = { ...oChoices(key) };
    for (const o of m ? waitingOps(m) : []) next[o.id] = access;
    opChoices.value = { ...opChoices.value, [key]: next };
  }
}

/** One review per source – only the waiting items, decided like the cards decide. */
const plan = computed(() => [
  ...shownRemote.value.map((s) => ({ kind: "remote" as const, key: s.key, decisions: toolDecisions(waitingTools(s), tChoices(s.key)) })),
  ...shownApis.value.map((m) => ({ kind: "api" as const, key: m.key, decisions: operationDecisions(waitingOps(m), oChoices(m.key)) })),
]);
const confirmCount = computed(() => plan.value.reduce((n, p) => n + p.decisions.length, 0));
const undecided = computed(() =>
  shownRemote.value.reduce((n, s) => n + waitingTools(s).filter((t) => toolChoice(t, tChoices(s.key)) === null).length, 0),
);
const total = computed(
  () => shownRemote.value.reduce((n, s) => n + waitingTools(s).length, 0) + shownApis.value.reduce((n, m) => n + waitingOps(m).length, 0),
);

async function confirmAll() {
  busy.value = true;
  error.value = null;
  try {
    for (const p of plan.value) {
      if (!p.decisions.length) continue;
      if (p.kind === "remote") await api.remoteMcpReview(p.key, p.decisions as { tool: string; access: ToolAccess }[]);
      else await api.apiReview(p.key, p.decisions as { operation: string; access: ApiAccess }[]);
      if (p.kind === "remote") delete toolChoices.value[p.key];
      else delete opChoices.value[p.key];
    }
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
    await load();
  }
}

function openCatalog(id: string) {
  void mcp.select(id);
  goTo("catalog");
}
/** The source's own card (login, write access, every tool) in its section. */
function openSource(kind: "remote" | "api", key: string) {
  mcp.remoteFocus = key;
  goTo("sources", kind === "remote" ? "remote" : "apis");
}
/** Set to Write while writing is off on this device: such an item is not offered (ADR 0034 addendum 2026-12-15). */
const writeOffRemote = (s: RemoteServerView) => !s.writeAccess && waitingTools(s).some((t) => toolChoice(t, tChoices(s.key)) === "write");
const writeOffApi = (m: ApiModuleView) => !m.writeAccess && waitingOps(m).some((o) => operationChoice(o, oChoices(m.key)) === "write");

const TOOL_STATE: Record<string, { text: string; cls: string }> = {
  new: { text: "new", cls: "orange" },
  changed: { text: "changed – excluded meanwhile", cls: "red" },
};
const ACCESS: { value: ToolAccess; label: string }[] = [
  { value: "read", label: "Read" },
  { value: "write", label: "Write" },
  { value: "excluded", label: "Excluded" },
];
</script>

<template>
  <div class="review scroll">
    <div v-if="!loaded" class="row"><Spinner /></div>
    <template v-else>
      <p v-if="error" class="red selectable row"><Icon name="xOctagon" />{{ error }}</p>
      <Empty
        v-if="!total && !data.length"
        icon="check"
        title="Nothing to review"
        description="New or changed tools of remote MCP servers and operations of APIs show up here until you review them."
      />
      <template v-else>
        <section v-for="v in data" :key="v.source" class="source">
          <div class="row head">
            <Icon name="database" />
            <span class="title">{{ v.title }}</span>
            <span class="muted small">database</span>
            <span class="spacer" />
            <button class="link small row" @click="openCatalog(v.source)"><Icon name="table" :size="11" />Open Data Catalog</button>
          </div>
          <p v-if="v.problem" class="orange small row"><Icon name="warning" :size="12" />AI assistants cannot read this database: {{ v.problem }}</p>
          <div v-for="p in v.pending" :key="p.database ?? ''" class="row">
            <span class="grow small">
              <template v-if="p.unmatched.length">Data rules without a match: <span class="mono">{{ p.unmatched.join(", ") }}</span> – all of it waits.</template>
              <template v-else>
                <template v-if="p.lost.length">Excluded data disappeared: <span class="mono">{{ p.lost.join(", ") }}</span>. </template>{{ p.waiting.length }} new column{{ p.waiting.length === 1 ? " waits" : "s wait" }}.
              </template>
            </span>
            <button class="btn" @click="dataReview = { view: v, pending: p }">Review…</button>
          </div>
        </section>
        <section v-for="s in shownRemote" :key="s.key" class="source">
          <div class="row head">
            <Icon name="sparkles" />
            <span class="title">{{ s.title }}</span>
            <span class="muted small">remote MCP server</span>
            <span class="spacer" />
            <span class="muted small">set all:</span>
            <button v-for="a in ACCESS" :key="a.value" class="link small" @click="chooseAll('remote', s.key, a.value)">{{ a.label }}</button>
            <button class="link small row" v-tip="'Login, write access and every tool of this server'" @click="openSource('remote', s.key)">
              <Icon name="sparkles" :size="11" />Open Server
            </button>
          </div>
          <table class="items">
            <tr v-for="t in waitingTools(s)" :key="t.name">
              <td class="name mono">{{ t.name }}</td>
              <td class="desc muted small">{{ t.description }}<span v-if="t.readOnlyHint !== null" class="hint"> · server says: {{ t.readOnlyHint ? "read only" : "may write" }}</span></td>
              <td class="state small" :class="TOOL_STATE[t.state]?.cls">{{ TOOL_STATE[t.state]?.text }}</td>
              <td>
                <select
                  :value="toolChoice(t, tChoices(s.key)) ?? ''"
                  :class="{ open: toolChoice(t, tChoices(s.key)) === null }"
                  :aria-label="`Access of ${t.name}`"
                  @change="chooseTool(s.key, t.name, ($event.target as HTMLSelectElement).value as ToolAccess)"
                >
                  <option v-if="toolChoice(t, tChoices(s.key)) === null" value="" disabled>Choose…</option>
                  <option v-for="a in ACCESS" :key="a.value" :value="a.value">{{ a.label }}</option>
                </select>
              </td>
            </tr>
          </table>
          <p v-if="writeOffRemote(s)" class="orange small row">
            <Icon name="warning" :size="12" />Writing tools are switched off for this server on {{ thisDevice() }} – tools set to Write are not offered until you allow them (Open Server).
          </p>
        </section>
        <section v-for="m in shownApis" :key="m.key" class="source">
          <div class="row head">
            <Icon name="braces" />
            <span class="title">{{ m.title }}</span>
            <span class="muted small">API</span>
            <span class="spacer" />
            <span class="muted small">set all:</span>
            <button v-for="a in ACCESS" :key="a.value" class="link small" @click="chooseAll('api', m.key, a.value)">{{ a.label }}</button>
            <button class="link small row" v-tip="'Description, login, write access and every operation of this API'" @click="openSource('api', m.key)">
              <Icon name="braces" :size="11" />Open API
            </button>
          </div>
          <table class="items">
            <tr v-for="o in waitingOps(m)" :key="o.id">
              <td class="name mono">{{ o.method }} {{ o.path }}</td>
              <td class="desc muted small">{{ o.summary || o.id }}</td>
              <td class="state small orange">{{ o.excluded === "changed since your review" ? "changed – excluded meanwhile" : "new" }}</td>
              <td>
                <select
                  :value="operationChoice(o, oChoices(m.key))"
                  :aria-label="`Access of ${o.method} ${o.path}`"
                  @change="chooseOp(m.key, o.id, ($event.target as HTMLSelectElement).value as ApiAccess)"
                >
                  <option v-for="a in ACCESS" :key="a.value" :value="a.value">{{ a.label }}</option>
                </select>
              </td>
            </tr>
          </table>
          <p v-if="writeOffApi(m)" class="orange small row">
            <Icon name="warning" :size="12" />Write access is switched off for this API on {{ thisDevice() }} – operations set to Write are not offered until you allow it (Open API).
          </p>
        </section>
        <div v-if="total" class="row foot">
          <span class="muted small grow">
            {{ undecided ? `${undecided} tool${undecided === 1 ? " needs" : "s need"} your choice – the server does not say whether ${undecided === 1 ? "it writes" : "they write"}. ` : "" }}Suggestions follow the server's hints; nothing is offered to AI assistants before you confirm.
          </span>
          <button class="btn primary" :disabled="busy || confirmCount === 0" @click="confirmAll()">
            <Spinner v-if="busy" :size="10" /><Icon v-else name="check" />Confirm {{ confirmCount || "" }}
          </button>
        </div>
      </template>
      <p v-if="elsewhere" class="muted small">
        {{ elsewhere }} more waiting in sources you don't use right now (connection not ticked for Connect, module switched off
        or AI access off) – they are in Remote Servers and APIs.
      </p>
      <DataRulesReview v-if="dataReview" :view="dataReview.view" :pending="dataReview.pending" @close="dataReview = null" @done="(dataReview = null), load()" />
    </template>
  </div>
</template>

<style scoped>
.review { flex: 1; min-height: 0; padding: 12px 16px; display: flex; flex-direction: column; gap: 12px; }
.source { border: 0.5px solid var(--line-strong); border-radius: 8px; padding: 8px 12px; display: flex; flex-direction: column; gap: 6px; }
.head { gap: 8px; }
.title { font-weight: 600; }
.link.row { gap: 4px; white-space: nowrap; }
.items { width: 100%; border-collapse: collapse; }
.items td { padding: 4px 6px; border-top: 0.5px solid var(--line); vertical-align: top; }
.name { white-space: nowrap; }
.desc { width: 100%; }
.state { white-space: nowrap; }
.hint { font-style: italic; }
select.open { color: var(--faint); }
.foot { gap: 8px; }
.row.small { gap: 5px; }
</style>
