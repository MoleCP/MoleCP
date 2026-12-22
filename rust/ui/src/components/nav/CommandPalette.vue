<script setup lang="ts">
// Command palette (⌘K / Ctrl+K, ADR 0061): type to find a page, a Settings tab, a favorite group or an action of a
// connection; ↑/↓ choose, Return runs, Escape or a click outside closes. Opened by the user only – Return / Escape
// are fine here (the rule against them is for dialogs that pop up unasked).
import { computed, nextTick, onMounted, ref, watch } from "vue";
import { api, type MainPage } from "../../lib/api";
import { filterEntries, paletteEntries, type PaletteEntry } from "../../lib/commands";
import { storeTab } from "../../lib/platform";
import { showConnection } from "../../stores/navigation";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";

const emit = defineEmits<{ close: []; go: [page: MainPage] }>();
const o = useOverview();
const st = useSettings();
const text = ref("");
const index = ref(0);
const field = ref<HTMLInputElement | null>(null);
const listEl = ref<HTMLElement | null>(null);

/** Not in `paletteEntries`: the panel's search has its own lock entries. */
const lockEntries = computed<PaletteEntry[]>(() => {
  const words = ["pin", "passphrase", "saved", "end", "everything"];
  const both: PaletteEntry = { id: "lock-disconnect", group: "Actions", title: "Lock and disconnect", icon: "lock", words, run: () => void o.run(api.lockAndDisconnect) };
  return o.locked ? [both] : [{ id: "lock", group: "Actions", title: "Lock Now", icon: "lock", words, run: () => void o.run(api.lockNow) }, both];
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
const shown = computed(() => filterEntries(entries.value, text.value));
/** Rows with a group heading before the first entry of each group. */
const rows = computed(() => shown.value.map((e, i) => ({ entry: e, heading: i === 0 || shown.value[i - 1]?.group !== e.group ? e.group : null })));

watch(text, () => (index.value = 0));
watch(index, async (i) => {
  await nextTick();
  listEl.value?.querySelector(`[data-index="${i}"]`)?.scrollIntoView({ block: "nearest" });
});
onMounted(() => field.value?.focus());

function run(e: PaletteEntry | undefined) {
  if (!e) return;
  emit("close");
  e.run();
}
function key(e: KeyboardEvent) {
  const n = shown.value.length;
  if (e.key === "ArrowDown") {
    e.preventDefault();
    if (n) index.value = (index.value + 1) % n;
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    if (n) index.value = (index.value - 1 + n) % n;
  } else if (e.key === "Enter") {
    e.preventDefault();
    run(shown.value[index.value]);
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
          placeholder="Go to a page, connect, open a terminal …"
          aria-label="Search pages and actions"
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
        <div v-if="!rows.length" class="none muted">Nothing found – “|” separates alternatives.</div>
      </div>
      <div class="foot muted small">↑ ↓ choose · ↩ run · esc close</div>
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
.foot { padding: 6px 14px; border-top: 0.5px solid var(--line-strong); flex: none; }
</style>
