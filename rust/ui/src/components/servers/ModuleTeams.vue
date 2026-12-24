<script setup lang="ts">
// Teams of one module in its editor (ADR 0078): the matrix of its connection only – this module marked on top, the others
// below to compare – and one-click answers. Leaving it without a team is fine: the module is then in no team's export.
import { computed, ref } from "vue";
import type { ConnectionDraft, ModuleDraft } from "../../lib/api";
import {
  MAX_TEAM_COLUMNS, MODULE_INFO, copyTeams, moduleScope, moduleTeams, setAllTeams, unassigned, useConnections,
} from "../../stores/connections";
import FormRow from "../ui/FormRow.vue";
import TeamGrid from "./TeamGrid.vue";
import TeamPicker from "./TeamPicker.vue";

const props = defineProps<{ draft: ConnectionDraft; module: ModuleDraft }>();
const emit = defineEmits<{ personal: [] }>();
const cs = useConnections();
/** The connection's teams plus ones only the module still names (removed from the connection). */
const teams = computed(() => [...props.draft.teams, ...props.module.teams.filter((t) => !props.draft.teams.includes(t))]);
const picked = ref<string[] | null>(null);
const columns = computed({
  get: () => {
    if (teams.value.length <= MAX_TEAM_COLUMNS) return teams.value;
    const kept = (picked.value ?? []).filter((t) => teams.value.includes(t));
    if (kept.length) return kept;
    const own = moduleTeams(props.draft, props.module);
    const start = [...own, ...teams.value.filter((t) => !own.includes(t))].slice(0, MAX_TEAM_COLUMNS);
    return teams.value.filter((t) => start.includes(t));
  },
  set: (v) => (picked.value = v),
});
const others = computed(() => props.draft.modules.filter((m) => m.id !== props.module.id));
/** Comparing helps while choosing – an already assigned module shows its own line only. */
const compare = ref(unassigned(props.draft, props.module));
const groups = computed(() => [{ draft: props.draft, modules: compare.value ? [props.module, ...others.value] : [props.module] }]);
/** "Same as …": the last other module with teams of its own. */
const twin = computed(() => others.value.filter((m) => m.ownTeams && m.teams.length && moduleScope(props.draft, m) === "team").at(-1));
const text = computed(() => {
  if (unassigned(props.draft, props.module)) return "No team yet – in no single team's export until you choose.";
  if (props.module.ownTeams) return props.module.teams.length ? `Only for ${props.module.teams.join(", ")}.` : "Tick at least one team – or choose All teams.";
  return "Every team of the connection – also teams it gets later.";
});
</script>

<template>
  <FormRow label="Teams">
    <button class="link" @click="setAllTeams(draft, module, true), cs.touch()">All teams</button>
    <button v-if="twin" class="link" @click="copyTeams(twin, module), cs.touch()">Same as {{ twin.name || MODULE_INFO[twin.type].title }}</button>
    <button class="link" @click="emit('personal')">Only me</button>
    <span class="small grow" :class="unassigned(draft, module) ? 'orange' : 'muted'">{{ text }}</span>
  </FormRow>
  <div class="matrix">
    <TeamPicker v-if="teams.length > MAX_TEAM_COLUMNS" v-model="columns" :teams="teams.map((name) => ({ name }))" wide />
    <div>
      <TeamGrid :groups="groups" :columns="columns" :only="module.id" />
      <button v-if="others.length" class="link small more" @click="compare = !compare">{{ compare ? "Hide other modules" : "Compare with other modules" }}</button>
    </div>
  </div>
</template>

<style scoped>
.matrix { min-width: 0; margin-bottom: 8px; }
.more { margin-top: 4px; }
</style>
