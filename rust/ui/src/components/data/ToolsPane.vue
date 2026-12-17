<script setup lang="ts">
// Tools pane of a remote MCP server (ADR 0036): tool list | form built from the tool's input schema, Run (⌘↩), the
// answer as table (JSON lists, TSV, Markdown, CSV), JSON or text. Only tools confirmed for read run; the review and
// the OAuth login are the Sources page's (one decision for AI assistants and the Data tab).
import { computed, ref, watch } from "vue";
import type { ToolAccess } from "../../lib/api";
import { copyText, type McpField, type McpTool } from "../../lib/api-data";
import { keys } from "../../lib/platform";
import { useMcpTools } from "../../stores/mcpTools";
import { useBrowser } from "./browserKey";
import { seconds } from "./dataFormat";
import { vDtip } from "./tooltip";
import DIcon from "./DIcon.vue";
import McpLoginAction from "./McpLoginAction.vue";
import DSplitter from "./DSplitter.vue";
import ResultGrid from "./ResultGrid.vue";

const browser = useBrowser();
const tools = useMcpTools(browser.windowId);
const listWidth = ref(230);
const formHeight = ref(220);
/** Review choices until "Confirm" (tool → access) */
const choices = ref<Record<string, ToolAccess>>({});

watch(
  () => browser.serverId,
  (id) => {
    choices.value = {};
    void tools.load(id);
  },
  { immediate: true },
);

const values = computed(() => (tools.tool ? tools.fieldValues(tools.tool.name) : {}));
const state = computed(() => tools.current);
const run = computed(() => state.value?.run ?? null);
const info = computed(() => tools.tools?.info ?? browser.server?.mcp ?? null);
const ROLE: Record<string, string> = { tables: "table list", structure: "structure", query: "Data + Query" };
const ACCESS: { value: ToolAccess; label: string }[] = [
  { value: "read", label: "Read" },
  { value: "write", label: "Write" },
  { value: "excluded", label: "Excluded" },
];

function choice(t: McpTool): ToolAccess {
  return choices.value[t.name] ?? t.access;
}
function choose(t: McpTool, access: ToolAccess) {
  choices.value = { ...choices.value, [t.name]: access };
}
async function confirmReview() {
  const decisions = tools.pending.map((t) => ({ tool: t.name, access: choice(t) }));
  choices.value = {};
  await tools.review(decisions);
  // the sidebar said "no tool to list tables" while the tools waited for this review – read the tables now
  if (browser.catalogError || !browser.catalog?.tables.length) void browser.collectCatalog();
}
function stateTip(t: McpTool): string {
  if (t.runnable) return "Confirmed for reading – runs here and for AI assistants";
  if (t.state === "new") return "Not reviewed yet – confirm it below";
  if (t.state === "changed") return "Changed since your review – excluded until you confirm it again";
  return t.access === "write" ? "Writes – only AI assistants may call it, with your approval per call" : "Excluded – not offered, and refused when called";
}
function placeholder(f: McpField): string {
  if (f.defaultValue !== null) return `default: ${f.defaultValue}`;
  if (f.kind === "json") return "JSON, e.g. {\"a\": 1} or [1, 2]";
  if (f.kind === "integer" || f.kind === "number") return "number";
  return f.required ? "required" : "optional";
}
function setValue(name: string, value: string) {
  values.value[name] = value;
}
function keydown(event: KeyboardEvent) {
  if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
    event.preventDefault();
    void tools.run();
  }
}
function exportRows(selected: number[] | null = null) {
  const r = run.value;
  if (!r?.result || !r.resultId || !tools.tool) return;
  browser.exportRequest = {
    source: "query",
    name: tools.tool.name,
    result: r.result,
    resultId: r.resultId,
    visible: r.result.columns.map((_c, i) => i),
    selected,
    canFetchAll: false,
  };
}
</script>

<template>
  <div class="d-col d-grow" style="min-height: 0">
    <!-- server line: login, fetch, recognized tools -->
    <div class="d-bar d-caption" style="gap: 10px; padding: 5px 10px; flex-wrap: wrap">
      <DIcon name="sparkles" :size="13" style="color: var(--d-accent)" />
      <span v-if="info" class="d-muted">
        {{ info.toolCount === 1 ? "1 tool" : `${info.toolCount} tools` }}<template v-if="info.fetched"> · fetched {{ info.fetched }}</template>
      </span>
      <span v-if="info?.oauth" :class="info.loggedIn ? 'd-muted' : 'd-warn-text'">{{ info.loggedIn ? "logged in" : "not logged in" }}</span>
      <span v-if="info?.engineGuessed && info.query" v-dtip="'No tool mentions MySQL or PostgreSQL, so the Data and Query panes quote names MySQL-style'" class="d-faint">SQL dialect assumed: MySQL</span>
      <span class="d-spacer" />
      <button v-if="info?.oauth && !info.loggedIn" v-dtip="'Opens the server\'s login page in your browser'" class="d-link" :disabled="tools.busy !== null" @click="tools.login()">
        {{ tools.busy === "login" ? "Waiting for the browser…" : "Log in…" }}
      </button>
      <button v-dtip="'Read the tool list from the server again (tools/list)'" class="d-link d-row" style="gap: 3px" :disabled="tools.busy !== null" @click="tools.refresh()">
        <span v-if="tools.busy === 'refresh'" class="d-spinner" style="width: 10px; height: 10px" />
        <DIcon v-else name="reload" :size="11" /> Fetch Tools
      </button>
    </div>
    <div v-if="tools.error" class="d-bar d-caption d-error-text" style="padding: 5px 10px; user-select: text; white-space: pre-wrap">{{ tools.error }}</div>

    <!-- review of new / changed tools -->
    <div v-if="tools.pending.length" class="d-review">
      <div class="d-row" style="gap: 6px">
        <DIcon name="warning" :size="14" style="color: var(--d-orange)" />
        <b style="flex: none">{{ tools.pending.length === 1 ? "1 tool is waiting" : `${tools.pending.length} tools are waiting` }} for your review</b>
      </div>
      <span class="d-muted d-caption">The server's read-only hint is only a suggestion. Only tools you confirm for reading run here; the same decision applies to AI assistants.</span>
      <div v-for="t in tools.pending" :key="t.name" class="d-row" style="gap: 8px">
        <code class="d-ellipsis" style="width: 180px; flex: none">{{ t.name }}</code>
        <span v-if="t.state === 'changed'" class="d-error-text d-caption" style="flex: none">changed</span>
        <span v-dtip="t.description" class="d-ellipsis d-muted d-caption d-grow">{{ t.description }}</span>
        <span class="d-segmented">
          <button v-for="a in ACCESS" :key="a.value" :class="{ 'd-active': choice(t) === a.value }" @click="choose(t, a.value)">{{ a.label }}</button>
        </span>
      </div>
      <div class="d-row"><span class="d-spacer" /><button class="d-btn d-primary" :disabled="tools.busy !== null" @click="confirmReview">Confirm</button></div>
    </div>

    <div class="d-row d-grow" style="align-items: stretch; min-height: 0">
      <!-- tool list -->
      <div class="d-col" :style="{ width: `${listWidth}px`, flex: 'none', background: 'var(--d-side)' }">
        <div style="padding: 8px; flex: none"><input v-model="tools.search" class="d-input" style="width: 100%" placeholder="Filter tools" /></div>
        <div class="d-tree d-grow">
          <div
            v-for="t in tools.filtered"
            :key="t.name"
            v-dtip="stateTip(t)"
            class="d-tree-row"
            :class="{ 'd-tree-on': t.name === tools.toolName }"
            @click="tools.toolName = t.name"
          >
            <DIcon :name="t.runnable ? 'wrench' : 'lock'" :size="12" :class="{ 'd-faint': !t.runnable }" />
            <span class="d-ellipsis" style="flex: 1" :class="{ 'd-faint': !t.runnable && t.name !== tools.toolName }">{{ t.name }}</span>
            <span v-if="t.role" class="d-chip">{{ ROLE[t.role] }}</span>
          </div>
          <div v-if="!tools.filtered.length" class="d-center d-caption">
            <span v-if="tools.loading" class="d-spinner" />
            <span v-else class="d-muted">{{ tools.tools?.tools.length ? "No matching tools" : "No tools yet – Connect, or Fetch Tools." }}</span>
          </div>
        </div>
      </div>
      <DSplitter v-model:size="listWidth" axis="x" :min="170" :max="420" />

      <!-- form and answer -->
      <div v-if="tools.tool" class="d-col d-grow" style="min-width: 0" @keydown="keydown">
        <div class="d-col d-tool-form" :style="{ height: `${formHeight}px` }">
          <div class="d-row" style="gap: 8px">
            <b style="user-select: text">{{ tools.tool.name }}</b>
            <span v-if="tools.tool.role" class="d-chip">{{ ROLE[tools.tool.role] }}</span>
            <span class="d-spacer" />
            <button
              v-dtip="tools.tool.runnable ? `Run the tool (${keys('⌘↩')})` : stateTip(tools.tool)"
              class="d-btn d-primary d-row"
              style="gap: 4px"
              :disabled="!tools.tool.runnable || state?.loading"
              @click="tools.run()"
            >
              <DIcon name="play" :size="11" /> Run
            </button>
          </div>
          <p v-if="tools.tool.description" class="d-muted d-caption" style="margin: 0; white-space: pre-wrap; user-select: text">{{ tools.tool.description }}</p>
          <div v-if="tools.tool.fields.length" class="d-form-grid">
            <template v-for="f in tools.tool.fields" :key="f.name">
              <label v-dtip="f.description" class="d-caption" :class="{ 'd-muted': !f.required }">{{ f.name }}<span v-if="f.required" style="color: var(--d-error)"> *</span></label>
              <select v-if="f.kind === 'choice'" class="d-input" :value="values[f.name] ?? ''" @change="setValue(f.name, ($event.target as HTMLSelectElement).value)">
                <option value="">{{ f.required ? "– choose –" : "(not set)" }}</option>
                <option v-for="o in f.options" :key="o" :value="o">{{ o }}</option>
              </select>
              <select v-else-if="f.kind === 'boolean'" class="d-input" :value="values[f.name] ?? ''" @change="setValue(f.name, ($event.target as HTMLSelectElement).value)">
                <option value="">{{ f.defaultValue !== null ? `(default: ${f.defaultValue})` : "(not set)" }}</option>
                <option value="true">true</option>
                <option value="false">false</option>
              </select>
              <textarea
                v-else-if="f.kind === 'multiline' || f.kind === 'json'"
                class="d-input d-mono"
                rows="3"
                spellcheck="false"
                :placeholder="placeholder(f)"
                :value="values[f.name] ?? ''"
                @input="setValue(f.name, ($event.target as HTMLTextAreaElement).value)"
              />
              <input
                v-else
                class="d-input"
                :inputmode="f.kind === 'integer' || f.kind === 'number' ? 'decimal' : 'text'"
                :placeholder="placeholder(f)"
                :value="values[f.name] ?? ''"
                @input="setValue(f.name, ($event.target as HTMLInputElement).value)"
              />
            </template>
          </div>
          <span v-else class="d-faint d-caption">No arguments.</span>
        </div>
        <DSplitter v-model:size="formHeight" axis="y" :min="80" :max="700" />
        <div class="d-grow" style="position: relative; display: flex; min-height: 100px">
          <ResultGrid
            v-if="run?.result && state?.view === 'table'"
            class="d-grow"
            :result="run.result"
            :version="state.version"
            @export="exportRows($event)"
            @show-value="browser.showValue({ ...$event, context: tools.tool.name })"
          />
          <pre v-else-if="run && !run.error && state?.view !== 'table'" class="d-answer">{{ state?.view === "json" ? run.json : run.text }}</pre>
          <div class="d-overlay-msg">
            <div v-if="run?.error" class="d-error-card">
              <DIcon name="warning" :size="22" />
              <span style="white-space: pre-wrap">{{ run.error.message }}</span>
              <button v-if="run.error.kind === 'tunnel' && run.error.tunnel === 'disconnected'" class="d-link" @click="browser.connect()">Connect</button>
              <McpLoginAction :error="run.error" />
            </div>
            <span v-else-if="state?.loading && !run" class="d-spinner d-big" />
            <span v-else-if="run?.result && state?.view === 'table' && !run.result.rows.length" class="d-muted">No rows</span>
            <div v-else-if="!run" class="d-center" style="max-width: 520px">
              <span class="d-muted">{{ tools.tool.runnable ? `Fill in the arguments and press Run (${keys("⌘↩")}).` : stateTip(tools.tool) }}</span>
              <span class="d-faint d-caption">Answers that are lists of objects or tab-separated, Markdown or CSV tables are shown as a grid; anything else as JSON or text.</span>
            </div>
          </div>
        </div>
        <div class="d-bar d-foot d-caption">
          <span class="d-segmented">
            <button :class="{ 'd-active': state?.view === 'table' }" :disabled="!run?.result" @click="state && (state.view = 'table')">Table</button>
            <button :class="{ 'd-active': state?.view === 'json' }" :disabled="!run?.json" @click="state && (state.view = 'json')">JSON</button>
            <button :class="{ 'd-active': state?.view === 'text' }" :disabled="!run || !!run.error" @click="state && (state.view = 'text')">Text</button>
          </span>
          <span v-if="run?.result" class="d-num" style="flex: none">{{ run.result.rows.length === 1 ? "1 row" : `${run.result.rows.length.toLocaleString("en-US")} rows` }}</span>
          <span v-if="run?.note" v-dtip="run.note" class="d-warn-text d-ellipsis" style="max-width: 280px">{{ run.note }}</span>
          <span v-if="run?.elapsedMs != null" class="d-muted d-num" style="flex: none">{{ seconds(run.elapsedMs) }}</span>
          <button v-dtip="'Export the rows as CSV, JSON, SQL INSERT or Markdown – to a file or the clipboard'" class="d-link d-row" style="gap: 3px; flex: none" :disabled="!run?.result?.rows.length" @click="exportRows()">
            <DIcon name="export" :size="11" /> Export…
          </button>
          <span class="d-spacer" />
          <template v-if="run?.arguments">
            <code class="d-ellipsis d-muted" style="min-width: 0; max-width: 45%; user-select: text">{{ run.arguments.replace(/\s+/g, " ") }}</code>
            <button v-dtip="'Copy the arguments (JSON)'" class="d-icon-btn" @click="copyText(run.arguments)"><DIcon name="copy" :size="12" /></button>
          </template>
        </div>
      </div>
      <div v-else class="d-empty d-grow">
        <DIcon name="wrench" :size="34" />
        <h3>Choose a tool</h3>
        <p>Tools of {{ tools.tools?.title ?? browser.server?.title }}, each with a form built from its input schema. The tools for the table list, structure and queries are also used by the other panes.</p>
      </div>
    </div>
  </div>
</template>

<style>
.d-review {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  border-bottom: 1px solid var(--d-line);
  background: var(--d-accent-soft);
  flex: none;
}
.d-tool-form {
  gap: 8px;
  padding: 10px 12px;
  overflow-y: auto;
  flex: none;
}
.d-form-grid {
  display: grid;
  grid-template-columns: minmax(90px, max-content) 1fr;
  gap: 6px 10px;
  align-items: start;
}
.d-form-grid label {
  padding-top: 4px;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
/* only the tool form's text areas – an unscoped `.d-mono` gave every monospace span a resize grip (2026-12-17) */
textarea.d-mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 12px;
  resize: vertical;
}
.d-chip {
  flex: none;
  font-size: 10.5px;
  padding: 0 5px;
  border-radius: 4px;
  color: var(--d-accent);
  background: var(--d-accent-soft);
}
.d-tree-row.d-tree-on .d-chip {
  color: #fff;
  background: rgba(255, 255, 255, 0.25);
}
.d-answer {
  flex: 1;
  margin: 0;
  padding: 10px 12px;
  overflow: auto;
  font: 12px/1.45 ui-monospace, SFMono-Regular, Menlo, monospace;
  white-space: pre-wrap;
  user-select: text;
}
</style>
