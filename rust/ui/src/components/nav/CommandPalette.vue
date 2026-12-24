<script setup lang="ts">
// Command palette (⌘K / Ctrl+K, ADR 0061): type to find a page, a Settings tab, a favorite group or an action of a
// connection, a table or a saved query; what was used last comes first (`lib/paletteSearch.ts`). ↑/↓ choose, Return runs, Escape or a click outside closes. Opened by the user only – Return / Escape
// are fine here (the rule against them is for dialogs that pop up unasked).
import { computed, nextTick, onMounted, ref, watch } from "vue";
import { api, type MainPage } from "../../lib/api";
import { paletteEntries, type PaletteEntry } from "../../lib/commands";
import { paletteRows, PREFIXES, recentIds, recentNeedsData, remember, type PaletteData } from "../../lib/paletteSearch";
import { storeTab } from "../../lib/platform";
import { useDataShared } from "../../stores/dataShared";
import { showConnection } from "../../stores/navigation";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";

const emit = defineEmits<{ close: []; go: [page: MainPage] }>();
const o = useOverview();
const st = useSettings();
const shared = useDataShared();
const text = ref("");
const index = ref(0);
const field = ref<HTMLInputElement | null>(null);
const listEl = ref<HTMLElement | null>(null);

/** Not in `paletteEntries`: the panel's search has its own lock entries. */
const lockEntries = computed<PaletteEntry[]>(() => {
  const words = ["pin", "passphrase", "saved", "end", "everything"];
  const both: PaletteEntry = { id: "lock-disconnect", group: "Actions", title: "Lock and disconnect", icon: "lock", words, ends: true, run: () => void o.run(api.lockAndDisconnect) };
  return o.locked ? [both] : [{ id: "lock", group: "Actions", title: "Lock Now", icon: "lock", words, ends: true, run: () => void o.run(api.lockNow) }, both];
});
const entries = computed(() => [
  ...lockEntries.value,
  ...paletteEntries(
    {
      servers: o.servers,
      favorites: o.data?.favorites ?? [],
      mcpOn: st.settings?.mcpEnabled ?? false,
      monitorOn: st.settings?.monitorEnabled ?? false,
      storeTab: storeTab(),
    },
    {
      goTo: (page) => emit("go", page),
      settings: (tab) => void api.openSettings(tab),
      act: (action) => void o.run(action),
      editConnection: (name) => showConnection(name),
      connect: api.connect,
      disconnect: api.disconnect,
      connectGroup: api.connectGroup,
      disconnectGroup: api.disconnectGroup,
      forwardOpen: api.forwardOpen,
      openTerminal: api.openTerminal,
      openBrowser: (server) => api.openBrowser(server, false),
      mount: api.mount,
      unmount: api.unmount,
    },
  ),
]);

const data = computed<PaletteData>(() => ({
  servers: shared.servers,
  index: shared.tableIndex,
  queries: shared.list,
  open: (tab) => {
    shared.openTabRequest = tab;
    emit("go", "data");
  },
}));
const recent = computed(() => recentIds(st.ui("paletteRecent")));
/** Tables and saved queries are read when they are needed: a text is typed or one of them was used last. */
const dataLoaded = ref(false);
const loading = ref(false);
watch(
  () => text.value.trim() !== "" || recentNeedsData(recent.value),
  async (needed) => {
    if (!needed || loading.value || dataLoaded.value) return;
    loading.value = true;
    await shared.start();
    // the list is there from before – `start` returned at once while its first read still runs
    if (!shared.serversLoaded) await shared.loadServers();
    await shared.loadSearch("main");
    dataLoaded.value = shared.serversError === null && shared.tableIndexLoaded;
    loading.value = false;
  },
  { immediate: true },
);

const rows = computed(() => paletteRows(text.value, entries.value, recent.value, data.value));

// A new text chooses its best match; rows that arrive later (tables, a changed state) never move another entry under
// the finger on Return.
let listedFor = text.value;
watch(rows, (now, before) => {
  const chosen = listedFor === text.value ? before[index.value]?.entry.id : undefined;
  listedFor = text.value;
  index.value = Math.max(0, now.findIndex((r) => r.entry.id === chosen));
});
watch(index, async (i) => {
  await nextTick();
  listEl.value?.querySelector(`[data-index="${i}"]`)?.scrollIntoView({ block: "nearest" });
});
onMounted(() => field.value?.focus());

function run(e: PaletteEntry | undefined) {
  if (!e) return;
  emit("close");
  if (!e.ends) {
    const owners = { servers: o.servers.map((s) => s.id), favorites: (o.data?.favorites ?? []).map((g) => g.id) };
    st.setUi("paletteRecent", remember(recent.value, e.id, owners, dataLoaded.value ? data.value : null));
  }
  e.run();
}
function key(e: KeyboardEvent) {
  const n = rows.value.length;
  if (e.key === "ArrowDown") {
    e.preventDefault();
    if (n) index.value = (index.value + 1) % n;
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    if (n) index.value = (index.value - 1 + n) % n;
  } else if (e.key === "Enter") {
    e.preventDefault();
    run(rows.value[index.value]?.entry);
  } else if (e.key === "Escape") {
    e.preventDefault();
    emit("close");
  }
}
</script>

<template>
  <div class="backdrop" @mousedown.self="emit('close')">
    <div class="palette" role="dialog" aria-label="Search and actions">
      <div class="head">
        <Icon name="search" :size="15" class="muted" />
        <input
          ref="field"
          v-model="text"
          class="query"
          placeholder="Go to a page, connect, open a table or a saved query …"
          aria-label="Search pages, actions, tables and saved queries"
          spellcheck="false"
          autocomplete="off"
          @keydown="key"
        />
      </div>
      <div ref="listEl" class="list scroll" role="listbox">
        <template v-for="(r, i) in rows" :key="r.entry.id">
          <div v-if="r.heading" class="heading">{{ r.heading }}</div>
          <button
            class="entry"
            :class="{ active: i === index }"
            :data-index="i"
            role="option"
            :aria-selected="i === index"
            @mousemove="index = i"
            @click="run(r.entry)"
          >
            <Icon :name="r.entry.icon" :size="14" class="icon" />
            <span class="title">{{ r.entry.title }}</span>
            <span v-if="r.entry.detail" class="detail">{{ r.entry.detail }}</span>
          </button>
        </template>
        <div v-if="!rows.length" class="none muted">{{ loading ? "Reading the table list …" : "Nothing found – “|” separates alternatives." }}</div>
      </div>
      <div class="foot muted small">
        <span>↑ ↓ choose · ↩ run · esc close</span>
        <span>Only <template v-for="(p, i) in PREFIXES" :key="p.char">{{ i ? " · " : "" }}<b>{{ p.char }}</b> {{ p.what }}</template></span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.backdrop {
  position: fixed; inset: 0; z-index: 50; background: rgba(0, 0, 0, 0.18); display: flex; justify-content: center;
  align-items: flex-start; padding-top: 12vh;
}
.palette {
  width: 560px; max-width: calc(100% - 32px); max-height: 66vh; display: flex; flex-direction: column; background: var(--pane);
  border-radius: 10px; box-shadow: var(--shadow); overflow: hidden;
}
.head { display: flex; align-items: center; gap: 8px; padding: 0 14px; border-bottom: 0.5px solid var(--line-strong); flex: none; }
.query { flex: 1; border: none; outline: none; background: transparent; font-size: 15px; height: 44px; padding: 0; color: var(--fg); }
.list { flex: 1; padding: 4px 0; }
.heading { font-size: 11px; font-weight: 600; color: var(--muted); padding: 8px 14px 3px; }
.entry {
  display: flex; align-items: center; gap: 9px; width: 100%; height: 30px; padding: 0 14px; border: none; background: none;
  color: var(--fg); font-size: 13px; text-align: left;
}
.entry.active { background: var(--accent); color: #fff; }
.entry.active .icon, .entry.active .detail { color: #fff; }
.icon { color: var(--accent); flex: none; }
.title { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.detail { color: var(--muted); font-size: 11.5px; max-width: 40%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.none { padding: 14px; }
.foot { display: flex; justify-content: space-between; gap: 12px; padding: 6px 14px; border-top: 0.5px solid var(--line-strong); flex: none; }
</style>
