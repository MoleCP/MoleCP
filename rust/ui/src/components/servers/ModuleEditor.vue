<script setup lang="ts">
// One module of a connection: the fields of its type, team/personal switch (only on team connections – a personal
// connection cannot contain team modules), remove, and below "Your settings" (login, own port, mount point – only on
// this machine, ADR 0035).
import { computed, nextTick, ref, watch } from "vue";
import { reveal } from "../../lib/reveal";
import { api, type ConnectionDraft, type DraftEngine, type ModuleDraft } from "../../lib/api";
import { isMac } from "../../lib/platform";
import { API_AUTH, MODULE_INFO, useConnections } from "../../stores/connections";
import KeyFileField from "./KeyFileField.vue";
import LogModuleFields from "./LogModuleFields.vue";
import ModulePersonal from "./ModulePersonal.vue";
import ModuleSwitch from "./ModuleSwitch.vue";
import FormRow from "../ui/FormRow.vue";
import Icon from "../ui/Icon.vue";
import Segmented from "../ui/Segmented.vue";

const props = defineProps<{ draft: ConnectionDraft; module: ModuleDraft; closable?: boolean }>();
const emit = defineEmits<{ remove: []; close: [] }>();
const cs = useConnections();
const m = computed(() => props.module);
const info = computed(() => MODULE_INFO[m.value.type]);
/** A refused host key of the mount endpoint led here (ADR 0050). */
const marked = computed(
  () => m.value.type === "mount" && cs.hostKeyMark?.field === "endpointHostKey" && cs.hostKeyMark.connection === props.draft.originalName,
);
const endpointHostKeyField = ref<HTMLInputElement | null>(null);
watch(
  () => marked.value && !!endpointHostKeyField.value,
  (ready) => {
    if (ready) void nextTick(() => reveal(endpointHostKeyField.value));
  },
  { immediate: true },
);
const scope = computed({
  get: () => (m.value.scope === "personal" ? "personal" : "team"),
  set: (v: string) => {
    m.value.scope = v === "personal" ? "personal" : "inherit";
    if (v === "personal") {
      // a personal module is for no team (ADR 0063)
      m.value.ownTeams = false;
      m.value.teams = [];
    }
    cs.touch();
  },
});
/** Teams per module (ADR 0063): offered for team modules of a team connection with more than one team – and always
 *  while the module still names teams, so a team removed from the connection can be fixed here. */
const teamsChoice = computed(
  () => props.draft.scope === "team" && scope.value === "team" && (props.draft.teams.length > 1 || m.value.ownTeams),
);
/** The connection's teams plus the ones only the module still names (removed from the connection – struck out). */
const teamChoices = computed(() => [...props.draft.teams, ...m.value.teams.filter((t) => !props.draft.teams.includes(t))]);
const teamsMode = computed({
  get: () => (m.value.ownTeams ? "selected" : "all"),
  set: (v: "all" | "selected") => {
    m.value.ownTeams = v === "selected";
    // "Selected" starts with every team ticked – unticking narrows it; "All teams" forgets the list
    m.value.teams = v === "selected" ? [...props.draft.teams] : [];
    cs.touch();
  },
});
function toggleTeam(team: string, on: boolean) {
  m.value.teams = on ? [...m.value.teams.filter((t) => t !== team), team].sort((a, b) => teamChoices.value.indexOf(a) - teamChoices.value.indexOf(b)) : m.value.teams.filter((t) => t !== team);
  cs.touch();
}
const jumpChoices = computed(() => cs.drafts.filter((x) => x.jumpHost && x.id !== props.draft.id).flatMap((x) => x.aliasList.filter(Boolean)));
const databaseTargets = {
  mysql: "/var/run/mysqld/mysqld.sock",
  mariadb: "/run/mysqld/mysqld.sock",
  postgresql: "127.0.0.1:5432",
  clickhouse: "127.0.0.1:9000",
  sqlite: "",
  mongodb: "127.0.0.1:27017",
  redis: "127.0.0.1:6379",
} as const;
/** A connection without host: a SQLite file on this computer (ADR 0052). */
const onThisComputer = computed(() => !props.draft.host.trim());
async function chooseDatabaseFile() {
  const path = await api.chooseDatabaseFile().catch(() => null);
  if (path) {
    m.value.target = path;
    cs.touch();
  }
}
const testing = ref(false);
const testResult = ref<{ ok: boolean; text: string } | null>(null);
async function test() {
  testing.value = true;
  testResult.value = null;
  try {
    const text = await api.databaseTest(cs.savedId(props.draft) ?? "", m.value.name);
    testResult.value = { ok: true, text };
  } catch (e) {
    testResult.value = { ok: false, text: String(e) };
  } finally {
    testing.value = false;
  }
}
const aiTip =
  "AI assistants (MoleCP's MCP file tools): not shared = no file source; offered = listed in list_file_sources; only when named = only when you name it. You are asked before any access; remote files are read over SFTP, never through a mount.";
/** Plain-language help next to the AI access choice (setup wizard review, 2026-12-03). */
const aiHelp =
  "Offered: AI assistants may find these files when they look for something – they still ask you before they list or read anything.\nOnly when named: only when you name this connection in your question.\nNot shared: assistants never see them.";
const dbAiHelp =
  "Automatic: AI assistants may use this database whenever it fits your question.\nOnly when named: only when you name this connection in your question.\nOff: assistants never see it. Every tunnel still needs your approval.";
async function chooseMountPoint() {
  const path = await api.chooseFolder("mount").catch(() => null);
  if (path) {
    m.value.mount = path;
    cs.touch();
  }
}
async function chooseFolder() {
  const path = await api.chooseFolder().catch(() => null);
  if (path) {
    m.value.path = path;
    cs.touch();
  }
}
function engine(v: DraftEngine) {
  const old = m.value.engine;
  m.value.engine = v;
  if (!m.value.target || m.value.target === databaseTargets[old]) m.value.target = databaseTargets[v];
  if (!m.value.name || m.value.name === old || m.value.name === (old === "postgresql" ? "postgres" : old)) m.value.name = v === "postgresql" ? "postgres" : v;
  // the MySQL / MariaDB clients cannot check the certificate through the tunnel (ADR 0047)
  if (v !== "postgresql" && m.value.tls === "verify") m.value.tls = "require";
  cs.touch();
}
const tlsTip =
  "Encryption between the server side of the tunnel and the database. Cloud databases (Amazon RDS, Azure Database) usually demand it: required = no connection without TLS. Check certificate (PostgreSQL, host:port target): the certificate must name the target host and be signed by a CA your system trusts.";
</script>

<template>
  <div class="module" :class="{ personal: draft.scope === 'personal' || module.scope === 'personal' }">
    <div class="mhead row">
      <ModuleSwitch :draft="draft" :module="module" />
      <Icon :name="info.icon" />
      <span class="mtitle">{{ info.title }}</span>
      <span class="muted small ellipsis grow">{{ info.hint }}</span>
      <Segmented
        v-if="draft.scope === 'team'"
        v-model="scope"
        :options="[{ value: 'team', label: 'Team' }, { value: 'personal', label: 'Personal' }]"
        v-tip="'Personal modules stay out of team exports – e.g. your own web UI forward on a team server'"
      />
      <button class="icon-btn" v-tip="'Remove module'" @click="emit('remove')"><Icon name="trash" /></button>
      <button v-if="closable" class="btn" v-tip="'Back to the overview'" @click="emit('close')"><Icon name="check" />Done</button>
    </div>

    <FormRow v-if="teamsChoice" label="Teams">
      <Segmented
        v-model="teamsMode"
        :options="[{ value: 'all', label: 'All teams' }, { value: 'selected', label: 'Selected' }]"
        v-tip="'All teams: every team of the connection gets this module in its team export. Selected: only the ticked ones.'"
      />
      <template v-if="module.ownTeams">
        <label v-for="t in teamChoices" :key="t" class="check" :class="{ stray: !draft.teams.includes(t) }" v-tip="draft.teams.includes(t) ? '' : `The connection no longer has team ${t} – untick it`">
          <input type="checkbox" :checked="module.teams.includes(t)" @change="toggleTeam(t, ($event.target as HTMLInputElement).checked)" />{{ t }}
        </label>
      </template>
      <span class="muted small teams-hint">{{
        module.ownTeams
          ? module.teams.length
            ? `Only colleagues of ${module.teams.join(", ")} get this module in a team export.`
            : "Tick at least one team – or choose All teams."
          : `Every team of the connection: ${draft.teams.join(", ") || "none yet"}.`
      }}</span>
    </FormRow>

    <template v-if="module.type === 'files'">
      <FormRow label="Name" hint="optional – a further files module of the connection needs one (e.g. logs)">
        <input v-model="module.name" placeholder="none" class="short" />
      </FormRow>
      <FormRow label="Start folder"><input v-model="module.path" placeholder="empty = the login folder" /></FormRow>
      <FormRow label="Protocol">
        <Segmented
          v-model="module.protocol"
          :options="[{ value: 'sftp', label: 'SFTP' }, { value: 'scp', label: 'SCP only' }]"
          v-tip="'SCP only: the server has no SFTP subsystem – AI file access lists with a shell command and downloads with scp'"
          @update:model-value="cs.touch()"
        />
      </FormRow>
      <FormRow label="AI assistants">
        <select v-model="module.ai" class="short" v-tip="aiTip">
          <option value="off">Files: not shared</option>
          <option value="auto">Files: offered</option>
          <option value="named">Files: only when named</option>
        </select>
        <Icon name="info" class="info" v-tip="aiHelp" />
      </FormRow>
      <template v-if="module.ai !== 'off'">
        <FormRow label="">
          <label class="check" v-tip="'Names starting with a dot (.env, .ssh, .git) – left out by default'"><input v-model="module.hiddenFiles" type="checkbox" @change="cs.touch()" /> Include hidden files and folders</label>
        </FormRow>
        <FormRow label="AI summaries">
          <select v-model="module.summaries" class="short" v-tip="'May AI assistants save short summaries of the files in this module? Choose never for folders with customer or personal data.'">
            <option value="general">like AI Assistants → Access</option>
            <option value="never">never</option>
            <option value="session">ask once per session</option>
            <option value="always">yes</option>
          </select>
        </FormRow>
        <FormRow label="Metadata age">
          <input v-model="module.maxAge" class="port" placeholder="general" v-tip="'Hours – older folder lists are read again when an assistant gets access. Empty = like AI Assistants → Access'" />
          <span class="muted small">hours</span>
        </FormRow>
        <FormRow label="Max file size">
          <input v-model="module.maxFileSize" class="port" placeholder="general" v-tip="'MB, 1–100 – larger files are not handed to an assistant (metadata only). Empty = like AI Assistants → Access'" />
          <span class="muted small">MB</span>
        </FormRow>
      </template>
    </template>

    <template v-else-if="module.type === 'mount'">
      <FormRow label="Remote folder"><input v-model="module.path" placeholder="/" /></FormRow>
      <FormRow label="Mount point">
        <input v-model="module.mount" placeholder="name below the mount folder, or an absolute path" class="grow" />
        <button class="btn" v-tip="'Choose the folder in which the server folder appears'" @click="chooseMountPoint"><Icon name="folder" />Choose…</button>
      </FormRow>

      <FormRow label="Host">
        <Segmented
          :model-value="module.endpoint ? 'other' : 'same'"
          :options="[{ value: 'same', label: 'this connection' }, { value: 'other', label: 'another host' }]"
          @update:model-value="module.endpoint = $event === 'other'; cs.touch()"
        />
        <span class="muted small">{{ module.endpoint ? "e.g. a separate SFTP server for the files of this server" : "mounts over the connection's own login" }}</span>
      </FormRow>
      <template v-if="module.endpoint">
        <FormRow label="SFTP host"><input v-model="module.endpointHost" placeholder="e.g. sftp-files.example.com" /></FormRow>
        <FormRow label="Port"><input v-model="module.endpointPort" placeholder="22" class="port" /></FormRow>
        <FormRow label="Jump host">
          <select v-model="module.endpointVia">
            <option value="">none (direct)</option>
            <option v-for="a in jumpChoices" :key="a" :value="a">{{ a }}</option>
            <option v-if="module.endpointVia && !jumpChoices.includes(module.endpointVia)" :value="module.endpointVia">{{ module.endpointVia }} (missing)</option>
          </select>
        </FormRow>
        <FormRow label="User"><input v-model="module.endpointUser" placeholder="empty = user of the connection" /></FormRow>
        <FormRow label="Login with">
          <Segmented
            v-model="module.endpointAuth"
            :options="[{ value: 'inherit', label: 'like the connection' }, { value: 'key', label: 'key' }, { value: 'password', label: 'password' }]"
            @update:model-value="cs.touch()"
          />
        </FormRow>
        <FormRow v-if="module.endpointAuth === 'key' || (module.endpointAuth === 'inherit' && draft.auth === 'key')" label="Key">
          <KeyFileField v-model="module.endpointKey" placeholder="empty = key of the connection" />
        </FormRow>
        <FormRow label="Host key">
          <input
            ref="endpointHostKeyField"
            v-model="module.endpointHostKey"
            :class="{ attention: marked }"
            placeholder="optional: SHA256:… – “Test Login” shows it"
            v-tip="'Pinned host key of the SFTP host'"
            @input="cs.hostKeyMark = null"
          />
        </FormRow>
        <FormRow v-if="marked">
          <span class="red small">The SFTP host's key did not match this pin, or known_hosts bypasses it. Change it only if you know
            the server's key really changed – “Test Login” shows the current one.</span>
        </FormRow>
      </template>
      <FormRow label="AI assistants">
        <select v-model="module.ai" class="short" v-tip="aiTip">
          <option value="off">Files: not shared</option>
          <option value="auto">Files: offered</option>
          <option value="named">Files: only when named</option>
        </select>
        <Icon name="info" class="info" v-tip="aiHelp" />
      </FormRow>
      <template v-if="module.ai !== 'off'">
        <FormRow label="">
          <label class="check" v-tip="'Names starting with a dot (.env, .ssh, .git) – left out by default'"><input v-model="module.hiddenFiles" type="checkbox" @change="cs.touch()" /> Include hidden files and folders</label>
        </FormRow>
        <FormRow label="AI summaries">
          <select v-model="module.summaries" class="short" v-tip="'May AI assistants save short summaries of the files in this module? Choose never for folders with customer or personal data.'">
            <option value="general">like AI Assistants → Access</option>
            <option value="never">never</option>
            <option value="session">ask once per session</option>
            <option value="always">yes</option>
          </select>
        </FormRow>
        <FormRow label="Metadata age">
          <input v-model="module.maxAge" class="port" placeholder="general" v-tip="'Hours – older folder lists are read again when an assistant gets access. Empty = like AI Assistants → Access'" />
          <span class="muted small">hours</span>
        </FormRow>
        <FormRow label="Max file size">
          <input v-model="module.maxFileSize" class="port" placeholder="general" v-tip="'MB, 1–100 – larger files are not handed to an assistant (metadata only). Empty = like AI Assistants → Access'" />
          <span class="muted small">MB</span>
        </FormRow>
      </template>
    </template>

    <template v-else-if="module.type === 'database'">
      <FormRow v-if="!onThisComputer" label="Engine">
        <Segmented
          :model-value="module.engine"
          :options="[{ value: 'mysql', label: 'MySQL' }, { value: 'mariadb', label: 'MariaDB' }, { value: 'postgresql', label: 'PostgreSQL' }, { value: 'clickhouse', label: 'ClickHouse' }, { value: 'sqlite', label: 'SQLite' }, { value: 'mongodb', label: 'MongoDB' }, { value: 'redis', label: 'Redis' }]"
          @update:model-value="engine($event as DraftEngine)"
        />
      </FormRow>
      <FormRow label="Name"><input v-model="module.name" placeholder="e.g. mysql" class="short" /></FormRow>
      <template v-if="module.engine === 'sqlite' && onThisComputer">
        <FormRow label="File">
          <input v-model="module.target" placeholder="~/data/app.db on this computer" class="grow" />
          <button class="btn" @click="chooseDatabaseFile">Choose…</button>
        </FormRow>
        <FormRow>
          <span class="muted small">Read in place with sqlite3 on this computer, read-only – changes to the file show up on their own.</span>
        </FormRow>
      </template>
      <template v-else-if="module.engine === 'sqlite'">
        <FormRow label="File">
          <input v-model="module.target" placeholder="/srv/app/data.db or ~/data/app.db on the server" class="grow" />
        </FormRow>
        <FormRow label="Read">
          <Segmented
            :model-value="module.sqliteLocal ? 'local' : 'server'"
            :options="[{ value: 'server', label: 'on the server (recommended)' }, { value: 'local', label: 'on this computer' }]"
            @update:model-value="module.sqliteLocal = $event === 'local'; cs.touch()"
          />
        </FormRow>
        <FormRow>
          <span class="muted small">{{
            module.sqliteLocal
              ? "A copy of the file is fetched over SSH and read with sqlite3 on this computer – nothing has to be installed on the server."
              : "sqlite3 runs on the server (version 3.37 or newer must be installed there); only results travel."
          }}</span>
        </FormRow>
        <template v-if="module.sqliteLocal">
          <FormRow label="Cache">
            <input v-model="module.cacheHours" class="port" inputmode="numeric" placeholder="24" v-tip="'Hours the copy is kept – 0 = fetch it for every query'" />
            <span class="muted">hours – encrypted unless you switch it off under Your settings</span>
          </FormRow>
          <FormRow v-if="isMac()">
            <span class="orange small row"><Icon name="warning" />On macOS the decrypted copy lies in MoleCP's private temp folder while a query runs
              (Linux keeps it in memory only).</span>
          </FormRow>
        </template>
      </template>
      <template v-else>
        <FormRow v-if="module.engine === 'clickhouse'" label="Protocol">
          <Segmented
            :model-value="module.clickhouseHttp ? 'http' : 'native'"
            :options="[{ value: 'native', label: 'native (clickhouse-client)' }, { value: 'http', label: 'HTTP (curl)' }]"
            @update:model-value="module.clickhouseHttp = $event === 'http'; cs.touch()"
          />
        </FormRow>
        <FormRow v-if="module.engine === 'clickhouse'">
          <span class="muted small">{{
            module.clickhouseHttp
              ? "The target is ClickHouse's HTTP port (usually 8123; 8443 with TLS) – nothing to install, also on Windows."
              : "The target is the native port (usually 9000) – needs clickhouse-client, which has no Windows build."
          }}</span>
        </FormRow>
        <FormRow label="Forward">
          <input v-model="module.localPort" placeholder="33059" class="port" v-tip="'Local port'" />
          <Icon name="arrowRight" class="muted" />
          <input v-model="module.target" :placeholder="module.engine === 'clickhouse' ? (module.clickhouseHttp ? 'host:8123' : 'host:9000') : '/var/run/mysqld/mysqld.sock or host:port'" class="grow" />
        </FormRow>
      </template>
      <FormRow label="Use">
        <label class="check" v-tip="'Offer this database in the Data tab'"><input v-model="module.dataTab" type="checkbox" /> Data tab</label>
        <select v-model="module.ai" class="short" v-tip="'AI assistants (MCP): automatic = they may pick it when looking for data; only when named = when you name the connection; off = never'">
          <option value="auto">AI: automatic</option>
          <option value="named">AI: only when named</option>
          <option value="off">AI: off</option>
        </select>
        <Icon name="info" class="info" v-tip="dbAiHelp" />
      </FormRow>
      <FormRow v-if="cs.savedId(draft)" label="Test">
        <button class="btn" :disabled="testing" v-tip="'Connects like the Data tab and counts the tables – save your changes first'" @click="test">
          <Icon name="checkCircle" />Test
        </button>
        <span v-if="testResult" :class="testResult.ok ? 'green' : 'red'" class="small selectable">{{ testResult.text }}</span>
      </FormRow>
      <FormRow v-if="module.engine !== 'sqlite'" label="TLS">
        <select v-model="module.tls" class="short" v-tip="tlsTip">
          <option value="prefer">when offered</option>
          <option value="require">required</option>
          <option value="verify" :disabled="module.engine !== 'postgresql'">required + check certificate</option>
        </select>
      </FormRow>
    </template>

    <template v-else-if="module.type === 'forward'">
      <FormRow label="Name"><input v-model="module.name" placeholder="e.g. grafana" class="short" /></FormRow>
      <FormRow label="Forward">
        <input v-model="module.localPort" placeholder="48300" class="port" v-tip="'Local port'" />
        <Icon name="arrowRight" class="muted" />
        <input v-model="module.target" placeholder="host:port or socket on the server side" class="grow" />
      </FormRow>
      <FormRow label="Open">
        <input v-model="module.open" :placeholder="module.localPort ? `optional: http://127.0.0.1:${module.localPort}/` : 'optional: http://127.0.0.1:<port>/'" v-tip="'Web address for the “Open” button – http/https only, never a command'" />
      </FormRow>
    </template>

    <template v-else-if="module.type === 'folder'">
      <FormRow label="Name"><input v-model="module.name" placeholder="e.g. team-drive" class="short" /></FormRow>
      <FormRow label="Folder">
        <input v-model="module.path" placeholder="~/Library/CloudStorage/… or /Volumes/…" class="grow" />
        <button class="btn" v-tip="'Choose the folder'" @click="chooseFolder"><Icon name="folder" />Choose…</button>
      </FormRow>
      <FormRow label="AI assistants">
        <select v-model="module.ai" class="short" v-tip="aiTip">
          <option value="off">Files: not shared</option>
          <option value="auto">Files: offered</option>
          <option value="named">Files: only when named</option>
        </select>
        <Icon name="info" class="info" v-tip="aiHelp" />
      </FormRow>
      <template v-if="module.ai !== 'off'">
        <FormRow label="">
          <label class="check" v-tip="'Names starting with a dot (.env, .ssh, .git) – left out by default'"><input v-model="module.hiddenFiles" type="checkbox" @change="cs.touch()" /> Include hidden files and folders</label>
        </FormRow>
        <FormRow label="AI summaries">
          <select v-model="module.summaries" class="short" v-tip="'May AI assistants save short summaries of the files in this module? Choose never for folders with customer or personal data.'">
            <option value="general">like AI Assistants → Access</option>
            <option value="never">never</option>
            <option value="session">ask once per session</option>
            <option value="always">yes</option>
          </select>
        </FormRow>
        <FormRow label="Metadata age">
          <input v-model="module.maxAge" class="port" placeholder="general" v-tip="'Hours – older folder lists are read again when an assistant gets access. Empty = like AI Assistants → Access'" />
          <span class="muted small">hours</span>
        </FormRow>
        <FormRow label="Max file size">
          <input v-model="module.maxFileSize" class="port" placeholder="general" v-tip="'MB, 1–100 – larger files are not handed to an assistant (metadata only). Empty = like AI Assistants → Access'" />
          <span class="muted small">MB</span>
        </FormRow>
      </template>
      <span class="muted small hint">Read only after you allow access (AI Assistants → Sources → File Sources, or the dialog when an assistant asks). Use a path that exists on every team member's computer, e.g. ~/…</span>
    </template>

    <template v-else-if="module.type === 'mcp'">
      <FormRow label="Name"><input v-model="module.name" placeholder="e.g. common" class="short" /></FormRow>
      <FormRow label="URL"><input v-model="module.url" placeholder="https://mcp.example.com/mcp" /></FormRow>
      <FormRow v-if="draft.host.trim()" label="Reach">
        <Segmented
          :model-value="module.tunnel ? 'tunnel' : 'direct'"
          :options="[{ value: 'direct', label: 'directly' }, { value: 'tunnel', label: 'through this server' }]"
          @update:model-value="module.tunnel = $event === 'tunnel'; cs.touch()"
        />
        <input v-if="module.tunnel" v-model="module.localPort" placeholder="local port" class="port" v-tip="'Local port of the tunnel to the URL’s host'" />
      </FormRow>
      <FormRow label="Login">
        <Segmented
          v-model="module.auth"
          :options="[{ value: 'none', label: 'none' }, { value: 'oauth', label: 'OAuth' }]"
          @update:model-value="cs.touch()"
        />
      </FormRow>
      <!-- display hint only – the rule itself is molecp_core::connections::is_unencrypted_mcp_url (ADR 0046) -->
      <span v-if="/^http:\/\/(?!127\.|localhost[:/]|\[::1\])/i.test(module.url.trim()) && !module.tunnel" class="orange small hint row">
        <Icon name="warning" :size="12" />http:// is not encrypted – requests and login tokens can be read on the network. Use https:// or reach it through this server.
      </span>
    </template>

    <template v-else-if="module.type === 'api'">
      <FormRow label="Name"><input v-model="module.name" placeholder="e.g. billing" class="short" /></FormRow>
      <FormRow label="Base URL"><input v-model="module.url" placeholder="https://api.example.com/v2" v-tip="'Every request goes here – the description’s own server list is never used'" /></FormRow>
      <FormRow v-if="draft.host.trim()" label="Reach">
        <Segmented
          :model-value="module.tunnel ? 'tunnel' : 'direct'"
          :options="[{ value: 'direct', label: 'directly' }, { value: 'tunnel', label: 'through this server' }]"
          @update:model-value="module.tunnel = $event === 'tunnel'; cs.touch()"
        />
        <input v-if="module.tunnel" v-model="module.localPort" placeholder="local port" class="port" v-tip="'Local port of the tunnel to the base URL’s host'" />
      </FormRow>
      <FormRow label="Description">
        <input v-model="module.api.spec" placeholder="https://…/openapi.json, /openapi.yaml or file" v-tip="'OpenAPI 3 or Swagger 2 (JSON or YAML): a URL, a path on the API, or “file” – then each user uploads it in AI Assistants → Sources → APIs'" />
      </FormRow>
      <FormRow label="Login">
        <select v-model="module.api.auth" @change="cs.touch()">
          <option v-for="a in API_AUTH" :key="a.value" :value="a.value">{{ a.label }}</option>
        </select>
        <label class="row small" v-tip="'A client certificate (chosen on each computer in AI Assistants → Sources → APIs), with any login'"><input v-model="module.api.mtls" type="checkbox" @change="cs.touch()" />client certificate</label>
      </FormRow>
      <template v-if="module.api.auth === 'api-key'">
        <FormRow label="Key">
          <select v-model="module.api.keyIn" class="short" @change="cs.touch()">
            <option value="">in a header</option>
            <option value="query">in the query</option>
            <option value="cookie">in a cookie</option>
          </select>
          <input v-model="module.api.keyName" placeholder="name, e.g. X-Api-Key" />
        </FormRow>
      </template>
      <FormRow v-if="module.api.auth === 'basic' || module.api.auth === 'digest' || module.api.auth === 'ntlm'" label="User">
        <input v-model="module.api.user" placeholder="optional – else each user enters their own" />
      </FormRow>
      <template v-if="module.api.auth === 'oauth-client' || module.api.auth === 'oauth-code' || module.api.auth === 'oauth-device' || module.api.auth === 'oidc'">
        <FormRow label="Client id"><input v-model="module.api.clientId" placeholder="client id" /></FormRow>
        <FormRow v-if="module.api.auth === 'oidc' || module.api.auth === 'oauth-code'" label="Discovery URL"><input v-model="module.api.discoveryUrl" placeholder="https://login.example.com/.well-known/openid-configuration" /></FormRow>
        <FormRow v-if="module.api.auth === 'oauth-code'" label="Authorization URL"><input v-model="module.api.authorizationUrl" placeholder="https://login.example.com/authorize (or the discovery URL)" /></FormRow>
        <FormRow v-if="module.api.auth === 'oauth-device'" label="Device URL"><input v-model="module.api.deviceUrl" placeholder="https://login.example.com/device" /></FormRow>
        <FormRow v-if="module.api.auth !== 'oidc'" label="Token URL"><input v-model="module.api.tokenUrl" placeholder="https://login.example.com/token" /></FormRow>
        <FormRow label="Scopes"><input v-model="module.api.scopes" placeholder="optional, e.g. read invoices" /></FormRow>
      </template>
      <template v-if="module.api.auth === 'aws-sigv4'">
        <FormRow label="Region"><input v-model="module.api.region" placeholder="eu-central-1" class="short" /></FormRow>
        <FormRow label="Service"><input v-model="module.api.service" placeholder="execute-api" class="short" /></FormRow>
      </template>
      <FormRow label="AI access">
        <Segmented
          v-model="module.ai"
          :options="[{ value: 'auto', label: 'automatic' }, { value: 'named', label: 'only when named' }, { value: 'off', label: 'off' }]"
          @update:model-value="cs.touch()"
        />
      </FormRow>
      <FormRow label="Exclude">
        <textarea v-model="module.api.exclude" rows="3" placeholder="one rule per line: operationId, DELETE /**, /users/*/password, tag:admin" v-tip="'Excluded for everyone who imports this connection: AI assistants never see these operations, and requests to them are refused'" @input="cs.touch()" />
      </FormRow>
      <FormRow label="Only include">
        <textarea v-model="module.api.include" rows="2" placeholder="optional allowlist – same rules; empty = everything not excluded" @input="cs.touch()" />
      </FormRow>
      <span class="muted small hint">Secrets are never in this file – each user enters them in AI Assistants → Sources → APIs and reviews which operations AI assistants may read or write.</span>
      <span v-if="/^http:\/\/(?!127\.|localhost[:/]|\[::1\])/i.test(module.url.trim()) && !module.tunnel" class="orange small hint row">
        <Icon name="warning" :size="12" />http:// is not encrypted – requests and login values can be read on the network. Use https:// or reach it through this server.
      </span>
    </template>

    <LogModuleFields v-else-if="module.type === 'logs'" :draft="draft" :module="module" />

    <ModulePersonal :draft="draft" :module="module" />
  </div>
</template>

<style scoped>
.module { border: 0.5px solid var(--line-strong); border-radius: 8px; padding: 6px 10px; margin: 6px 0; }
.module.personal { border-style: dashed; }
.mhead { gap: 6px; min-height: 28px; }
.mtitle { font-weight: 600; }
.short { max-width: 200px; flex: 0 0 200px !important; }
.port { flex: 0 0 90px !important; min-width: 0 !important; }
.hint { display: block; margin: 2px 0 6px; }
.info { color: var(--faint); cursor: help; flex: none; }
.info:hover { color: var(--accent); }
.stray { color: var(--orange); text-decoration: line-through; }
.teams-hint { flex-basis: 100%; }
</style>
