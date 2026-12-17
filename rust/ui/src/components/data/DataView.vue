<script setup lang="ts">
// Data tab / Data window (HeidiSQL-like, ADR 0027): sidebar (server + table tree) | header with Data / Structure /
// Query and the pane. Each DataView has its own browser (`windowId`); query tabs and hidden columns are shared.
import { computed, onBeforeUnmount, onMounted, provide, ref } from "vue";
import { isNoSql, type DataPaneKind, type DataWindowState } from "../../lib/api-data";
import { useDataBrowser } from "../../stores/dataBrowser";
import { useDataShared } from "../../stores/dataShared";
import { browserKey } from "./browserKey";
import { vDtip } from "./tooltip";
import DataPane from "./DataPane.vue";
import DataSidebar from "./DataSidebar.vue";
import DIcon from "./DIcon.vue";
import DModal from "./DModal.vue";
import DSplitter from "./DSplitter.vue";
import ExportSheet from "./ExportSheet.vue";
import LogPane from "./LogPane.vue";
import McpNoQueryTool from "./McpNoQueryTool.vue";
import QueryPane from "./QueryPane.vue";
import SchemaPane from "./SchemaPane.vue";
import StructurePane from "./StructurePane.vue";
import ToolsPane from "./ToolsPane.vue";
import ValueViewer from "./ValueViewer.vue";
import "./data.css";

const props = withDefaults(defineProps<{ windowId: string; initial?: DataWindowState | null }>(), { initial: null });
const browser = useDataBrowser(props.windowId);
const shared = useDataShared();
provide(browserKey, browser);

const sidebarWidth = ref(270);
const panes = computed(() => {
  const list: { id: DataPaneKind; title: string }[] = [
    { id: "data", title: "Data" },
    { id: "structure", title: "Structure" },
  ];
  if (browser.hasQueryPane) list.push({ id: "query", title: "Query" });
  // remote MCP servers (ADR 0036): their tools with a form each
  if (browser.server?.kind === "mcp") list.push({ id: "tools", title: "Tools" });
  return list;
});

const flush = () => browser.stop();
onMounted(() => {
  void browser.start(props.initial ?? undefined);
  window.addEventListener("beforeunload", flush);
});
onBeforeUnmount(() => {
  window.removeEventListener("beforeunload", flush);
  browser.stop();
});

function openInQuery() {
  void browser.openDataInQuery();
}
</script>

<template>
  <div class="d-root">
    <div :style="{ width: `${sidebarWidth}px`, flex: 'none' }">
      <DataSidebar />
    </div>
    <DSplitter v-model:size="sidebarWidth" axis="x" :min="220" :max="420" />
    <div class="d-col d-grow">
      <div v-if="!browser.serverId" class="d-empty">
        <DIcon name="cylinder" :size="34" />
        <h3>No database server</h3>
        <p>In Connections, tick “Connect” for a connection with a database, MCP server or Logs module.</p>
      </div>
      <!-- a log (ADR 0062): its own pane – time window, conditions, Rows / Group by -->
      <LogPane v-else-if="browser.server?.kind === 'log'" :id="browser.serverId" @changed="shared.loadServers()" />
      <template v-else>
        <div class="d-bar" style="gap: 10px; padding: 6px 10px; background: var(--d-bg)">
          <template v-if="browser.pane === 'query'">
            <DIcon name="cursor" class="d-muted" />
            <b class="d-ellipsis">SELECT queries on {{ browser.server?.title ?? browser.serverId }}</b>
            <span v-if="browser.server?.mcp?.query" class="d-muted d-caption d-ellipsis">through the tool “{{ browser.server.mcp.query }}”</span>
          </template>
          <template v-else-if="browser.pane === 'tools'">
            <DIcon name="wrench" class="d-muted" />
            <b class="d-ellipsis">Tools of {{ browser.server?.title ?? browser.serverId }}</b>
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
          <span class="d-segmented">
            <button v-for="p in panes" :key="p.id" :class="{ 'd-active': browser.pane === p.id }" style="min-width: 76px" @click="browser.setPane(p.id)">{{ p.title }}</button>
          </span>
        </div>
        <McpNoQueryTool v-if="browser.noQueryTool && (browser.pane === 'query' || (browser.pane === 'data' && browser.table))" :pane="browser.pane === 'query' ? 'query' : 'data'" />
        <QueryPane v-else-if="browser.pane === 'query'" />
        <ToolsPane v-else-if="browser.pane === 'tools'" />
        <SchemaPane v-else-if="!browser.table && browser.schemaId" />
        <div v-else-if="!browser.table" class="d-empty">
          <DIcon name="table" :size="34" />
          <h3>Choose a table</h3>
          <p>Shows the first {{ browser.limit }} rows; filter them with a WHERE condition, e.g. id IN (10, 20, 33). Write your own SELECT queries in the Query tab. Click a schema for an overview of its tables.</p>
        </div>
        <DataPane v-else-if="browser.pane === 'data'" />
        <StructurePane v-else />
      </template>
    </div>

    <DModal v-if="browser.connectPrompt" :width="400" @close="browser.cancelConnect()">
      <h2>Connect to {{ browser.server?.title ?? browser.connectPrompt }}?</h2>
      <p v-if="browser.server?.kind === 'mcp'" style="margin: 0; line-height: 1.4" class="d-muted">
        The MCP server is not connected. Connect it now?{{ browser.server.mcp?.direct ? "" : " Its tunnel starts first with your usual SSH login, e.g. with your security key." }}{{ browser.server.mcp?.oauth && !browser.server.mcp.loggedIn ? " The login opens in your browser." : "" }}
      </p>
      <p v-else style="margin: 0; line-height: 1.4" class="d-muted">The tunnel is not connected. Connect now? You'll log in as usual, then the table list is read fresh.</p>
      <div class="d-actions">
        <button class="d-btn" @click="browser.cancelConnect()">Cancel</button>
        <button class="d-btn d-primary" @click="browser.confirmConnect()">Connect</button>
      </div>
    </DModal>
    <ExportSheet v-if="browser.exportRequest" :request="browser.exportRequest" @close="browser.exportRequest = null" />
    <ValueViewer v-if="browser.valueView" :request="browser.valueView" @close="browser.valueView = null" />
    <div v-if="browser.message" class="d-float d-toast" @click="browser.message = null">{{ browser.message }}</div>
  </div>
</template>
