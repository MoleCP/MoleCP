<script setup lang="ts">
import { computed } from "vue";
import { api, type McpRegistration, type McpSettingsSection } from "../../lib/api";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";
import CopyCommandButton from "./CopyCommandButton.vue";
import SettingsRow from "./SettingsRow.vue";

const emit = defineEmits<{ section: [section: McpSettingsSection] }>();
const st = useSettings();
const s = computed(() => st.settings);
const status = computed(() => st.status);
const off = computed(() => !s.value?.mcpEnabled);
function setSummaries(v: string) {
  void st.patch({ fileSummaries: v === "ask" ? null : (v as "always" | "session" | "never") });
}
const logDays = computed(() => {
  const days = s.value?.mcpLogDays ?? 7;
  return [1, 7, 30, 90].includes(days) ? [1, 7, 30, 90] : [1, 7, 30, 90, days].sort((x, y) => x - y);
});
const regText = (r: McpRegistration | null, name: string) =>
  r === "registered" ? `Set up as MCP server “${name}”` : r === "outdated" ? "Outdated – the app moved" : "Not set up yet";
</script>

<template>
  <template v-if="s && status">
    <SettingsRow label="Access">
      <label class="check">
        <input type="checkbox" :checked="s.mcpEnabled" @change="st.patch({ mcpEnabled: !s.mcpEnabled })" />
        Allow AI assistants (Claude, Grok Build, OpenCode) to list servers and run read-only MySQL and PostgreSQL queries
      </label>
      <span class="muted">Claude Code, Claude Desktop, Grok Build (Cursor) or OpenCode start the app in MCP mode. A tunnel opens only after you allow it in a
        dialog, followed by your usual SSH login (e.g. with your security key).</span>
    </SettingsRow>
    <SettingsRow label="Data catalog">
      <div class="row" :class="{ dim: off }">
        <span>{{ status.catalog.summary }}</span>
        <button class="btn" :disabled="off || status.catalog.running > 0" v-tip="'Collects the catalog of all connected servers again'" @click="api.catalogUpdateAll()">
          {{ status.catalog.running ? `Updating ${status.catalog.running}…` : "Update Now" }}
        </button>
        <button class="btn" :disabled="off" v-tip="'Opens the Data tab of the main window'" @click="api.openMainWindow('data', 'catalog')">Show…</button>
      </div>
      <span class="muted">Where data lives (databases, tables, columns – no contents), so Claude finds the right server without opening
        tunnels. Collected automatically when a tunnel connects (at most once a day) with your database login (Settings → Databases,
        assigned in the database module under Settings → Connections; default: your SSH user), and only while access above is allowed.</span>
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
        <button class="btn" :disabled="off" @click="emit('section', 'files')">File Sources…</button>
      </div>
      <span class="muted">Folders AI assistants may read once you allow access: Files and Mount modules with “AI assistants”
        turned on and Local folder modules (Settings → Connections). A module can override both settings – e.g. no summaries for a
        folder with customer data. Summaries stay on this computer; summaries with personal data or secrets are rejected.</span>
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
        <button class="btn" :disabled="off" v-tip="'Opens the Activity tab of the main window'" @click="api.openMainWindow('activity')"><Icon name="pulse" />Activity…</button>
      </div>
      <span class="muted">The Activity tab always shows live which tools your AI assistant calls and what it asks for – the SQL it
        sends, search words, file paths, remote MCP tools – never the answers; it is kept in memory only. Log files keep it in the
        log folder on this computer, one file per day; requests may contain personal data (e.g. values in SQL), so they are off by
        default.</span>
    </SettingsRow>
    <SettingsRow label="Glossary">
      <div class="row" :class="{ dim: off }">
        <span class="ellipsis">{{ status.glossary.count }} term{{ status.glossary.count === 1 ? "" : "s" }} in {{ status.glossary.path }}</span>
        <button class="btn" :disabled="off" v-tip="'Opens the Data tab of the main window'" @click="api.openMainWindow('data', 'glossary')">Edit…</button>
      </div>
    </SettingsRow>
    <SettingsRow v-if="status.mcp.claudeCodeInstalled" label="Claude Code">
      <div class="row" :class="{ dim: off }">
        <span :class="status.mcp.claudeCode === 'outdated' ? 'orange row' : 'muted'">
          <Icon v-if="status.mcp.claudeCode === 'outdated'" name="warning" />
          {{ status.mcp.claudeCode === "registered" ? regText("registered", status.mcp.name) : status.mcp.claudeCode === "outdated" ? "Outdated (the app moved) – run in a terminal:" : "Not set up yet – run in a terminal:" }}
        </span>
        <CopyCommandButton v-if="status.mcp.claudeCode !== 'registered'" :command="status.mcp.command" />
      </div>
      <code v-if="status.mcp.claudeCode !== 'registered'" class="mono small selectable cmd">{{ status.mcp.command }}</code>
    </SettingsRow>
    <SettingsRow v-if="status.mcp.claudeDesktop" label="Claude Desktop">
      <div class="row" :class="{ dim: off }">
        <span :class="status.mcp.claudeDesktop === 'outdated' ? 'orange' : 'muted'">{{ regText(status.mcp.claudeDesktop, status.mcp.name) }}</span>
        <button
          v-if="status.mcp.claudeDesktop !== 'registered'"
          class="btn"
          :disabled="off || status.mcp.claudeDesktopPending"
          v-tip="'Adds the MCP server to Claude\'s config file (the chat in the Claude app). Claude must not be running while the file is written.'"
          @click="api.mcpSetup('claudeDesktop').then(st.load)"
        >Add to Claude Desktop</button>
      </div>
      <span v-if="status.mcp.claudeDesktopMessage" class="muted">{{ status.mcp.claudeDesktopMessage }}</span>
    </SettingsRow>
    <SettingsRow v-if="status.mcp.cursor" label="Grok Build (Cursor)">
      <div class="row" :class="{ dim: off }">
        <span :class="status.mcp.cursor === 'outdated' ? 'orange' : 'muted'">{{ regText(status.mcp.cursor, status.mcp.name) }}</span>
        <button v-if="status.mcp.cursor !== 'registered'" class="btn" :disabled="off" v-tip="'Opens Grok Build (formerly Cursor), which asks you to confirm the MCP server'" @click="api.mcpSetup('cursor')">
          Add to Grok Build
        </button>
      </div>
    </SettingsRow>
    <SettingsRow v-if="status.mcp.opencode" label="OpenCode">
      <div class="row" :class="{ dim: off }">
        <span :class="status.mcp.opencode === 'outdated' ? 'orange' : 'muted'">{{ regText(status.mcp.opencode, status.mcp.name) }}</span>
        <button
          v-if="status.mcp.opencode !== 'registered'"
          class="btn"
          :disabled="off"
          v-tip="`Adds the MCP server to ${status.mcp.opencodeConfig} (OpenCode reads it at start)`"
          @click="api.mcpSetup('opencode').then(st.load)"
        >Add to OpenCode</button>
      </div>
      <span v-if="status.mcp.opencodeMessage" class="muted">{{ status.mcp.opencodeMessage }}</span>
      <code v-if="status.mcp.opencodeMessage?.includes('by hand')" class="mono small selectable cmd">{{ status.mcp.opencodeEntry }}</code>
      <span v-if="status.mcp.opencode !== 'registered'" class="muted">{{ status.mcp.opencodeHint }}</span>
    </SettingsRow>
    <SettingsRow label="Other assistants">
      <div class="row" :class="{ dim: off }">
        <span class="muted">Any assistant that speaks MCP over stdio (GitHub Copilot, Codex, LM Studio, …): add this command with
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
.hours { width: 70px; }
.cmd { max-width: 520px; white-space: pre-wrap; word-break: break-all; color: var(--muted); }
</style>
