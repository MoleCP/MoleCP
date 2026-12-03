<script setup lang="ts">
// "New connection" (ADR 0033): 1 type (preset) → 2 name and how to reach it (+ Test Login, pin the host key) →
// 3 modules → 4 group, teams, scope. Only for creating – editing uses the flat form. The draft is checked by Rust like any
// other draft; "Create" adds it to the list and saves when everything is valid.
import { computed, ref, watch } from "vue";
import { api, type ConnectionDraft, type ModuleType } from "../../lib/api";
import { MODULE_INFO, PRESETS, emptyModule, fromPreset, useConnections, type Preset } from "../../stores/connections";
import FormRow from "../ui/FormRow.vue";
import FormSection from "../ui/FormSection.vue";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import Modal from "../ui/Modal.vue";
import Segmented from "../ui/Segmented.vue";
import KeyFileField from "./KeyFileField.vue";
import LoginTestSection from "./LoginTestSection.vue";
import ModuleEditor from "./ModuleEditor.vue";

const emit = defineEmits<{ close: []; import: []; importSshConfig: [] }>();
const cs = useConnections();
const step = ref(1);
const preset = ref<Preset | null>(null);
const d = ref<ConnectionDraft | null>(null);
const problems = ref<string[]>([]);
const STEPS = ["Type", "Connection", "Modules", "Group & sharing"];

function choose(p: Preset) {
  preset.value = p;
  d.value = fromPreset(p);
  if (p === "jump") d.value.group = "Jump hosts";
  else d.value.group = cs.selected && !cs.selected.jumpHost ? cs.selected.group : cs.allGroups.find((g) => g !== "Jump hosts") ?? "";
  step.value = 2;
}
const ssh = computed(() => (d.value?.host.trim() ?? "") !== "");
const jumpChoices = computed(() => cs.drafts.filter((x) => x.jumpHost).flatMap((x) => x.aliasList.filter(Boolean)));

let timer: number | undefined;
watch(
  d,
  () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(async () => {
      if (!d.value) return;
      const all = [...cs.drafts, d.value];
      problems.value = (await api.connectionsValidate(all).catch(() => ({}) as Record<string, string[]>))[d.value.id] ?? [];
    }, 200);
  },
  { deep: true },
);
/** Problems that belong to the current step – the name step shows the rest. */
const stepProblems = computed(() => {
  const p = problems.value;
  if (step.value === 2) return p.filter((x) => /name|host|port|jump|key|user|url/i.test(x) && !/^Module/.test(x));
  if (step.value === 3) return p.filter((x) => /module|database|forward|mcp|mount|local port|url/i.test(x));
  return p;
});
const canNext = computed(() => {
  if (!d.value) return false;
  if (step.value === 2) return (ssh.value || preset.value === "mcp" || preset.value === "folder") && d.value.aliasList.some((a) => a.trim()) && stepProblems.value.length === 0;
  if (step.value === 3) return stepProblems.value.length === 0 && d.value.modules.length > 0;
  return problems.value.length === 0;
});
const single = (t: ModuleType) => t === "terminal" || t === "files" || t === "mount";
const addItems = computed<MenuItem[]>(() =>
  (Object.keys(MODULE_INFO) as ModuleType[])
    // without SSH only direct MCP servers and local folders; a local folder never belongs to an SSH connection
    .filter((t) => (ssh.value ? t !== "folder" : t === "mcp" || t === "folder"))
    .map((t) => ({
      label: MODULE_INFO[t].title,
      icon: MODULE_INFO[t].icon,
      tip: MODULE_INFO[t].hint,
      disabled: single(t) && !!d.value?.modules.some((m) => m.type === t),
      action: () => d.value?.modules.push(emptyModule(t, d.value)),
    })),
);
const newTeam = ref("");
function addTeam() {
  const t = newTeam.value.trim();
  if (t && d.value && !d.value.teams.includes(t)) d.value.teams.push(t);
  newTeam.value = "";
}
async function create() {
  if (!d.value || !canNext.value) return;
  cs.add(d.value);
  emit("close");
  await cs.validate();
  if (!cs.problemList.length) await cs.save();
}
</script>

<template>
  <Modal title="New connection" :width="640" escape @close="emit('close')">
    <div class="steps row">
      <template v-for="(s, i) in STEPS" :key="s">
        <span class="step" :class="{ active: step === i + 1, done: step > i + 1 }"><span class="num">{{ i + 1 }}</span>{{ s }}</span>
        <Icon v-if="i < STEPS.length - 1" name="chevronRight" :size="12" class="muted" />
      </template>
    </div>

    <div v-if="step === 1" class="tiles">
      <button v-for="p in PRESETS" :key="p.id" class="tile" @click="choose(p.id)">
        <Icon :name="p.icon" :size="22" />
        <span class="ttitle">{{ p.title }}</span>
        <span class="muted small">{{ p.hint }}</span>
      </button>
      <button class="tile" @click="emit('import')">
        <Icon name="download" :size="22" />
        <span class="ttitle">Import</span>
        <span class="muted small">Connections file from a colleague</span>
      </button>
      <button class="tile" @click="emit('importSshConfig')">
        <Icon name="terminal" :size="22" />
        <span class="ttitle">From ~/.ssh/config</span>
        <span class="muted small">Servers you already reach with ssh – read when you continue</span>
      </button>
    </div>

    <div v-else-if="d" class="body scroll">
      <template v-if="step === 2">
        <FormSection v-if="preset === 'mcp'" title="MCP server" footer="Reached directly by URL, or through an SSH connection (enter a host below).">
          <ModuleEditor v-for="m in d.modules.filter((x) => x.type === 'mcp')" :key="m.id" :draft="d" :module="m" @remove="d.modules = d.modules.filter((x) => x.id !== m.id)" />
        </FormSection>
        <FormSection v-if="preset === 'folder'" title="Local folder" footer="A folder on this computer that AI assistants may read once you allow access, e.g. a Dropbox or shared drive folder.">
          <ModuleEditor v-for="m in d.modules.filter((x) => x.type === 'folder')" :key="m.id" :draft="d" :module="m" @remove="d.modules = d.modules.filter((x) => x.id !== m.id)" />
        </FormSection>
        <FormSection :title="preset === 'mcp' ? 'Name and SSH (optional)' : preset === 'folder' ? 'Name' : 'Name and how to reach it'">
          <FormRow label="Name"><input :value="d.aliasList[0]" placeholder="ssh name, e.g. sales-db1" autofocus @input="d.aliasList[0] = ($event.target as HTMLInputElement).value.replace(/\s/g, '')" /></FormRow>
          <FormRow v-if="preset !== 'folder'" label="Host"><input v-model="d.host" :placeholder="preset === 'mcp' ? 'only for a tunnel – empty = direct' : 'e.g. db1.example.com'" /></FormRow>
          <template v-if="ssh">
            <FormRow label="Port"><input v-model="d.port" placeholder="22" class="short" /></FormRow>
            <FormRow label="Jump host">
              <select v-model="d.via">
                <option value="">none (direct)</option>
                <option v-for="a in jumpChoices" :key="a" :value="a">{{ a }}</option>
              </select>
            </FormRow>
            <FormRow label="User"><input v-model="d.user" placeholder="empty = your identity from Settings" /></FormRow>
            <FormRow label="Login with">
              <Segmented v-model="d.auth" :options="[{ value: 'key', label: 'key' }, { value: 'password', label: 'password' }]" />
            </FormRow>
            <FormRow v-if="d.auth === 'key'" label="Key"><KeyFileField v-model="d.key" placeholder="empty = your identity from Settings" /></FormRow>
          </template>
        </FormSection>
        <LoginTestSection v-if="ssh" :draft="d" :can-test="stepProblems.length === 0 && d.aliasList.some((a) => a.trim() !== '')" />
      </template>

      <template v-else-if="step === 3">
        <FormSection title="Modules" footer="Each module becomes a button in Connect. You can change them later.">
          <ModuleEditor v-for="m in d.modules" :key="m.id" :draft="d" :module="m" @remove="d.modules = d.modules.filter((x) => x.id !== m.id)" />
          <FormRow><MenuButton :items="addItems" button-class="btn" align="left"><Icon name="plus" />Add module</MenuButton></FormRow>
        </FormSection>
      </template>

      <template v-else>
        <FormSection title="Group and sharing">
          <FormRow label="Group">
            <input v-model="d.group" list="group-list" placeholder="e.g. sales" />
            <datalist id="group-list"><option v-for="g in cs.allGroups" :key="g" :value="g" /></datalist>
          </FormRow>
          <FormRow label="Teams">
            <span v-for="t in d.teams" :key="t" class="tag row"><Icon name="tag" :size="11" />{{ t }}
              <button class="icon-btn tiny" @click="d.teams = d.teams.filter((x) => x !== t)"><Icon name="x" :size="10" /></button>
            </span>
            <input v-model="newTeam" list="wiz-team-list" placeholder="add team…" class="team-input" @keydown.enter.prevent="addTeam" @change="addTeam" />
            <datalist id="wiz-team-list"><option v-for="t in cs.allTeams" :key="t" :value="t" /></datalist>
          </FormRow>
          <FormRow label="Scope">
            <Segmented v-model="d.scope" :options="[{ value: 'team', label: 'Team' }, { value: 'personal', label: 'Personal' }]" />
            <span class="muted small">{{ d.scope === "personal" ? "Only yours – not in team exports." : "Shared with your team in team exports." }}</span>
          </FormRow>
          <FormRow v-if="ssh && preset !== 'jump'">
            <label class="check"><input v-model="d.jumpHost" type="checkbox" /> <Icon name="branch" :size="13" /> Offer as jump host</label>
          </FormRow>
        </FormSection>
        <FormSection title="Summary">
          <FormRow>
            <span class="row summary">
              <span v-for="m in d.modules" :key="m.id" class="chip"><Icon :name="MODULE_INFO[m.type].icon" :size="12" />{{ m.name || MODULE_INFO[m.type].title }}</span>
            </span>
          </FormRow>
        </FormSection>
      </template>

      <div v-if="stepProblems.length && step > 1" class="problems">
        <span v-for="p in stepProblems" :key="p" class="orange row small"><Icon name="warning" />{{ p }}</span>
      </div>
    </div>

    <template #footer>
      <button class="btn" @click="emit('close')">Cancel</button>
      <button v-if="step > 1" class="btn" @click="step--"><Icon name="chevronLeft" />Back</button>
      <button v-if="step > 1 && step < 4" class="btn primary" :disabled="!canNext" @click="step++">Next<Icon name="chevronRight" /></button>
      <button v-if="step === 4" class="btn primary" :disabled="!canNext" @click="create"><Icon name="check" />Create</button>
    </template>
  </Modal>
</template>

<style scoped>
.steps { gap: 6px; margin-bottom: 12px; font-size: 12px; }
.step { display: inline-flex; align-items: center; gap: 5px; color: var(--muted); }
.step.active { color: var(--accent); font-weight: 600; }
.step.done { color: var(--text); }
.num { display: inline-flex; width: 17px; height: 17px; border-radius: 50%; border: 1px solid currentColor; align-items: center; justify-content: center; font-size: 10px; }
.tiles { display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; }
.tile {
  display: flex; flex-direction: column; align-items: flex-start; gap: 3px; padding: 12px; border-radius: 8px; text-align: left;
  border: 0.5px solid var(--line-strong); background: var(--pane);
}
.tile:hover { border-color: var(--accent); }
.ttitle { font-weight: 600; }
.body { max-height: 60vh; }
.short { max-width: 120px; flex: 0 0 120px !important; }
.tag { gap: 2px; padding: 0 2px 0 6px; border-radius: 4px; background: var(--row-hover); font-size: 11px; }
.tiny { padding: 1px; }
.team-input { max-width: 140px; flex: 0 0 140px !important; min-width: 0 !important; }
.chip { display: inline-flex; align-items: center; gap: 3px; padding: 1px 6px; border-radius: 4px; background: var(--row-hover); font-size: 11px; }
.summary { gap: 4px; flex-wrap: wrap; }
.problems { display: flex; flex-direction: column; gap: 2px; margin-top: 8px; }
</style>
