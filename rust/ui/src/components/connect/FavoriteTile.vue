<script setup lang="ts">
// A favorite as a tile (ADR 0074): a click anywhere connects everything and opens its windows (again: brings them back),
// only the ▾ opens the list. While a favorite is edited, a click chooses the tile to edit instead. A module dragged over
// it gets the drop zones.
import { computed, ref } from "vue";
import { api, type FavoriteGroup } from "../../lib/api";
import { editedFavorite } from "../../lib/connectDetails";
import { showContextMenu } from "../../lib/contextMenu";
import { favDrag } from "../../lib/favoriteDrag";
import { showEditor } from "../../lib/favoriteEdit";
import { clickTip, doneCount, memberTip } from "../../lib/favoriteProgress";
import { windowIcon, windowName } from "../../lib/favorites";
import type { TipLine } from "../../lib/tip";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import type { MenuItem } from "../ui/MenuButton.vue";
import Popover from "../ui/Popover.vue";
import Spinner from "../ui/Spinner.vue";
import FavoriteMenu from "./FavoriteMenu.vue";

const props = defineProps<{ group: FavoriteGroup }>();
const emit = defineEmits<{ grab: [e: PointerEvent]; step: [e: KeyboardEvent] }>();
const o = useOverview();
const root = ref<HTMLElement | null>(null);
const open = ref(false);
const rows = computed(() => o.rowsOf(props.group));
const done = computed(() => doneCount(rows.value));
const busy = computed(() => o.groupBusy(props.group));
const windows = computed(() => rows.value.filter((r) => r.opens).length);
const editing = computed(() => editedFavorite.value !== null);
const selected = computed(() => editedFavorite.value === props.group.id);
const drag = computed(() => {
  const d = favDrag.value;
  return d?.target?.kind === "tile" && d.target.group === props.group.id ? { item: d.item, open: d.target.open } : null;
});
const tip = computed<TipLine[] | string>(() => {
  if (favDrag.value || open.value) return "";
  if (editing.value) return selected.value ? "" : `Edit “${props.group.name}”`;
  const click = clickTip(props.group, rows.value, busy.value).split("\n");
  return [{ title: click[0] }, ...click.slice(1).map((text) => ({ text })), ...(rows.value.length ? memberTip(rows.value, o.mountBlocker) : [])];
});
function click() {
  if (editing.value || !rows.value.length) showEditor(props.group.id);
  else if (!busy.value) void o.run(() => api.connectGroup(props.group.id));
}
const menu = computed<MenuItem[]>(() => [
  { label: "Edit…", icon: "pencil", action: () => showEditor(props.group.id) },
  { label: "Duplicate", icon: "copy", action: () => void o.run(() => api.favoriteDuplicate(props.group.id)) },
  { divider: true },
  { label: "Delete Favorite", icon: "trash", danger: true, action: () => void o.run(() => api.favoriteDelete(props.group.id)) },
]);
</script>

<template>
  <div ref="root" class="ftile" :class="{ busy, selected, over: drag }" :data-fav-tile="group.id" @contextmenu="showContextMenu($event, menu)">
    <button
      type="button"
      class="main"
      :aria-label="`${group.name}, ${done} of ${rows.length} connected`"
      :aria-pressed="editing ? selected : undefined"
      v-tip="tip"
      @click="click"
      @pointerdown="emit('grab', $event)"
      @keydown="emit('step', $event)"
    >
      <Spinner v-if="busy" :size="12" /><Icon v-else name="star" filled class="star" :size="13" />
      <span class="name ellipsis">{{ group.name }}</span>
      <span v-if="!rows.length" class="muted">empty</span>
      <template v-else>
        <span class="bars" aria-hidden="true"><i v-for="r in rows" :key="r.key" :class="r.state" /></span>
        <span class="digits" :class="done === rows.length ? 'green' : 'muted'">{{ done }}/{{ rows.length }}</span>
        <span v-if="windows" class="digits muted wins"><Icon name="window" :size="12" />{{ windows }}</span>
      </template>
    </button>
    <button
      type="button"
      class="more"
      :aria-expanded="open"
      :aria-label="`What “${group.name}” connects`"
      v-tip="open ? '' : 'Every connection, its window, End'"
      @click="open = !open"
    ><Icon name="chevronRight" :size="11" /></button>
    <Popover v-if="open" :anchor="root" :label="group.name" @close="open = false">
      <FavoriteMenu :group="group" @edit="(open = false), showEditor(group.id)" />
    </Popover>
    <div v-if="drag" class="zones">
      <div class="zone" :class="{ on: !drag.open }" data-fav-zone="plain">
        <Icon :name="drag.item.always && drag.item.window ? windowIcon[drag.item.window] : 'boltHorizontal'" :size="16" />
        <strong>{{ drag.item.always && drag.item.window ? `Open ${windowName(drag.item.window)}` : "Connect only" }}</strong>
        <span class="muted small">{{ drag.item.always ? "logs in, then opens it" : [drag.item.label, drag.item.meta].filter(Boolean).join(" ") }}</span>
      </div>
      <div v-if="drag.item.window && !drag.item.always" class="zone" :class="{ on: drag.open }" data-fav-zone="open">
        <Icon :name="windowIcon[drag.item.window]" :size="16" />
        <strong>Connect + {{ windowName(drag.item.window) }}</strong>
        <span class="muted small">{{ { data: "opens the database", web: "opens the page", folder: "shows the folder", terminal: "", files: "" }[drag.item.window] }}</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.ftile { position: relative; display: flex; max-width: 340px; height: 32px; border: 0.5px solid var(--button-line); border-radius: 7px; background: var(--button); }
.ftile.busy { border-color: var(--orange); }
.ftile.selected, .ftile.over { border-color: var(--accent); box-shadow: 0 0 0 0.5px var(--accent); background: color-mix(in srgb, var(--accent) 16%, var(--pane)); }
.main, .more { border: none; background: none; cursor: pointer; touch-action: none; }
.main { display: flex; align-items: center; gap: 8px; min-width: 0; padding: 0 10px; border-radius: 6px 0 0 6px; }
.more { flex: none; width: 28px; padding: 0; border-left: 0.5px solid var(--button-line); border-radius: 0 6px 6px 0; color: var(--muted); }
.main:hover, .more:hover, .more[aria-expanded="true"] { background: var(--row-hover); }
.main:focus-visible, .more:focus-visible { outline: 1.5px solid var(--accent); outline-offset: -2px; }
.more :deep(svg) { transform: rotate(90deg); }
.name { flex: 0 1 auto; font-weight: 600; text-align: left; }
.star { color: var(--yellow); }
.digits { font-variant-numeric: tabular-nums; }
.wins { display: inline-flex; align-items: center; gap: 3px; }
.bars { display: inline-flex; gap: 2px; flex: 0 50 auto; min-width: 12px; overflow: hidden; }
.bars i { width: 7px; min-width: 2px; height: 4px; border-radius: 2px; background: var(--line-strong); }
.bars .done { background: var(--green); }
.bars .busy { background: var(--orange); }
.bars .failed { background: var(--red); }
.zones { position: absolute; top: 100%; left: 0; z-index: 20; display: flex; gap: 8px; padding: 10px; margin-top: 4px; border-radius: 9px; background: var(--pane); box-shadow: var(--shadow); }
/* the way from the tile to its zones belongs to the tile */
.zones::before { content: ""; position: absolute; left: 0; right: 0; top: -6px; height: 6px; }
.zone { display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 2px; width: 160px; height: 76px; padding: 0 8px; border: 1px dashed var(--accent);
  border-radius: 6px; text-align: center; white-space: nowrap; overflow: hidden; }
.zone.on { background: var(--accent-soft); color: var(--accent); }
</style>
