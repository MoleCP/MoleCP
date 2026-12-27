<script setup lang="ts">
// Query pane: named tabs (saved per server; double-click renames, context menu rename / duplicate / close), SQL
// editor, database, limit, result grid. ⌘↩ / F9 runs the selection or the statement under the cursor – the engine
// puts SET @variables in and checks SELECT-only before anything reaches the server. Temporary tabs (clock icon, italic
// name – e.g. from MCP activity → "Open in Query") are not saved and gone when the app quits; "Keep" saves one. After a
// run the editor frames what was sent (SET statements used + the query). "Format" (⇧⌘F) lays out the selection or the
// whole tab readably – MCP queries arrive as one line. Unknown columns (red) and columns in WHERE / ON that no index
// can serve (notice) are underlined
// (`indexHints.ts`); after a run the engine reads the structures of the statement's tables for it.
import { computed, nextTick, onMounted, ref, watch } from "vue";
import { copyText, isNoSql } from "../../lib/api-data";
import { keys } from "../../lib/platform";
import { useBrowser } from "./browserKey";
import { seconds } from "./dataFormat";
import { hintLabel, hintTip, useIndexHints } from "./indexHints";
import { menuIcon, openMenu } from "./menu";
import { vDtip } from "./tooltip";
import { useDataShared } from "../../stores/dataShared";
import DatabaseLoginError from "./DatabaseLoginError.vue";
import DIcon from "./DIcon.vue";
import McpLoginAction from "./McpLoginAction.vue";
import DSplitter from "./DSplitter.vue";
import PlanView from "./PlanView.vue";
import QueryHistory from "./QueryHistory.vue";
import FunctionHintBar from "./FunctionHintBar.vue";
import ResultGrid from "./ResultGrid.vue";
import SqlEditor from "./SqlEditor.vue";
import SqlText from "./SqlText.vue";

const browser = useBrowser();
const shared = useDataShared();
const editorHeight = ref(180);
const editor = ref<InstanceType<typeof SqlEditor> | null>(null);
const renaming = ref<string | null>(null);
const renameText = ref("");
const renameInput = ref<HTMLInputElement[] | HTMLInputElement | null>(null);

const query = computed(() => browser.currentQuery);
// a tab opened for the user ("Open in Query"): caret into the editor – only the caret, nothing runs. Also on mount:
// the pane often appears together with the request, when the flag no longer changes.
function focusRequested() {
  if (!browser.focusEditor || !editor.value) return;
  browser.focusEditor = false;
  requestAnimationFrame(() => editor.value?.focus());
}
watch(() => [browser.focusEditor, query.value?.id] as const, focusRequested, { flush: "post" });
onMounted(focusRequested);
const outcome = computed(() => browser.currentOutcome);
const indexHints = useIndexHints(() =>
  browser.serverId && browser.engine && query.value
    ? { serverId: browser.serverId, engine: browser.engine, text: query.value.sql, filter: false, database: query.value.database, contextTable: null }
    : null,
);
// a finished run: the connection is up – read the structures of the statement's tables once
watch(
  () => outcome.value?.loading,
  (loading, before) => {
    if (before && !loading && outcome.value?.result && !outcome.value.plan) void indexHints.refresh(true);
  },
);
const hidden = computed(() => browser.hidden(browser.queryHiddenKey));
/** Why there is no Explain here (null = there is) – ADR 0080 */
const noExplain = computed(() =>
  browser.server?.kind === "mcp"
    ? "Explain is not available for MCP servers – their query tool runs SELECT only"
    : isNoSql(browser.engine)
      ? "Explain is not available for MongoDB, Redis and Elasticsearch"
      : null,
);
/** MongoDB, Elasticsearch: the request block under the cursor (blank lines separate requests); Redis: the line (ADR 0054). */
const queryPlaceholder = computed(() =>
  browser.engine === "mongodb"
    ? `db.orders.find({status: "paid"}).sort({_id: -1}).limit(20) – ${keys("⌘↩")} runs the request under the cursor (blank lines separate requests)`
    : browser.engine === "redis"
      ? `HGETALL user:1 – one read command per line, ${keys("⌘↩")} runs the line under the cursor`
      : browser.engine === "elasticsearch"
        ? `GET orders/_search\n{"query": {"term": {"status": "paid"}}, "size": 20}\n\nLike in Kibana's Dev Tools – ${keys("⌘↩")} runs the request under the cursor (blank lines separate requests)`
      : `SELECT … FROM … – ${keys("⌘↩")} runs the statement under the cursor`,
);
const complete = browser.completer(
  () => browser.currentQuery?.database ?? null,
  () => null,
);

function startRename(id: string, name: string) {
  renaming.value = id;
  renameText.value = name;
  void nextTick(() => {
    const el = Array.isArray(renameInput.value) ? renameInput.value[0] : renameInput.value;
    el?.focus();
    el?.select();
  });
}
function finishRename(save: boolean) {
  const id = renaming.value;
  renaming.value = null;
  if (save && id && renameText.value.trim()) void browser.renameQuery(id, renameText.value);
}
// middle click closes a tab like in a browser (user 2026-12-16) – press and release on the same tab. mousedown/up
// instead of auxclick: WebKit on older macOS has no auxclick; `prevent` keeps Linux / Windows from starting autoscroll.
const middlePressed = ref<string | null>(null);
function middleClose(id: string) {
  const pressed = middlePressed.value;
  middlePressed.value = null;
  if (pressed === id && renaming.value !== id && browser.queries.length > 1) void browser.closeQuery(id);
}
function tabMenu(event: MouseEvent, id: string, name: string, temporary: boolean) {
  event.preventDefault();
  openMenu(event.clientX, event.clientY, [
    { label: "Rename…", icon: menuIcon("pencil"), action: () => startRename(id, name) },
    { label: "Duplicate", icon: menuIcon("copy"), action: () => void browser.duplicateQuery(id) },
    temporary
      ? { label: "Keep (Save Query)", icon: menuIcon("save"), action: () => void browser.setQueryTemporary(id, false) }
      : { label: "Make Temporary", icon: menuIcon("clock"), action: () => void browser.setQueryTemporary(id, true) },
    { separator: true },
    { label: "Close", icon: menuIcon("x"), action: browser.queries.length > 1 ? () => void browser.closeQuery(id) : undefined },
  ]);
}
function setDatabase(value: string) {
  if (query.value) void browser.setQueryDatabase(query.value.id, value || null);
}
</script>

<template>
  <div class="d-col d-grow">
    <div class="d-bar d-qtabs" style="padding: 0 4px 0 6px">
      <div class="d-row d-grow" style="overflow-x: auto; gap: 2px; scrollbar-width: none">
        <div
          v-for="tab in browser.queries"
          :key="tab.id"
          v-dtip="(tab.temporary ? 'Temporary – not saved, gone when MoleCP quits\n\n' : '') + (tab.sql ? tab.sql.slice(0, 300) : tab.name)"
          class="d-qtab"
          :class="{ 'd-qtab-on': query?.id === tab.id, 'd-qtab-temp': tab.temporary }"
          @click="browser.selectQuery(tab.id)"
          @dblclick="startRename(tab.id, tab.name)"
          @contextmenu="tabMenu($event, tab.id, tab.name, tab.temporary)"
          @mousedown.middle.prevent="middlePressed = tab.id"
          @mouseup.middle="middleClose(tab.id)"
        >
          <DIcon :name="tab.temporary ? 'clock' : 'lines'" :size="11" class="d-muted" />
          <input
            v-if="renaming === tab.id"
            ref="renameInput"
            v-model="renameText"
            class="d-input"
            style="height: 18px; width: 140px"
            maxlength="60"
            @keydown.enter.prevent="finishRename(true)"
            @keydown.esc.prevent.stop="finishRename(false)"
            @blur="finishRename(true)"
            @click.stop
          />
          <span v-else class="d-ellipsis" style="max-width: 180px">{{ tab.name }}</span>
          <span v-if="browser.outcomes[tab.id]?.loading" class="d-spinner" style="width: 9px; height: 9px" />
          <button v-if="browser.queries.length > 1" v-dtip="tab.temporary ? 'Close the tab (or middle-click it)' : 'Close the tab – deletes the query (or middle-click the tab)'" class="d-icon-btn d-qclose" @click.stop="browser.closeQuery(tab.id)">
            <DIcon name="x" :size="9" />
          </button>
        </div>
      </div>
      <button v-dtip="'New query tab'" aria-label="New Query" class="d-icon-btn" @click="browser.newQuery()"><DIcon name="plus" /></button>
      <button v-dtip="'New temporary query tab – not saved, gone when MoleCP quits'" aria-label="New Temporary Query" class="d-icon-btn" @click="browser.newQuery('', undefined, true)">
        <DIcon name="clock" />
      </button>
    </div>
    <div class="d-bar">
      <button
        v-dtip="`Run the selection, or the statement under the cursor (${keys('⌘↩')} or F9) – SELECT only`"
        class="d-btn"
        :disabled="outcome?.loading || !query"
        @click="browser.runQuery()"
      >
        <span v-if="outcome?.loading" class="d-spinner" />
        <DIcon v-else name="play" :size="10" fill />
        Run
      </button>
      <button
        v-dtip="noExplain ?? 'Show how the database would run the statement under the cursor (EXPLAIN) – it does not run'"
        class="d-btn"
        :disabled="!!noExplain || outcome?.loading || !query"
        @click="browser.explainQuery()"
      >
        <DIcon name="search" :size="11" />
        Explain
      </button>
      <QueryHistory />
      <select
        v-if="query"
        v-dtip="'Unqualified table names resolve in this database'"
        class="d-select"
        style="max-width: 260px"
        :value="query.database ?? ''"
        @change="setDatabase(($event.target as HTMLSelectElement).value)"
      >
        <option value="">Login's default database</option>
        <option v-for="db in browser.databases" :key="db" :value="db">{{ db }}</option>
        <option v-if="query.database && !browser.databases.includes(query.database)" :value="query.database">{{ query.database }}</option>
      </select>
      <button
        v-dtip="`Format the selection, or the whole tab (${keys('⇧⌘F')}) – line breaks and indentation only, the SQL stays the same`"
        class="d-btn"
        :disabled="!query?.sql.trim() || isNoSql(browser.engine)"
        @click="browser.formatQuery()"
      >
        <DIcon name="format" :size="11" />
        Format
      </button>
      <span v-if="indexHints.errors.value.length" v-dtip="hintTip(indexHints.errors.value)" class="d-error-text d-row d-caption" style="gap: 3px; white-space: nowrap">
        <DIcon name="warning" :size="11" /> {{ hintLabel(indexHints.errors.value) }}
      </span>
      <span v-if="indexHints.notices.value.length" v-dtip="hintTip(indexHints.notices.value)" class="d-muted d-row d-caption" style="gap: 3px; white-space: nowrap">
        <DIcon name="info" :size="11" style="color: var(--d-accent)" /> {{ hintLabel(indexHints.notices.value) }}
      </span>
      <span class="d-spacer" />
      <template v-if="query?.temporary">
        <span v-dtip="'This tab is not saved – it is gone when MoleCP quits'" class="d-muted d-caption d-row" style="gap: 4px"><DIcon name="clock" :size="11" />Temporary</span>
        <button v-dtip="'Save this query tab like the others'" class="d-link d-row" style="gap: 3px" @click="browser.setQueryTemporary(query.id, false)">
          <DIcon name="save" :size="11" /> Keep
        </button>
      </template>
      <span class="d-muted d-caption">Limit</span>
      <input
        v-model="browser.limitText"
        v-dtip="`At most this many rows are shown (1–${shared.settings.maxLimit.toLocaleString('en-US')})`"
        class="d-input d-num"
        style="width: 62px; text-align: right"
        @keydown.enter="browser.storeLimit()"
        @blur="browser.storeLimit()"
      />
    </div>
    <div class="d-col" :style="{ height: `${editorHeight}px`, flex: 'none' }">
      <SqlEditor
        v-if="query"
        ref="editor"
        class="d-grow"
        :model-value="query.sql"
        :doc-id="`${browser.serverId}|${query.id}`"
        :engine="browser.engine ?? 'mysql'"
        :complete="complete"
        :ran="outcome?.ran ?? null"
        :index-hints="indexHints.hints.value"
        :placeholder="queryPlaceholder"
        @update:model-value="browser.updateSql(query.id, $event)"
        @selection="browser.editorSelection = $event"
        @run="browser.runQuery()"
        @format="browser.formatQuery()"
        @hint="browser.functionHint = $event"
      />
      <FunctionHintBar v-if="browser.functionHint" :hint="browser.functionHint" />
    </div>
    <DSplitter v-model:size="editorHeight" axis="y" :min="70" :max="900" />
    <div class="d-grow" style="position: relative; display: flex; min-height: 120px">
      <PlanView
        v-if="outcome?.plan && outcome.result"
        class="d-grow"
        :plan="outcome.plan"
        :result="outcome.result"
        :version="outcome.version"
        @sort="(column) => browser.sortQueryResult(column)"
        @export="browser.exportQuery($event)"
        @show-value="browser.showValue({ ...$event, context: `Plan – ${query?.name ?? 'Query'}` })"
      />
      <ResultGrid
        v-else-if="outcome?.result"
        class="d-grow"
        :result="outcome.result"
        :version="outcome.version"
        :order="outcome.sortColumn ? [{ column: outcome.sortColumn, descending: outcome.descending }] : []"
        :hidden="hidden"
        @sort="(column) => browser.sortQueryResult(column)"
        @hide="browser.setHidden(browser.queryHiddenKey, $event)"
        @export="browser.exportQuery($event)"
        @show-value="browser.showValue({ ...$event, context: query?.name ?? 'Query' })"
      />
      <div class="d-overlay-msg">
        <div v-if="outcome?.error" class="d-error-card">
          <DIcon name="warning" :size="22" />
          <DatabaseLoginError v-if="outcome.error.databaseLogin" :problem="outcome.error.databaseLogin" />
          <span v-else>{{ outcome.error.message }}</span>
          <button v-if="outcome.error.kind === 'tunnel' && outcome.error.tunnel === 'disconnected'" class="d-link" @click="browser.connect()">Connect</button>
          <McpLoginAction :error="outcome.error" />
        </div>
        <span v-else-if="outcome?.loading && !outcome.result" class="d-spinner d-big" />
        <span v-else-if="outcome?.result && !outcome.result.rows.length" class="d-muted">No rows</span>
        <div v-else-if="!outcome?.result" class="d-center" style="max-width: 560px">
          <span class="d-muted">Write a SELECT query and press {{ keys("⌘↩") }}.</span>
          <span class="d-faint d-caption">
            Several queries in one tab: separate them with ; – {{ keys("⌘↩") }} runs the one under the cursor (or the selection). SET @name = value; above a query: the value
            is put into the query (MySQL).
          </span>
        </div>
      </div>
    </div>
    <div class="d-bar d-foot d-caption">
      <span v-if="outcome?.plan" class="d-muted">Plan – the query did not run</span>
      <template v-else-if="outcome?.result">
        <span class="d-num">{{ outcome.result.rows.length === 1 ? "1 row" : `${outcome.result.rows.length.toLocaleString("en-US")} rows` }}</span>
        <span v-if="outcome.more" class="d-warn-text">– more rows exist (limit {{ browser.limit }})</span>
      </template>
      <span v-if="outcome?.elapsedMs != null" class="d-muted d-num">{{ seconds(outcome.elapsedMs) }}</span>
      <span v-if="outcome?.variables.length" v-dtip="'Substituted into the query before sending:\n' + outcome.variables.join('\n')" class="d-muted">
        {{ outcome.variables.length === 1 ? "1 variable" : `${outcome.variables.length} variables` }}
      </span>
      <span v-if="hidden.length && !outcome?.plan" class="d-row" style="gap: 4px">
        <span v-dtip="[...hidden].sort().join(', ')" class="d-muted">{{ hidden.length === 1 ? "1 hidden column" : `${hidden.length} hidden columns` }}</span>
        <button class="d-link" @click="browser.setHidden(browser.queryHiddenKey, [])">Show All</button>
      </span>
      <button v-dtip="'Export the rows as CSV, JSON, SQL INSERT or Markdown – to a file or the clipboard'" class="d-link d-row" style="gap: 3px" :disabled="!outcome?.result?.rows.length" @click="browser.exportQuery()">
        <DIcon name="export" :size="11" /> Export…
      </button>
      <span class="d-spacer" />
      <template v-if="outcome?.sql">
        <SqlText class="d-ellipsis" style="user-select: text; max-width: 60%" :sql="outcome.sql" :engine="browser.engine ?? 'mysql'" />
        <button v-dtip="'Copy the SQL'" class="d-icon-btn" @click="copyText(outcome.sql)"><DIcon name="copy" :size="12" /></button>
      </template>
    </div>
  </div>
</template>

<style>
.d-qtabs {
  min-height: 30px;
}
.d-qtab {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 2px 6px 2px 8px;
  border-radius: 5px;
  cursor: default;
  white-space: nowrap;
  flex: none;
  height: 22px;
}
.d-qtab:hover {
  background: var(--d-hover);
}
.d-qtab.d-qtab-on {
  background: var(--d-accent-soft);
}
.d-qtab.d-qtab-temp .d-ellipsis {
  font-style: italic;
}
.d-qclose {
  height: 16px;
  min-width: 16px;
  padding: 0;
}
</style>
