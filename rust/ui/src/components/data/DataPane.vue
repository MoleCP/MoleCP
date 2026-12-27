<script setup lang="ts">
// Data pane: toolbar (Sorting, Columns, limit, paging, reload, reset, Open in Query), WHERE filter (history, SQL
// field with completion, Apply; unknown columns (red) and columns no index can serve (notice) are underlined –
// `indexHints.ts`), grid, footer (rows, sort, Count, time, hidden columns, Export, executed SQL).
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { copyText, isNoSql } from "../../lib/api-data";
import { keys, shiftClick } from "../../lib/platform";
import { useBrowser } from "./browserKey";
import { seconds } from "./dataFormat";
import { hintLabel, hintTip, useIndexHints } from "./indexHints";
import { openMenuBelow, type MenuItem } from "./menu";
import { vDtip } from "./tooltip";
import { useDataShared } from "../../stores/dataShared";
import ColumnsPopover from "./ColumnsPopover.vue";
import DatabaseLoginError from "./DatabaseLoginError.vue";
import DIcon from "./DIcon.vue";
import McpLoginAction from "./McpLoginAction.vue";
import DPopover from "./DPopover.vue";
import FunctionHintBar from "./FunctionHintBar.vue";
import ResultGrid from "./ResultGrid.vue";
import SortingPopover from "./SortingPopover.vue";
import SqlEditor from "./SqlEditor.vue";
import SqlText from "./SqlText.vue";

const browser = useBrowser();
const shared = useDataShared();
const hidden = computed(() => browser.hidden(browser.tableHiddenKey));
const shownColumns = computed(() => browser.allColumns.filter((c) => !hidden.value.includes(c)).length);
const history = computed(() => shared.filtersOf(browser.tableHiddenKey));
/** MongoDB / Redis / Elasticsearch (ADR 0054, 0084): the filter is a document / a key pattern / a query – no SQL completion, quick filters or "Open in
 *  Query" (they build SQL). */
const noSql = computed(() => isNoSql(browser.engine));
const filterLabel = computed(() => (browser.engine === "mongodb" ? "{ }" : browser.engine === "redis" ? "MATCH" : browser.engine === "elasticsearch" ? "QUERY" : "WHERE"));
const filterTip = computed(() =>
  browser.engine === "mongodb"
    ? "Filter document like in find() – e.g. {status: \"paid\", total: {$gt: 10}}"
    : browser.engine === "redis"
      ? "Key pattern (glob) instead of the group's – e.g. user:1* or session:*:token"
      : browser.engine === "elasticsearch"
        ? "Lucene text – status:paid AND total:>10 – or a query clause like {\"range\": {\"total\": {\"gt\": 10}}}"
      : "WHERE condition – completes columns and tables while typing (Esc shows all, ↑↓ choose, Return/Tab insert)",
);
const filterPlaceholder = computed(() =>
  browser.engine === "mongodb"
    ? "e.g. {status: \"paid\", created: {$gte: ISODate(\"2026-11-01\")}}"
    : browser.engine === "redis"
      ? "e.g. user:1* – a key pattern"
      : browser.engine === "elasticsearch"
        ? "e.g. status:paid AND total:>10 – or {\"term\": {\"status\": \"paid\"}}"
      : "e.g. id IN (10, 20, 33, 45) AND created_at > '2026-11-01' – Esc lists columns",
);
const sqlComplete = browser.completer(
  () => browser.tableDatabase,
  () => browser.tableId,
);
const filterEditor = ref<InstanceType<typeof SqlEditor> | null>(null);
// asked again when the structure arrives (it is read for the header marks anyway)
const indexHints = useIndexHints(
  () =>
    browser.serverId && browser.engine && browser.tableId
      ? { serverId: browser.serverId, engine: browser.engine, text: browser.filter, filter: true, database: browser.tableDatabase, contextTable: browser.tableId }
      : null,
  () => browser.structure,
);
// opened from the MCP activity with a pattern in the filter field: caret there to refine it (also on mount – the pane
// appears together with the request)
function focusRequested() {
  if (!browser.focusFilter || !filterEditor.value) return;
  browser.focusFilter = false;
  requestAnimationFrame(() => filterEditor.value?.focus());
}
watch(() => browser.focusFilter, focusRequested, { flush: "post" });
onMounted(focusRequested);
const firstRow = computed(() => browser.offset + (browser.result?.rows.length ? 1 : 0));

function historyMenu(event: MouseEvent) {
  const items: MenuItem[] = history.value.length
    ? history.value.map((filter) => ({ label: filter.length > 90 ? filter.slice(0, 90) + "…" : filter, action: () => ((browser.filter = filter), browser.applyFilter()) }))
    : [{ header: "No filters yet – applied filters are remembered here" }];
  if (history.value.length) items.push({ separator: true }, { label: "Clear History", action: () => void shared.clearFilters(browser.tableHiddenKey) });
  openMenuBelow(event.currentTarget as HTMLElement, items);
}

// ⌘R reload, F9 apply – the web view would otherwise reload the page on ⌘R
function key(event: KeyboardEvent) {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "r") {
    event.preventDefault();
    void browser.loadData();
  } else if (event.key === "F9") {
    event.preventDefault();
    browser.applyFilter();
  }
}
onMounted(() => window.addEventListener("keydown", key));
onBeforeUnmount(() => window.removeEventListener("keydown", key));
</script>

<template>
  <div class="d-col d-grow">
    <div class="d-bar">
      <DPopover :open="browser.sortingOpen" :width="380" @close="browser.sortingOpen = false">
        <template #trigger>
          <button v-dtip="`Sort by one or more columns – or click a column header (${shiftClick()} adds more)`" class="d-btn" @click="browser.sortingOpen = !browser.sortingOpen">
            <DIcon name="sort" :size="12" /> {{ browser.order.length ? `Sorting (${browser.order.length})` : "Sorting" }}
          </button>
        </template>
        <SortingPopover />
      </DPopover>
      <DPopover :open="browser.columnsOpen" :width="340" @close="browser.columnsOpen = false">
        <template #trigger>
          <button v-dtip="'Show or hide columns – or right-click a column header'" class="d-btn" @click="browser.columnsOpen = !browser.columnsOpen">
            <DIcon name="columns" :size="12" /> Columns ({{ shownColumns }}/{{ browser.allColumns.length }})
          </button>
        </template>
        <ColumnsPopover />
      </DPopover>
      <span class="d-spacer" />
      <span class="d-muted d-caption">Limit</span>
      <input
        v-model="browser.limitText"
        v-dtip="`Rows per page (1–${shared.settings.maxLimit.toLocaleString('en-US')}), applied with Return`"
        class="d-input d-num"
        style="width: 62px; text-align: right"
        @keydown.enter="browser.applyLimit()"
      />
      <button v-dtip="'First page'" class="d-icon-btn" :disabled="browser.offset === 0 || browser.loading" @click="browser.firstPage()"><DIcon name="first-page" /></button>
      <button v-dtip="`Previous ${browser.limit} rows`" class="d-icon-btn" :disabled="browser.offset === 0 || browser.loading" @click="browser.previousPage()">
        <DIcon name="chevron-left" />
      </button>
      <button v-dtip="`Next ${browser.limit} rows`" class="d-icon-btn" :disabled="!browser.hasNextPage || browser.loading" @click="browser.nextPage()"><DIcon name="chevron-right" /></button>
      <button v-dtip="`Reload (${keys('⌘R')})`" class="d-icon-btn" @click="browser.loadData()">
        <span v-if="browser.loading" class="d-spinner" />
        <DIcon v-else name="reload" />
      </button>
      <span style="width: 1px; height: 18px; background: var(--d-line)" />
      <button v-dtip="'Reset filter, sort and page'" class="d-icon-btn" :disabled="browser.isReset || browser.loading" @click="browser.resetView()"><DIcon name="reset" /></button>
      <button
        v-dtip="'Open these rows in a new query tab – with the visible columns, filter, sort, limit, page and database'"
        class="d-btn"
        :disabled="!browser.result || noSql"
        @click="browser.openDataInQuery()"
      >
        <DIcon name="open-query" :size="12" /> Open in Query
      </button>
    </div>
    <div class="d-bar" style="background: var(--d-bg)">
      <button
        v-dtip="history.length ? `Last ${history.length} filters of this table – pick one to apply it again` : 'Filter history – the last 10 filters applied to this table are remembered here'"
        class="d-link d-row"
        style="gap: 2px"
        :style="{ color: history.length ? 'var(--d-accent)' : 'var(--d-muted)' }"
        @click="historyMenu"
      >
        <span class="d-mono" style="font-size: 11px">{{ filterLabel }}</span><DIcon name="history" :size="11" />
      </button>
      <SqlEditor
        ref="filterEditor"
        v-dtip="indexHints.current.value.length ? null : filterTip"
        class="d-grow"
        :model-value="browser.filter"
        :engine="browser.engine ?? 'mysql'"
        single-line
        :focus-on-switch="false"
        :placeholder="filterPlaceholder"
        :complete="noSql ? null : sqlComplete"
        :index-hints="indexHints.hints.value"
        @update:model-value="browser.filter = $event"
        @submit="browser.applyFilter()"
        @hint="browser.functionHint = $event"
      />
      <span
        v-if="indexHints.errors.value.length"
        v-dtip="hintTip(indexHints.errors.value)"
        class="d-error-text d-row d-caption"
        style="gap: 3px; flex: none; white-space: nowrap"
      >
        <DIcon name="warning" :size="11" /> {{ hintLabel(indexHints.errors.value) }}
      </span>
      <span
        v-if="indexHints.notices.value.length"
        v-dtip="hintTip(indexHints.notices.value)"
        class="d-muted d-row d-caption"
        style="gap: 3px; flex: none; white-space: nowrap"
      >
        <DIcon name="info" :size="11" style="color: var(--d-accent)" /> {{ hintLabel(indexHints.notices.value) }}
      </span>
      <button v-dtip="'Apply the filter (Return or F9)'" class="d-btn" :disabled="browser.loading" @click="browser.applyFilter()">Apply</button>
      <button v-dtip="'Clear the filter'" class="d-icon-btn" :disabled="!browser.filter && !browser.appliedFilter" @click="browser.clearFilter()"><DIcon name="x-circle" /></button>
    </div>
    <FunctionHintBar v-if="browser.functionHint" :hint="browser.functionHint" />
    <div class="d-grow" style="position: relative; display: flex; border-top: 1px solid var(--d-line)">
      <ResultGrid
        v-if="browser.result"
        class="d-grow"
        :result="browser.result"
        :version="browser.resultVersion"
        :order="browser.order"
        :fallback-columns="browser.table?.columns.map((c) => c.name) ?? []"
        :types="browser.columnTypes"
        :marks="browser.structure?.columnMarks ?? {}"
        :hidden="hidden"
        server-sort
        :quick-filter="!noSql"
        :open-in-query="!noSql"
        @sort="(column, additive) => browser.sort(column, additive)"
        @set-order="browser.setOrder($event)"
        @filter="(column, values) => browser.addFilter(column, values)"
        @hide="browser.setHidden(browser.tableHiddenKey, $event)"
        @export="browser.exportTable($event)"
        @open-in-query="browser.openDataInQuery($event)"
        @show-value="browser.showValue({ ...$event, context: browser.table?.qualifiedName ?? '' })"
      />
      <div class="d-overlay-msg">
        <div v-if="browser.error" class="d-error-card">
          <DIcon name="warning" :size="22" />
          <DatabaseLoginError v-if="browser.error.databaseLogin" :problem="browser.error.databaseLogin" />
          <span v-else>{{ browser.error.message }}</span>
          <button v-if="browser.error.kind === 'tunnel' && browser.error.tunnel === 'disconnected'" class="d-link" @click="browser.connect()">Connect</button>
          <McpLoginAction :error="browser.error" />
          <!-- SQLite copy (ADR 0052): the server was not reachable or the copy is gone – fetch the file again -->
          <button v-if="browser.sqliteCopy" class="d-link" :disabled="browser.collecting" @click="browser.collectCatalog()">Fetch fresh copy</button>
        </div>
        <span v-else-if="browser.loading && !browser.result" class="d-spinner d-big" />
        <span v-else-if="browser.result && !browser.result.rows.length" class="d-muted">{{ browser.appliedFilter ? "No rows match the filter" : "No rows" }}</span>
      </div>
    </div>
    <div class="d-bar d-foot d-caption">
      <span v-if="browser.result" class="d-num">Rows {{ firstRow }}–{{ browser.offset + browser.result.rows.length }}</span>
      <span v-if="browser.order.length" class="d-row d-muted" style="gap: 3px">
        <span class="d-ellipsis">Sorted: {{ browser.order.map((k) => k.column + (k.descending ? " ↓" : " ↑")).join(", ") }}</span>
        <button v-dtip="'Clear the sort'" class="d-icon-btn" style="height: 16px; min-width: 16px; padding: 0" @click="browser.setOrder([])"><DIcon name="x-circle" :size="11" /></button>
      </span>
      <span v-if="browser.total" class="d-muted">of {{ browser.total }}</span>
      <button v-else-if="browser.result" v-dtip="'Count all rows matching the filter (SELECT COUNT(*) – can be slow on big tables)'" class="d-link" @click="browser.countRows()">Count</button>
      <span v-if="browser.elapsedMs !== null" class="d-muted d-num">{{ seconds(browser.elapsedMs) }}</span>
      <span v-if="hidden.length" class="d-row" style="gap: 4px">
        <span v-dtip="[...hidden].sort().join(', ')" class="d-muted">{{ hidden.length === 1 ? "1 hidden column" : `${hidden.length} hidden columns` }}</span>
        <button class="d-link" @click="browser.setHidden(browser.tableHiddenKey, [])">Show All</button>
      </span>
      <button
        v-dtip="'Export the rows as CSV, JSON, SQL INSERT or Markdown – to a file or the clipboard'"
        class="d-link d-row"
        style="gap: 3px"
        :disabled="!browser.result?.rows.length"
        @click="browser.exportTable()"
      >
        <DIcon name="export" :size="11" /> Export…
      </button>
      <span class="d-spacer" />
      <SqlText class="d-ellipsis" style="user-select: text; max-width: 60%" :sql="browser.sql" :engine="browser.engine ?? 'mysql'" />
      <button v-dtip="'Copy the SQL'" class="d-icon-btn" :disabled="!browser.sql" @click="copyText(browser.sql)"><DIcon name="copy" :size="12" /></button>
    </div>
  </div>
</template>
