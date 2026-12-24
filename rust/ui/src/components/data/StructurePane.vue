<script setup lang="ts">
// Structure: table metadata (engine, rows, sizes, collation, times), columns (key, type, collation, null, default,
// extra, comment), keys / indexes and foreign keys – colored like HeidiSQL. Collations other than the table's default
// are marked: joining them with columns of another collation fails on MySQL or skips indexes. The search field narrows the columns and the keys that use them (TableStructure.filtered).
// Hovering a key / foreign key marks its columns in the table with their position in the key; a click pins it.
import { computed, nextTick, ref, watch } from "vue";
import type { TableStructure } from "../../lib/api-data";
import { useBrowser } from "./browserKey";
import { byteSize, groupedNumber, isEnumLike, keyColor, kindClass, kindOfType, shortType } from "./dataFormat";
import { hideTip, showTip, tipHeader, tipPlain, tipStructureColumn, vDtip } from "./tooltip";
import { h } from "vue";
import DatabaseLoginError from "./DatabaseLoginError.vue";
import DIcon from "./DIcon.vue";
import McpLoginAction from "./McpLoginAction.vue";
import DSplitter from "./DSplitter.vue";
import { phraseQuery } from "../../lib/search";

const browser = useBrowser();
const keysHeight = ref(190);

const filtered = computed<TableStructure | null>(() => {
  const full = browser.structure;
  const query = phraseQuery(browser.structureSearch);
  if (!full || query.empty) return full;
  const hits = full.columns.filter((c) => query.matches(c.name, c.type, c.comment, c.collation));
  const names = new Set(hits.map((c) => c.name));
  return {
    ...full,
    columns: hits,
    keys: full.keys.filter((k) => query.matches(k.name) || k.columns.some((c) => names.has(c))),
    foreignKeys: full.foreignKeys.filter((f) => query.matches(f.name) || f.columns.some((c) => names.has(c))),
  };
});

/** Metadata line above the columns: engine · collation · rows · sizes · auto increment · created / updated */
const facts = computed(() => {
  const t = browser.structure?.table;
  if (!t) return [];
  const out: { label: string; value: string; tip?: string; mono?: boolean }[] = [];
  if (t.view) out.push({ label: "", value: t.kind.toLowerCase() });
  if (t.engine) out.push({ label: "Engine", value: t.engine });
  if (t.collation) out.push({ label: "Collation", value: t.collation, mono: true, tip: "Default collation of the table – columns with another one are marked" });
  if (t.rows !== null) out.push({ label: "Rows ≈", value: groupedNumber(t.rows), tip: "Estimated from the server's statistics, not counted (exact number: Count in the Data pane)" });
  if (t.dataBytes !== null) out.push({ label: "Data", value: byteSize(t.dataBytes) });
  if (t.indexBytes !== null) out.push({ label: "Index", value: byteSize(t.indexBytes) });
  if (t.freeBytes) out.push({ label: "Free", value: byteSize(t.freeBytes), tip: "Allocated but unused space" });
  if (t.autoIncrement !== null) out.push({ label: "Auto inc.", value: groupedNumber(t.autoIncrement) });
  if (t.rowFormat) out.push({ label: "Row format", value: t.rowFormat });
  if (t.created) out.push({ label: "Created", value: t.created });
  if (t.updated) out.push({ label: "Updated", value: t.updated, tip: "Last data change (InnoDB: since the last server restart only)" });
  return out;
});
const differing = computed(() => browser.structure?.columns.filter((c) => c.collationDiffers).length ?? 0);

function collationTip(event: MouseEvent, collation: string, differs: boolean) {
  const base = browser.structure?.defaultCollation;
  const text = differs
    ? `\`${collation}\` differs from the table's default \`${base ?? "?"}\`. Comparing or joining this column with columns of another collation needs COLLATE (MySQL: "Illegal mix of collations") and may not use an index.`
    : collation === "default"
      ? "The database's default collation"
      : `\`${collation}\` – the table's default`;
  showTip(`structure collation ${collation} ${differs}`, event.clientX, event.clientY, () => tipPlain(text), 420);
}

/** A key line in the lower list: indexes and foreign keys may share a name (MySQL), hence the prefix. */
type KeyLine = { id: string; columns: string[]; color: string };

const hoveredKey = ref<KeyLine | null>(null);
const pinnedKey = ref<KeyLine | null>(null);
const tableEl = ref<HTMLElement | null>(null);

/** Column name → 1-based position in the hovered (else pinned) key. */
const marked = computed(() => {
  const line = hoveredKey.value ?? pinnedKey.value;
  return { color: line?.color ?? "", positions: new Map((line?.columns ?? []).map((c, i) => [c, i + 1])) };
});

watch(
  () => browser.structure,
  () => {
    hoveredKey.value = null;
    pinnedKey.value = null;
  },
);

async function togglePin(line: KeyLine) {
  pinnedKey.value = pinnedKey.value?.id === line.id ? null : line;
  if (!pinnedKey.value) return;
  await nextTick();
  tableEl.value?.querySelector("tr.d-struct-marked")?.scrollIntoView({ block: "nearest" });
}

function cutTip(event: MouseEvent, text: string, render: () => ReturnType<typeof tipPlain>, always = false) {
  const el = event.currentTarget as HTMLElement;
  if (always || el.scrollWidth > el.clientWidth) showTip(`structure ${text}`, event.clientX, event.clientY, render);
}
</script>

<template>
  <div v-if="filtered && browser.structure" class="d-col d-grow">
    <div class="d-bar" style="background: var(--d-bg)">
      <DIcon name="search" class="d-muted" />
      <input v-model="browser.structureSearch" class="d-input d-grow" style="border: none; box-shadow: none" placeholder="Find column (name, type, collation or comment)" />
      <template v-if="browser.structureSearch">
        <span class="d-muted d-caption d-num">{{ filtered.columns.length }} of {{ browser.structure.columns.length }}</span>
        <button class="d-icon-btn" @click="browser.structureSearch = ''"><DIcon name="x-circle" /></button>
      </template>
    </div>
    <div v-if="facts.length" class="d-struct-facts d-caption">
      <span v-for="f in facts" :key="f.label" v-dtip="f.tip ?? ''">
        <span v-if="f.label" class="d-muted" style="margin-right: 4px">{{ f.label }}</span><span :class="{ 'd-mono': f.mono }">{{ f.value }}</span>
      </span>
      <span v-if="differing" class="d-row" style="gap: 3px; color: var(--d-warn)">
        <DIcon name="warning" :size="11" /> {{ differing === 1 ? "1 column has" : `${differing} columns have` }} another collation
      </span>
    </div>
    <div ref="tableEl" class="d-grow d-struct-table">
      <table>
        <thead>
          <tr>
            <th style="width: 58px; min-width: 58px">Key</th>
            <th>Column</th>
            <th>Type</th>
            <th>Collation</th>
            <th style="width: 48px">Null</th>
            <th>Default</th>
            <th>Extra</th>
            <th>Comment</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="column in filtered.columns" :key="column.name" :class="{ 'd-struct-marked': marked.positions.has(column.name) }">
            <td>
              <b class="d-caption" :style="{ color: keyColor(column.key) }">{{ column.key }}</b>
              <span v-if="marked.positions.has(column.name)" class="d-struct-pos" :style="{ background: marked.color }">{{ marked.positions.get(column.name) }}</span>
            </td>
            <td
              style="font-weight: 500; user-select: text"
              @mouseenter="showTip(`structure col ${column.name}`, $event.clientX, $event.clientY, () => tipStructureColumn(column, browser.structure?.columnMarks[column.name]))"
              @mouseleave="hideTip()"
            >
              {{ column.name }}
            </td>
            <td
              class="d-mono"
              :class="kindClass(kindOfType(column.type))"
              @mouseenter="cutTip($event, column.type, () => h('div', tipHeader(column.name, column.type)), isEnumLike(column.type))"
              @mouseleave="hideTip()"
            >
              {{ isEnumLike(column.type) ? shortType(column.type) : column.type }}
            </td>
            <td
              v-if="column.collation"
              class="d-mono"
              :class="{ 'd-muted': !column.collationDiffers }"
              :style="column.collationDiffers ? { color: 'var(--d-warn)', fontWeight: 600 } : {}"
              @mouseenter="collationTip($event, column.collation, column.collationDiffers)"
              @mouseleave="hideTip()"
            >
              <DIcon v-if="column.collationDiffers" name="warning" :size="11" style="vertical-align: -1px" />
              {{ column.collation }}
            </td>
            <td v-else />
            <td :class="column.nullable ? 'd-muted' : ''">{{ column.nullable ? "YES" : "NO" }}</td>
            <td
              v-if="column.defaultValue !== null"
              class="d-mono"
              :class="kindClass(kindOfType(column.type))"
              @mouseenter="cutTip($event, column.defaultValue ?? '', () => tipPlain(`Default: \`${column.defaultValue}\``))"
              @mouseleave="hideTip()"
            >
              {{ column.defaultValue }}
            </td>
            <td v-else class="k-null">NULL</td>
            <td style="color: var(--d-keyword)" @mouseenter="cutTip($event, column.extra, () => tipPlain(column.extra))" @mouseleave="hideTip()">{{ column.extra }}</td>
            <td class="d-muted" @mouseenter="cutTip($event, column.comment, () => tipPlain(column.comment))" @mouseleave="hideTip()">{{ column.comment }}</td>
          </tr>
        </tbody>
      </table>
    </div>
    <DSplitter v-model:size="keysHeight" axis="y" after :min="80" :max="600" />
    <div class="d-struct-keys" :style="{ height: `${keysHeight}px` }">
      <div class="d-struct-section">Keys ({{ filtered.keys.length }})</div>
      <div v-if="!filtered.keys.length" class="d-struct-line d-muted">No keys / indexes</div>
      <div
        v-for="key in filtered.keys"
        :key="key.name"
        class="d-struct-line d-struct-key"
        :class="{ pinned: pinnedKey?.id === `key ${key.name}` }"
        @mouseenter="hoveredKey = { id: `key ${key.name}`, columns: key.columns, color: keyColor(key.displayKind) }"
        @mouseleave="hoveredKey = null"
        @click="togglePin({ id: `key ${key.name}`, columns: key.columns, color: keyColor(key.displayKind) })"
      >
        <DIcon name="key" :size="13" :style="{ color: keyColor(key.displayKind) }" />
        <b class="d-caption" style="width: 64px" :style="{ color: keyColor(key.displayKind) }">{{ key.displayKind }}</b>
        <span style="min-width: 140px; font-weight: 500">{{ key.name }}</span>
        <span class="d-mono" style="color: var(--d-identifier)">{{ key.columns.join(", ") }}</span>
        <span class="d-spacer" />
        <span class="d-muted d-caption">{{ key.type }}</span>
      </div>
      <div class="d-struct-section">Foreign keys ({{ filtered.foreignKeys.length }})</div>
      <div v-if="!filtered.foreignKeys.length" class="d-struct-line d-muted">No foreign keys</div>
      <div
        v-for="fk in filtered.foreignKeys"
        :key="fk.name"
        class="d-struct-line d-struct-key"
        :class="{ pinned: pinnedKey?.id === `fk ${fk.name}` }"
        @mouseenter="hoveredKey = { id: `fk ${fk.name}`, columns: fk.columns, color: 'var(--d-fk)' }"
        @mouseleave="hoveredKey = null"
        @click="togglePin({ id: `fk ${fk.name}`, columns: fk.columns, color: 'var(--d-fk)' })"
      >
        <DIcon name="link" :size="13" class="d-muted" />
        <span style="min-width: 140px; font-weight: 500">{{ fk.name }}</span>
        <span class="d-mono">
          <span style="color: var(--d-identifier)">{{ fk.columns.join(", ") }}</span>
          <span class="d-muted"> → </span>
          <span style="color: var(--d-accent)">{{ fk.referencedTable }}</span>
          <span style="color: var(--d-identifier)"> ({{ fk.referencedColumns.join(", ") }})</span>
        </span>
      </div>
    </div>
  </div>
  <div v-else-if="browser.loadingStructure" class="d-empty"><span class="d-spinner d-big" /></div>
  <div v-else class="d-empty">
    <DatabaseLoginError v-if="browser.structureError?.databaseLogin" :problem="browser.structureError.databaseLogin" />
    <span v-else-if="browser.structureError" class="d-error-text" style="user-select: text; white-space: pre-wrap">{{ browser.structureError.message }}</span>
    <div class="d-row">
      <button v-if="browser.structureError?.kind === 'tunnel' && browser.structureError.tunnel === 'disconnected'" class="d-btn" @click="browser.connect()">Connect</button>
      <McpLoginAction :error="browser.structureError" button />
      <button v-dtip="'Read the structure again'" class="d-btn" @click="browser.loadStructure(true)">Reload</button>
    </div>
  </div>
</template>

<style>
.d-struct-facts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 3px 14px;
  padding: 5px 12px;
  border-top: 1px solid var(--d-line);
  user-select: text;
}
.d-struct-keys {
  overflow: auto;
  flex: none;
  padding-bottom: 6px;
}
.d-struct-section {
  font-size: 11px;
  font-weight: 600;
  color: var(--d-muted);
  padding: 8px 12px 3px;
}
.d-struct-line {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 2px 14px;
  user-select: text;
  white-space: nowrap;
}
.d-struct-key {
  border-radius: 4px;
  margin: 0 6px;
  padding: 2px 8px;
}
.d-struct-key:hover {
  background: var(--d-hover);
}
.d-struct-key.pinned {
  background: var(--d-sel);
}
.d-struct-table tbody tr.d-struct-marked {
  background: var(--d-accent-soft);
}
.d-struct-pos {
  display: inline-block;
  min-width: 15px;
  height: 15px;
  line-height: 15px;
  padding: 0 3px;
  float: right;
  margin-top: 1px;
  border-radius: 8px;
  color: #fff;
  font-size: 10px;
  font-weight: 600;
  text-align: center;
  vertical-align: 1px;
  box-sizing: border-box;
}
</style>
