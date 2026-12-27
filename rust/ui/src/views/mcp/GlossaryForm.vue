<script setup lang="ts">
// Form of one glossary term: term, aliases, meaning, group; instructions for AI assistants (+ "every question");
// tables picked from the data catalog; optional column notes and example query (folded, no animation).
// "Used for" scopes the term to connections/databases, a table can be bound to one database (ADR 0042).
import { computed } from "vue";
import type { GlossaryEntry, GlossaryTable } from "../../lib/api-data";
import { openMenu, openMenuBelow, type MenuItem } from "../../components/data/menu";
import { vDtip } from "../../components/data/tooltip";
import { problemsOf, scopeList, tableList, useGlossary } from "../../stores/mcpGlossary";
import { useGlossaryGaps } from "../../stores/glossaryGaps";
import DIcon from "../../components/data/DIcon.vue";
import DPopover from "../../components/data/DPopover.vue";

const props = defineProps<{ entry: GlossaryEntry }>();
const store = useGlossary();
const problems = computed(() => problemsOf(props.entry, store.drafts, store.draftScopes));
const fileScopes = computed(() => store.draftScopes.filter((s) => s.trim()));
const gaps = useGlossaryGaps();
/** Made from an unexplained word (ADR 0084): how it was asked, and tables the assistants read next */
const origin = computed(() => (store.dirty ? gaps.origins[props.entry.id] : undefined));
const originTables = computed(() => (origin.value?.tables ?? []).filter((t) => !tableList(props.entry).some((n) => n.toLowerCase() === t.name.toLowerCase())));
const typed = computed(() => store.tablePickerFilter.trim());
let columnCounter = 0;

function chooseTopic(event: MouseEvent) {
  openMenuBelow(
    event.currentTarget as HTMLElement,
    store.topics.map((topic) => ({ label: topic, action: () => (props.entry.topic = topic) })),
  );
}
function openPicker() {
  store.tablePickerFilter = "";
  store.tablePickerOpen = true;
}
function pick(table: string) {
  if (!tableList(props.entry).some((t) => t.toLowerCase() === table.toLowerCase())) props.entry.tables.push({ name: table, source: "" });
  store.tablePickerOpen = false;
}
function removeTable(table: GlossaryTable) {
  props.entry.tables = props.entry.tables.filter((t) => t !== table);
}
const shownTables = computed(() => props.entry.tables.filter((t) => t.name.trim()));
function scopeMenu(event: MouseEvent) {
  const chosen = scopeList(props.entry).map((s) => s.toLowerCase());
  const items: MenuItem[] = store.termScopeOptions
    .filter((o) => !chosen.includes(o.value.toLowerCase()))
    .map((o) => ({ label: o.label, action: () => props.entry.scopes.push(o.value) }));
  if (!items.length) items.push({ label: store.databases.length ? "Every database is chosen" : "No databases in your connections yet", disabled: true });
  openMenuBelow(event.currentTarget as HTMLElement, items);
}
function removeScope(scope: string) {
  props.entry.scopes = props.entry.scopes.filter((s) => s !== scope);
}
function bindMenu(event: MouseEvent, table: GlossaryTable) {
  const current = table.source.trim().toLowerCase();
  const items: MenuItem[] = [
    { label: "Any server – found in the data catalog", checked: !current, action: () => (table.source = "") },
    { separator: true },
  ];
  const sources = store.sourcesOf(table.name);
  if (current && !sources.some((s) => s.toLowerCase() === current)) sources.unshift(table.source.trim());
  if (!sources.length) items.push({ label: "No database has this table in your data catalog", disabled: true });
  for (const source of sources) items.push({ label: store.scopeLabel(source), checked: source.toLowerCase() === current, action: () => (table.source = source) });
  openMenuBelow(event.currentTarget as HTMLElement, items);
}
const boundMissing = (table: GlossaryTable) => {
  const source = table.source.trim().toLowerCase();
  if (!source || !store.catalogIndex.length || !store.indexed(table.name)) return false;
  return !store.sourcesOf(table.name).some((s) => s.toLowerCase() === source || s.toLowerCase().startsWith(source + "/"));
};
function addColumn(name = "") {
  props.entry.columns.push({ id: `col-${Date.now().toString(36)}-${++columnCounter}`, name, description: "" });
}
function columnMenu(event: MouseEvent) {
  const known = store.columnsOf(tableList(props.entry)).filter((n) => !props.entry.columns.some((c) => c.name === n));
  if (!known.length) return addColumn();
  const items: MenuItem[] = known.slice(0, 200).map((name) => ({ label: name, action: () => addColumn(name) }));
  items.push({ separator: true }, { label: "Other Column", action: () => addColumn() });
  const r = (event.currentTarget as HTMLElement).getBoundingClientRect();
  openMenu(r.left, r.bottom + 3, items);
}
</script>

<template>
  <div class="g-form">
    <section v-if="origin" class="g-section">
      <div class="g-header"><span class="d-grow">How it was asked ({{ origin.count }}×)</span><button class="d-link" style="font-weight: 400" @click="gaps.open = true">Back to the List</button></div>
      <span v-for="text in origin.texts" :key="text">“{{ text }}”</span>
    </section>
    <section class="g-section">
      <label class="g-field">
        <span>Term</span>
        <input v-model="entry.term" class="d-input" placeholder="e.g. Conversion rate" />
      </label>
      <label class="g-field">
        <span>Alias</span>
        <input v-model="entry.aliases" class="d-input" placeholder="comma-separated words people use in questions, e.g. sales, Bestellungen" />
      </label>
      <div class="g-field g-top">
        <span>Meaning</span>
        <div class="d-col" style="gap: 4px; flex: 1">
          <textarea v-model="entry.description" class="d-textarea" rows="3" />
          <span class="d-muted d-caption">What the term means in your data: the right table, how to count it, filters to apply.</span>
        </div>
      </div>
      <div class="g-field">
        <span>Group</span>
        <input v-model="entry.topic" class="d-input" style="flex: 1" placeholder="optional, e.g. products" />
        <button v-if="store.topics.length" class="d-btn" @click="chooseTopic">Choose <DIcon name="chevron-down" :size="10" /></button>
      </div>
      <div class="g-field g-top">
        <span>Used for</span>
        <div class="d-col" style="gap: 4px; flex: 1">
          <div class="d-row" style="gap: 6px; flex-wrap: wrap">
            <span v-if="!scopeList(entry).length" class="d-muted">{{ fileScopes.length ? `Like the glossary (${fileScopes.map(store.scopeLabel).join(", ")})` : "Everywhere" }}</span>
            <span v-for="scope in entry.scopes.filter((s) => s.trim())" :key="scope" class="g-chip">
              <DIcon name="cylinder" :size="11" /> {{ store.scopeLabel(scope) }}
              <button v-dtip="'Remove'" :aria-label="`Remove ${scope}`" class="g-chip-x" @click="removeScope(scope)"><DIcon name="x" :size="9" /></button>
            </span>
            <button class="d-link d-row" style="gap: 4px" @click="scopeMenu"><DIcon name="plus" :size="11" /> Connection or Database…</button>
          </div>
          <span class="d-muted d-caption">{{
            fileScopes.length
              ? "Optional – narrows the term to some of the glossary's databases."
              : "Optional – only when the term means something on these databases only. AI assistants see it (and its team rule) only when one of them is involved."
          }}</span>
        </div>
      </div>
    </section>

    <section class="g-section">
      <div class="g-header" style="color: var(--d-accent)"><DIcon name="sparkles" :size="13" /> Instructions for AI assistants</div>
      <textarea v-model="entry.instructions" class="d-textarea g-instructions" rows="3" />
      <label class="d-check"><input v-model="entry.always" type="checkbox" /> Apply to every question – not only when this term comes up</label>
      <div class="d-muted d-caption">
        Claude follows these like a prompt, e.g. “Always use LIMIT 100 when reading data.” With the checkbox they become team rules and come
        with every answer of the MCP server.
      </div>
    </section>

    <section class="g-section">
      <div class="g-header">Tables</div>
      <div v-for="(table, index) in shownTables" :key="`${index}-${table.name}`" class="d-row g-table-row">
        <div class="d-col d-grow">
          <span>{{ table.name.trim() }}</span>
          <span v-if="boundMissing(table)" class="d-warn-text d-caption d-row" style="gap: 4px">
            <DIcon name="warning" :size="11" /> Not on {{ store.scopeLabel(table.source) }} in your data catalog – AI assistants are pointed to {{ store.sourcesOf(table.name).join(", ") }} (moved?)
          </span>
          <span v-else-if="store.indexed(table.name)" class="d-muted d-caption">on {{ store.indexed(table.name)?.servers.join(", ") }}</span>
          <span v-else-if="store.catalogIndex.length" class="d-warn-text d-caption d-row" style="gap: 4px">
            <DIcon name="warning" :size="11" /> Not in your data catalog (typo, no access, or the server was never connected)
          </span>
        </div>
        <button
          v-dtip="'Bind the table to one database – it is still found elsewhere when it moves'"
          class="d-btn"
          :aria-label="`Database of ${table.name}`"
          @click="bindMenu($event, table)"
        >
          <DIcon :name="table.source.trim() ? 'link' : 'search'" :size="11" /> {{ table.source.trim() ? store.scopeLabel(table.source) : "Any server" }} <DIcon name="chevron-down" :size="10" />
        </button>
        <button v-dtip="'Remove table'" class="d-icon-btn" @click="removeTable(table)"><DIcon name="trash" /></button>
      </div>
      <template v-if="originTables.length">
        <div class="d-muted d-caption">Read by AI assistants after these searches:</div>
        <div v-for="table in originTables" :key="table.name" class="d-row g-table-row">
          <span>{{ table.name }}</span><span class="d-muted d-caption">{{ table.count }}×</span>
          <button class="d-btn d-row" style="gap: 4px" :aria-label="`Add ${table.name}`" @click="pick(table.name)"><DIcon name="plus" :size="11" /> Add</button>
        </div>
      </template>
      <DPopover :open="store.tablePickerOpen" :width="520" @close="store.tablePickerOpen = false">
        <template #trigger>
          <button class="d-link d-row" style="gap: 4px" @click="openPicker"><DIcon name="plus" :size="11" /> Add Table…</button>
        </template>
        <div class="d-col" style="gap: 8px; height: 330px">
          <input v-model="store.tablePickerFilter" class="d-input" placeholder="Search your data catalog, e.g. orders" autofocus />
          <span v-if="!store.catalogIndex.length" class="d-muted d-caption">No data catalog yet – it is collected when a tunnel connects. You can still add a table as schema.table.</span>
          <span v-else-if="!typed" class="d-muted d-caption">{{ store.catalogIndex.length }} tables in your data catalog – type part of a name to filter.</span>
          <div class="d-col d-grow" style="overflow-y: auto; gap: 1px">
            <button v-for="name in store.pickerResults" :key="name" class="g-pick" @click="pick(name)">
              <span>{{ name }}</span>
              <span class="d-muted d-caption d-ellipsis">{{ store.indexed(name)?.servers.join(", ") }}</span>
            </button>
          </div>
          <button v-if="[2, 3].includes(typed.split('.').filter(Boolean).length) && !typed.includes(' ') && !store.indexed(typed)" class="d-link" style="align-self: flex-start" @click="pick(typed)">
            Add “{{ typed }}” (not in your data catalog)
          </button>
        </div>
      </DPopover>
      <div class="d-muted d-caption">Optional – only when one specific table is the right one. The servers that have it are found automatically, so moving a table needs no change here; bind it to a database only when several have a table of that name.</div>
    </section>

    <section class="g-section">
      <div class="g-header">Optional</div>
      <button class="g-fold" @click="store.showColumnNotes = !store.showColumnNotes">
        <DIcon :name="store.showColumnNotes ? 'chevron-down' : 'chevron-right'" :size="11" /> Column notes{{ entry.columns.length ? ` (${entry.columns.length})` : "" }}
      </button>
      <template v-if="store.showColumnNotes">
        <div v-for="column in entry.columns" :key="column.id" class="d-row" style="gap: 8px">
          <input v-model="column.name" class="d-input" style="width: 180px" placeholder="column" />
          <input v-model="column.description" class="d-input d-grow" placeholder="what it means, units, values" />
          <button v-dtip="'Remove note'" class="d-icon-btn" @click="entry.columns = entry.columns.filter((c) => c.id !== column.id)"><DIcon name="trash" /></button>
        </div>
        <button class="d-link d-row" style="gap: 4px; align-self: flex-start" @click="columnMenu"><DIcon name="plus" :size="11" /> Add Column Note</button>
      </template>
      <button class="g-fold" @click="store.showExample = !store.showExample">
        <DIcon :name="store.showExample ? 'chevron-down' : 'chevron-right'" :size="11" /> Example query{{ entry.example ? " ✓" : "" }}
      </button>
      <textarea v-if="store.showExample" v-model="entry.example" class="d-textarea d-mono" rows="5" spellcheck="false" />
    </section>

    <section v-if="problems.length" class="g-section">
      <div v-for="problem in problems" :key="problem" class="d-warn-text d-row" style="gap: 6px"><DIcon name="warning" :size="12" /> {{ problem }}</div>
    </section>
  </div>
</template>

<style>
.g-form {
  padding: 14px 18px 24px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.g-section {
  background: var(--d-bar);
  border: 1px solid var(--d-line-soft);
  border-radius: 9px;
  padding: 12px 14px;
  display: flex;
  flex-direction: column;
  gap: 9px;
}
.g-field {
  display: flex;
  align-items: center;
  gap: 10px;
}
.g-field.g-top {
  align-items: flex-start;
}
.g-field > span:first-child {
  width: 70px;
  flex: none;
  color: var(--d-muted);
}
.g-field > .d-input {
  flex: 1;
}
.g-header {
  font-weight: 600;
  display: flex;
  align-items: center;
  gap: 5px;
}
.g-instructions {
  border-color: color-mix(in srgb, var(--d-accent) 60%, transparent);
}
.g-table-row {
  padding: 2px 0;
  gap: 6px;
}
.g-chip-x {
  display: inline-flex;
  background: none;
  border: none;
  padding: 2px;
  color: var(--d-muted);
  cursor: pointer;
}
.g-fold {
  display: flex;
  align-items: center;
  gap: 6px;
  background: none;
  border: none;
  padding: 2px 0;
  font: inherit;
  color: var(--d-fg);
  cursor: pointer;
  text-align: left;
}
.g-pick {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  background: none;
  border: none;
  padding: 3px 6px;
  border-radius: 4px;
  font: inherit;
  color: var(--d-fg);
  text-align: left;
  cursor: pointer;
}
.g-pick:hover {
  background: var(--d-accent);
  color: #fff;
}
.g-pick:hover .d-muted {
  color: rgba(255, 255, 255, 0.85);
}
</style>
