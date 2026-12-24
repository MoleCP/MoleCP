<script setup lang="ts">
// Content of one Data tab (HeidiSQL-like, ADR 0027, 0075): header with Data / Structure / Query / Tools and the pane.
// The tab's sidebar stands next to it (`DataView.vue`); query tabs and hidden columns are shared by all of them.
import { computed } from "vue";
import { isNoSql, type DataPaneKind } from "../../lib/api-data";
import { useMcpTools } from "../../stores/mcpTools";
import { useSettings } from "../../stores/settings";
import DatabaseLoginModal from "../servers/DatabaseLoginModal.vue";
import { useBrowser } from "./browserKey";
import { vDtip } from "./tooltip";
import DataPane from "./DataPane.vue";
import DIcon from "./DIcon.vue";
import DModal from "./DModal.vue";
import ExportSheet from "./ExportSheet.vue";
import LogPane from "./LogPane.vue";
import McpNoQueryTool from "./McpNoQueryTool.vue";
import QueryPane from "./QueryPane.vue";
import SchemaPane from "./SchemaPane.vue";
import StructurePane from "./StructurePane.vue";
import ToolsPane from "./ToolsPane.vue";
import ValueViewer from "./ValueViewer.vue";

/** Dialogs of a hidden tab stay out of the way – they are teleported to the page */
defineProps<{ shown: boolean }>();
const browser = useBrowser();
const st = useSettings();
const tools = useMcpTools(browser.windowId);
const TITLES: Record<DataPaneKind, string> = { data: "Data", structure: "Structure", query: "Query", tools: "Tools" };
const isMcp = computed(() => browser.server?.kind === "mcp");

/** The login assigned to the denied database; undefined = the settings are still loading. */
const assignedLogin = computed(() => {
  const s = st.settings;
  return s ? (s.databaseLogins.find((l) => l.id === s.databaseLoginAssignments[browser.loginEdit ?? ""]) ?? null) : undefined;
});

function openInQuery() {
  void browser.openDataInQuery();
}
</script>

<template>
  <div class="d-col d-grow">
    <div v-if="!browser.serverId" class="d-empty">
      <DIcon name="cylinder" :size="34" />
      <h3>No database server</h3>
      <p>In Connections, tick “Connect” for a connection with a database, MCP server or Logs module.</p>
    </div>
    <!-- a log (ADR 0062): its own pane – time window, conditions, Rows / Group by -->
    <LogPane v-else-if="browser.server?.kind === 'log'" :id="browser.serverId" />
    <template v-else>
      <div class="d-bar" style="gap: 10px; padding: 6px 10px; background: var(--d-bg); min-height: 37px">
        <template v-if="browser.pane === 'query'">
          <DIcon name="cursor" class="d-muted" />
          <b class="d-ellipsis">SELECT queries on {{ browser.server?.title ?? browser.serverId }}</b>
          <span v-if="browser.server?.mcp?.query" class="d-muted d-caption d-ellipsis">through the tool “{{ browser.server.mcp.query }}”</span>
        </template>
        <template v-else-if="browser.pane === 'tools'">
          <DIcon name="wrench" class="d-muted" />
          <b class="d-ellipsis" style="user-select: text">{{ tools.toolName ?? `Tools of ${browser.server?.title ?? browser.serverId}` }}</b>
        </template>
        <template v-else-if="browser.table">
          <DIcon :name="browser.table.view ? 'eye' : 'table'" class="d-muted" />
          <b class="d-ellipsis" style="user-select: text">{{ browser.table.qualifiedName }}</b>
          <span v-if="browser.table.note" class="d-muted d-caption d-ellipsis">{{ browser.table.note }}</span>
        </template>
        <template v-else-if="browser.schemaId">
          <DIcon name="cylinder" style="color: var(--d-accent)" />
          <b class="d-ellipsis" style="user-select: text">{{ browser.schemaId }}</b>
          <span class="d-muted d-caption">Schema overview</span>
        </template>
        <span class="d-spacer" />
        <button
          v-if="browser.pane !== 'query' && browser.pane !== 'tools' && browser.table && !browser.noQueryTool && !isNoSql(browser.engine)"
          v-dtip="'Open the table (with filter, sort and visible columns) in a new query tab'"
          class="d-link"
          @click="openInQuery"
        >
          Open in Query
        </button>
        <span v-if="browser.panes.length > 1" class="d-segmented" style="flex: none">
          <button v-for="p in browser.panes" :key="p" :class="{ 'd-active': browser.pane === p }" style="min-width: 70px" @click="browser.setPane(p)">{{ TITLES[p] }}</button>
        </span>
      </div>
      <McpNoQueryTool v-if="browser.noQueryTool && (browser.pane === 'query' || (browser.pane === 'data' && browser.table))" :pane="browser.pane === 'query' ? 'query' : 'data'" />
      <QueryPane v-else-if="browser.pane === 'query'" />
      <ToolsPane v-else-if="browser.pane === 'tools'" />
      <SchemaPane v-else-if="!browser.table && browser.schemaId" />
      <div v-else-if="!browser.table" class="d-empty">
        <DIcon name="table" :size="34" />
        <h3>Choose a table</h3>
        <button v-if="browser.sameTable" class="d-btn d-primary" @click="browser.selectTable(browser.sameTable.qualifiedName)"><DIcon name="table" /> Open {{ browser.sameTable.name }} here too</button>
        <p>Shows the first {{ browser.limit }} rows; filter them with a WHERE condition, e.g. id IN (10, 20, 33). Write your own SELECT queries in the Query tab. Click a schema for an overview of its tables.</p>
      </div>
      <DataPane v-else-if="browser.pane === 'data'" />
      <StructurePane v-else />
    </template>

    <DModal v-if="shown && browser.connectPrompt" :width="400" @close="browser.cancelConnect()">
      <h2>Connect to {{ browser.server?.title ?? browser.connectPrompt }}?</h2>
      <p v-if="isMcp" style="margin: 0; line-height: 1.4" class="d-muted">
        The MCP server is not connected. Connect it now?{{ browser.server?.mcp?.direct ? "" : " Its tunnel starts first with your usual SSH login, e.g. with your security key." }}{{ browser.server?.mcp?.oauth && !browser.server.mcp.loggedIn ? " The login opens in your browser." : "" }}
      </p>
      <p v-else style="margin: 0; line-height: 1.4" class="d-muted">The tunnel is not connected. Connect now? You'll log in as usual, then the table list is read fresh.</p>
      <div class="d-actions">
        <button class="d-btn" @click="browser.cancelConnect()">Cancel</button>
        <button class="d-btn d-primary" @click="browser.confirmConnect()">Connect</button>
      </div>
    </DModal>
    <ExportSheet v-if="shown && browser.exportRequest" :request="browser.exportRequest" @close="browser.exportRequest = null" />
    <ValueViewer v-if="shown && browser.valueView" :request="browser.valueView" @close="browser.valueView = null" />
    <DatabaseLoginModal
      v-if="shown && browser.loginEdit && (assignedLogin !== undefined)"
      :login="assignedLogin"
      :server="browser.loginEdit"
      :engine="browser.engine"
      choose
      save-label="Save and Retry"
      @saved="browser.loginChanged()"
      @close="browser.loginEdit = null"
    />
    <div v-if="browser.notice && !browser.message" class="d-float d-toast d-toast-ok" role="status" @click="browser.notice = null"><DIcon name="check" :size="13" />{{ browser.notice }}</div>
    <div v-if="browser.message" class="d-float d-toast" @click="browser.message = null">{{ browser.message }}</div>
  </div>
</template>
