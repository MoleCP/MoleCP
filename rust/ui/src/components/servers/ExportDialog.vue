<script setup lang="ts">
// Share connections (ADR 0033): pick saved connections (filter by team), then Personal / Team / Complete. The file
// name is prefilled (`connections_team.yaml`) and follows the suffix as you type. Personal modules travel with their
// connection; jump hosts the selection uses are added by Rust. Passwords are never in a file. With a team chosen, the
// team export takes only that team's modules (ADR 0063) and names the team in the file – the rows say how many.
import { computed, ref } from "vue";
import type { ConnectionDraft, FileScope } from "../../lib/api";
import { hasPersonal, hostlessIcon, moduleForTeam, moduleScope, titleOf, unassigned, useConnections } from "../../stores/connections";
import Icon, { type IconName } from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import TriCheckbox from "../ui/TriCheckbox.vue";

const emit = defineEmits<{ close: []; assign: [] }>();
const cs = useConnections();
const team = ref(cs.teamFilter);
const saved = computed(() => cs.drafts.filter((d) => d.uid && (!team.value || d.teams.includes(team.value))));
const picked = ref<Set<string>>(new Set(saved.value.map((d) => d.uid)));
const suffix = ref(team.value);
const done = ref<string | null>(null);

function toggle(uid: string, on: boolean) {
  const next = new Set(picked.value);
  if (on) next.add(uid);
  else next.delete(uid);
  picked.value = next;
}
function setTeam(t: string) {
  team.value = t;
  picked.value = new Set(saved.value.map((d) => d.uid));
  if (!suffix.value || cs.allTeams.includes(suffix.value)) suffix.value = t;
}
const clean = computed(() => suffix.value.trim().replace(/[^\p{L}\p{N}._-]/gu, "_").replace(/^[_.]+|[_.]+$/g, ""));
const fileName = (scope: FileScope) => `connections_${scope}${clean.value ? `_${clean.value}` : ""}.yaml`;
const selection = computed(() => saved.value.filter((d) => picked.value.has(d.uid)));
/** Modules of `d` in a team export for the chosen team (`null` = no team chosen: every team module) – the same rule as
 *  `sharing::export` in Rust. */
function teamPart(d: ConnectionDraft): { modules: number; included: boolean } | null {
  if (!team.value || d.scope !== "team") return null;
  const teamModules = d.modules.filter((m) => moduleScope(d, m) === "team");
  const modules = teamModules.filter((m) => moduleForTeam(d, m, team.value)).length;
  return { modules, included: modules > 0 || (teamModules.length === 0 && d.teams.includes(team.value)) };
}
function partText(d: ConnectionDraft): string {
  const p = teamPart(d);
  if (!p) return "";
  if (!p.included) return `no module for ${team.value}`;
  return d.modules.length ? `${p.modules} of ${d.modules.length} module${d.modules.length === 1 ? "" : "s"}` : "";
}
function partTip(d: ConnectionDraft): string {
  const other = d.modules.filter((m) => !moduleForTeam(d, m, team.value)).map((m) => (m.name ? `${m.type} “${m.name}”` : m.type));
  return other.length ? `Not in the team file for ${team.value}: ${other.join(", ")}` : `Every module goes into the team file for ${team.value}`;
}
/** Selected modules nobody chose teams for yet (ADR 0078) – named here, or a colleague misses one and nobody knows why. */
const open = computed(() => selection.value.reduce((n, d) => n + d.modules.filter((m) => unassigned(d, m)).length, 0));
const counts = computed(() => ({
  team: selection.value.filter((d) => d.scope === "team" && (teamPart(d)?.included ?? true)).length,
  personal: selection.value.filter(hasPersonal).length,
  complete: selection.value.length,
}));
const buttons: { scope: FileScope; icon: IconName; label: string; tip: string }[] = [
  { scope: "personal", icon: "person", label: "Personal", tip: "Only your personal connections and modules (with the connections they belong to) – e.g. for your other computer" },
  { scope: "team", icon: "people", label: "Team", tip: "Team connections without your personal modules – with a team chosen, only the modules for that team. Send it to colleagues" },
  { scope: "complete", icon: "stack3d", label: "Complete", tip: "Personal and team – everything selected" },
];
async function run(scope: FileScope) {
  const path = await cs.exportFile(selection.value.map((d) => d.uid), scope, clean.value, team.value || null);
  if (path) done.value = path;
}
</script>

<template>
  <Modal title="Export connections" :width="560" escape @close="emit('close')">
    <p v-if="cs.dirty" class="orange row small"><Icon name="warning" />Unsaved changes are not exported – save first.</p>
    <div class="row filter">
      <span class="muted">Team</span>
      <select :value="team" @change="setTeam(($event.target as HTMLSelectElement).value)">
        <option value="">Everything (no team filter)</option>
        <option v-for="t in cs.allTeams" :key="t" :value="t">{{ t }}</option>
      </select>
      <span class="grow" />
      <TriCheckbox
        :states="saved.map((d) => picked.has(d.uid))"
        label="All"
        @change="picked = $event ? new Set(saved.map((d) => d.uid)) : new Set()"
      />
    </div>
    <div class="list scroll">
      <label v-for="d in saved" :key="d.uid" class="row item">
        <input type="checkbox" :checked="picked.has(d.uid)" @change="toggle(d.uid, ($event.target as HTMLInputElement).checked)" />
        <Icon :name="d.jumpHost ? 'branch' : d.host ? 'server' : hostlessIcon(d)" class="muted" />
        <span class="grow ellipsis">{{ titleOf(d) }}</span>
        <Icon v-if="hasPersonal(d)" name="person" :size="12" class="muted" v-tip="d.scope === 'personal' ? 'Personal connection' : 'Has personal modules'" />
        <span v-if="partText(d)" class="muted small part" :class="{ out: !teamPart(d)?.included }" v-tip="partTip(d)">{{ partText(d) }}</span>
        <span class="muted small">{{ d.group }}</span>
      </label>
      <p v-if="!saved.length" class="muted">No saved connections{{ team ? ` with team ${team}` : "" }}.</p>
    </div>
    <p v-if="open" class="orange row small open">
      <Icon name="warning" /><span class="grow">{{ open }} module{{ open === 1 ? " has" : "s have" }} no team yet – {{ team ? `not in the team file for ${team}` : "without a team filter, everyone who gets the file gets them too" }}.</span>
      <button class="link small" @click="emit('assign')">Assign…</button>
    </p>
    <div class="row name">
      <span class="muted">File name</span>
      <input v-model="suffix" placeholder="suffix, e.g. sales" class="suffix" v-tip="'Usually the team – colleagues see it in the file name'" />
      <span class="mono small muted ellipsis">{{ fileName("team") }}</span>
    </div>
    <p v-if="done" class="green row small selectable"><Icon name="checkCircle" />Written to {{ done }}</p>
    <template #footer>
      <button class="btn" @click="emit('close')">Close</button>
      <button
        v-for="b in buttons"
        :key="b.scope"
        class="btn"
        :class="{ primary: b.scope === 'team' }"
        :disabled="cs.dirty || counts[b.scope] === 0"
        v-tip="`${b.tip}\n→ ${fileName(b.scope)}`"
        @click="run(b.scope)"
      ><Icon :name="b.icon" />{{ b.label }} ({{ counts[b.scope] }})</button>
    </template>
  </Modal>
</template>

<style scoped>
.filter { gap: 8px; margin-bottom: 6px; }
.list { max-height: 300px; border: 0.5px solid var(--line-strong); border-radius: 6px; padding: 4px; }
.item { gap: 8px; padding: 3px 6px; border-radius: 5px; }
.item:hover { background: var(--row-hover); }
.open { gap: 6px; margin: 8px 0 0; }
.name { gap: 8px; margin-top: 10px; }
.suffix { max-width: 180px; }
.part { flex: none; }
.part.out { color: var(--faint); }
</style>
