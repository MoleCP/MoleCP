<script setup lang="ts">
// "New connection" (ADR 0033): type (preset) → how to reach it (+ Test Login, pin the host key) → modules → group,
// teams, scope. The steps depend on the type (setup wizard plan 2026-12-03): a local folder, a local SQLite file, an
// MCP server and an API (ADR 0060) have no modules step; the last two take an optional SSH host for a tunnel. Only for creating – editing uses the flat form. The draft is checked
// by Rust like any other draft; "Create" adds it to the list and saves when everything is valid.
import { computed, ref, watch } from "vue";
import { api, type ConnectionDraft, type DuplicatePair, type ModuleType } from "../../lib/api";
import { MAX_TEAM_COLUMNS, MODULE_INFO, PRESETS, emptyModule, fromPreset, setAllTeams, titleOf, useConnections, type Preset } from "../../stores/connections";
import FormRow from "../ui/FormRow.vue";
import FormSection from "../ui/FormSection.vue";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import Modal from "../ui/Modal.vue";
import Segmented from "../ui/Segmented.vue";
import LoginSection from "./LoginSection.vue";
import TeamGrid from "./TeamGrid.vue";
import TeamPicker from "./TeamPicker.vue";
import LoginTestSection from "./LoginTestSection.vue";
import ModuleEditor from "./ModuleEditor.vue";

const emit = defineEmits<{ close: []; import: []; importSshConfig: [] }>();
const cs = useConnections();
const step = ref(1);
const preset = ref<Preset | null>(null);
const d = ref<ConnectionDraft | null>(null);
const problems = ref<string[]>([]);
/** Connections that lead to the same server already (ADR 0086) – a hint, Next stays possible. */
const same = ref<{ draft: ConnectionDraft; sameLogin: boolean }[]>([]);
function sameServer(pairs: DuplicatePair[], id: string) {
  return pairs.flatMap((p) => {
    const draft = cs.drafts.find((x) => (p.a === id && x.id === p.b) || (p.b === id && x.id === p.a));
    return draft ? [{ draft, sameLogin: p.sameLogin }] : [];
  });
}
function openInstead(id: string) {
  cs.selectedId = id;
  emit("close");
}
/** Database: on a server (tunnel over SSH) or a SQLite file on this computer (no host, ADR 0052). */
const dbKind = ref<"ssh" | "sqlite">("ssh");
const steps = computed(() => {
  switch (preset.value) {
    case "mcp":
      return ["Type", "Server", "Sharing"];
    case "api":
      return ["Type", "API", "Sharing"];
    case "folder":
      return ["Type", "Folder", "Sharing"];
    case "database":
      return dbKind.value === "sqlite" ? ["Type", "File", "Sharing"] : ["Type", "Connection", "Database", "Sharing"];
    default:
      return ["Type", "Connection", "Modules", "Sharing"];
  }
});
/** Name of the current step – the template switches on it. */
const stepName = computed(() => steps.value[step.value - 1] ?? "Type");
const reachStep = computed(() => step.value === 2);
const lastStep = computed(() => step.value === steps.value.length);
function setDbKind(kind: "ssh" | "sqlite") {
  dbKind.value = kind;
  if (!d.value) return;
  const db = d.value.modules.find((m) => m.type === "database");
  if (kind === "sqlite") {
    Object.assign(d.value, { host: "", port: "", via: "", user: "", key: "" });
    if (db) Object.assign(db, { engine: "sqlite", name: "sqlite", target: "", localPort: "", tls: "prefer" });
  } else {
    d.value.port = "22";
    if (db) Object.assign(db, { engine: "mysql", name: "mysql", target: "/var/run/mysqld/mysqld.sock" });
  }
}

function choose(p: Preset) {
  preset.value = p;
  dbKind.value = "ssh";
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
      const id = d.value?.id;
      if (id) same.value = sameServer(await api.connectionsDuplicates(all).catch(() => []), id);
    }, 200);
  },
  { deep: true },
);
/** Problems that belong to the current step – the name step shows the rest. */
const stepProblems = computed(() => {
  const p = problems.value;
  if (lastStep.value) return p;
  // the API preset edits its module on this step – its problems ("API “name”: auth … needs …") belong here
  if (reachStep.value) return p.filter((x) => (/name|host|port|jump|key|user|url|file|folder|path/i.test(x) || (preset.value === "api" && /\bAPI “/.test(x))) && !/^Module/.test(x));
  return p.filter((x) => /module|database|forward|mcp|mount|local port|url/i.test(x));
});
/** Name entered and no name problem – shown as "free" next to the field. */
const nameFree = computed(() => !!d.value?.aliasList[0]?.trim() && !problems.value.some((x) => /name/i.test(x)));
/** MCP server and API: the host is optional – only for a tunnel. */
const hostOptional = computed(() => preset.value === "mcp" || preset.value === "api");
const withoutHost = computed(() => hostOptional.value || preset.value === "folder" || (preset.value === "database" && dbKind.value === "sqlite"));
const canNext = computed(() => {
  if (!d.value) return false;
  if (lastStep.value) return problems.value.length === 0;
  if (reachStep.value) {
    const sqliteFile = !(preset.value === "database" && dbKind.value === "sqlite") || d.value.modules.some((m) => m.target.trim());
    return (ssh.value || withoutHost.value) && sqliteFile && d.value.aliasList.some((a) => a.trim()) && stepProblems.value.length === 0;
  }
  return stepProblems.value.length === 0 && d.value.modules.length > 0;
});
const single = (t: ModuleType) => t === "terminal" || t === "files" || t === "mount";
const addItems = computed<MenuItem[]>(() =>
  (Object.keys(MODULE_INFO) as ModuleType[])
    // without SSH only direct MCP servers, APIs and local folders; a local folder never belongs to an SSH connection
    .filter((t) => (ssh.value ? t !== "folder" : t === "mcp" || t === "api" || t === "folder"))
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
// ADR 0078: modules are added before the teams – with a second team they wait for a choice, with one they simply are its
watch(
  () => d.value?.scope === "team" && d.value.teams.length > 1,
  (several) => {
    for (const m of d.value?.modules ?? []) {
      if (several && !m.ownTeams && m.scope !== "personal") m.unassigned = true;
      if (!several && m.unassigned) m.unassigned = false;
    }
  },
);
const matrixTeams = computed(() => (d.value?.scope === "team" && d.value.teams.length > 1 ? d.value.teams : []));
const picked = ref<string[]>([]);
const columns = computed({
  get: () => {
    const kept = matrixTeams.value.filter((t) => picked.value.includes(t));
    return matrixTeams.value.length > MAX_TEAM_COLUMNS && kept.length ? kept : matrixTeams.value.slice(0, MAX_TEAM_COLUMNS);
  },
  set: (v) => (picked.value = v),
});
function allForAll() {
  if (d.value) for (const m of d.value.modules) if (m.scope !== "personal") setAllTeams(d.value, m, true);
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
      <template v-for="(s, i) in steps" :key="s">
        <span class="step" :class="{ active: step === i + 1, done: step > i + 1 }"><span class="num">{{ i + 1 }}</span>{{ s }}</span>
        <Icon v-if="i < steps.length - 1" name="chevronRight" :size="12" class="muted" />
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
      <template v-if="reachStep">
        <FormSection v-if="preset === 'database'" title="Where is the database?">
          <FormRow label="">
            <Segmented :model-value="dbKind" :options="[{ value: 'ssh', label: 'On a server (via SSH)' }, { value: 'sqlite', label: 'Local SQLite file' }]" @update:model-value="setDbKind" />
          </FormRow>
          <FormRow label="">
            <span class="muted small">{{ dbKind === "ssh" ? "MoleCP opens a tunnel to the server and reads the database through it." : "A SQLite file on this computer – no server, no login. It is only read, never changed." }}</span>
          </FormRow>
        </FormSection>
        <FormSection v-if="preset === 'database' && dbKind === 'sqlite'" title="SQLite file">
          <ModuleEditor v-for="m in d.modules.filter((x) => x.type === 'database')" :key="m.id" :draft="d" :module="m" @remove="d.modules = d.modules.filter((x) => x.id !== m.id)" />
        </FormSection>
        <FormSection v-if="preset === 'mcp'" title="MCP server" footer="Reached directly by URL, or through an SSH connection (enter a host below).">
          <ModuleEditor v-for="m in d.modules.filter((x) => x.type === 'mcp')" :key="m.id" :draft="d" :module="m" @remove="d.modules = d.modules.filter((x) => x.id !== m.id)" />
        </FormSection>
        <FormSection v-if="preset === 'api'" title="API" footer="Reached directly by its base URL, or through an SSH connection (enter a host below).">
          <ModuleEditor v-for="m in d.modules.filter((x) => x.type === 'api')" :key="m.id" :draft="d" :module="m" @remove="d.modules = d.modules.filter((x) => x.id !== m.id)" />
        </FormSection>
        <FormSection v-if="preset === 'folder'" title="Local folder" footer="A folder on this computer that AI assistants may read once you allow access, e.g. a Dropbox or shared drive folder.">
          <ModuleEditor v-for="m in d.modules.filter((x) => x.type === 'folder')" :key="m.id" :draft="d" :module="m" @remove="d.modules = d.modules.filter((x) => x.id !== m.id)" />
        </FormSection>
        <FormSection :title="hostOptional ? 'Name and SSH (optional)' : withoutHost ? 'Name' : 'Name and how to reach it'">
          <FormRow label="Name">
            <input :value="d.aliasList[0]" placeholder="ssh name, e.g. sales-db1" autofocus @input="d.aliasList[0] = ($event.target as HTMLInputElement).value.replace(/\s/g, '')" />
            <span v-if="nameFree" class="green small row"><Icon name="check" :size="11" />free</span>
            <Icon name="info" class="info" v-tip="'Used as the ssh name (ssh <name>) and shown in Connect. It must be unique – every connection and every further name is checked.'" />
          </FormRow>
          <FormRow v-if="!withoutHost || hostOptional" label="Host"><input v-model="d.host" :placeholder="hostOptional ? 'only for a tunnel – empty = direct' : 'e.g. db1.example.com'" /></FormRow>
          <div v-if="ssh && same.length" class="hint" role="status">
            <Icon name="info" class="accent" />
            <div class="col grow">
              <span v-for="x in same" :key="x.draft.id">
                You already have a connection to this server{{ x.sameLogin ? "" : " with another login" }}: <b>{{ titleOf(x.draft) }}</b>
                <span class="chips"><span v-for="m in x.draft.modules" :key="m.id" class="chip"><Icon :name="MODULE_INFO[m.type].icon" :size="11" />{{ m.name || MODULE_INFO[m.type].title }}</span></span>
                <button class="link" @click="openInstead(x.draft.id)">Open {{ titleOf(x.draft) }} Instead</button>
              </span>
              <span class="muted small">Next creates another connection to it.</span>
            </div>
          </div>
          <template v-if="ssh">
            <FormRow label="Port"><input v-model="d.port" placeholder="22" class="short" /></FormRow>
            <FormRow label="Jump host">
              <select v-model="d.via">
                <option value="">none (direct)</option>
                <option v-for="a in jumpChoices" :key="a" :value="a">{{ a }}</option>
              </select>
            </FormRow>
          </template>
        </FormSection>
        <LoginSection v-if="ssh" :draft="d" />
        <LoginTestSection v-if="ssh" :draft="d" :can-test="stepProblems.length === 0 && d.aliasList.some((a) => a.trim() !== '')" />
      </template>

      <template v-else-if="!lastStep">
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
            <Icon name="info" class="info" v-tip="'Only changes how the list looks: connections with the same group are shown together in Connect and Settings. It has no effect on sharing.'" />
          </FormRow>
          <FormRow label=""><span class="muted small">Only for the list – rows with the same group are shown together.</span></FormRow>
          <FormRow label="Teams">
            <span v-for="t in d.teams" :key="t" class="tag row"><Icon name="tag" :size="11" />{{ t }}
              <button class="icon-btn tiny" @click="d.teams = d.teams.filter((x) => x !== t)"><Icon name="x" :size="10" /></button>
            </span>
            <input v-model="newTeam" list="wiz-team-list" placeholder="add team…" class="team-input" @keydown.enter.prevent="addTeam" @change="addTeam" />
            <datalist id="wiz-team-list"><option v-for="t in cs.allTeams" :key="t" :value="t" /></datalist>
            <Icon name="info" class="info" v-tip="'Tags for passing connections on: Connections → Export → Team writes every connection with the tag into the file you send to colleagues. A connection can have several tags.'" />
          </FormRow>
          <FormRow label=""><span class="muted small">For passing it on – a team export takes every connection with this tag.</span></FormRow>
          <FormRow label="Scope">
            <Segmented v-model="d.scope" :options="[{ value: 'team', label: 'Team' }, { value: 'personal', label: 'Personal' }]" />
            <span class="muted small">{{ d.scope === "personal" ? "Only yours – not in team exports." : "Shared with your team in team exports." }}</span>
            <Icon name="info" class="info" v-tip="'Team: may go into a team export. Personal: stays on this device and is never part of a team export.'" />
          </FormRow>
          <FormRow v-if="ssh && preset !== 'jump'">
            <label class="check"><input v-model="d.jumpHost" type="checkbox" /> <Icon name="branch" :size="13" /> Offer as jump host</label>
          </FormRow>
        </FormSection>
        <FormSection v-if="matrixTeams.length && d.modules.length" title="Who gets which module?" footer="A module without a team is in no single team's export – you can choose later.">
          <FormRow><button class="link" @click="allForAll">Every module for all teams</button></FormRow>
          <TeamPicker v-if="matrixTeams.length > MAX_TEAM_COLUMNS" v-model="columns" :teams="matrixTeams.map((name) => ({ name }))" wide />
          <TeamGrid :groups="[{ draft: d, modules: d.modules }]" :columns="columns" />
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
      <button v-if="step > 1 && !lastStep" class="btn primary" :disabled="!canNext" @click="step++">Next<Icon name="chevronRight" /></button>
      <button v-if="step > 1 && lastStep" class="btn primary" :disabled="!canNext" @click="create"><Icon name="check" />Create</button>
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
.hint { display: flex; align-items: flex-start; gap: 8px; margin: 6px 0; padding: 8px 10px; border-radius: 8px; background: var(--accent-soft); }
.hint .col { gap: 5px; }
.hint .accent { color: var(--accent); margin-top: 1px; }
.hint .chips { display: flex; flex-wrap: wrap; gap: 4px; margin: 3px 0; }
.summary { gap: 4px; flex-wrap: wrap; }
.problems { display: flex; flex-direction: column; gap: 2px; margin-top: 8px; }
.info { color: var(--faint); cursor: help; flex: none; }
.info:hover { color: var(--accent); }
</style>
