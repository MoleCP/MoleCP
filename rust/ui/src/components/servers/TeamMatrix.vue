<script setup lang="ts">
// Connections → Teams… (ADR 0078): which team gets which module, over all team connections. Edits the drafts like the
// form; Done saves when everything is valid.
import { computed, ref } from "vue";
import { MAX_TEAM_COLUMNS, moduleForTeam, moduleTeams, unassigned, useConnections } from "../../stores/connections";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import Segmented from "../ui/Segmented.vue";
import TeamGrid from "./TeamGrid.vue";
import TeamPicker from "./TeamPicker.vue";

const props = defineProps<{ startUnassigned?: boolean }>();
const emit = defineEmits<{ close: [] }>();
const cs = useConnections();
const teamDrafts = computed(() => cs.drafts.filter((d) => d.scope === "team"));
const teams = computed(() =>
  cs.allTeams.map((name) => ({
    name,
    count: teamDrafts.value.reduce((n, d) => n + d.modules.filter((m) => moduleForTeam(d, m, name)).length, 0),
  })),
);
const first = (list: string[]) => list.slice(0, MAX_TEAM_COLUMNS);
const columns = ref<string[]>(cs.teamFilter && cs.allTeams.includes(cs.teamFilter) ? [cs.teamFilter] : first(cs.allTeams));
/** The modules listed under "Without team" – fixed when the view is opened, so a row stays while its teams are ticked. */
const listed = ref<Set<string> | null>(null);
const view = computed({
  get: () => (listed.value ? "unassigned" : "all"),
  set: (v: "all" | "unassigned") => {
    if (v === "all") {
      listed.value = null;
      return;
    }
    const drafts = teamDrafts.value.filter((d) => d.modules.some((m) => unassigned(d, m)));
    listed.value = new Set(drafts.flatMap((d) => d.modules.filter((m) => unassigned(d, m)).map((m) => m.id)));
    const needed = cs.allTeams.filter((t) => drafts.some((d) => d.teams.includes(t)));
    if (needed.length) columns.value = first(needed);
  },
});
if (props.startUnassigned) view.value = "unassigned";
const groups = computed(() =>
  teamDrafts.value.flatMap((d) => {
    const ids = listed.value;
    if (ids) {
      const modules = d.modules.filter((m) => ids.has(m.id));
      return modules.length ? [{ draft: d, modules }] : [];
    }
    // a module may still name a team its connection lost – that connection must stay reachable here
    const named = (t: string) => d.teams.includes(t) || d.modules.some((m) => moduleTeams(d, m).includes(t));
    return columns.value.some(named) ? [{ draft: d, modules: d.modules }] : [];
  }),
);
const hidden = computed(() => (listed.value ? 0 : teamDrafts.value.length - groups.value.length));
const note = ref<{ ok: boolean; text: string } | null>(null);
function rename(old: string, name: string) {
  const problem = cs.renameTeam(old, name);
  if (!problem) columns.value = columns.value.map((t) => (t === old ? name : t));
  note.value = problem
    ? { ok: false, text: problem }
    : { ok: true, text: `Colleagues get the name “${name}” with your next export. A file that still says “${old}” brings the old name back.` };
}
async function done() {
  await cs.saveIfValid();
  emit("close");
}
</script>

<template>
  <Modal title="Teams" :width="860" escape @close="emit('close')">
    <div class="row top">
      <Segmented v-model="view" :options="[{ value: 'all', label: 'All modules' }, { value: 'unassigned', label: 'Without team', count: cs.unassignedCount }]" />
      <span class="muted small grow">Which team gets which module in its team export.</span>
    </div>
    <div class="split">
      <TeamPicker v-model="columns" :teams="teams" renamable class="left" @rename="rename" />
      <div class="right scroll">
        <TeamGrid v-if="groups.length" :groups="groups" :columns="columns" heads :partial="!!listed" />
        <p v-else class="muted pad">{{ listed ? "Every module has its teams." : "No connection belongs to these teams." }}</p>
        <p v-if="hidden" class="muted small pad">{{ hidden }} connection{{ hidden === 1 ? "" : "s" }} without {{ columns.length === 1 ? "this team" : "these teams" }} hidden</p>
      </div>
    </div>
    <p v-if="note" class="row small" :class="note.ok ? 'muted' : 'orange'"><Icon :name="note.ok ? 'info' : 'warning'" />{{ note.text }}</p>
    <template #footer><button class="btn primary" @click="done"><Icon name="check" />Done</button></template>
  </Modal>
</template>

<style scoped>
.top { gap: 10px; margin-bottom: 8px; }
.split { display: grid; grid-template-columns: 180px minmax(0, 1fr); gap: 10px; height: min(460px, calc(100vh - 230px)); }
.left { border-right: 0.5px solid var(--line-strong); padding-right: 10px; }
.pad { margin: 0; padding: 8px 6px; }
</style>
