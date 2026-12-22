<script setup lang="ts">
// The ☆ of a connection (ADR 0074): choose a favorite on top, then tick what of this connection it connects and – with
// the button behind – whether the window opens too. `show()` opens it from another menu's "Favorites…".
import { computed, ref } from "vue";
import type { FavoriteGroup, ServerView } from "../../lib/api";
import { addToFavorite, newFavorite, toggleInFavorite } from "../../lib/favoriteEdit";
import { coveringEntry, favoriteEntries, memberEntry, rowFavorite, windowAction, windowIcon } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import Popover from "../ui/Popover.vue";

const props = defineProps<{ server: ServerView }>();
const o = useOverview();
const root = ref<HTMLElement | null>(null);
const open = ref(false);
const groups = computed(() => o.data?.favorites ?? []);
const entries = computed(() => favoriteEntries(props.server));
const connect = computed(() => entries.value.filter((e) => !e.always));
const windows = computed(() => entries.value.filter((e) => e.always));
const star = computed(() => rowFavorite(props.server, groups.value));
const picked = ref<string | null>(null);
const group = computed(() => groups.value.find((g) => g.id === picked.value) ?? groups.value.find((g) => here(g)) ?? groups.value[0]);
const here = (g: FavoriteGroup) => g.serverIDs.filter((e) => memberEntry(e).id === props.server.id).length;
const ticked = (g: FavoriteGroup, entry: string) => coveringEntry(g, entry) !== undefined;
const tip = computed(() =>
  star.value === "whole" ? "Favorites – the whole connection" : star.value === "some" ? "Favorites – some of its modules" : "Add to favorites – modules, terminal, file browser",
);
function toggle() {
  open.value = !open.value;
  // stays on this one while it is open, whatever its first tick changes
  picked.value = open.value ? (group.value?.id ?? null) : null;
}
defineExpose({ show: () => !open.value && toggle() });
</script>

<template>
  <span v-if="entries.length" ref="root" class="starbox">
    <button type="button" class="icon-btn star" :class="star" aria-label="Favorites" :aria-expanded="open" v-tip="open ? '' : tip" @click.stop="toggle">
      <Icon name="star" :filled="star === 'whole'" />
    </button>
    <Popover v-if="open" :anchor="root" :label="`Favorites of ${server.displayName}`" @close="open = false">
      <div class="pick">
        <div class="tabs" role="group" aria-label="Favorite">
          <button v-for="g in groups" :key="g.id" class="tab" :class="{ on: g.id === group?.id }" :aria-pressed="g.id === group?.id" @click="picked = g.id">
            {{ g.name }}<span v-if="here(g)" class="n">{{ here(g) }}</span>
          </button>
          <button class="link new" @click="(open = false), newFavorite()"><Icon name="plus" :size="12" />New…</button>
        </div>
        <p v-if="!group" class="muted">No favorite yet – “New…” makes one and shows everything you can add.</p>
        <template v-else>
          <div v-if="connect.length" class="head muted small"><span>Connect</span><span>and open</span></div>
          <div v-for="e in connect" :key="e.entry" class="line">
            <label class="check">
              <input type="checkbox" :checked="ticked(group, e.entry)" @change="toggleInFavorite(group, e)" />
              <Icon :name="e.icon" :size="12" class="muted" /><span class="ellipsis">{{ e.label }}</span>
            </label>
            <span class="ellipsis muted meta" :class="{ mono: e.meta?.startsWith(':') }">{{ e.meta }}</span>
            <button
              v-if="e.window"
              class="btn win"
              :class="{ on: group.open.includes(e.entry) }"
              :aria-pressed="group.open.includes(e.entry)"
              @click="addToFavorite(group.id, e, { open: !group.open.includes(e.entry) })"
            ><Icon :name="windowIcon[e.window]" :size="12" />{{ windowAction(e.window) }}</button>
          </div>
          <div v-if="windows.length" class="head muted small"><span>Open</span></div>
          <div v-for="e in windows" :key="e.entry" class="line">
            <label class="check">
              <input type="checkbox" :checked="ticked(group, e.entry)" @change="toggleInFavorite(group, e)" />
              <Icon :name="e.icon" :size="12" class="muted" /><span class="ellipsis">{{ e.label === "Files" ? "File browser" : e.label }}</span>
            </label>
            <span class="ellipsis muted meta">logs in first</span>
          </div>
        </template>
      </div>
    </Popover>
  </span>
</template>

<style scoped>
.starbox { display: inline-flex; }
.star { color: var(--faint); }
.star.whole, .star.some { color: var(--yellow); }
.pick { width: 430px; max-width: 100%; }
.tabs { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
.tab { height: 22px; padding: 0 9px; border: none; border-radius: 5px; background: var(--row-hover); color: var(--fg); }
.tab.on { background: var(--accent); color: #fff; }
.tab .n { margin-left: 5px; opacity: 0.7; font-variant-numeric: tabular-nums; }
.new { display: inline-flex; align-items: center; gap: 3px; margin-left: 4px; }
p { margin: 10px 0 2px; }
.head, .line { display: grid; grid-template-columns: minmax(0, 1.5fr) minmax(0, 1fr) 132px; align-items: center; gap: 10px; border-bottom: 0.5px solid var(--line); }
.head { padding: 10px 0 4px; }
.head span:last-child:not(:first-child) { grid-column: 3; }
.line { min-height: 31px; }
.line:last-child { border-bottom: none; }
.check { min-width: 0; }
.meta { font-size: 11.5px; }
.win { justify-content: flex-start; color: var(--muted); background: none; box-shadow: none; }
.win.on { border-color: var(--accent); background: var(--accent-soft); color: var(--accent); }
</style>
