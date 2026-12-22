<script setup lang="ts">
// The ▾ of a favorite (ADR 0073): one line per module – state, connect / end it alone, its window – and below what to do
// with all of them. Ending ends the connections only, windows stay open.
import { computed } from "vue";
import { api, type FavoriteGroup } from "../../lib/api";
import { doneCount, onItsWay, type MemberRow } from "../../lib/favoriteProgress";
import { windowAction, windowIcon, windowName } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import Spinner from "../ui/Spinner.vue";

const props = defineProps<{ group: FavoriteGroup }>();
const emit = defineEmits<{ edit: [] }>();
const o = useOverview();
const rows = computed(() => o.rowsOf(props.group));
const done = computed(() => doneCount(rows.value));
const starting = computed(() => o.groupBusy(props.group));
const all = computed(() => rows.value.length > 0 && done.value === rows.value.length);
const windows = computed(() => rows.value.filter((r) => r.opens).length);
const state = computed(() => {
  const n = rows.value.length;
  if (!n) return "empty";
  if (starting.value) return `connecting ${Math.min(done.value + 1, n)} of ${n}`;
  return all.value ? "all connected" : `${done.value} of ${n} connected`;
});
const text = (r: MemberRow) => (r.touch ? "touch your key…" : r.state === "done" ? r.address || r.text : r.text);
const act = (run: () => Promise<unknown>) => void o.run(run);
</script>

<template>
  <div class="fmenu">
    <header class="row">
      <strong class="ellipsis">{{ group.name }}</strong><span class="muted">{{ state }}</span><span class="spacer" />
      <button class="link edit" @click="emit('edit')"><Icon name="pencil" :size="12" />Edit</button>
    </header>
    <p v-if="!rows.length" class="muted">Nothing in it can connect – choose with “Edit” what it starts.</p>
    <div v-for="r in rows" :key="r.key" class="line" :class="r.state">
      <span class="sign">
        <Icon v-if="r.touch" name="hand" :size="12" class="orange" />
        <Spinner v-else-if="r.state === 'busy'" :size="11" />
        <Icon v-else-if="r.state === 'done'" name="check" :size="12" class="green" />
        <Icon v-else-if="r.state === 'failed'" name="warning" :size="12" class="red" />
        <span v-else class="ring" />
      </span>
      <span class="ellipsis" v-tip="r.server">{{ r.server }}</span>
      <span class="module"><Icon :name="r.icon" :size="12" class="muted" /><span class="ellipsis">{{ r.module }}</span></span>
      <span class="ellipsis txt" v-tip="text(r)">{{ text(r) }}</span>
      <button
        v-if="r.state === 'done' || onItsWay(r)"
        class="icon-btn grey"
        :aria-label="`${r.state === 'done' ? 'End' : 'Cancel'} ${r.label}`"
        v-tip="r.state === 'done' ? 'End this connection' : 'Cancel this login'"
        @click="act(() => api.switchMember(group.id, r.key, false))"
      ><Icon :name="r.state === 'done' ? 'stop' : 'x'" :size="11" :filled="r.state === 'done'" /></button>
      <button
        v-else
        class="icon-btn"
        :disabled="!!o.blocker"
        :aria-label="`Connect ${r.label}`"
        v-tip="'Connect only this'"
        @click="act(() => api.switchMember(group.id, r.key, true))"
      ><Icon name="boltHorizontal" :size="13" /></button>
      <button v-if="r.window" class="btn win" :disabled="r.state !== 'done'" v-tip="windowAction(r.window)" @click="act(() => api.showGroup(group.id, r.key))">
        <Icon :name="windowIcon[r.window]" :size="12" />{{ windowName(r.window) }}
      </button>
      <span v-else />
    </div>
    <footer v-if="rows.length" class="row">
      <template v-if="starting">
        <button class="btn" @click="act(() => api.cancelGroup(group.id))"><Icon name="x" :size="12" />Cancel</button>
        <span class="muted small">Stops the logins still to come</span>
      </template>
      <template v-else>
        <button v-if="!all" class="btn" :disabled="!!o.blocker" v-tip="o.blocker ?? undefined" @click="act(() => api.connectGroup(group.id, true))">
          <Icon name="boltHorizontal" :size="12" />{{ done ? "Connect rest" : "Connect all" }}
        </button>
        <button v-else-if="windows" class="btn" @click="act(() => api.showGroup(group.id))"><Icon name="window" :size="12" />Show all windows</button>
        <button v-if="done" class="btn" @click="act(() => api.disconnectGroup(group.id))"><Icon name="stop" :size="11" filled />End connections</button>
        <span v-if="done" class="muted small">Windows stay open</span>
      </template>
    </footer>
  </div>
</template>

<style scoped>
.fmenu { width: 500px; max-width: 100%; }
header { padding-bottom: 6px; }
.edit { display: inline-flex; align-items: center; gap: 4px; }
p { margin: 4px 0; }
.line { display: grid; grid-template-columns: 14px minmax(0, 1.1fr) minmax(0, 1fr) minmax(0, 1.2fr) 22px 86px; align-items: center; gap: 8px; min-height: 31px;
  border-bottom: 0.5px solid var(--line); }
.sign { display: flex; justify-content: center; }
.ring { width: 8px; height: 8px; border-radius: 50%; box-shadow: inset 0 0 0 1.5px var(--faint); }
.module { display: flex; align-items: center; gap: 5px; min-width: 0; }
.txt { color: var(--muted); }
.busy .txt { color: var(--orange); }
.failed .txt { color: var(--red); }
.win { justify-content: flex-start; padding: 0 7px; }
.win :deep(svg) { color: var(--accent); }
.win:disabled :deep(svg) { color: inherit; }
footer { flex-wrap: wrap; padding-top: 9px; }
</style>
