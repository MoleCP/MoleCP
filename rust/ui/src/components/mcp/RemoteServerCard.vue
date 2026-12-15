<script setup lang="ts">
// One remote MCP server (ADR 0034) – the same card in AI Assistants → Sources → Remote Servers and in Connections (MCP module →
// Your settings): login (OAuth, opens the browser on click only), fetch the tools, review them (read / write /
// excluded; the server's readOnlyHint is only a suggestion), write access on this device with a warning. Only
// reviewed, unchanged tools reach the AI assistant and the Data tab.
import { computed, ref } from "vue";
import { api, type RemoteServerView, type RemoteToolView, type ToolAccess } from "../../lib/api";
import { wordsQuery } from "../../lib/search";
import { thisDevice } from "../../lib/platform";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import Spinner from "../ui/Spinner.vue";

/** link: where the card links to – the connection (from AI Assistants → Sources) or the list of all MCP servers (from
 *  Connections). */
const props = defineProps<{ server: RemoteServerView; link: "connection" | "mcpTab" | null; plain?: boolean }>();
const emit = defineEmits<{ update: [view: RemoteServerView]; open: [] }>();

const busy = ref<string | null>(null);
const error = ref<string | null>(null);
const confirmWrite = ref(false);
/** Pending choices (tool → access) until "Confirm". */
const choices = ref<Record<string, ToolAccess>>({});

async function run(what: string, f: () => Promise<RemoteServerView>) {
  busy.value = what;
  error.value = null;
  try {
    const view = await f();
    choices.value = {};
    emit("update", view);
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = null;
  }
}
const s = () => props.server;
/** A new tool the server does not mark (no readOnlyHint) gets no suggestion: the MCP default would be "may write", and
 *  one "Confirm" took that for all 74 tools of a server, none reached the assistant (2026-12-15). The user chooses. */
const open = (t: RemoteToolView) => t.state === "new" && t.readOnlyHint === null;
const choice = (t: RemoteToolView): ToolAccess | null => choices.value[t.name] ?? (open(t) ? null : t.access);
function choose(tool: string, access: ToolAccess) {
  choices.value = { ...choices.value, [tool]: access };
}
/** What "Confirm" sends: own choices, and the suggestions of the server-marked and changed tools – never an open one. */
const changed = () =>
  s().tools.filter((t) => choice(t) !== null && (t.state !== "confirmed" || choices.value[t.name] !== undefined));
const undecided = computed(() => s().tools.filter((t) => choice(t) === null).length);
function confirm() {
  const decisions = changed().flatMap((t) => {
    const access = choice(t);
    return access ? [{ tool: t.name, access }] : [];
  });
  void run("review", () => api.remoteMcpReview(s().key, decisions));
}
const search = ref("");
const shown = computed(() => {
  const q = wordsQuery(search.value);
  return s().tools.filter((t) => q.matches(t.name, t.description));
});
/** Bulk choice for all tools, or the shown ones after a search (e.g. every `get-…` tool). */
function chooseShown(access: ToolAccess) {
  const next = { ...choices.value };
  for (const t of shown.value) next[t.name] = access;
  choices.value = next;
}
/** Tools set to Write while writing tools are off on this device: never offered – not even for reading, since MoleCP
 *  cannot keep an MCP tool from writing (ADR 0034 addendum 2026-12-15). */
const writeHidden = computed(() => (s().writeAccess ? 0 : s().tools.filter((t) => choice(t) === "write").length));
const unhinted = computed(() => s().tools.filter((t) => t.readOnlyHint === null).length);
const tunnelDown = () => !!s().tunnelServer && s().tunnelState !== "connected";
const STATE: Record<string, { text: string; cls: string }> = {
  new: { text: "new", cls: "orange" },
  changed: { text: "changed – excluded", cls: "red" },
  confirmed: { text: "", cls: "" },
};
const ACCESS: { value: ToolAccess; label: string }[] = [
  { value: "read", label: "Read" },
  { value: "write", label: "Write" },
  { value: "excluded", label: "Excluded" },
];
</script>

<template>
  <section class="server" :class="{ plain }">
    <div class="row head">
      <Icon name="sparkles" />
      <span class="title grow">{{ server.title }}</span>
      <span v-if="server.tunnelServer" class="muted small row" v-tip="`Reached through the tunnel of ${server.tunnelServer}`">
        <Icon name="transfer" :size="12" />{{ server.tunnelState === "connected" ? "tunnel connected" : "tunnel not connected" }}
      </span>
      <span v-else class="muted small row" v-tip="'Reached by its URL – no tunnel'"><Icon name="transfer" :size="12" />direct</span>
      <template v-if="server.oauth">
        <span class="small row" :class="server.loggedIn ? 'green' : 'muted'"><Icon :name="server.loggedIn ? 'lockOpen' : 'lock'" :size="12" />{{ server.loggedIn ? "logged in" : "not logged in" }}</span>
        <button
          v-if="!server.loggedIn"
          class="btn"
          :disabled="busy !== null || tunnelDown()"
          v-tip="tunnelDown() ? `Connect ${server.tunnelServer} in Connect first` : 'Opens the login page in your browser and fetches the tools'"
          @click="run('login', () => api.remoteMcpLogin(server.key))"
        ><Spinner v-if="busy === 'login'" :size="10" /><Icon v-else name="person" />Log in…</button>
        <button v-else class="btn" :disabled="busy !== null" @click="run('logout', () => api.remoteMcpLogout(server.key))"><Icon name="power" />Log out</button>
      </template>
      <button
        class="btn"
        :disabled="busy !== null || tunnelDown() || (server.oauth && !server.loggedIn)"
        v-tip="'Ask the server for its tools'"
        @click="run('refresh', () => api.remoteMcpRefresh(server.key))"
      ><Spinner v-if="busy === 'refresh'" :size="10" /><Icon v-else name="refresh" />Fetch tools</button>
    </div>
    <div class="row sub">
      <span class="muted small selectable grow">{{ server.url }}{{ server.fetched ? ` · tools fetched ${server.fetched}` : " · tools not fetched yet" }}</span>
      <button v-if="link === 'connection'" class="link small row" v-tip="'Edit the connection of this MCP server'" @click="emit('open')">
        <Icon name="rack" :size="11" />Connection {{ server.connection }}
      </button>
      <button v-else-if="link === 'mcpTab'" class="link small row" v-tip="'All remote MCP servers in AI Assistants → Sources'" @click="emit('open')">
        <Icon name="sparkles" :size="11" />All MCP servers
      </button>
    </div>
    <p v-if="server.warning" class="orange selectable row small"><Icon name="warning" />{{ server.warning }}</p>
    <p v-if="error" class="red selectable row small"><Icon name="xOctagon" />{{ error }}</p>
    <div class="row write">
      <label class="check" v-tip="'Writing tools are offered to the AI assistant, but each call still needs your approval'">
        <input
          type="checkbox"
          :checked="server.writeAccess"
          @change="($event.target as HTMLInputElement).checked ? ((confirmWrite = true), (($event.target as HTMLInputElement).checked = false)) : run('write', () => api.remoteMcpWriteAccess(server.key, false))"
        />
        <Icon name="warning" :size="12" :class="server.writeAccess ? 'orange' : 'muted'" /> Allow writing tools on {{ thisDevice() }}
      </label>
    </div>
    <p v-if="unhinted && server.tools.some(open)" class="muted small">
      {{ unhinted === server.tools.length ? "The server marks none of its tools" : `The server does not mark ${unhinted} of its tools` }}
      as read only or writing – choose Read, Write or Excluded for those yourself. Read tools are offered without asking;
      choose Write for any tool that may change something.
    </p>
    <div v-if="server.tools.length" class="row tools-head">
      <input v-if="server.tools.length > 8" v-model="search" class="grow" placeholder="Search tools – name, description; | for alternatives" />
      <span v-else class="grow"></span>
      <span class="muted small">{{ search.trim() ? `set ${shown.length} shown:` : "set all:" }}</span>
      <button v-for="a in ACCESS" :key="a.value" class="link small" @click="chooseShown(a.value)">{{ a.label }}</button>
    </div>
    <table v-if="server.tools.length" class="tools">
      <tr v-for="t in shown" :key="t.name">
        <td class="tname mono">{{ t.name }}</td>
        <td class="tdesc muted small">{{ t.description }}<span v-if="t.readOnlyHint !== null" class="hint"> · server says: {{ t.readOnlyHint ? "read only" : "may write" }}</span></td>
        <td class="tstate small" :class="STATE[t.state]?.cls">{{ STATE[t.state]?.text }}</td>
        <td>
          <select :value="choice(t) ?? ''" :class="{ open: choice(t) === null }" @change="choose(t.name, ($event.target as HTMLSelectElement).value as ToolAccess)">
            <option v-if="choice(t) === null" value="" disabled>Choose…</option>
            <option v-for="a in ACCESS" :key="a.value" :value="a.value">{{ a.label }}</option>
          </select>
        </td>
      </tr>
    </table>
    <div v-if="writeHidden" class="row small warn">
      <Icon name="warning" :size="12" class="orange" />
      <span class="orange grow">{{ writeHidden }} tool{{ writeHidden === 1 ? " has" : "s have" }} write access, but writing is
        switched off for this server on {{ thisDevice() }} – {{ writeHidden === 1 ? "it is" : "they are" }} not offered to your assistant.</span>
      <button class="btn" :disabled="busy !== null" @click="confirmWrite = true"><Icon name="warning" />Allow writing tools…</button>
    </div>
    <div v-if="server.tools.length" class="row foot">
      <span class="muted small grow">{{ undecided ? `${undecided} tool${undecided === 1 ? " needs" : "s need"} your choice. ` : "" }}{{ server.pending ? `${server.pending} tool${server.pending === 1 ? " is" : "s are"} waiting for your review and not offered until then.` : "All tools reviewed." }}</span>
      <button class="btn primary" :disabled="busy !== null || changed().length === 0" @click="confirm()"><Icon name="check" />Confirm {{ changed().length || "" }}</button>
    </div>

    <Modal v-if="confirmWrite" title="Allow writing tools?" :width="420">
      <p>Tools you marked as <b>Write</b> on {{ server.title }} will be offered to your AI assistant. They may change
        data on that server. MoleCP asks you before each call.</p>
      <template #footer>
        <button class="btn" @click="confirmWrite = false">Cancel</button>
        <button class="btn primary" @click="run('write', () => api.remoteMcpWriteAccess(server.key, true)), (confirmWrite = false)">
          <Icon name="warning" />Allow writing tools
        </button>
      </template>
    </Modal>
  </section>
</template>

<style scoped>
.server { border: 0.5px solid var(--line-strong); border-radius: 8px; padding: 8px 12px; margin-bottom: 12px; display: flex; flex-direction: column; gap: 6px; }
.server.plain { border: none; padding: 2px 0; margin: 0; }
.head { gap: 8px; }
.sub { gap: 8px; }
.title { font-weight: 600; }
.write, .tools-head, .warn { gap: 8px; }
select.open { color: var(--faint); }
.tools { width: 100%; border-collapse: collapse; }
.tools td { padding: 4px 6px; border-top: 0.5px solid var(--line); vertical-align: top; }
.tname { white-space: nowrap; }
.tdesc { width: 100%; }
.tstate { white-space: nowrap; }
.hint { font-style: italic; }
.foot { gap: 8px; }
.link.row { gap: 4px; white-space: nowrap; }
</style>
