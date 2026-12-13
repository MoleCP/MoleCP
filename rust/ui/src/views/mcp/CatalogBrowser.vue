<script setup lang="ts">
// AI Assistants → Data Catalog: what AI assistants know per server (exactly what find_data searches) – tables, row
// estimates, columns; Connect, Update Now, delete, show the file, database login, "Add to Glossary". Remote MCP
// servers too (their tables come from the reviewed tools – no database login).
// "Connect" right here: before, Update Now was only disabled while the tunnel was down (2026-11-26).
import { computed, onMounted, ref } from "vue";
import { openMenuBelow } from "../../components/data/menu";
import { dateText, engineTitle } from "../../components/data/dataFormat";
import { vDtip } from "../../components/data/tooltip";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import { goTo } from "../../stores/navigation";
import { titleOf, useGlossary } from "../../stores/mcpGlossary";
import type { CatalogServer } from "../../lib/api-data";
import { isMac } from "../../lib/platform";
import DIcon from "../../components/data/DIcon.vue";
import DSplitter from "../../components/data/DSplitter.vue";
import DatabaseLoginPicker from "./DatabaseLoginPicker.vue";
import DModal from "../../components/data/DModal.vue";
import { api, type ApiModuleView, type LogSourceView } from "../../lib/api";
import ApiCatalog from "./ApiCatalog.vue";
import LogCatalogView from "./LogCatalogView.vue";

const store = useMcpCatalog();
const glossary = useGlossary();
const listWidth = ref(270);
const columnsHeight = ref(220);

onMounted(() => {
  void store.start();
  void glossary.start();
  void loadApis();
  void loadLogs();
});

// Log modules (ADR 0062): their structure (fields, files) is part of the catalog – a selected log replaces the
// server view.
const logs = ref<LogSourceView[]>([]);
const logId = ref<string | null>(null);
const logSource = computed(() => logs.value.find((l) => l.id === logId.value) ?? null);
async function loadLogs() {
  try {
    logs.value = (await api.logSources()).filter((l) => l.ai !== "off");
  } catch {
    logs.value = [];
  }
}
function selectLog(id: string) {
  apiKey.value = null;
  logId.value = id;
}
function logStatus(l: LogSourceView): string {
  if (l.format === "table") return `table ${l.table}`;
  if (!l.catalog) return "no structure yet";
  return `${l.catalog.fields.length} fields · ${dateText(l.updated)}`;
}

// API modules (ADR 0060): their descriptions are part of the catalog – a selected API replaces the server view.
const apis = ref<ApiModuleView[]>([]);
const apiKey = ref<string | null>(null);
const apiModule = computed(() => apis.value.find((a) => a.key === apiKey.value) ?? null);
async function loadApis() {
  try {
    apis.value = (await api.apiModules()).filter((a) => a.ai !== "off");
  } catch {
    apis.value = [];
  }
}
function selectServer(id: string) {
  apiKey.value = null;
  logId.value = null;
  store.select(id);
}
function apiChanged(view: ApiModuleView) {
  apis.value = apis.value.map((a) => (a.key === view.key ? view : a));
}
function apiStatus(a: ApiModuleView): string {
  if (!a.loaded) return "description not loaded";
  return `${a.operations.length} operations · ${dateText(a.loaded)}`;
}

function tunnelTip(server: CatalogServer): string {
  // MCP servers: connected = an open session (ADR 0036 addendum 2026-11-27)
  if (server.kind === "mcp") return server.tunnel.state === "connected" ? "MCP server connected" : `MCP server not connected${server.direct ? " (reached directly)" : ""}`;
  return server.tunnel.state === "connected" ? "Tunnel connected" : "Tunnel not connected";
}
const blockerOf = (server: CatalogServer) => (server.tunnel.state === "disconnected" ? server.tunnel.blocker : null);
const canConnect = (server: CatalogServer) => (server.kind === "mcp" || !server.direct) && (server.tunnel.state === "disconnected" || server.tunnel.state === "failed");
const confirmClearAll = ref(false);
async function clearAll() {
  confirmClearAll.value = false;
  try {
    await api.catalogClearAll();
  } catch (e) {
    store.error = String(e);
  }
}
function statusText(server: CatalogServer): string {
  if (server.running) return "Updating…";
  if (!server.overview) return "not collected yet";
  if (!server.overview.access) return "no database access";
  return `${server.overview.tables} tables · ${dateText(server.overview.updated)}`;
}
function more(event: MouseEvent, server: CatalogServer) {
  openMenuBelow(event.currentTarget as HTMLElement, [
    { label: isMac() ? "Show in Finder" : "Show in File Manager", action: server.overview ? () => void store.reveal(server.id) : undefined },
    {
      label: "Delete Catalog",
      tip: "AI assistants no longer find tables on this server until it is collected again (next connect)",
      action: server.overview ? () => void store.remove(server.id) : undefined,
    },
  ]);
}
function showInGlossary(id: string) {
  glossary.filter = "";
  glossary.selectedId = id;
  goTo("glossary");
}
function addToGlossary(table: string) {
  glossary.addTable(table);
  goTo("glossary");
}
</script>

<template>
  <div class="d-row d-grow" style="align-items: stretch">
    <div class="d-col" :style="{ width: `${listWidth}px`, flex: 'none', background: 'var(--d-side)', overflowY: 'auto', padding: '6px' }">
      <div v-for="server in store.servers" :key="server.id" class="g-list-row" :class="{ 'g-on': !apiModule && !logSource && server.id === store.serverId }" @click="selectServer(server.id)">
        <span
          v-dtip="tunnelTip(server)"
          :style="{ color: server.tunnel.state === 'connected' ? 'var(--d-ok)' : 'var(--d-faint)' }"
        ><DIcon name="dot" :size="8" fill /></span>
        <div class="d-col d-grow">
          <span class="d-ellipsis">{{ server.title }}</span>
          <span class="d-caption g-sub">{{ statusText(server) }}</span>
        </div>
        <span v-if="server.failure" v-dtip="'The last update failed'" style="color: var(--d-orange)"><DIcon name="warning" :size="13" /></span>
        <span v-if="server.aiNamed" v-dtip="'Only used when you name this server'" class="g-sub"><DIcon name="hand" :size="13" /></span>
        <span v-if="server.kind === 'mcp'" v-dtip="'Remote MCP server – tables from its tools'" class="d-caption g-sub" style="border: 1px solid var(--d-line); border-radius: 4px; padding: 0 4px">MCP</span>
      </div>
      <div v-if="!store.servers.length" class="d-center d-muted d-caption">No server with a MySQL or PostgreSQL forward or an MCP server.</div>
      <template v-if="apis.length">
        <div class="d-caption g-sub" style="padding: 10px 6px 4px; font-weight: 600">APIs</div>
        <div v-for="a in apis" :key="a.key" class="g-list-row" :class="{ 'g-on': a.key === apiKey }" @click="apiKey = a.key; logId = null">
          <span class="g-sub"><DIcon name="link" :size="12" /></span>
          <div class="d-col d-grow">
            <span class="d-ellipsis">{{ a.title }}</span>
            <span class="d-caption g-sub">{{ apiStatus(a) }}</span>
          </div>
          <span v-if="a.ai === 'named'" v-dtip="'Only used when you name this API'" class="g-sub"><DIcon name="hand" :size="13" /></span>
        </div>
      </template>
      <template v-if="logs.length">
        <div class="d-caption g-sub" style="padding: 10px 6px 4px; font-weight: 600">Logs</div>
        <div v-for="l in logs" :key="l.id" class="g-list-row" :class="{ 'g-on': l.id === logId }" @click="selectLog(l.id)">
          <span class="g-sub"><DIcon name="lines" :size="12" /></span>
          <div class="d-col d-grow">
            <span class="d-ellipsis">{{ l.title }}</span>
            <span class="d-caption g-sub">{{ logStatus(l) }}</span>
          </div>
          <span v-if="l.ai === 'named'" v-dtip="'Only used when you name this log'" class="g-sub"><DIcon name="hand" :size="13" /></span>
        </div>
      </template>
      <span class="d-grow" />
      <button class="d-btn" style="margin: 8px 4px 4px" v-dtip="'Delete every stored catalog: the tables of all servers, the table lists of MCP servers and the file catalogs (paths, checksums, AI summaries). Databases are collected again on the next connect.'" @click="confirmClearAll = true">
        <DIcon name="trash" :size="13" />Clear All…
      </button>
    </div>
    <DSplitter v-model:size="listWidth" axis="x" :min="220" :max="380" />
    <div v-if="logSource" class="d-col d-grow" style="min-width: 0">
      <div class="d-col" style="flex: none; padding: 12px; gap: 4px; border-bottom: 1px solid var(--d-line)">
        <b style="font-size: 15px">{{ logSource.title }}</b>
        <span class="d-caption d-muted">{{ logSource.format === "table" ? `table ${logSource.table}` : `${logSource.format} · ${logSource.path}` }}{{ logSource.catalog ? ` · ${logSource.catalog.parsedPercent} % of the sampled lines read` : "" }} – what AI assistants find through find_data and list_log_sources, never log lines</span>
      </div>
      <LogCatalogView :source="logSource" />
    </div>
    <ApiCatalog v-else-if="apiModule" :module="apiModule" @changed="apiChanged" />
    <div v-else-if="store.server" class="d-col d-grow">
      <!-- flex: none – with 250 tables the header shrank and the table was drawn over the login line (2026-11-25) -->
      <div class="d-col" style="flex: none; padding: 12px; gap: 4px; border-bottom: 1px solid var(--d-line)">
        <div class="d-row">
          <b style="font-size: 15px">{{ store.server.title }}</b>
          <span class="d-spacer" />
          <button
            v-if="canConnect(store.server)"
            v-dtip="blockerOf(store.server) ?? 'Connect the tunnel – the catalog is collected once it is up'"
            class="d-btn"
            :disabled="blockerOf(store.server) !== null"
            @click="store.connect(store.server.id)"
          >
            Connect
          </button>
          <span v-else-if="store.server.tunnel.state === 'connecting'" class="d-muted d-caption">Connecting…</span>
          <button
            v-dtip="store.server.tunnel.state === 'connected' ? 'Collect the catalog of this server again' : 'Connect the tunnel first'"
            class="d-btn"
            :disabled="store.server.tunnel.state !== 'connected' || store.server.running"
            @click="store.update(store.server.id)"
          >
            {{ store.server.running ? "Updating…" : "Update Now" }}
          </button>
          <button class="d-icon-btn" @click="more($event, store.server)"><DIcon name="ellipsis" /></button>
        </div>
        <span v-if="store.server.overview" class="d-muted">
          {{
            store.server.overview.access
              ? `Collected ${dateText(store.server.overview.updated)} · ${store.server.overview.tables} tables in ${store.server.overview.databases} databases · ${store.server.kind === "mcp" ? "read through the server's tools – Update Now reads them again" : "updated when the tunnel connects"}`
              : `Collected ${dateText(store.server.overview.updated)}: your database login has no access – AI assistants never suggest this server.`
          }}
        </span>
        <span v-else class="d-muted">{{
          store.server.kind === "mcp"
            ? "Not collected yet – Update Now reads the tables through the server's tools (first log in and confirm a tool that lists tables)."
            : "Not collected yet – it will be collected the next time the tunnel connects."
        }}</span>
        <span v-if="store.server.kind === 'mcp'" class="d-muted">
          Not searched by <i>find_data</i> – AI assistants use this server through its own tools (list_tables, query, …).
        </span>
        <div v-if="store.server.kind === 'mcp'" class="d-row">
          <span class="d-muted">Login and tools:</span>
          <button class="d-link" v-dtip="'AI Assistants → Sources → Remote Servers'" @click="goTo('sources', 'remote')">Remote Servers…</button>
        </div>
        <div v-else class="d-row">
          <span class="d-muted">{{ engineTitle(store.server.engine) }} login:</span>
          <DatabaseLoginPicker :server-id="store.server.id" :engine="store.server.engine" :ssh-user="store.server.sshUser" />
        </div>
        <span v-if="store.server.aiNamed" class="d-muted d-row" style="gap: 5px">
          <DIcon name="hand" :size="12" /> Not searched: AI assistants use this server only when you name it (Connections → database module → AI).
        </span>
        <span v-if="store.server.failure" class="d-warn-text d-row" style="gap: 5px">
          <DIcon name="warning" :size="12" /> Last update failed (the previous catalog is kept): {{ store.server.failure }}
        </span>
      </div>
      <template v-if="store.schema && store.schema.server === store.server.id">
        <template v-if="store.schema.access">
          <div class="d-row" style="flex: none; padding: 8px">
            <input v-model="store.filter" class="d-input d-grow" placeholder="Filter tables, e.g. customers email" />
            <span class="d-muted d-caption d-num">{{
              store.rows.length === store.schema.tables.length ? `${store.rows.length} tables` : `${store.rows.length} of ${store.schema.tables.length} tables`
            }}</span>
          </div>
          <div class="d-grow d-struct-table">
            <table>
              <thead>
                <tr><th>Table</th><th style="width: 100px; text-align: right">Rows ≈</th><th style="width: 70px; text-align: right">Columns</th><th>Comment</th></tr>
              </thead>
              <tbody>
                <tr
                  v-for="t in store.rows"
                  :key="t.qualifiedName"
                  :class="{ 'g-row-on': t.qualifiedName === store.selectedTable }"
                  @click="store.selectedTable = t.qualifiedName"
                >
                  <td>
                    {{ t.qualifiedName }} <span v-if="t.view" class="d-muted d-caption">view</span>
                    <span v-if="glossary.termsFor(t.qualifiedName).length" v-dtip="'In the glossary'" class="d-muted"><DIcon name="book" :size="11" /></span>
                  </td>
                  <td class="d-num" style="text-align: right">{{ t.view || t.rows === null ? "" : t.rows.toLocaleString("en-US") }}</td>
                  <td class="d-num" style="text-align: right">{{ t.columns.length }}</td>
                  <td class="d-muted">{{ t.note ?? "" }}</td>
                </tr>
              </tbody>
            </table>
          </div>
          <DSplitter v-model:size="columnsHeight" axis="y" after :min="100" :max="600" />
          <div class="d-col" :style="{ height: `${columnsHeight}px`, flex: 'none' }">
            <template v-if="store.table">
              <div class="d-row" style="flex: none; padding: 8px">
                <b>{{ store.table.qualifiedName }}</b>
                <span v-if="store.table.note" class="d-muted d-ellipsis">{{ store.table.note }}</span>
                <span class="d-spacer" />
                <button v-if="glossary.termsFor(store.table.qualifiedName)[0]" class="d-link" @click="showInGlossary(glossary.termsFor(store.table.qualifiedName)[0]?.id ?? '')">
                  Show “{{ titleOf(glossary.termsFor(store.table.qualifiedName)[0]!) }}” in Glossary
                </button>
                <button v-dtip="'New glossary term for this table – explain what it holds and how to use it'" class="d-btn" @click="addToGlossary(store.table.qualifiedName)">
                  Add to Glossary…
                </button>
              </div>
              <div class="d-grow d-struct-table">
                <table>
                  <thead>
                    <tr><th style="width: 34%">Column</th><th style="width: 22%">Type</th><th>Comment</th></tr>
                  </thead>
                  <tbody>
                    <tr v-for="c in store.table.columns" :key="c.name">
                      <td>{{ c.name }}</td>
                      <td class="d-muted d-mono">{{ c.type }}</td>
                      <td class="d-muted">{{ c.comment ?? "" }}</td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </template>
            <div v-else class="d-empty">Select a table to see its columns.</div>
          </div>
        </template>
        <div v-else class="d-empty">
          <DIcon name="lock" :size="30" />
          <h3>No database access</h3>
          <p style="user-select: text">{{ store.schema.error?.trim() }}</p>
        </div>
      </template>
      <div v-else-if="store.loading" class="d-empty"><span class="d-spinner d-big" /></div>
      <div v-else class="d-empty">
        <DIcon name="tray" :size="30" />
        <h3>No catalog yet</h3>
        <p>Connect the tunnel to read the databases, tables and columns your database login can see.</p>
      </div>
    </div>
    <div v-else class="d-empty">
      <DIcon name="cylinder" :size="34" />
      <h3>No server with a database</h3>
      <p>The data catalog is collected for servers with a MySQL or PostgreSQL forward.</p>
    </div>
    <DModal v-if="confirmClearAll" :width="420" @close="confirmClearAll = false">
      <div class="d-col" style="gap: 10px">
        <strong>Clear the whole data catalog?</strong>
        <span class="d-muted">Deletes the stored tables of every server, the table lists of MCP servers and the file catalogs including AI summaries. AI assistants find nothing until it is collected again (databases on the next connect, files on the next access). This cannot be undone.</span>
        <div class="d-row" style="gap: 8px; justify-content: flex-end">
          <button class="d-btn" @click="confirmClearAll = false">Cancel</button>
          <button class="d-btn d-primary" @click="clearAll"><DIcon name="trash" :size="12" />Clear All</button>
        </div>
      </div>
    </DModal>
  </div>
</template>

<style>
.d-struct-table tbody tr.g-row-on {
  background: var(--d-accent) !important;
  color: #fff;
}
.d-struct-table tbody tr.g-row-on .d-muted {
  color: rgba(255, 255, 255, 0.85);
}
</style>
