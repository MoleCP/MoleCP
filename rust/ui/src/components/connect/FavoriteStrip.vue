<script setup lang="ts">
// The favorites on top of the Connect page (ADR 0074): the tiles in one line (wrapping), Edit / New; while a module is
// dragged also the place for a new favorite. Tiles sort by dragging them or with the arrow keys.
import { computed } from "vue";
import { api, type FavoriteGroup } from "../../lib/api";
import { editedFavorite } from "../../lib/connectDetails";
import { moved, useDragSort } from "../../lib/dragSort";
import { favDrag, swallowClick } from "../../lib/favoriteDrag";
import { newFavorite, showEditor } from "../../lib/favoriteEdit";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import FavoriteTile from "./FavoriteTile.vue";

/** `groups`: the ones the filter leaves; only the full list can be sorted. */
const props = defineProps<{ groups: FavoriteGroup[] }>();
const o = useOverview();
const all = computed(() => o.data?.favorites ?? []);
const sortable = computed(() => props.groups.length > 1 && props.groups.length === all.value.length);
const sort = useDragSort(
  (from, to) => void o.run(() => api.favoriteOrder(moved(all.value, from, to).map((g) => g.id)), "Could not sort the favorites"),
  undefined,
  true,
  swallowClick,
);
</script>

<template>
  <section class="strip" :class="{ stuck: favDrag }" aria-label="Favorites">
    <div class="tiles" data-sort-list>
      <div
        v-for="(g, i) in groups"
        :key="g.id"
        class="slot"
        data-sort-row
        :class="{ 'sort-moving': sort.moving.value === i, before: sort.lineBefore(i), after: sort.lineAfter(i) }"
      >
        <FavoriteTile :group="g" @grab="sortable && sort.start($event, i)" @step="sortable && sort.key($event, i, groups.length)" />
      </div>
      <span v-if="favDrag" class="newdrop" :class="{ over: favDrag.target?.kind === 'new' }" data-fav-new><Icon name="plus" :size="12" />New favorite</span>
      <span v-if="!all.length && !favDrag" class="muted">Favorites start several modules with one click and open their windows.</span>
    </div>
    <span v-if="favDrag" class="muted hint">Esc cancels</span>
    <span v-else-if="editedFavorite" class="muted hint">{{ all.length > 1 ? "Click a tile to edit it" : "" }}</span>
    <span v-else class="links">
      <button v-if="groups[0]" class="link" @click="showEditor(groups[0].id)"><Icon name="pencil" :size="12" />Edit…</button>
      <button class="link" @click="newFavorite()"><Icon name="plus" :size="12" />New…</button>
    </span>
  </section>
</template>

<style scoped>
.strip { display: flex; flex-wrap: wrap; align-items: flex-start; gap: 14px; padding: 12px 0 2px; }
/* a chip dragged up from far below: the tiles are the target, so they stay in sight */
.strip.stuck { position: sticky; top: 0; z-index: 15; padding-bottom: 8px; margin-bottom: -6px; background: var(--pane); }
.tiles { flex: 1 1 260px; display: flex; flex-wrap: wrap; align-items: center; gap: 8px; min-width: 0; min-height: 32px; }
.slot { position: relative; min-width: 0; max-width: 100%; }
.slot.before::before, .slot.after::after { content: ""; position: absolute; top: 0; bottom: 0; width: 2px; background: var(--accent); }
.slot.before::before { left: -5px; }
.slot.after::after { right: -5px; }
.newdrop { display: inline-flex; align-items: center; gap: 5px; height: 32px; padding: 0 12px; border: 1px dashed var(--line-strong); border-radius: 7px; color: var(--muted); }
.newdrop.over { border-color: var(--accent); background: var(--accent-soft); color: var(--accent); }
.links { display: flex; gap: 14px; }
.links .link { display: inline-flex; align-items: center; gap: 4px; }
.links, .hint { flex: none; line-height: 32px; }
</style>
