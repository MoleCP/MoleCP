<script setup lang="ts">
// The favorite being edited, beside the list (ADR 0074): its name, the entries in the order they start, what opens after
// each and when. Every change is saved right away; "Cancel" of a new one deletes it again.
import { computed, nextTick, ref, watch } from "vue";
import { api, type FavoriteGroup, type OpenWindows } from "../../lib/api";
import { closeEditor, editedIsNew } from "../../lib/connectDetails";
import { moved, useDragSort } from "../../lib/dragSort";
import { favDrag } from "../../lib/favoriteDrag";
import { addToFavorite, removeFromFavorite, runningModules, showEditor } from "../../lib/favoriteEdit";
import { covers, favModules, memberEntry, windowAction, windowIcon, type FavModule, type WindowKind } from "../../lib/favorites";
import type { IconName } from "../ui/Icon.vue";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";

const props = defineProps<{ group: FavoriteGroup }>();
const o = useOverview();
const name = ref(props.group.name);
const field = ref<HTMLInputElement | null>(null);
watch(
  () => props.group.id,
  async () => {
    name.value = props.group.name;
    await nextTick();
    if (editedIsNew.value) field.value?.select();
  },
  { immediate: true },
);
function rename() {
  const text = name.value.trim();
  if (!text) name.value = props.group.name;
  else if (text !== props.group.name) void o.run(() => api.favoriteRename(props.group.id, text), "Could not rename the favorite");
}

interface Card {
  entry: string;
  server: string;
  what: string;
  icon: IconName;
  window: WindowKind | null;
  always: boolean;
  /** Why it does not start. */
  note: string;
  /** What a broader entry stands for – then it can be split. */
  parts: FavModule[];
}
const PART = { whole: "whole connection", tunnel: "all tunnels", ai: "all AI access", mount: "mount", module: "", terminal: "Terminal", files: "Files" } as const;
const cards = computed<Card[]>(() =>
  props.group.serverIDs.map((entry) => {
    const { id, part } = memberEntry(entry);
    const s = o.servers.find((x) => x.id === id);
    const modules = s ? favModules(s) : [];
    const m = modules.find((x) => x.entry === entry);
    const parts = modules.filter((x) => covers(entry, x.entry));
    const kind = part === "ai" ? `all AI ${entry.endsWith(":logs") ? "logs" : "files"}` : PART[part];
    return {
      entry,
      server: id,
      what: m?.label ?? (parts.length ? kind : entry.slice(id.length + 1) || kind),
      icon: m?.icon ?? (part === "whole" ? "server" : part === "ai" ? "sparkles" : "transfer"),
      window: m?.window ?? null,
      always: m?.always ?? false,
      note: m ? (m.ready ? "" : "off – no local port") : parts.length ? "" : s ? "not there or switched off" : "connection not found",
      parts,
    };
  }),
);
const sort = useDragSort((from, to) => void o.run(() => api.favoriteEntriesOrder(props.group.id, moved(props.group.serverIDs, from, to)), "Could not sort the favorite"));
const dropAt = computed(() => {
  const t = favDrag.value?.target;
  return t?.kind === "list" ? t.index : null;
});

const running = computed(() => runningModules(o.servers.flatMap(favModules)));
function addRunning() {
  void o.run(async () => {
    for (const m of running.value) await api.favoritePut(props.group.id, m.entry, { open: m.window !== null && !m.always ? true : undefined });
  }, "Could not change the favorite");
}

const TIMES: { value: OpenWindows; label: string; text: string }[] = [
  { value: "together", label: "When everything is connected", text: "All windows open together at the end" },
  { value: "each", label: "Each as soon as it connects", text: "Start working while the rest connects" },
  { value: "manual", label: "Only when I click", text: "Open them from the tile or with ▾" },
];
const setTime = (e: Event) => void o.run(() => api.favoriteWindows(props.group.id, (e.target as HTMLSelectElement).value as OpenWindows));
function duplicate() {
  void o.run(async () => {
    const copy = await api.favoriteDuplicate(props.group.id);
    await o.refresh();
    showEditor(copy.id);
  }, "Could not duplicate the favorite");
}
function remove() {
  const id = props.group.id;
  closeEditor();
  void o.run(() => api.favoriteDelete(id), "Could not delete the favorite");
}
</script>

<template>
  <aside class="editor" aria-label="Edit favorite">
    <header class="row">
      <input ref="field" v-model="name" class="grow nm" aria-label="Name of the favorite" placeholder="Name, e.g. Start of day" @change="rename" @keydown.enter="field?.blur()" />
      <button v-if="!editedIsNew" class="icon-btn grey" aria-label="Duplicate" v-tip="'Duplicate'" @click="duplicate"><Icon name="copy" /></button>
      <button class="icon-btn red" aria-label="Delete favorite" v-tip="'Delete this favorite'" @click="remove"><Icon name="trash" /></button>
    </header>
    <span class="muted small">Runs from top to bottom</span>
    <div class="cards scroll" data-sort-list :data-fav-list="group.id">
      <template v-for="(c, i) in cards" :key="c.entry">
        <div v-if="dropAt === i" class="here">Drop here</div>
        <div class="card" data-sort-row :class="{ 'sort-moving': sort.moving.value === i, 'sort-before': sort.lineBefore(i), 'sort-after': sort.lineAfter(i) }">
          <button class="sort-handle" :aria-label="`Move ${c.server} ${c.what}`" v-tip="'Drag to sort (arrow keys)'" @pointerdown="sort.start($event, i)" @keydown="sort.key($event, i, cards.length)">
            <Icon name="grip" :size="12" />
          </button>
          <div class="grow">
            <div class="top"><Icon :name="c.icon" :size="13" class="muted" /><strong class="ellipsis">{{ c.server }}</strong><span class="muted ellipsis">{{ c.what }}</span></div>
            <div v-if="c.note" class="then orange small"><Icon name="warning" :size="11" />{{ c.note }}</div>
            <div v-else-if="c.parts.length" class="then small">
              <button class="link small" v-tip="'One entry per module – then each can have its place and open its window'" @click="addToFavorite(group.id, c.parts[0]!, { index: i })">Split into modules</button>
            </div>
            <label v-else-if="c.window && !c.always" class="then muted">then
              <select :value="group.open.includes(c.entry) ? 'open' : 'none'" @change="addToFavorite(group.id, c, { open: ($event.target as HTMLSelectElement).value === 'open' })">
                <option value="open">{{ windowAction(c.window) }}</option><option value="none">Nothing</option>
              </select>
            </label>
            <div v-else-if="c.window" class="then muted">then <span class="fixed"><Icon :name="windowIcon[c.window]" :size="12" />{{ windowAction(c.window) }}</span></div>
          </div>
          <button class="icon-btn grey" :aria-label="`Remove ${c.server} ${c.what}`" v-tip="'Take it out'" @click="removeFromFavorite(group.id, c.entry)"><Icon name="x" :size="13" /></button>
        </div>
      </template>
      <div v-if="cards.length && dropAt === cards.length" class="here">Drop here</div>
      <div v-if="!cards.length" class="none" :class="{ over: dropAt !== null }">
        <Icon name="plus" :size="18" /><span>Click + or drag something here</span>
        <span class="muted small">Databases, mounts, web pages, terminals and file browsers</span>
      </div>
    </div>
    <button v-if="!cards.length && running.length" class="btn running" @click="addRunning"><Icon name="pulse" :size="12" />Add the {{ running.length }} running now</button>
    <label v-if="cards.length" class="when">
      <span class="muted small">Open windows</span>
      <select :value="group.openWindows" @change="setTime"><option v-for="t in TIMES" :key="t.value" :value="t.value">{{ t.label }}</option></select>
      <span class="muted small">{{ TIMES.find((t) => t.value === group.openWindows)?.text }}</span>
    </label>
    <footer class="row">
      <button v-if="editedIsNew" class="btn" v-tip="'Deletes the new favorite again'" @click="remove">Cancel</button>
      <button v-else class="btn" :disabled="!cards.length || !!o.blocker" v-tip="o.blocker ?? 'Connects everything and opens its windows'" @click="o.run(() => api.connectGroup(group.id))"><Icon name="play" :size="12" />Start</button>
      <span class="spacer" />
      <button class="btn primary" @click="closeEditor"><Icon name="check" :size="12" />Done</button>
    </footer>
  </aside>
</template>

<style scoped>
.editor { display: flex; flex-direction: column; gap: 8px; min-height: 0; padding: 13px 14px; border-left: 0.5px solid var(--line-strong); background: var(--bg); }
.nm { font-weight: 600; height: 26px; }
.icon-btn.red { color: var(--red); }
.cards { flex: 0 1 auto; display: flex; flex-direction: column; gap: 7px; min-height: 90px; padding: 1px; }
.card { display: flex; align-items: flex-start; gap: 6px; flex: none; padding: 7px 5px 7px 4px; border: 0.5px solid var(--line); border-radius: 7px; background: var(--pane); }
.card .sort-handle { opacity: 1; color: var(--faint); }
.top { display: flex; align-items: center; gap: 6px; min-height: 20px; min-width: 0; }
.top strong { flex: 0 1 auto; }
.then { display: flex; align-items: center; gap: 7px; min-height: 22px; margin-top: 3px; }
.then select { flex: 0 1 170px; }
.fixed { display: inline-flex; align-items: center; gap: 5px; color: var(--fg); }
.here { flex: none; padding: 8px; border: 1px dashed var(--accent); border-radius: 7px; background: var(--accent-soft); text-align: center; pointer-events: none; }
.none { display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 6px; min-height: 190px; padding: 16px; border: 1px dashed var(--line-strong); border-radius: 7px; text-align: center; }
.none :deep(svg) { color: var(--accent); }
.none.over { border-color: var(--accent); background: var(--accent-soft); }
.running { justify-content: center; color: var(--accent); }
.when { display: flex; flex-direction: column; gap: 4px; padding-top: 8px; border-top: 0.5px solid var(--line); }
footer { margin-top: 2px; }
</style>
