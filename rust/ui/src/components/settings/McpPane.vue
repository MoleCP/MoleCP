<script setup lang="ts">
import { computed, ref } from "vue";
import { api, type McpRegistration } from "../../lib/api";
import { goTo } from "../../stores/navigation";
import { useSettings } from "../../stores/settings";
import { blockedText } from "../../lib/askMode";
import { useOverview } from "../../stores/overview";
import AskModeRadios from "../mcp/AskModeRadios.vue";
import ProviderNotice from "../mcp/ProviderNotice.vue";
import Icon from "../ui/Icon.vue";
import CopyCommandButton from "./CopyCommandButton.vue";
import SettingsRow from "./SettingsRow.vue";

const st = useSettings();
const s = computed(() => st.settings);
const status = computed(() => st.status);
const o = useOverview();
o.start();
/** Who tells MoleCP when a task ends (ADR 0076). A set-up client has its hooks too – without them it is outdated. */
const taskEnds = computed(() => {
  const all = (status.value?.mcp.clients ?? []).filter((c) => c.installed);
  const names = (list: typeof all) => list.map((c) => c.name).join(", ");
  return {
    reported: names(all.filter((c) => c.reportsTasks && c.status === "registered")),
    open: names(all.filter((c) => c.reportsTasks && c.status !== "registered")),
    never: names(all.filter((c) => !c.reportsTasks)) || "Other assistants",
  };
});
const blocked = computed(() => (o.data?.aiBlocked ?? []).map((b) => ({ ...b, group: o.byId.get(b.connection)?.group ?? "" })));
const off = computed(() => !s.value?.mcpEnabled);
/** ADR 0065: the areas AI assistants may propose changes for. */
const CHANGE_AREAS = [
  { key: "connections", label: "Connections – add a connection, add or change modules" },
  { key: "monitor", label: "Monitor checks – add or change checks (needs Monitor)" },
  { key: "glossary", label: "Glossary – add or change terms" },
] as const;
function setSummaries(v: string) {
  void st.patch({ fileSummaries: v === "ask" ? null : (v as "always" | "session" | "never") });
}
type LogLimit = "logMaxTransferMb" | "logMaxSeconds" | "logMaxRows" | "logMaxAnswerKb" | "logMaxGridRows";
/** A log limit field: whole numbers in the range the backend clamps to, the default for an empty field. */
function setLimit(key: LogLimit, event: Event, fallback: number, min: number, max: number) {
  const value = Math.round(Number((event.target as HTMLInputElement).value)) || fallback;
  void st.patch({ [key]: Math.min(Math.max(value, min), max) });
}
/** Parallel calls (ADR 0068) – ranges of `molecp_catalog::parallel`; the app clamps them again */
type ParallelKey = "overall" | "perServer" | "maxCalls" | "waitSeconds";
function setParallel(key: ParallelKey | "enabled", value: number | boolean) {
  const current = s.value?.mcpParallel;
  if (!current) return;
  void st.patch({ mcpParallel: { ...current, [key]: value } });
}
const PARALLEL_CHOICES: Record<ParallelKey, number[]> = {
  overall: [1, 2, 3, 4, 6, 8],
  perServer: [1, 2, 3, 4],
  maxCalls: [4, 8, 16, 24, 32],
  waitSeconds: [15, 30, 60, 120, 300, 600],
};
const choices = (key: ParallelKey) => {
  const value = s.value?.mcpParallel[key] ?? 0;
  const list = PARALLEL_CHOICES[key];
  return list.includes(value) ? list : [...list, value].sort((x, y) => x - y);
};
const logDays = computed(() => {
  const choices = [1, 3, 7, 14, 30]; // molecp_catalog::mcp_log::DAY_CHOICES
  const days = s.value?.mcpLogDays ?? 1;
  return choices.includes(days) ? choices : [...choices, days].sort((x, y) => x - y);
});
/** Installed clients first; the others only on request (one list for all – `registration::Client` in Rust). */
const showAllClients = ref(false);
const shownClients = computed(() => {
  const all = status.value?.mcp.clients ?? [];
  return [...all.filter((c) => c.installed), ...(showAllClients.value ? all.filter((c) => !c.installed) : [])];
});
const hiddenClients = computed(() => (status.value?.mcp.clients ?? []).filter((c) => !c.installed).length);
const regText = (r: McpRegistration | null, name: string) =>
  r === "registered" ? `Set up as MCP server “${name}”` : r === "outdated" ? "Set up again – outdated, or the hook for the end of a task is missing" : "Not set up yet";
</script>

<template>
  <template v-if="s && status">
    <SettingsRow label="Access">
      <label class="check">
        <input type="checkbox" :checked="s.mcpEnabled" @change="st.patch({ mcpEnabled: !s.mcpEnabled })" />
        Allow AI assistants (Claude, Codex, Copilot, …) to list servers and run read-only database queries
      </label>
      <span class="muted">The assistants set up below start the app in MCP mode. A tunnel opens only after you allow it in a
        dialog, followed by your usual SSH login (e.g. with your security key).</span>
      <ProviderNotice>
        <button v-if="!off" class="link" @click="goTo('catalog')">Exclude Tables and Columns…</button>
      </ProviderNotice>
    </SettingsRow>
    <SettingsRow label="Requests">
      <AskModeRadios :model-value="s.aiAskMode" :disabled="off" @update:model-value="st.patch({ aiAskMode: $event })" />
      <span class="muted">Applies to databases, logs, files, APIs and remote MCP servers. Requests that come together are always collected in one dialog.</span>
    </SettingsRow>
    <SettingsRow label="End of a task">
      <div v-if="taskEnds.reported" class="task" :class="{ dim: off }"><span class="dot green" /><span>{{ taskEnds.reported }} – reported to MoleCP</span></div>
      <div v-if="taskEnds.open" class="task" :class="{ dim: off }"><span class="dot" /><span>{{ taskEnds.open }} – once set up here (see below)</span></div>
      <div class="task" :class="{ dim: off }"><span class="dot" /><span class="muted">{{ taskEnds.never }} – not available</span></div>
      <span class="muted">Without a report access ends 30 minutes after you allowed it. The hooks that report it are part of the setup below
        and never pass on your messages. With “Ask once” MoleCP ignores the reports.</span>
    </SettingsRow>
    <SettingsRow v-if="blocked.length" label="Blocked for AI">
      <div class="blocked">
        <div v-for="b in blocked" :key="b.connection" class="row">
          <Icon name="lock" :size="14" class="muted" />
          <span class="col grow"><b class="ellipsis">{{ b.connection }}</b><span class="muted small">{{ b.group ? `${b.group} · ` : "" }}{{ blockedText(b.since) }}</span></span>
          <button class="btn" @click="o.run(() => api.aiBlock(b.connection, false))"><Icon name="lockOpen" :size="12" />Allow Again</button>
        </div>
      </div>
      <span class="muted">Assistants are refused without a dialog, even while the tunnel is up. Applies to this computer only and is never exported.</span>
    </SettingsRow>
    <SettingsRow label="Data catalog">
      <div class="row" :class="{ dim: off }">
        <span>{{ status.catalog.summary }}</span>
        <button class="btn" :disabled="off || status.catalog.running > 0" v-tip="'Collects the catalog of all connected servers again'" @click="api.catalogUpdateAll()">
          {{ status.catalog.running ? `Updating ${status.catalog.running}…` : "Update Now" }}
        </button>
        <button class="btn" :disabled="off" @click="goTo('catalog')">Show…</button>
      </div>
      <span class="muted">Where data lives (databases, tables, columns – no contents), so Claude finds the right server without opening
        tunnels. Collected automatically when a tunnel connects (at most once a day) with your database login (Settings → Logins & Keychain,
        assigned in the database module under Connections; default: your SSH user), and only while access above is allowed.</span>
    </SettingsRow>
    <SettingsRow label="Monitor">
      <label class="check" :class="{ dim: off || !s.monitorEnabled }">
        <input type="checkbox" :checked="s.monitorMcp" :disabled="off || !s.monitorEnabled" @change="st.patch({ monitorMcp: !s.monitorMcp })" />
        Monitor tools – assistants may ask about your web page checks (monitor_status, monitor_page)
      </label>
      <span class="muted">{{ s.monitorEnabled ? "Each check decides what it shares: off (default), status only, or status and the page text of its last check. The assistant never triggers a request." : "Needs Monitor (Settings → General)." }}</span>
    </SettingsRow>
    <SettingsRow label="Changes">
      <div class="col changes" :class="{ dim: off }">
        <label v-for="area in CHANGE_AREAS" :key="area.key" class="check" :class="{ dim: area.key === 'monitor' && !s.monitorEnabled }">
          <input
            type="checkbox"
            :checked="s.aiChanges[area.key]"
            :disabled="off || (area.key === 'monitor' && !s.monitorEnabled)"
            @change="st.patch({ aiChanges: { ...s.aiChanges, [area.key]: !s.aiChanges[area.key] } })"
          />
          {{ area.label }}
        </label>
      </div>
      <span class="muted">Assistants may propose to add, extend or change entries (read_config, propose_config_change) – never to
        delete them. Nothing is saved until you click Apply in the dialog that shows the change and its risks; new Monitor checks
        start paused unless you tick “Start checking right away”.</span>
    </SettingsRow>
    <SettingsRow label="Files">
      <div class="row" :class="{ dim: off }">
        <span>On access, read folder lists again when older than</span>
        <input
          type="number"
          min="1"
          max="8760"
          class="hours"
          :value="s.fileCatalogMaxAgeHours"
          :disabled="off"
          @change="st.patch({ fileCatalogMaxAgeHours: Math.min(Math.max(Math.round(Number(($event.target as HTMLInputElement).value)) || 24, 1), 8760) })"
        />
        <span>hours</span>
      </div>
      <div class="row" :class="{ dim: off }">
        <span>Hand files to assistants up to</span>
        <input
          type="number"
          min="1"
          max="100"
          class="hours"
          :value="s.fileReadMaxMb"
          :disabled="off"
          v-tip="'Images go to the assistant as an image, PDF, Word, Excel and other files as an attached file. Larger files: metadata only. A module may set its own limit.'"
          @change="st.patch({ fileReadMaxMb: Math.min(Math.max(Math.round(Number(($event.target as HTMLInputElement).value)) || 10, 1), 100) })"
        />
        <span>MB</span>
      </div>
      <div class="row" :class="{ dim: off }">
        <span>AI summaries of files</span>
        <select :value="s.fileSummaries ?? 'ask'" :disabled="off" @change="setSummaries(($event.target as HTMLSelectElement).value)">
          <option value="ask">Ask the first time</option>
          <option value="always">Yes</option>
          <option value="session">Ask once per session</option>
          <option value="never">Never</option>
        </select>
        <button class="btn" :disabled="off" @click="goTo('sources', 'files')">File Sources…</button>
      </div>
      <span class="muted">Folders AI assistants may read once you allow access: Files and Mount modules with “AI assistants”
        turned on and Local folder modules (Connections). A module can override both settings – e.g. no summaries for a
        folder with customer data. Summaries stay on this computer; summaries with personal data or secrets are rejected.</span>
    </SettingsRow>
    <SettingsRow label="Logs">
      <div class="row" :class="{ dim: off }">
        <span>Per evaluation: transfer up to</span>
        <input type="number" min="1" max="10000" class="hours" :value="s.logMaxTransferMb" :disabled="off"
          v-tip="'What may travel from the server per evaluation (compressed in the reduced mode). With jq on the server only results travel.'"
          @change="setLimit('logMaxTransferMb', $event, 200, 1, 10000)" />
        <span>MB, run up to</span>
        <input type="number" min="5" max="3600" class="hours" :value="s.logMaxSeconds" :disabled="off" @change="setLimit('logMaxSeconds', $event, 300, 5, 3600)" />
        <span>s</span>
      </div>
      <div class="row" :class="{ dim: off }">
        <span>Rows per answer</span>
        <input type="number" min="1" max="10000" class="hours" :value="s.logMaxRows" :disabled="off" @change="setLimit('logMaxRows', $event, 200, 1, 10000)" />
        <span>answer size up to</span>
        <input type="number" min="16" max="4096" class="hours" :value="s.logMaxAnswerKb" :disabled="off" @change="setLimit('logMaxAnswerKb', $event, 256, 16, 4096)" />
        <span>KB, Data tab rows up to</span>
        <input type="number" min="100" max="50000" class="hours wide" :value="s.logMaxGridRows" :disabled="off" @change="setLimit('logMaxGridRows', $event, 50000, 100, 50000)" />
        <button class="btn" :disabled="off" @click="goTo('sources', 'logs')">Logs…</button>
      </div>
      <span class="muted">Server logs of the connections (Logs modules). A module can override transfer, time and rows.
        A reached limit is always named in the answer – never a silently cut result.</span>
    </SettingsRow>
    <SettingsRow label="Parallel requests">
      <div class="row" :class="{ dim: off }">
        <label class="check">
          <input type="checkbox" :checked="s.mcpParallel.enabled" :disabled="off" @change="setParallel('enabled', !s.mcpParallel.enabled)" />
          Run calls of an assistant in parallel
        </label>
      </div>
      <div class="row" :class="{ dim: off || !s.mcpParallel.enabled }">
        <span>At once</span>
        <select :value="s.mcpParallel.overall" :disabled="off || !s.mcpParallel.enabled" @change="setParallel('overall', Number(($event.target as HTMLSelectElement).value))">
          <option v-for="n in choices('overall')" :key="n" :value="n">{{ n }}</option>
        </select>
        <span>per server</span>
        <select :value="s.mcpParallel.perServer" :disabled="off || !s.mcpParallel.enabled" @change="setParallel('perServer', Number(($event.target as HTMLSelectElement).value))">
          <option v-for="n in choices('perServer')" :key="n" :value="n">{{ n }}</option>
        </select>
        <span>calls per batch</span>
        <select :value="s.mcpParallel.maxCalls" :disabled="off || !s.mcpParallel.enabled" @change="setParallel('maxCalls', Number(($event.target as HTMLSelectElement).value))">
          <option v-for="n in choices('maxCalls')" :key="n" :value="n">{{ n }}</option>
        </select>
        <span>answer after</span>
        <select :value="s.mcpParallel.waitSeconds" :disabled="off || !s.mcpParallel.enabled" @change="setParallel('waitSeconds', Number(($event.target as HTMLSelectElement).value))">
          <option v-for="n in choices('waitSeconds')" :key="n" :value="n">{{ n < 60 ? `${n} s` : `${n / 60} min` }}</option>
        </select>
      </div>
      <span class="muted">Assistants may send several calls at once, or one <span class="mono">run_parallel</span> batch of reading calls
        (e.g. the same log search on every server) – MoleCP runs them side by side within these limits; one call per log
        source or database at a time (remote MCP servers and APIs: up to the per-server limit). A batch answers with what finished after the chosen time, the rest is collected
        later. Off: one call after the other. Every call is checked like a single one; the Activity page shows a batch as
        a group with a time line.</span>
    </SettingsRow>
    <SettingsRow label="Activity log">
      <div class="row" :class="{ dim: off }">
        <label class="check">
          <input type="checkbox" :checked="s.mcpLogEnabled" :disabled="off" @change="st.patch({ mcpLogEnabled: !s.mcpLogEnabled })" />
          Write log files
        </label>
        <select :value="s.mcpLogDays" :disabled="off || !s.mcpLogEnabled" @change="st.patch({ mcpLogDays: Number(($event.target as HTMLSelectElement).value) })">
          <option v-for="d in logDays" :key="d" :value="d">{{ d === 1 ? "keep today only" : `keep ${d} days` }}</option>
        </select>
        <button class="btn" :disabled="off" @click="goTo('activity')"><Icon name="pulse" />Activity…</button>
      </div>
      <span class="muted">The Activity page always shows live which tools your AI assistant calls and what it asks for – the SQL it
        sends, search words, file paths, remote MCP tools – never the answers; it is kept in memory only. Log files keep it in the
        log folder on this computer, one file per day; requests may contain personal data (e.g. values in SQL), so they are off by
        default.</span>
    </SettingsRow>
    <SettingsRow label="Glossary">
      <div class="row" :class="{ dim: off }">
        <span class="ellipsis">{{ status.glossary.count }} term{{ status.glossary.count === 1 ? "" : "s" }} in {{ status.glossary.path }}</span>
        <button class="btn" :disabled="off" @click="goTo('glossary')">Edit…</button>
      </div>
    </SettingsRow>
    <SettingsRow v-for="c in shownClients" :key="c.id" :label="c.name">
      <div class="row" :class="{ dim: off }">
        <span v-if="!c.installed" class="faint">Not installed</span>
        <template v-else>
          <span :class="c.status === 'outdated' ? 'orange row' : 'muted'">
            <Icon v-if="c.status === 'outdated'" name="warning" />
            {{ c.setup === "command" && c.status !== "registered" ? (c.status === "outdated" ? "Outdated – run in a terminal:" : "Not set up yet – run in a terminal:") : regText(c.status, status.mcp.name) }}
          </span>
          <CopyCommandButton v-if="c.setup === 'command' && c.command && c.status !== 'registered'" :command="c.command" />
          <button
            v-else-if="c.setup !== 'command' && c.status !== 'registered'"
            class="btn"
            :disabled="off || c.pending"
            v-tip="c.setup === 'link' ? `Opens ${c.name}, which asks you to confirm the MCP server, and adds the hooks that report the end of a task` : `Adds the MCP server to ${c.config}${c.reportsTasks ? ' and the hooks that report the end of a task' : ''}${c.id === 'claudeDesktop' ? ' – Claude must not be running while the file is written' : ''}`"
            @click="api.mcpSetup(c.id).then(st.load)"
          >Add to {{ c.name }}</button>
        </template>
      </div>
      <code v-if="c.installed && c.setup === 'command' && c.command && c.status !== 'registered'" class="mono small selectable cmd">{{ c.command }}</code>
      <span v-if="c.message" class="muted">{{ c.message }}</span>
      <code v-if="c.message?.includes('by hand')" class="mono small selectable cmd">{{ c.entry }}</code>
      <span v-if="c.installed && c.taskNote" class="muted">{{ c.taskNote }}</span>
      <span v-if="c.installed && c.hint && c.status !== 'registered'" class="muted">{{ c.hint }}</span>
    </SettingsRow>
    <SettingsRow v-if="hiddenClients" label="">
      <button class="link" @click="showAllClients = !showAllClients">
        {{ showAllClients ? "Hide assistants that are not installed" : `Show ${hiddenClients} more (not installed)` }}
      </button>
    </SettingsRow>
    <SettingsRow label="Other assistants">
      <div class="row" :class="{ dim: off }">
        <span class="muted">Any assistant that speaks MCP over stdio (LM Studio, Zed, …): add this command with
          the argument <code class="mono">--mcp</code>, or paste the entry into its MCP config.</span>
      </div>
      <code class="mono small selectable cmd">{{ status.mcp.binary }} --mcp</code>
      <div class="row" :class="{ dim: off }">
        <CopyCommandButton :command="status.mcp.binary" title="Copy Path" />
        <CopyCommandButton :command="status.mcp.manualEntry" title="Copy Config Entry" />
      </div>
    </SettingsRow>
  </template>
</template>

<style scoped>
.dim { opacity: 0.5; }
.task { display: flex; align-items: baseline; gap: 7px; }
.blocked { width: 100%; max-width: 560px; border: 0.5px solid var(--line-strong); border-radius: 8px; background: var(--pane); }
.blocked .row { gap: 9px; padding: 7px 10px; }
.blocked .row + .row { border-top: 0.5px solid var(--line); }
.changes { gap: 3px; }
.hours { width: 70px; }
.hours.wide { width: 84px; }
.cmd { max-width: 520px; white-space: pre-wrap; word-break: break-all; color: var(--muted); }
</style>
