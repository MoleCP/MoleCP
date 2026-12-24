<script setup lang="ts">
// Teams of one module in its editor (ADR 0078): one checkbox per team of the connection. The comparison with other modules
// is the matrix in Teams…. Leaving it without a team is fine: the module is then in no single team's export.
import { computed, ref } from "vue";
import type { ConnectionDraft, ModuleDraft } from "../../lib/api";
import { phraseQuery } from "../../lib/search";
import {
  MODULE_INFO, copyTeams, moduleForTeam, moduleScope, setAllTeams, setModuleTeam, unassigned, useConnections,
} from "../../stores/connections";
import FormRow from "../ui/FormRow.vue";
import Segmented from "../ui/Segmented.vue";

const props = defineProps<{ draft: ConnectionDraft; module: ModuleDraft }>();
const cs = useConnections();
/** The connection's teams plus ones only the module still names (removed from the connection – struck out). */
const teams = computed(() => [...props.draft.teams, ...props.module.teams.filter((t) => !props.draft.teams.includes(t))]);
/** A filter only pays off for a long list. */
const FILTER_FROM = 13;
const search = ref("");
const shown = computed(() => {
  if (teams.value.length < FILTER_FROM) return teams.value;
  const q = phraseQuery(search.value);
  return teams.value.filter((t) => q.matches(t));
});
const mode = computed({
  get: () => (props.module.ownTeams || props.module.unassigned ? "selected" : "all"),
  set: (v: "all" | "selected") => {
    if (v === mode.value) return;
    setAllTeams(props.draft, props.module, v === "all");
    cs.touch();
  },
});
function toggle(team: string) {
  setModuleTeam(props.draft, props.module, team, !moduleForTeam(props.draft, props.module, team));
  cs.touch();
}
/** "Same as …": the last other module with teams of its own. */
const twin = computed(() =>
  props.draft.modules.filter((m) => m.id !== props.module.id && m.ownTeams && m.teams.length && moduleScope(props.draft, m) === "team").at(-1),
);
const text = computed(() => {
  if (unassigned(props.draft, props.module)) return "No team yet – in no single team's export until you choose.";
  if (props.module.ownTeams) return `Only for ${props.module.teams.join(", ")}.`;
  return "Every team of the connection – also teams it gets later.";
});
</script>

<template>
  <FormRow label="Teams">
    <Segmented v-model="mode" :options="[{ value: 'all', label: 'All teams' }, { value: 'selected', label: 'Selected' }]" />
    <button v-if="twin" class="link" @click="copyTeams(twin, module), cs.touch()">Same as {{ twin.name || MODULE_INFO[twin.type].title }}</button>
    <input v-if="teams.length >= FILTER_FROM" v-model="search" type="search" class="filter" placeholder="Filter teams" aria-label="Filter teams" />
    <div class="teams" :class="{ all: mode === 'all' }">
      <label
        v-for="t in shown"
        :key="t"
        class="check"
        :class="{ stray: !draft.teams.includes(t) }"
        v-tip="draft.teams.includes(t) ? '' : `The connection no longer has team ${t} – untick it`"
      ><input type="checkbox" :checked="moduleForTeam(draft, module, t)" @change="toggle(t)" /><span class="ellipsis">{{ t }}</span></label>
      <span v-if="!shown.length" class="muted small">No team found</span>
    </div>
    <span class="small text" :class="unassigned(draft, module) ? 'orange' : 'muted'">{{ text }}</span>
  </FormRow>
</template>

<style scoped>
.teams { flex-basis: 100%; display: grid; grid-template-columns: repeat(auto-fill, minmax(105px, 1fr)); gap: 5px 10px; }
.teams .check { min-width: 0; }
/* ticked through "All teams", not one by one */
.teams.all input { opacity: 0.5; }
.stray { color: var(--orange); text-decoration: line-through; }
.text { flex-basis: 100%; }
.filter { max-width: 150px; }
</style>
