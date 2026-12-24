<script setup lang="ts">
// Schema overview (click on a schema in the sidebar): every table with engine, row estimate, sizes, collation,
// auto increment, created / updated and comment – sortable, searchable; a click opens the table. Collations in use
// are listed on top: mixed collations make MySQL joins fail ("Illegal mix of collations") or skip indexes.
import { computed, h, ref } from "vue";
import type { TableInfo } from "../../lib/api-data";
import { useBrowser } from "./browserKey";
import { byteSize, groupedNumber } from "./dataFormat";
import { hideTip, showTip, tipPlain, vDtip } from "./tooltip";
import DatabaseLoginError from "./DatabaseLoginError.vue";
import DIcon from "./DIcon.vue";
import { phraseQuery } from "../../lib/search";

const browser = useBrowser();

type SortColumn = "name" | "rows" | "dataBytes" | "indexBytes" | "engine" | "collation" | "autoIncrement" | "created" | "updated" | "comment";
const sortColumn = ref<SortColumn>("name");
const descending = ref(false);

const ROWS_TIP =
  "Estimated from the server's statistics, not counted. InnoDB estimates can be far off, and MySQL 8 caches them (information_schema_stats_expiry, default 24 h). For an exact number, use Count in the Data pane.";

const columns: { id: SortColumn; title: string; numeric?: boolean; tip?: string }[] = [
  { id: "name", title: "Name" },
  { id: "rows", title: "Rows ≈", numeric: true, tip: ROWS_TIP },
  { id: "dataBytes", title: "Data", numeric: true, tip: "Size of the table data (PostgreSQL: incl. TOAST)" },
  { id: "indexBytes", title: "Index", numeric: true, tip: "Size of all indexes" },
  { id: "engine", title: "Engine", tip: "MySQL storage engine / PostgreSQL access method" },
  { id: "collation", title: "Collation", tip: "Default collation of the table – a warning sign marks columns with another collation" },
  { id: "autoIncrement", title: "Auto inc.", numeric: true, tip: "Next AUTO_INCREMENT value" },
  { id: "created", title: "Created" },
  { id: "updated", title: "Updated", tip: "Last data change (MySQL; InnoDB: since the last server restart only)" },
  { id: "comment", title: "Comment" },
];

/** Columns without any value (PostgreSQL has no times, collation per table or auto increment) are left out. */
const shownColumns = computed(() => {
  const tables = browser.overview?.tables ?? [];
  return columns.filter((c) => c.id === "name" || c.id === "comment" || tables.some((t) => t[c.id] !== null && t[c.id] !== ""));
});

/** Columns with another collation than their table's, per table */
const otherByTable = computed(() => {
  const map = new Map<string, { column: string; collation: string }[]>();
  for (const entry of browser.overview?.otherCollations ?? []) {
    const list = map.get(entry.table) ?? [];
    list.push({ column: entry.column, collation: entry.collation });
    map.set(entry.table, list);
  }
  return map;
});

const filtered = computed(() => {
  const tables = browser.overview?.tables ?? [];
  const query = phraseQuery(browser.overviewSearch);
  const hits = query.empty
    ? tables
    : tables.filter((t) => query.matches(t.name, t.comment, t.engine, t.collation, ...(otherByTable.value.get(t.name) ?? []).map((c) => c.collation)));
  const key = sortColumn.value;
  const sign = descending.value ? -1 : 1;
  return [...hits].sort((a, b) => {
    const x = a[key];
    const y = b[key];
    if (x === y) return a.name.localeCompare(b.name);
    // empty values last in both directions
    if (x === null || x === "") return 1;
    if (y === null || y === "") return -1;
    return sign * (typeof x === "number" && typeof y === "number" ? x - y : String(x).localeCompare(String(y), undefined, { numeric: true }));
  });
});

const totals = computed(() => {
  const tables = browser.overview?.tables ?? [];
  const sum = (pick: (t: TableInfo) => number | null) => tables.reduce((n, t) => n + (pick(t) ?? 0), 0);
  return {
    tables: tables.filter((t) => !t.view).length,
    views: tables.filter((t) => t.view).length,
    rows: sum((t) => t.rows),
    data: sum((t) => t.dataBytes),
    index: sum((t) => t.indexBytes),
  };
});

const mixed = computed(() => (browser.overview?.collations.length ?? 0) > 1);

function sortBy(id: SortColumn) {
  if (sortColumn.value === id) descending.value = !descending.value;
  else {
    sortColumn.value = id;
    // sizes and counts: biggest first
    descending.value = columns.find((c) => c.id === id)?.numeric === true;
  }
}

function open(table: TableInfo) {
  const schema = browser.overview?.schema;
  if (schema) browser.selectTable(`${schema}.${table.name}`);
}

function cell(table: TableInfo, id: SortColumn): string {
  switch (id) {
    case "rows":
    case "autoIncrement":
      return table[id] === null ? "" : groupedNumber(table[id]);
    case "dataBytes":
    case "indexBytes":
      return table[id] === null ? "" : byteSize(table[id]);
    default:
      return table[id] ?? "";
  }
}

function sizeTip(event: MouseEvent, table: TableInfo) {
  const parts = [
    table.dataBytes !== null ? `Data ${byteSize(table.dataBytes)}` : null,
    table.indexBytes !== null ? `Index ${byteSize(table.indexBytes)}` : null,
    table.freeBytes ? `Free ${byteSize(table.freeBytes)} (allocated, unused)` : null,
    table.rowFormat ? `Row format ${table.rowFormat}` : null,
  ].filter((p): p is string => p !== null);
  if (parts.length) showTip(`overview size ${table.name}`, event.clientX, event.clientY, () => tipPlain(parts.join("\n")));
}

function collationTip(event: MouseEvent, table: TableInfo) {
  const others = otherByTable.value.get(table.name) ?? [];
  if (!others.length) return;
  const base = table.collation ?? "the database's collation";
  showTip(`overview collation ${table.name}`, event.clientX, event.clientY, () =>
    h("div", [
      h("span", { class: "t-title" }, `${others.length} ${others.length === 1 ? "column differs" : "columns differ"} from ${base}`),
      ...others.slice(0, 25).flatMap((c) => ["\n", h("span", { class: "t-mono" }, c.column), "  ", h("span", { style: "color: var(--d-warn)" }, c.collation)]),
      others.length > 25 ? `\n… ${others.length - 25} more` : "",
      "\n",
      h("span", { class: "t-hint" }, "Joins and comparisons with columns of another collation may need COLLATE and may not use an index"),
    ]),
  );
}

function cutTip(event: MouseEvent, key: string, text: string) {
  const el = event.currentTarget as HTMLElement;
  if (el.scrollWidth > el.clientWidth) showTip(`overview ${key}`, event.clientX, event.clientY, () => tipPlain(text));
}
</script>

<template>
  <div v-if="browser.overview" class="d-col d-grow">
    <div class="d-bar" style="background: var(--d-bg)">
      <DIcon name="search" class="d-muted" />
      <input v-model="browser.overviewSearch" class="d-input d-grow" style="border: none; box-shadow: none" placeholder="Find table (name, comment, engine or collation)" />
      <template v-if="browser.overviewSearch">
        <span class="d-muted d-caption d-num">{{ filtered.length }} of {{ browser.overview.tables.length }}</span>
        <button class="d-icon-btn" @click="browser.overviewSearch = ''"><DIcon name="x-circle" /></button>
      </template>
      <button v-dtip="'Read the overview again'" class="d-icon-btn" :disabled="browser.loadingOverview" @click="browser.loadOverview(true)">
        <span v-if="browser.loadingOverview" class="d-spinner" />
        <DIcon v-else name="reload" />
      </button>
    </div>
    <div class="d-schema-summary d-caption">
      <span>
        <b class="d-num">{{ totals.tables.toLocaleString("en-US") }}</b> {{ totals.tables === 1 ? "table" : "tables" }}<template v-if="totals.views">
          · <b class="d-num">{{ totals.views.toLocaleString("en-US") }}</b> {{ totals.views === 1 ? "view" : "views" }}</template
        >
      </span>
      <span v-dtip="ROWS_TIP" class="d-muted">≈ {{ groupedNumber(totals.rows) }} rows</span>
      <span class="d-muted">Data {{ byteSize(totals.data) }} · Index {{ byteSize(totals.index) }}</span>
      <span v-if="browser.overview.collation" v-dtip="'Default for new tables and columns of this schema (PostgreSQL: of the database)'" class="d-muted">
        Default: <span class="d-mono" style="color: var(--d-fg)">{{ browser.overview.charset ? `${browser.overview.charset} / ` : "" }}{{ browser.overview.collation }}</span>
      </span>
      <span v-if="browser.overview.truncated" class="d-error-text">Only the first {{ browser.overview.tables.length.toLocaleString("en-US") }} tables</span>
    </div>
    <div v-if="browser.overview.collations.length" class="d-schema-collations d-caption">
      <span class="d-muted">Collations</span>
      <button
        v-for="(use, index) in browser.overview.collations"
        :key="use.collation"
        v-dtip="`Show the tables using ${use.collation}`"
        class="d-schema-chip d-mono"
        :class="{ 'd-schema-chip-warn': mixed && index > 0 }"
        @click="browser.overviewSearch = use.collation"
      >
        {{ use.collation }}
        <span class="d-num">{{ [use.tables ? `${use.tables} ${use.tables === 1 ? "table" : "tables"}` : "", use.columns ? `${use.columns} ${use.columns === 1 ? "column" : "columns"}` : ""].filter(Boolean).join(" · ") }}</span>
      </button>
      <span v-if="mixed" class="d-row" style="gap: 4px; color: var(--d-warn)">
        <DIcon name="warning" :size="12" /> Mixed collations – joins across them may need COLLATE and skip indexes
      </span>
    </div>
    <div class="d-grow d-struct-table">
      <table>
        <thead>
          <tr>
            <th
              v-for="c in shownColumns"
              :key="c.id"
              v-dtip="c.tip ?? ''"
              class="d-schema-th"
              :style="{ textAlign: c.numeric ? 'right' : 'left' }"
              @click="sortBy(c.id)"
            >
              {{ c.title }}
              <DIcon v-if="sortColumn === c.id" :name="descending ? 'arrow-down' : 'arrow-up'" :size="9" />
            </th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="t in filtered" :key="t.name" class="d-schema-row" @click="open(t)">
            <template v-for="c in shownColumns" :key="c.id">
              <td v-if="c.id === 'name'" style="font-weight: 500" @mouseenter="cutTip($event, `name ${t.name}`, t.name)" @mouseleave="hideTip()">
                <span class="d-row" style="gap: 5px">
                  <DIcon :name="t.view ? 'eye' : 'table'" :size="12" class="d-muted" />
                  <span class="d-ellipsis">{{ t.name }}</span>
                </span>
              </td>
              <td v-else-if="c.id === 'dataBytes' || c.id === 'indexBytes'" class="d-num" style="text-align: right" @mouseenter="sizeTip($event, t)" @mouseleave="hideTip()">
                {{ cell(t, c.id) }}
              </td>
              <td v-else-if="c.id === 'collation'" class="d-mono" @mouseenter="collationTip($event, t)" @mouseleave="hideTip()">
                <span class="d-row" style="gap: 4px">
                  <span class="d-ellipsis">{{ t.collation ?? "" }}</span>
                  <span v-if="otherByTable.get(t.name)?.length" class="d-row" style="gap: 2px; color: var(--d-warn)">
                    <DIcon name="warning" :size="11" /><span class="d-caption d-num">{{ otherByTable.get(t.name)?.length }}</span>
                  </span>
                </span>
              </td>
              <td
                v-else-if="c.id === 'comment'"
                class="d-muted"
                style="max-width: 420px"
                @mouseenter="cutTip($event, `comment ${t.name}`, t.comment)"
                @mouseleave="hideTip()"
              >
                {{ t.view && !t.comment ? t.kind.toLowerCase() : t.comment }}
              </td>
              <td v-else :class="{ 'd-num': c.numeric, 'd-muted': c.id === 'created' || c.id === 'updated' }" :style="{ textAlign: c.numeric ? 'right' : 'left' }">
                {{ cell(t, c.id) }}
              </td>
            </template>
          </tr>
        </tbody>
      </table>
      <div v-if="!filtered.length" class="d-center d-caption d-muted" style="padding: 20px">
        {{ browser.overview.tables.length ? "No matching tables" : "No tables in this schema" }}
      </div>
    </div>
  </div>
  <div v-else-if="browser.loadingOverview" class="d-empty"><span class="d-spinner d-big" /></div>
  <div v-else class="d-empty">
    <DatabaseLoginError v-if="browser.overviewError?.databaseLogin" :problem="browser.overviewError.databaseLogin" />
    <span v-else-if="browser.overviewError" class="d-error-text" style="user-select: text; white-space: pre-wrap">{{ browser.overviewError.message }}</span>
    <div class="d-row">
      <button v-if="browser.overviewError?.kind === 'tunnel' && browser.overviewError.tunnel === 'disconnected'" class="d-btn" @click="browser.connect()">Connect</button>
      <button v-dtip="'Read the overview again'" class="d-btn" @click="browser.loadOverview(true)">Reload</button>
    </div>
  </div>
</template>

<style>
.d-schema-summary,
.d-schema-collations {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 14px;
  padding: 6px 12px;
  border-top: 1px solid var(--d-line);
  user-select: text;
}
.d-schema-collations {
  gap: 4px 6px;
  padding-top: 0;
  border-top: none;
}
.d-schema-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 20px;
  padding: 0 7px;
  font-size: 11px;
  color: var(--d-fg);
  background: var(--d-control);
  border: 1px solid var(--d-line);
  border-radius: 10px;
  cursor: default;
}
.d-schema-chip span {
  font-family: var(--d-sans);
  color: var(--d-muted);
}
.d-schema-chip:hover {
  background: var(--d-hover);
}
.d-schema-chip-warn {
  border-color: var(--d-warn);
  color: var(--d-warn);
}
.d-schema-th {
  cursor: default;
  user-select: none;
  white-space: nowrap;
}
.d-schema-th:hover {
  color: var(--d-accent);
}
.d-schema-row:hover {
  background: var(--d-hover) !important;
}
</style>
