<script setup lang="ts">
// The team matrix (ADR 0078): modules as rows, the given teams as columns. One building block for the Teams dialog
// (every connection), the module editor (one connection, the edited module marked) and the wizard's last step.
// "All" = every team of the connection, also ones it gets later; ticking teams narrows it; unticking the last one leaves
// the module without a team – never back to all teams.
import { computed } from "vue";
import type { ConnectionDraft, ModuleDraft } from "../../lib/api";
import {
  MODULE_INFO, hostlessIcon, moduleForTeam, moduleScope, moduleTeams, setAllTeams, setModuleTeam, titleOf, unassigned, useConnections,
} from "../../stores/connections";
import Icon from "../ui/Icon.vue";

const props = defineProps<{
  groups: { draft: ConnectionDraft; modules: ModuleDraft[] }[];
  columns: string[];
  /** A row per connection that switches all its modules at once. */
  heads?: boolean;
  /** The rows are only some of the connection's modules: its row does not switch the ones that are not shown. */
  partial?: boolean;
  /** Only this module can be changed, the others are there to compare. */
  only?: string;
}>();
const cs = useConnections();
const label = (m: ModuleDraft) => (m.name ? `${MODULE_INFO[m.type].title} · ${m.name}` : MODULE_INFO[m.type].title);
const editable = (m: ModuleDraft) => !props.only || props.only === m.id;
const personal = (d: ConnectionDraft, m: ModuleDraft) => moduleScope(d, m) === "personal";
const isAll = (m: ModuleDraft) => !m.ownTeams && !m.unassigned;
/** Can the module be for `team`? Only teams of the connection (ADR 0063) – or one it still names, to take it off. */
const possible = (d: ConnectionDraft, m: ModuleDraft, team: string) => d.teams.includes(team) || (m.ownTeams && m.teams.includes(team));
const others = (d: ConnectionDraft, m: ModuleDraft) => (personal(d, m) ? [] : moduleTeams(d, m).filter((t) => !props.columns.includes(t)));
const hasOthers = computed(() => props.groups.some((g) => g.modules.some((m) => others(g.draft, m).length)));
const shared = (d: ConnectionDraft) => d.modules.filter((m) => !personal(d, m));
const count = (d: ConnectionDraft, team: string) => shared(d).filter((m) => moduleForTeam(d, m, team)).length;

function toggle(d: ConnectionDraft, m: ModuleDraft, team: string) {
  setModuleTeam(d, m, team, !moduleForTeam(d, m, team));
  cs.touch();
}
function toggleAll(d: ConnectionDraft, m: ModuleDraft) {
  setAllTeams(d, m, !isAll(m));
  cs.touch();
}
/** The connection's cell: every module for the team – or, when all are, none of them. */
function toggleConnection(d: ConnectionDraft, team: string) {
  const on = count(d, team) < shared(d).length;
  for (const m of shared(d)) setModuleTeam(d, m, team, on);
  cs.touch();
}
</script>

<template>
  <table class="grid">
    <thead>
      <tr>
        <th>{{ heads ? "Connection / module" : "Module" }}</th>
        <th v-tip="'Every team of the connection – also teams it gets later'">All</th>
        <th v-for="t in columns" :key="t"><span class="ellipsis team">{{ t }}</span></th>
        <th v-if="hasOthers" class="muted">Others</th>
      </tr>
    </thead>
    <tbody v-for="g in groups" :key="g.draft.id">
      <tr v-if="heads" class="head">
        <td><span class="row"><Icon :name="g.draft.jumpHost ? 'branch' : g.draft.host.trim() ? 'server' : hostlessIcon(g.draft)" class="muted" /><span class="ellipsis">{{ titleOf(g.draft) }}</span></span></td>
        <td />
        <td v-for="t in columns" :key="t">
          <button
            v-if="!partial && g.draft.teams.includes(t) && shared(g.draft).length"
            class="btn small"
            :aria-label="`All modules of ${titleOf(g.draft)} for ${t}`"
            v-tip="count(g.draft, t) < shared(g.draft).length ? `Give team ${t} every module of ${titleOf(g.draft)}` : `Take every module of ${titleOf(g.draft)} from team ${t}`"
            @click="toggleConnection(g.draft, t)"
          >{{ count(g.draft, t) }}/{{ shared(g.draft).length }}</button>
          <span v-else-if="!partial" class="faint" v-tip="g.draft.teams.includes(t) ? '' : `${titleOf(g.draft)} does not belong to team ${t} – add the team to the connection first (Edit → Teams)`">–</span>
        </td>
        <td v-if="hasOthers" />
      </tr>
      <tr v-for="m in g.modules" :key="m.id" :class="{ marked: only === m.id }">
        <td :class="{ inner: heads }">
          <span class="row name">
            <Icon :name="MODULE_INFO[m.type].icon" :size="13" />
            <span class="ellipsis" v-tip="label(m)">{{ heads ? label(m) : m.name || label(m) }}</span>
            <span v-if="personal(g.draft, m)" class="muted small row state"><Icon name="person" :size="11" />personal</span>
            <span v-else-if="unassigned(g.draft, m) && only !== m.id" class="orange small row state" v-tip="'In no single team\'s export until you choose its teams'"><Icon name="warning" :size="11" />No team yet</span>
          </span>
        </td>
        <template v-if="personal(g.draft, m)">
          <td /><td v-for="t in columns" :key="t" class="faint">–</td>
        </template>
        <template v-else>
          <td>
            <button
              v-if="editable(m)"
              class="cell"
              :class="{ on: isAll(m) }"
              :aria-pressed="isAll(m)"
              :aria-label="`${label(m)} for all teams`"
              @click="toggleAll(g.draft, m)"
            ><Icon v-if="isAll(m)" name="check" :size="12" /></button>
            <Icon v-else-if="isAll(m)" name="check" :size="12" class="muted" />
          </td>
          <td v-for="t in columns" :key="t">
            <button
              v-if="editable(m) && possible(g.draft, m, t)"
              class="cell"
              :class="{ on: moduleForTeam(g.draft, m, t), all: isAll(m), stray: !g.draft.teams.includes(t) }"
              :aria-pressed="moduleForTeam(g.draft, m, t)"
              :aria-label="`${label(m)} for ${t}`"
              v-tip="g.draft.teams.includes(t) ? '' : `The connection no longer has team ${t} – click to take it off`"
              @click="toggle(g.draft, m, t)"
            ><Icon v-if="moduleForTeam(g.draft, m, t)" name="check" :size="12" /></button>
            <Icon v-else-if="moduleForTeam(g.draft, m, t)" name="check" :size="12" class="muted" />
            <span v-else class="faint">{{ editable(m) ? "–" : "" }}</span>
          </td>
        </template>
        <td v-if="hasOthers" class="muted small" v-tip="others(g.draft, m).join(', ')">{{ others(g.draft, m).length ? `+${others(g.draft, m).length}` : "" }}</td>
      </tr>
    </tbody>
  </table>
</template>

<style scoped>
.grid { width: 100%; border-collapse: collapse; }
th, td { height: 28px; padding: 2px 6px; text-align: center; border-bottom: 0.5px solid var(--line); font-weight: 400; }
th { font-weight: 600; position: sticky; top: 0; background: var(--pane); z-index: 1; }
th:first-child, td:first-child { text-align: left; max-width: 0; width: 46%; min-width: 110px; }
.team { display: inline-block; max-width: 96px; vertical-align: bottom; }
.head td { background: var(--row-hover); font-weight: 600; }
.inner { padding-left: 22px; }
.row { gap: 6px; }
.state { gap: 3px; flex: none; }
.marked td { background: var(--accent-soft); }
.cell {
  display: inline-flex; align-items: center; justify-content: center; width: 26px; height: 20px; padding: 0; border-radius: 5px;
  border: 0.5px solid var(--button-line); background: var(--button); color: #fff; vertical-align: middle;
}
.cell.on { background: var(--accent); border-color: var(--accent); }
/* through "All" – paler than a team chosen on its own */
.cell.on.all { background: var(--accent-soft); color: var(--accent); }
.cell.stray { border-color: var(--orange); background: none; color: var(--orange); }
.cell:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
</style>
