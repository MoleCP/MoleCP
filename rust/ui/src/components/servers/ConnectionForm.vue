<script setup lang="ts">
// One connection: an overview first (card with how it is reached, tiles per module with icons) – the input fields
// appear only when you edit the connection or a module (the wizard is for creating). Edits the draft in place; any
// input marks the drafts dirty, Rust validates (problems below and in the footer).
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import { api } from "../../lib/api";
import { detections } from "../../lib/logSetup";
import { reveal } from "../../lib/reveal";
import type { ConnectionDraft, ModuleType } from "../../lib/api";
import { thisDevice } from "../../lib/platform";
import { MODULE_INFO, emptyModule, hostlessIcon, moduleScope, moduleSummary, useConnections } from "../../stores/connections";
import { useOverview } from "../../stores/overview";
import KnownHostConflicts from "../KnownHostConflicts.vue";
import FormRow from "../ui/FormRow.vue";
import FormSection from "../ui/FormSection.vue";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import Segmented from "../ui/Segmented.vue";
import DuplicateHint from "./DuplicateHint.vue";
import LogBulkAdd from "./LogBulkAdd.vue";
import LoginSection from "./LoginSection.vue";
import LoginTestSection from "./LoginTestSection.vue";
import ModuleEditor from "./ModuleEditor.vue";
import ModulePersonal from "./ModulePersonal.vue";
import ModuleSwitch from "./ModuleSwitch.vue";
import McpServersSection from "./McpServersSection.vue";
import PersonalSection from "./PersonalSection.vue";

const props = defineProps<{ draft: ConnectionDraft }>();
const emit = defineEmits<{ newGroup: [] }>();
const cs = useConnections();
const o = useOverview();
const d = computed(() => props.draft);
const ssh = computed(() => d.value.host.trim() !== "");
const problems = computed(() => cs.problems[d.value.id] ?? []);
/** Connection fields shown (new connections and broken ones start in edit mode). */
const editing = ref(d.value.originalName === null || problems.value.length > 0);
/** Modules shown with their input fields. */
const editingModules = ref<Set<string>>(new Set());
const showPersonal = ref(false);
/** Led here by a refused host key / known_hosts conflict (ADR 0050): open the field and mark it until it is edited. */
const mark = computed(() => (cs.hostKeyMark && cs.hostKeyMark.connection === d.value.originalName ? cs.hostKeyMark.field : null));
watch(
  mark,
  (field) => {
    if (field === "hostKey") {
      editing.value = true;
      void nextTick(() => reveal(hostKeyField.value));
    }
    const mount = d.value.modules.find((m) => m.type === "mount");
    if (field === "endpointHostKey" && mount) editModule(mount.id, true);
  },
  { immediate: true },
);
// "Open in Connections" of a denied database login: its module opens, `ModulePersonal` marks the login (ADR 0077)
watch(
  () => cs.loginMark,
  (m) => {
    if (!m || m.connection !== d.value.originalName) return;
    const module = d.value.modules.find((x) => x.type === "database" && x.name === m.module);
    if (module) editModule(module.id, true);
  },
  { immediate: true },
);
const hostKeyField = ref<HTMLInputElement | null>(null);
function unmark() {
  cs.hostKeyMark = null;
}
function editModule(id: string, on: boolean) {
  const next = new Set(editingModules.value);
  if (on) next.add(id);
  else next.delete(id);
  editingModules.value = next;
}
const aliasText = computed(() => d.value.aliasList.filter(Boolean).slice(1).join(", "));
/** Your identity (ADR 0030) replaces the written login on this computer – the card says which one is used. */
const myIdentity = computed(() => {
  const id = cs.savedId(d.value);
  const assigned = id ? o.byId.get(id)?.identity : cs.pendingIdentities[d.value.id];
  return assigned ? (o.data?.identities.find((i) => i.id === assigned) ?? null) : null;
});
const loginText = computed(() => {
  if (myIdentity.value) return `your identity ${myIdentity.value.title}`;
  const user = d.value.user.trim() || "your identity";
  if (d.value.auth === "password") return `${user} · password`;
  return d.value.key.trim() ? `${user} · key ${d.value.key.trim()}` : `${user} · key from Settings`;
});
const routeText = computed(() => {
  if (d.value.cloud === "awsSsm") return `AWS Session Manager${d.value.cloudRegion ? ` (${d.value.cloudRegion})` : ""}`;
  // the whole chain when the jump host has a jump host itself (connection map plan)
  if (path.value.hops.length > 1 && !path.value.loops) return `via ${path.value.hops.join(" → ")}`;
  return d.value.via ? `via ${d.value.via}` : "direct";
});
/** The way the login takes (connection map, plan 2026-12-connection-map.md): this computer → jump hosts → this one.
 *  Display only – saving checks the chain again (`topology::chain_problem`), a loop is refused there. */
const path = computed<{ hops: string[]; loops: boolean }>(() => {
  const hops: string[] = [];
  let via = d.value.cloud === "awsSsm" ? "" : d.value.via;
  let loops = false;
  const seen = new Set<string>([d.value.id]);
  while (via) {
    const next = cs.drafts.find((x) => x.aliasList.includes(via));
    if (!next) break;
    if (seen.has(next.id)) {
      loops = true;
      break;
    }
    seen.add(next.id);
    hops.unshift(next.aliasList[0] ?? via);
    via = next.cloud === "awsSsm" ? "" : next.via;
    if (next.cloud === "awsSsm") hops.unshift(`AWS SSM${next.cloudRegion ? ` (${next.cloudRegion})` : ""}`);
  }
  if (d.value.cloud === "awsSsm") hops.unshift(`AWS SSM${d.value.cloudRegion ? ` (${d.value.cloudRegion})` : ""}`);
  return { hops, loops };
});
const cloudTip =
  "AWS Session Manager: no open SSH port or bastion needed – your AWS CLI starts the session (aws ssm start-session). Needs the AWS CLI, the Session Manager plugin and a login (aws sso login). Host = the instance id.";
const hostKeyCount = computed(() => d.value.hostKey.split(",").map((s) => s.trim()).filter(Boolean).length);
const conflicts = computed(() => {
  const id = cs.savedId(d.value);
  return id ? (o.byId.get(id)?.knownHostConflicts ?? []).filter((c) => !c.sftp) : [];
});
const usedBy = computed(() => cs.usagesOf(d.value));
const jumpChoices = computed(() => cs.drafts.filter((x) => x.jumpHost && x.id !== d.value.id).flatMap((x) => x.aliasList.filter(Boolean)));
const hostKeyTip =
  "Pinned host key: a matching key is trusted without asking, a different one is refused. Separate several keys with commas. Get it from the server's admin or with “Test Login”.";
const hostKeyPlaceholder = "optional: SHA256:… or ssh-ed25519 AAAA… – “Test Login” shows it";

function setAlias(i: number, v: string) {
  d.value.aliasList[i] = v.replace(/\s/g, "");
}
const single = (t: ModuleType) => t === "terminal" || t === "files" || t === "mount";
const addItems = computed<MenuItem[]>(() => [
  ...moduleItems.value,
  // several log modules at once from one read of the server (user 2026-12-15)
  ...(ssh.value
    ? [
        { divider: true },
        {
          label: "Add Logs from Server…",
          icon: "log" as const,
          disabled: !d.value.originalName,
          tip: d.value.originalName
            ? "Reads the server's log files once and adds a log module for each file you choose"
            : "Save the connection first – reading the server logs in with it",
          action: () => (bulkLogs.value = true),
        },
      ]
    : []),
]);
const bulkLogs = ref(false);
const bulkAdded = ref(0);
// the session the log setup kept open for this connection ends when the editor leaves it (otherwise after a few idle
// minutes) – and so does the list it read
function endLogSetup(name: string | null) {
  if (!name) return;
  detections.delete(name);
  void api.logSetupEnd(name).catch(() => undefined);
}
watch(
  () => d.value.originalName,
  (_, before) => {
    bulkAdded.value = 0;
    endLogSetup(before ?? null);
  },
);
onBeforeUnmount(() => endLogSetup(d.value.originalName));
const moduleItems = computed<MenuItem[]>(() =>
  (Object.keys(MODULE_INFO) as ModuleType[])
    // without SSH only direct MCP servers and APIs, local folders and SQLite files (ADR 0052); a local folder never belongs to an
    // SSH connection
    .filter((t) => (ssh.value ? t !== "folder" : t === "mcp" || t === "api" || t === "folder" || t === "database"))
    .map((t) => ({
      label: !ssh.value && t === "database" ? "SQLite file" : MODULE_INFO[t].title,
      icon: MODULE_INFO[t].icon,
      tip: MODULE_INFO[t].hint,
      disabled: single(t) && d.value.modules.some((m) => m.type === t),
      action: () => {
        const m = emptyModule(t, d.value);
        if (!ssh.value && t === "database") {
          m.engine = "sqlite";
          m.name = "sqlite";
        }
        d.value.modules.push(m);
        if (t !== "terminal" || m.unassigned) editModule(m.id, true);
        cs.touch();
      },
    })),
);
function removeModule(id: string) {
  d.value.modules = d.value.modules.filter((m) => m.id !== id);
  cs.touch();
}
function group(e: Event) {
  const v = (e.target as HTMLSelectElement).value;
  if (v === "__new") {
    (e.target as HTMLSelectElement).value = d.value.group;
    emit("newGroup");
    return;
  }
  d.value.group = v;
}
const newTeam = ref("");
function addTeam() {
  const t = newTeam.value.trim();
  if (t && !d.value.teams.includes(t)) d.value.teams.push(t);
  newTeam.value = "";
  cs.touch();
}
function scope(v: "team" | "personal") {
  d.value.scope = v;
  // a personal connection cannot contain team modules – they all become personal
  if (v === "personal")
    for (const m of d.value.modules) {
      m.scope = "inherit";
      m.ownTeams = false; // a personal module is for no team (ADR 0063)
      m.teams = [];
      m.unassigned = false;
    }
  cs.touch();
}
</script>

<template>
  <div class="form scroll" @input="cs.touch()" @change="cs.touch()">
    <DuplicateHint :draft="d" />
    <!-- overview card -->
    <div v-if="!editing" class="card">
      <div class="row chead">
        <Icon :name="d.jumpHost ? 'branch' : ssh ? 'server' : hostlessIcon(d)" :size="20" />
        <div class="col grow">
          <span class="row cname">
            <span class="ellipsis">{{ d.aliasList.find(Boolean) ?? "(unnamed)" }}</span>
            <span v-if="d.scope === 'personal'" class="badge" v-tip="'Personal connection – only in personal exports'"><Icon name="person" :size="11" />personal</span>
            <span v-else class="badge muted" v-tip="'Team connection – changes are team changes'"><Icon name="people" :size="11" />team</span>
            <span v-if="d.jumpHost" class="badge" v-tip="'Other connections can log in through it'"><Icon name="branch" :size="11" />jump host</span>
          </span>
          <span v-if="aliasText" class="muted small">also: {{ aliasText }}</span>
        </div>
        <button class="btn" v-tip="'Change name, host, login and sharing'" @click="editing = true"><Icon name="pencil" />Edit</button>
      </div>
      <div class="facts">
        <template v-if="ssh">
          <span class="fact"><Icon name="network" :size="12" />{{ d.host }}{{ d.port ? `:${d.port}` : "" }}</span>
          <span class="fact"><Icon name="branch" :size="12" />{{ routeText }}</span>
          <span class="fact"><Icon name="key" :size="12" />{{ loginText }}</span>
          <span class="fact" :class="{ orange: !hostKeyCount }"><Icon name="shield" :size="12" />{{ hostKeyCount ? `host key pinned${hostKeyCount > 1 ? ` (${hostKeyCount})` : ""}` : "no host key pinned" }}</span>
        </template>
        <span v-else class="fact"><Icon :name="hostlessIcon(d)" :size="12" />no SSH – MCP servers and APIs by URL, local folders and SQLite files</span>
        <span class="fact"><Icon name="folder" :size="12" />{{ d.group || "no group" }}</span>
        <span v-for="t in d.teams" :key="t" class="fact"><Icon name="tag" :size="12" />{{ t }}</span>
      </div>
      <KnownHostConflicts v-if="conflicts.length" :conflicts="conflicts" />
    </div>

    <!-- device settings: collapsed, they apply immediately -->
    <div v-if="ssh && !d.jumpHost && cs.savedId(d)" class="personal">
      <button class="link row" @click="showPersonal = !showPersonal">
        <Icon name="chevronRight" :size="12" class="chev" :class="{ open: showPersonal }" />
        <Icon name="person" :size="13" /> Personal settings on {{ thisDevice() }}
        <span class="muted small">(Connect – applied immediately; SSH identity under Edit → Login)</span>
      </button>
      <PersonalSection v-if="showPersonal" :draft="d" />
    </div>

    <template v-if="editing">
    <FormSection title="General">
      <FormRow v-for="(alias, i) in d.aliasList" :key="i" :label="i === 0 ? 'Name' : `Alias ${i}`">
        <input :value="alias" :placeholder="i === 0 ? 'e.g. sales-db1' : 'further ssh name'" class="grow" @input="setAlias(i, ($event.target as HTMLInputElement).value)" />
        <span v-if="alias && cs.usagesOfAlias(alias).length" class="muted small" v-tip="`Jump host of: ${cs.usagesOfAlias(alias).join(', ')}`">
          <Icon name="branch" :size="12" /> {{ cs.usagesOfAlias(alias).length }}
        </span>
        <button
          v-if="i > 0"
          class="icon-btn"
          :disabled="!!alias && cs.usagesOfAlias(alias).length > 0"
          v-tip="alias && cs.usagesOfAlias(alias).length ? `Used by: ${cs.usagesOfAlias(alias).join(', ')}` : 'Remove alias'"
          @click="d.aliasList.splice(i, 1), cs.touch()"
        ><Icon name="trash" /></button>
      </FormRow>
      <FormRow><button class="link" @click="d.aliasList.push(''), cs.touch()"><Icon name="plus" /> Add alias</button></FormRow>
      <FormRow label="Group">
        <select :value="d.group" @change="group">
          <option v-if="!d.group" value="">choose…</option>
          <option v-for="g in cs.allGroups" :key="g" :value="g">{{ g }}</option>
          <option v-if="d.group && !cs.allGroups.includes(d.group)" :value="d.group">{{ d.group }}</option>
          <option value="__new">New…</option>
        </select>
      </FormRow>
      <FormRow label="Teams" hint="tags for team exports">
        <span v-for="t in d.teams" :key="t" class="tag row"><Icon name="tag" :size="11" />{{ t }}
          <button class="icon-btn tiny" v-tip="`Remove team ${t}`" @click="d.teams = d.teams.filter((x) => x !== t), cs.touch()"><Icon name="x" :size="10" /></button>
        </span>
        <input v-model="newTeam" list="team-list" placeholder="add team…" class="team-input" @keydown.enter.prevent="addTeam" @change="addTeam" />
        <datalist id="team-list"><option v-for="t in cs.allTeams" :key="t" :value="t" /></datalist>
      </FormRow>
      <FormRow label="Scope">
        <Segmented
          :model-value="d.scope"
          :options="[{ value: 'team', label: 'Team' }, { value: 'personal', label: 'Personal' }]"
          @update:model-value="scope($event as 'team' | 'personal')"
        />
        <span class="muted small">{{ d.scope === "personal" ? "Only in personal exports – all its modules are personal." : "Changes are team changes; single modules can be personal." }}</span>
      </FormRow>
    </FormSection>

    <FormSection title="Connection" :footer="ssh ? undefined : 'Without a host the connection can only hold MCP servers reached by URL.'">
      <FormRow label="Host">
        <input
          v-model="d.host"
          :placeholder="d.cloud === 'awsSsm' ? 'instance id, e.g. i-0123456789abcdef0' : 'e.g. db1.example.com – empty for a direct MCP URL'"
        />
      </FormRow>
      <template v-if="ssh">
        <FormRow label="Port"><input v-model="d.port" placeholder="22" class="short" /></FormRow>
        <FormRow label="Reached">
          <select v-model="d.cloud" v-tip="cloudTip" @change="d.cloud === 'awsSsm' && (d.via = ''), cs.touch()">
            <option value="none">over the network</option>
            <option value="awsSsm">through AWS Session Manager</option>
          </select>
        </FormRow>
        <template v-if="d.cloud === 'awsSsm'">
          <FormRow label="AWS region"><input v-model="d.cloudRegion" placeholder="e.g. eu-central-1" class="short" /></FormRow>
          <FormRow label="AWS profile" hint="empty = default">
            <input v-model="d.cloudProfile" placeholder="profile in ~/.aws/config" class="short" />
          </FormRow>
        </template>
        <FormRow v-else label="Jump host">
          <select v-model="d.via">
            <option value="">none (direct)</option>
            <option v-for="a in jumpChoices" :key="a" :value="a">{{ a }}</option>
            <option v-if="d.via && !jumpChoices.includes(d.via)" :value="d.via">{{ d.via }} (missing)</option>
          </select>
        </FormRow>
        <FormRow v-if="d.host.trim() && (path.hops.length || path.loops)" label="Path">
          <span class="row small path selectable">
            <span>This computer</span>
            <template v-for="(h, i) in path.hops" :key="i"><Icon name="chevronRight" :size="10" class="muted" /><span>{{ h }}</span></template>
            <Icon name="chevronRight" :size="10" class="muted" /><b>{{ d.aliasList[0] || "this connection" }}</b>
            <span v-if="path.loops" class="red">– the jump host chain loops; it cannot be saved</span>
          </span>
        </FormRow>
        <FormRow label="Host key">
          <input ref="hostKeyField" v-model="d.hostKey" :class="{ attention: mark === 'hostKey' }" :placeholder="hostKeyPlaceholder" v-tip="hostKeyTip" @input="unmark" />
        </FormRow>
        <FormRow v-if="mark === 'hostKey'">
          <span class="red small">The server's host key did not match this pin, or known_hosts bypasses it. Change the pin only if you
            know the server's key really changed – “Test Login” shows the current one.</span>
        </FormRow>
        <FormRow v-if="conflicts.length"><KnownHostConflicts :conflicts="conflicts" /></FormRow>
        <FormRow>
          <label
            class="check"
            v-tip="usedBy.length ? `Used as jump host by: ${usedBy.join(', ')}` : 'Other connections can log in through this one (ProxyJump). It also shows up in Connect with its own modules.'"
          >
            <input v-model="d.jumpHost" type="checkbox" :disabled="usedBy.length > 0 && d.jumpHost" /> <Icon name="branch" :size="13" /> Offer as jump host
          </label>
        </FormRow>
      </template>
    </FormSection>

    <LoginSection v-if="ssh" :draft="d" />
    <FormRow><button class="btn" :disabled="!d.aliasList.some(Boolean)" @click="editing = false; void cs.saveIfValid()"><Icon name="check" />Done</button></FormRow>
    </template>

    <FormSection title="Modules" footer="What you do with this connection. Every module shows up as a button in Connect and the menu bar. The checkbox switches a module on or off for you on this computer – like the connection's Connect checkbox, not saved in the connection.">
      <div class="tiles">
        <template v-for="m in d.modules" :key="m.id">
          <ModuleEditor
            v-if="editingModules.has(m.id)"
            class="wide"
            :draft="d"
            :module="m"
            closable
            @remove="removeModule(m.id)"
            @close="editModule(m.id, false); void cs.saveIfValid()"
          />
          <div v-else class="tile" :class="{ personal: moduleScope(d, m) === 'personal' }">
            <div class="row thead">
              <ModuleSwitch :draft="d" :module="m" />
              <Icon :name="MODULE_INFO[m.type].icon" :size="16" />
              <span class="ttitle grow ellipsis">{{ MODULE_INFO[m.type].title }}<span v-if="m.name" class="muted"> · {{ m.name }}</span></span>
              <Icon v-if="moduleScope(d, m) === 'personal'" name="person" :size="11" class="muted" v-tip="'Personal module'" />
              <button v-else-if="m.unassigned" class="link small orange row noteam" v-tip="'In no single team\'s export – click to choose its teams'" @click="editModule(m.id, true)"><Icon name="warning" :size="11" />No team</button>
              <span
                v-else-if="m.ownTeams"
                class="row tteams"
                :class="{ orange: m.teams.some((t) => !d.teams.includes(t)) || !m.teams.length }"
                v-tip="m.teams.some((t) => !d.teams.includes(t)) || !m.teams.length ? 'Its teams are not all teams of this connection – edit the module' : `Only for team ${m.teams.join(', ')} – team exports for other teams leave it out`"
              ><Icon name="tag" :size="11" />{{ m.teams.join(", ") || "no team" }}</span>
              <button v-if="m.type !== 'terminal' || d.teams.length > 1 || m.ownTeams || m.unassigned" class="icon-btn" v-tip="'Edit module'" @click="editModule(m.id, true)"><Icon name="pencil" /></button>
              <button class="icon-btn" v-tip="'Remove module'" @click="removeModule(m.id)"><Icon name="trash" /></button>
            </div>
            <span v-for="line in moduleSummary(d, m).filter((l) => !l.startsWith('Personal'))" :key="line" class="muted small ellipsis selectable">{{ line }}</span>
            <ModulePersonal :draft="d" :module="m" compact />
          </div>
        </template>
        <div class="tile add">
          <MenuButton :items="addItems" button-class="btn" align="left"><Icon name="plus" />Add module</MenuButton>
          <span v-if="!d.modules.length" class="muted small">e.g. Terminal, Files, Database</span>
          <span v-else-if="bulkAdded" class="small green">{{ bulkAdded }} log module{{ bulkAdded === 1 ? "" : "s" }} added – not saved yet</span>
        </div>
        <LogBulkAdd v-if="bulkLogs" :draft="d" @close="bulkLogs = false" @added="(n) => (bulkAdded = n)" />
      </div>
    </FormSection>

    <McpServersSection :draft="d" />

    <FormSection v-if="ssh && editing" title="Advanced">
      <FormRow label="ForwardAgent">
        <select v-model="d.forwardAgent" class="short">
          <option value="unset">not set</option>
          <option value="yes">yes</option>
          <option value="no">no</option>
        </select>
      </FormRow>
      <FormRow label="ControlMaster"><input v-model="d.controlMaster" placeholder="e.g. auto" /></FormRow>
      <FormRow label="ControlPath"><input v-model="d.controlPath" placeholder="e.g. /tmp/jp1-socket-%h:%p" /></FormRow>
      <FormRow label="ControlPersist"><input v-model="d.controlPersist" placeholder="e.g. 1h" /></FormRow>
    </FormSection>

    <FormSection v-if="ssh && editing" title="SSH Options" footer="Written for this connection only. Older algorithms are added to ssh's defaults, never replace them – for servers that offer nothing newer.">
      <FormRow label="Address family" hint="AddressFamily">
        <select v-model="d.ssh.addressFamily" class="short">
          <option value="">not set</option>
          <option value="inet">IPv4 only</option>
          <option value="inet6">IPv6 only</option>
          <option value="any">any</option>
        </select>
        <span class="muted small">IPv4 helps with “.local” names that resolve to IPv6 first</span>
      </FormRow>
      <FormRow label="Compression" hint="Compression">
        <select v-model="d.ssh.compression" class="short">
          <option value="unset">not set</option>
          <option value="yes">yes</option>
          <option value="no">no</option>
        </select>
      </FormRow>
      <FormRow label="Connect timeout" hint="seconds, 1–300"><input v-model="d.ssh.connectTimeout" class="short" placeholder="10" /></FormRow>
      <FormRow label="Keepalive" hint="seconds, 5–300"><input v-model="d.ssh.keepalive" class="short" placeholder="15" /></FormRow>
      <FormRow label="Host key algorithms" hint="added, comma separated"><input v-model="d.ssh.hostKeyAlgorithms" placeholder="e.g. ssh-rsa" /></FormRow>
      <FormRow label="Key algorithms" hint="PubkeyAcceptedAlgorithms"><input v-model="d.ssh.pubkeyAlgorithms" placeholder="e.g. ssh-rsa" /></FormRow>
      <FormRow label="Key exchange" hint="KexAlgorithms"><input v-model="d.ssh.kexAlgorithms" placeholder="e.g. diffie-hellman-group14-sha1" /></FormRow>
      <FormRow label="Ciphers" hint="Ciphers"><input v-model="d.ssh.ciphers" placeholder="e.g. aes128-cbc" /></FormRow>
    </FormSection>

    <LoginTestSection v-if="ssh" :draft="d" :can-test="problems.length === 0" />

    <FormSection v-if="problems.length">
      <FormRow v-for="p in problems" :key="p"><span class="orange row"><Icon name="warning" />{{ p }}</span></FormRow>
    </FormSection>
  </div>
</template>

<style scoped>
.form { height: 100%; padding: 14px 18px; }
.short { max-width: 120px; flex: 0 0 120px !important; }
.path { gap: 4px; flex-wrap: wrap; }
.card { border: 0.5px solid var(--line-strong); border-radius: 10px; padding: 10px 12px; margin-bottom: 10px; display: flex; flex-direction: column; gap: 8px; }
.chead { gap: 10px; }
.cname { gap: 6px; font-size: 15px; font-weight: 600; min-width: 0; }
.badge { display: inline-flex; align-items: center; gap: 3px; font-size: 10px; font-weight: 400; padding: 0 5px; border-radius: 4px; background: var(--row-hover); }
.facts { display: flex; flex-wrap: wrap; gap: 6px 14px; }
.fact { display: inline-flex; align-items: center; gap: 5px; font-size: 12px; }
.personal { margin-bottom: 8px; }
/* the hint wraps instead of being cut off in a narrow window */
.personal > .link { max-width: 100%; text-align: left; white-space: normal; }
.chev { transition: transform 0.15s; }
.chev.open { transform: rotate(90deg); }
.tiles { display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: 8px; margin: 4px 0; }
.tile { border: 0.5px solid var(--line-strong); border-radius: 8px; padding: 6px 8px; display: flex; flex-direction: column; gap: 2px; min-width: 0; }
.tile.personal { border-style: dashed; }
.tile.add { justify-content: center; align-items: flex-start; border-style: dashed; }
.thead { gap: 6px; }
.ttitle { font-weight: 600; }
.tteams { gap: 2px; font-size: 11px; color: var(--accent); flex: none; }
.noteam { gap: 3px; flex: none; color: var(--orange); }
.tteams.orange { color: var(--orange); }
.wide { grid-column: 1 / -1; }
.tag { gap: 2px; padding: 0 2px 0 6px; border-radius: 4px; background: var(--row-hover); font-size: 11px; }
.tiny { padding: 1px; }
.team-input { max-width: 140px; flex: 0 0 140px !important; min-width: 0 !important; }
</style>
