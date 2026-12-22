<script setup lang="ts">
// A connection while a favorite is edited (ADR 0073): every module, terminal and file browser written out as a chip –
// blue + adds it at the end (or drag it to a place), green ✓ is in and a click takes it out. Nothing here connects.
import { computed } from "vue";
import type { FavoriteGroup, ServerView } from "../../lib/api";
import { dragFavorite, type FavItem } from "../../lib/favoriteDrag";
import { toggleInFavorite } from "../../lib/favoriteEdit";
import { coveringEntry, favModules, favoriteEntries, windowAction, type FavModule } from "../../lib/favorites";
import Icon from "../ui/Icon.vue";

const props = defineProps<{ server: ServerView; group: FavoriteGroup }>();
const modules = computed(() => favModules(props.server));
const isIn = (entry: string) => coveringEntry(props.group, entry) !== undefined;
const whole = computed<FavItem | undefined>(() => {
  const e = favoriteEntries(props.server).find((x) => x.entry === props.server.id);
  return e && { ...e, server: props.server.id };
});
const tip = (m: FavModule) =>
  isIn(m.entry) ? "In the favorite – click to take it out" : `Click to add it${m.window ? ` (${windowAction(m.window)})` : ""}, or drag it to its place`;
</script>

<template>
  <div class="erow">
    <button
      type="button"
      class="whole"
      :disabled="!whole"
      :aria-pressed="whole ? isIn(whole.entry) : undefined"
      v-tip="whole ? 'The whole connection: click or drag it – all tunnels and the mount' : ''"
      @click="whole && toggleInFavorite(group, whole)"
      @pointerdown="dragFavorite($event, whole)"
    ><Icon name="grip" :size="12" :style="{ visibility: whole ? undefined : 'hidden' }" /><span class="ellipsis">{{ server.displayName }}</span></button>
    <div class="chips">
      <button
        v-for="m in modules"
        :key="m.entry"
        type="button"
        class="echip"
        :class="{ in: isIn(m.entry) }"
        :aria-pressed="isIn(m.entry)"
        v-tip="tip(m)"
        @click="toggleInFavorite(group, m, m.window !== null)"
        @pointerdown="dragFavorite($event, m)"
      >
        <Icon :name="m.icon" :size="12" />{{ m.label }}<span v-if="m.meta.startsWith(':') || !m.ready" class="port">{{ m.meta }}</span>
        <span class="mark"><Icon :name="isIn(m.entry) ? 'check' : 'plus'" :size="9" /></span>
      </button>
      <span v-if="!modules.length" class="muted small">Nothing a favorite could start</span>
    </div>
  </div>
</template>

<style scoped>
.erow { display: grid; grid-template-columns: minmax(80px, 22%) minmax(0, 1fr); align-items: center; gap: 8px; padding: 5px 0; }
.whole { display: flex; align-items: center; gap: 6px; min-width: 0; padding: 2px 0; border: none; background: none; color: var(--fg); cursor: grab; touch-action: none; text-align: left; }
.whole:disabled { cursor: default; }
.whole :deep(svg) { flex: none; color: var(--faint); }
.chips { display: flex; flex-wrap: wrap; gap: 5px; min-width: 0; }
.echip { display: inline-flex; align-items: center; gap: 5px; height: 22px; padding: 0 4px 0 9px; border: 1px dashed var(--accent); border-radius: 11px; background: none; color: var(--fg);
  font-size: 11.5px; cursor: grab; touch-action: none; white-space: nowrap; }
.echip:hover { background: var(--accent-soft); }
.echip:focus-visible, .whole:focus-visible { outline: 1.5px solid var(--accent); outline-offset: 1px; }
.echip.in { border: 1px solid var(--green); }
.port { font-family: var(--mono); font-size: 10.5px; color: var(--muted); }
.mark { display: inline-flex; align-items: center; justify-content: center; width: 14px; height: 14px; border-radius: 50%; background: var(--accent); color: #fff; }
.in .mark { background: var(--green); }
</style>
