<script setup lang="ts">
// Form of one glossary term: term, aliases, meaning, group; instructions for AI assistants (+ "every question");
// tables picked from the data catalog; optional column notes and example query (folded, no animation).
import { computed } from "vue";
import type { GlossaryEntry } from "../../lib/api-data";
import { openMenu, openMenuBelow, type MenuItem } from "../../components/data/menu";
import { vDtip } from "../../components/data/tooltip";
import { problemsOf, tableList, useGlossary } from "../../stores/mcpGlossary";
import DIcon from "../../components/data/DIcon.vue";
import DPopover from "../../components/data/DPopover.vue";

const props = defineProps<{ entry: GlossaryEntry }>();
const store = useGlossary();
const problems = computed(() => problemsOf(props.entry, store.drafts));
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
  if (!tableList(props.entry).some((t) => t.toLowerCase() === table.toLowerCase())) props.entry.tables.push(table);
  store.tablePickerOpen = false;
}
function removeTable(table: string) {
  props.entry.tables = props.entry.tables.filter((t) => t.trim() !== table);
}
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
      <div v-for="table in tableList(entry)" :key="table" class="d-row g-table-row">
        <div class="d-col d-grow">
          <span>{{ table }}</span>
          <span v-if="store.indexed(table)" class="d-muted d-caption">on {{ store.indexed(table)?.servers.join(", ") }}</span>
          <span v-else-if="store.catalogIndex.length" class="d-warn-text d-caption d-row" style="gap: 4px">
            <DIcon name="warning" :size="11" /> Not in your data catalog (typo, no access, or the server was never connected)
          </span>
        </div>
        <button v-dtip="'Remove table'" class="d-icon-btn" @click="removeTable(table)"><DIcon name="trash" /></button>
      </div>
      <DPopover :open="store.tablePickerOpen" :width="520" @close="store.tablePickerOpen = false">
        <template #trigger>
          <button class="d-link d-row" style="gap: 4px" @click="openPicker"><DIcon name="plus" :size="11" /> Add Table…</button>
        </template>
        <div class="d-col" style="gap: 8px; height: 330px">
          <input v-model="store.tablePickerFilter" class="d-input" placeholder="Search your data catalog, e.g. orders" autofocus />
          <span v-if="!store.catalogIndex.length" class="d-muted d-caption">No data catalog yet – it is collected when a tunnel connects. You can still add a table as schema.table.</span>
          <span v-else-if="!typed" class="d-muted d-caption">{{ store.catalogIndex.length }} tables in your data catalog – type part of a name.</span>
          <div class="d-col d-grow" style="overflow-y: auto; gap: 1px">
            <button v-for="name in store.pickerResults" :key="name" class="g-pick" @click="pick(name)">
              <span>{{ name }}</span>
              <span class="d-muted d-caption d-ellipsis">{{ store.indexed(name)?.servers.join(", ") }}</span>
            </button>
          </div>
          <button v-if="typed.split('.').length === 2 && !typed.includes(' ') && !store.indexed(typed)" class="d-link" style="align-self: flex-start" @click="pick(typed)">
            Add “{{ typed }}” (not in your data catalog)
          </button>
        </div>
      </DPopover>
      <div class="d-muted d-caption">Optional – only when one specific table is the right one. The servers that have it are found automatically, so moving a table needs no change here.</div>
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
