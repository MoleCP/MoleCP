<script setup lang="ts">
// Query history of the shown database (ADR 0079): statements the user ran here, newest first. A click only puts the text
// into the editor (an empty tab takes it, otherwise a new temporary tab) – nothing runs by itself.
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { api } from "../../lib/api";
import { dataApi, errorText, onDataEvent, type QueryHistory, type QueryHistoryEntry } from "../../lib/api-data";
import { phraseQuery } from "../../lib/search";
import { useBrowser } from "./browserKey";
import { ageText, dateText, groupedNumber, seconds } from "./dataFormat";
import { vDtip } from "./tooltip";
import DIcon from "./DIcon.vue";
import DPopover from "./DPopover.vue";
import SqlText from "./SqlText.vue";

const browser = useBrowser();
const open = ref(false);
const clearing = ref(false);
const search = ref("");
const history = ref<QueryHistory | null>(null);
const error = ref<string | null>(null);
const searchField = ref<HTMLInputElement | null>(null);

const listed = computed(() => {
  const query = phraseQuery(search.value);
  const entries = history.value?.entries ?? [];
  return query.empty ? entries : entries.filter((e) => query.matches(e.sql, e.database));
});

let request = 0;
async function load() {
  const id = browser.serverId;
  if (!id) return;
  const mine = ++request;
  try {
    const loaded = await dataApi.queryHistory(id);
    if (mine !== request) return;
    history.value = loaded;
    error.value = null;
  } catch (e) {
    if (mine === request) error.value = errorText(e);
  }
}
/** Up to 560 px, less when the pane stands at the window's right edge (two tabs side by side) */
const width = ref(560);
function toggle(event: MouseEvent) {
  open.value = !open.value;
  if (!open.value) return;
  const left = (event.currentTarget as HTMLElement).getBoundingClientRect().left;
  width.value = Math.max(300, Math.min(560, window.innerWidth - left - 12));
  search.value = "";
  clearing.value = false;
  history.value = null;
  void load().then(() => searchField.value?.focus());
}
watch(() => browser.serverId, () => (open.value = false));
const off = onDataEvent("data-store-changed", ({ what, serverId }) => {
  if (what === "history" && open.value && (!serverId || serverId === browser.serverId)) void load();
});
onBeforeUnmount(off);

async function act(run: () => Promise<void>) {
  try {
    await run();
    await load();
  } catch (e) {
    error.value = errorText(e);
  }
}
function take(entry: QueryHistoryEntry) {
  open.value = false;
  void browser.useHistory(entry.sql, entry.database);
}
const remove = (entry: QueryHistoryEntry) => act(() => dataApi.removeQueryHistory(browser.serverId ?? "", entry.id));
/** An unreadable file belongs to every database – it can only go as a whole. */
function clear() {
  clearing.value = false;
  void act(() => dataApi.clearQueryHistory(error.value ? null : browser.serverId));
}
function outcomeText(entry: QueryHistoryEntry): string {
  if (entry.rows == null) return "failed";
  return `${groupedNumber(entry.rows)}${entry.more ? "+" : ""} ${entry.rows === 1 && !entry.more ? "row" : "rows"}`;
}
const iso = (entry: QueryHistoryEntry) => new Date(entry.at).toISOString();
</script>

<template>
  <DPopover :open="open" :width="width" @close="open = false">
    <template #trigger>
      <button v-dtip="'Queries you ran on this database – a click puts one into the editor'" class="d-btn" :aria-expanded="open" @click="toggle">
        <DIcon name="history" :size="11" /> History
      </button>
    </template>
    <div class="d-col" style="gap: 8px">
      <div class="d-row">
        <h4>Query history</h4>
        <span class="d-spacer" />
        <template v-if="clearing">
          <span class="d-caption">{{ error ? "Remove the history of every database?" : "Remove all queries of this database?" }}</span>
          <button class="d-btn" @click="clear"><DIcon name="trash" :size="11" /> Remove</button>
          <button class="d-btn" @click="clearing = false">Cancel</button>
        </template>
        <button v-else-if="error || history?.entries.length" class="d-link d-row" style="gap: 3px" @click="clearing = true"><DIcon name="trash" :size="11" /> Clear all…</button>
      </div>
      <span v-if="error" class="d-error-text">{{ error }}</span>
      <template v-else-if="history?.enabled">
        <input ref="searchField" v-model="search" class="d-input" placeholder="Find query or database (a|b = one of them)" aria-label="Find query" />
        <div class="d-col d-qh-list">
          <div v-for="entry in listed" :key="entry.id" class="d-qh-row">
            <button v-dtip="entry.sql.slice(0, 1500)" class="d-qh-take" @click="take(entry)">
              <SqlText class="d-qh-sql" :sql="entry.sql.slice(0, 300)" :engine="browser.engine ?? 'mysql'" />
              <span class="d-row d-caption d-muted" style="gap: 8px">
                <span v-dtip="dateText(iso(entry))">{{ ageText(iso(entry), Date.now()) }}</span>
                <span v-if="entry.database">{{ entry.database }}</span>
                <span :class="{ 'd-error-text': entry.rows == null }">{{ outcomeText(entry) }}</span>
                <span class="d-num">{{ seconds(entry.ms) }}</span>
              </span>
            </button>
            <button v-dtip="'Remove from the history'" aria-label="Remove from the history" class="d-icon-btn" @click="remove(entry)"><DIcon name="x" :size="10" /></button>
          </div>
          <span v-if="!listed.length" class="d-muted" style="padding: 8px 4px">{{ history.entries.length ? "No match" : "Nothing yet – queries appear here after you run them." }}</span>
        </div>
      </template>
      <span v-else-if="history" class="d-muted">The query history is switched off – nothing is remembered.</span>
      <div class="d-row d-caption d-muted">
        <span v-if="history?.enabled">Kept {{ history.days === 1 ? "1 day" : `${history.days} days` }}, only on this computer</span>
        <span class="d-spacer" />
        <button class="d-link" @click="api.openSettings('general')">Settings…</button>
      </div>
    </div>
  </DPopover>
</template>

<style>
.d-qh-list {
  max-height: 380px;
  overflow-y: auto;
  gap: 1px;
}
.d-qh-row {
  display: flex;
  align-items: center;
  flex: none;
  gap: 4px;
  border-radius: 5px;
  padding-right: 4px;
}
.d-qh-row:hover {
  background: var(--d-hover);
}
.d-qh-take {
  flex: 1;
  min-width: 0;
  border: 0;
  background: none;
  color: inherit;
  font: inherit;
  text-align: left;
  padding: 4px 6px;
  cursor: default;
}
.d-qh-sql {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
}
</style>
