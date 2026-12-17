<script setup lang="ts">
// Sidebar: server pull-down (always opens below the button, status dot + badge), new window, tunnel line, table
// search (also column names), reload, database/table tree from the data catalog.
import { computed, h, onBeforeUnmount, onMounted, ref } from "vue";
import { useBrowser } from "./browserKey";
import { ageText, compactRows, dateText, engineTitle } from "./dataFormat";
import { menuIcon, openMenu, openMenuBelow, type MenuItem } from "./menu";
import { vDtip } from "./tooltip";
import { useDataShared } from "../../stores/dataShared";
import type { DataServer } from "../../lib/api-data";
import DIcon from "./DIcon.vue";
import SourceIcon from "./SourceIcon.vue";
import McpLoginAction from "./McpLoginAction.vue";

const browser = useBrowser();
const shared = useDataShared();
const searching = computed(() => browser.search.trim().length > 0);
// age of the table list ("Tables read 3 h ago") – a clock tick a minute is enough for that caption
const now = ref(Date.now());
let clock = 0;
onMounted(() => (clock = window.setInterval(() => (now.value = Date.now()), 60_000)));
onBeforeUnmount(() => window.clearInterval(clock));
const listAge = computed(() => {
  const updated = browser.catalog?.updated;
  if (!updated || copy.value) return null;
  const text = ageText(updated, now.value);
  if (!text) return null;
  const old = now.value - new Date(updated).getTime() > 24 * 3600 * 1000;
  return { text: `Tables read ${text}`, tip: `The table list was read ${dateText(updated)}. Reload reads it again – connecting from the Data page does too.`, old };
});
const statusTitle = { connected: "connected", connecting: "connecting", failed: "failed", disconnected: "not connected" } as const;
const sourceTitle = (s: { kind: string; engine: Parameters<typeof engineTitle>[0] }) => (s.kind === "mcp" ? "MCP server" : s.kind === "log" ? "Log" : engineTitle(s.engine));
// an MCP server is connected while a session is open (ADR 0036 addendum) – "tunnel connected" would be wrong there
const connectionTip = (s: DataServer) =>
  s.kind === "log"
    ? (s.tunnel.state === "connected" ? "session open" : "not connected")
    : s.kind === "mcp" ? `${statusTitle[s.tunnel.state]}${s.mcp?.direct ? " · direct, no tunnel" : " · through a tunnel"}` : `tunnel ${statusTitle[s.tunnel.state]}`;
const isMcp = computed(() => browser.server?.kind === "mcp");
/** "Connect & Log In" when the Connect will open the browser login */
const connectLabel = computed(() => (isMcp.value && browser.server?.mcp?.oauth && !browser.server.mcp.loggedIn ? "Connect & Log In" : "Connect"));
const connectTip = computed(() =>
  isMcp.value
    ? `${browser.server?.mcp?.direct ? "" : "Starts the tunnel, "}${browser.server?.mcp?.oauth && !browser.server.mcp.loggedIn ? "logs in (in your browser) and " : ""}opens a session with the MCP server`
    : (browser.server?.tunnel.state === "disconnected" ? (browser.server.tunnel.blocker ?? "") : ""),
);
const serverTip = computed(() => (browser.server ? `${sourceTitle(browser.server)} · ${connectionTip(browser.server)}` : ""));

function chooseServer(event: MouseEvent) {
  openMenuBelow(
    event.currentTarget as HTMLElement,
    shared.servers.map((s) => ({
      label: s.title,
      checked: s.id === browser.serverId,
      tip: `${sourceTitle(s)} · ${connectionTip(s)}`,
      icon: () => h(SourceIcon, { kind: s.kind, tunnel: s.tunnel.state }),
      action: () => void browser.chooseServer(s.id),
    })),
  );
}

// SQLite copy on this computer (ADR 0052): age of the copy, or the progress while a fresh one is fetched
const mb = (bytes: number) => (bytes / 1024 / 1024).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0);
const copy = computed(() => browser.sqliteCopy);
const downloading = computed(() => copy.value?.downloadDone != null);
const downloadPercent = computed(() => {
  const c = copy.value;
  return c?.downloadDone != null && c.downloadTotal ? Math.min(100, (c.downloadDone / c.downloadTotal) * 100) : null;
});
const downloadText = computed(() => {
  const c = copy.value;
  if (c?.downloadDone == null) return "";
  return `Fetching a fresh copy… ${mb(c.downloadDone)}${c.downloadTotal ? ` of ${mb(c.downloadTotal)}` : ""} MB`;
});
const copyText = computed(() => {
  const c = copy.value;
  if (!c) return "";
  if (c.hours === 0) return "Fetched for every query (no cache)";
  if (c.storedAt == null) return "No copy yet – fetched when a table is read";
  const at = new Date(c.storedAt * 1000);
  const expires = c.storedAt + c.hours * 3600 - Date.now() / 1000;
  const when = at.toLocaleString(undefined, { dateStyle: at.toDateString() === new Date().toDateString() ? undefined : "short", timeStyle: "short" });
  return `Copy from ${when}${expires > 0 ? "" : " · expired"}`;
});
const copyTip = computed(() => {
  const c = copy.value;
  if (!c) return "";
  return `A copy of the file is read on this computer – kept ${c.hours} h${c.plain ? ", not encrypted" : ", encrypted"} and fetched again when the file on the server changed. Reload fetches a fresh copy right away.`;
});

function isOpen(schema: string, count: number): boolean {
  return searching.value || count === 1 || browser.expanded.includes(schema);
}

function tableMenu(event: MouseEvent, table: string) {
  event.preventDefault();
  const items: MenuItem[] = [{ label: "Open in New Window", icon: menuIcon("window-plus"), action: () => void browser.openWindow(table) }, { separator: true }];
  if (table === browser.tableId) {
    items.push({
      label: "Reload Rows and Structure",
      icon: menuIcon("table"),
      action: () => {
        void browser.loadData(true);
        void browser.loadStructure(true);
      },
    });
  }
  items.push(reloadItem());
  openMenu(event.clientX, event.clientY, items);
}

/** Reload item of the schema / table menus: the table list of the whole source (the catalog is read per database
 *  source, not per schema); not connected → connect, which reads it fresh (user 2026-12-16). */
function reloadItem(): MenuItem {
  if (!browser.tunnelConnected) {
    const state = browser.server?.tunnel;
    const possible = state?.state === "failed" || (state?.state === "disconnected" && (state.blocker === null || !!browser.server?.mcp?.direct));
    return { label: "Connect and Reload Tables", icon: menuIcon("reload"), action: possible ? () => browser.connect() : undefined };
  }
  return { label: copy.value ? "Fetch Fresh Copy and Reload Tables" : "Reload Tables", icon: menuIcon("reload"), action: browser.collecting ? undefined : () => void browser.collectCatalog() };
}

/** "New Query in <schema>": a query tab that runs in that database (PostgreSQL: the database of "db.schema"). */
function newQueryIn(schema: string) {
  const database = browser.engine === "postgresql" ? (schema.split(".")[0] ?? schema) : schema;
  void browser.newQuery("", database).then(() => browser.setPane("query"));
}

function schemaMenu(event: MouseEvent, schema: string) {
  event.preventDefault();
  const items: MenuItem[] = [];
  if (browser.hasQueryPane && !browser.noQueryTool) items.push({ label: `New Query in ${schema}`, icon: menuIcon("cursor"), action: () => newQueryIn(schema) }, { separator: true });
  items.push(reloadItem());
  if (browser.server?.kind !== "mcp") {
    items.push({ separator: true }, { label: "Show Overview", icon: menuIcon("cylinder"), action: () => browser.selectSchema(schema) });
    // the overview of the chosen schema is a separate read (sizes, collations)
    if (browser.schemaId === schema && !browser.tableId) items.push({ label: "Reload Overview", icon: menuIcon("reload"), action: browser.loadingOverview ? undefined : () => void browser.loadOverview(true) });
  }
  openMenu(event.clientX, event.clientY, items);
}
</script>

<template>
  <div class="d-col d-sidebar">
    <!-- flex: none – with a long table list the header shrank and the tree was drawn over the filter field -->
    <div class="d-col" style="flex: none; gap: 6px; padding: 8px">
      <div class="d-row">
        <button v-dtip="serverTip" class="d-pulldown" :disabled="!shared.servers.length" @click="chooseServer">
          <SourceIcon v-if="browser.server" :kind="browser.server.kind" :tunnel="browser.server.tunnel.state" />
          <span class="d-ellipsis" style="flex: 1; text-align: left">{{ browser.server?.title ?? browser.serverId ?? (shared.servers.length ? "Choose a server" : "No database server") }}</span>
          <DIcon name="chevron-down" :size="11" class="d-muted" />
        </button>
        <button
          v-dtip="'Open this server and table in a new Data window – compare data side by side, even from the same server'"
          class="d-icon-btn"
          :disabled="!browser.serverId"
          @click="browser.openWindow()"
        >
          <DIcon name="window-plus" :size="15" />
        </button>
      </div>
      <template v-if="browser.server && browser.server.kind !== 'log'">
        <div v-if="browser.server.tunnel.state === 'connected'" class="d-row d-caption" style="gap: 4px">
          <span class="d-row" style="color: var(--d-ok); gap: 4px">
            <DIcon name="dot" :size="9" fill /> {{ isMcp ? (browser.server.mcp?.direct ? "Connected" : "Connected via tunnel") : browser.engine === "sqlite" ? "File – no tunnel needed" : "Tunnel connected" }}
          </span>
          <button v-if="isMcp" v-dtip="'Ends the session with the MCP server; its tunnel stays open (Connect tab)'" class="d-link" @click="browser.disconnect()">Disconnect</button>
        </div>
        <div v-else-if="browser.server.tunnel.state === 'connecting'" class="d-row d-caption d-muted">
          <span class="d-spinner" style="width: 9px; height: 9px" /> <span class="d-ellipsis">{{ browser.server.tunnel.text }}</span>
        </div>
        <div v-else-if="browser.server.tunnel.state === 'failed'" class="d-row d-caption">
          <span class="d-error-text" style="overflow: hidden; display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical">{{ browser.server.tunnel.message }}</span>
          <button v-dtip="connectTip" class="d-link" @click="browser.connect()">{{ connectLabel }}</button>
        </div>
        <div v-else class="d-row d-caption">
          <span class="d-muted">{{ isMcp ? "Not connected" : "Tunnel not connected" }}</span>
          <button v-dtip="connectTip" class="d-link" :disabled="browser.server.tunnel.blocker !== null && !(isMcp && browser.server.mcp?.direct)" @click="browser.connect()">{{ connectLabel }}</button>
        </div>
      </template>
      <template v-if="copy">
        <div v-if="downloading" class="d-col" style="gap: 3px">
          <span class="d-caption d-muted d-ellipsis">{{ downloadText }}</span>
          <div class="copy-bar" role="progressbar" :aria-valuenow="downloadPercent ?? undefined" aria-valuemin="0" aria-valuemax="100">
            <div :class="downloadPercent === null ? 'copy-bar-busy' : 'copy-bar-fill'" :style="downloadPercent === null ? {} : { width: `${downloadPercent}%` }" />
          </div>
        </div>
        <div v-else v-dtip="copyTip" class="d-row d-caption" style="gap: 6px">
          <span class="d-muted d-ellipsis">{{ copyText }}</span>
          <button class="d-link" :disabled="browser.collecting" @click="browser.collectCatalog()">Fetch fresh</button>
        </div>
      </template>
      <div v-if="browser.server?.kind !== 'log'" class="d-row">
        <input v-model="browser.search" class="d-input d-grow" placeholder="Filter tables or columns" />
        <button v-dtip="copy ? 'Fetch a fresh copy of the file and read its tables again' : 'Reload the list of databases and tables'" class="d-icon-btn" :disabled="!browser.tunnelConnected || browser.collecting" @click="browser.collectCatalog()">
          <span v-if="browser.collecting" class="d-spinner" />
          <DIcon v-else name="reload" />
        </button>
      </div>
    </div>
    <div v-if="listAge && browser.server?.kind !== 'log'" v-dtip="listAge.tip" class="d-caption d-ellipsis" :class="listAge.old ? 'd-warn-text' : 'd-faint'" style="padding: 0 10px 4px">
      <template v-if="browser.collecting">Reading tables…</template>
      <template v-else>{{ listAge.text }}</template>
    </div>
    <div v-if="browser.server?.kind === 'log'" class="d-caption d-muted" style="padding: 4px 10px; line-height: 1.4">
      A server log: choose a time window and conditions on the right. Fields and files are in AI Assistants → Sources → Logs.
    </div>
    <div v-else class="d-tree d-grow">
      <template v-for="schema in browser.schemas" :key="schema.name">
        <div
          v-dtip="browser.server?.kind === 'mcp' ? 'Click: fold · right-click: reload' : 'Click: overview of the tables (engine, rows, sizes, collations) · arrow: fold · right-click: reload'"
          class="d-tree-row d-tree-schema"
          :class="{ 'd-tree-on': schema.name === browser.schemaId && !browser.tableId }"
          @click="browser.server?.kind === 'mcp' ? browser.toggleSchema(schema.name) : browser.selectSchema(schema.name)"
          @contextmenu="schemaMenu($event, schema.name)"
        >
          <span class="d-tree-fold" @click.stop="!searching && browser.toggleSchema(schema.name)">
            <DIcon :name="isOpen(schema.name, browser.schemas.length) ? 'chevron-down' : 'chevron-right'" :size="10" class="d-muted" />
          </span>
          <DIcon name="cylinder" :size="13" style="color: var(--d-accent)" />
          <span class="d-ellipsis" style="flex: 1">{{ schema.name }}</span>
          <span class="d-badge-count">{{ schema.tables.length }}</span>
        </div>
        <template v-if="isOpen(schema.name, browser.schemas.length)">
          <div
            v-for="table in schema.tables"
            :key="table.qualifiedName"
            v-dtip="table.note ?? table.qualifiedName"
            class="d-tree-row d-tree-table"
            :class="{ 'd-tree-on': table.qualifiedName === browser.tableId }"
            @click="browser.selectTable(table.qualifiedName)"
            @contextmenu="tableMenu($event, table.qualifiedName)"
          >
            <DIcon :name="table.view ? 'eye' : 'table'" :size="13" class="d-muted" />
            <span class="d-ellipsis" style="flex: 1">{{ table.name }}</span>
            <span v-if="table.rows !== null" class="d-faint d-caption d-num">{{ compactRows(table.rows) }}</span>
          </div>
        </template>
      </template>
      <div v-if="!browser.schemas.length" class="d-center d-caption">
        <template v-if="browser.collecting"><span class="d-spinner" /><span class="d-muted">Reading tables…</span></template>
        <template v-else-if="browser.catalogError">
          <span class="d-error-text" style="user-select: text; white-space: pre-wrap">{{ browser.catalogError }}</span>
          <template v-if="browser.server?.kind === 'mcp'">
            <McpLoginAction v-if="browser.server.mcp?.oauth && !browser.server.mcp.loggedIn" :error="{ kind: 'mcpLogin', message: '', login: 'required' }" />
            <button v-else class="d-link" @click="browser.collectCatalog()">Try again</button>
            <button class="d-link" @click="browser.setPane('tools')">Open Tools</button>
          </template>
        </template>
        <span v-else-if="!browser.serverId" class="d-muted">No server with a MySQL/PostgreSQL forward is ticked for Connect.</span>
        <span v-else-if="!browser.catalog" class="d-muted">{{ browser.tunnelConnected ? "No table list yet" : isMcp ? "Connect to read the tables." : "Connect the tunnel to read the tables." }}</span>
        <span v-else class="d-muted">No matching tables</span>
      </div>
    </div>
  </div>
</template>

<style>
.d-sidebar {
  background: var(--d-side);
  height: 100%;
}
.d-pulldown {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  height: 24px;
  padding: 0 8px 0 6px;
  font: inherit;
  font-size: 12.5px;
  color: var(--d-fg);
  background: var(--d-control);
  border: 1px solid var(--d-line);
  border-radius: 6px;
  cursor: default;
  box-shadow: 0 0.5px 1px rgba(0, 0, 0, 0.06);
}
.d-pulldown:disabled {
  color: var(--d-faint);
}
.d-tree {
  flex: 1 1 0;
  overflow-y: auto;
  border-top: 1px solid var(--d-line);
  padding: 4px 6px;
}
.d-tree-row {
  display: flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 6px;
  border-radius: 5px;
  cursor: default;
  white-space: nowrap;
  user-select: none;
}
.d-tree-schema {
  font-weight: 500;
}
.d-tree-fold {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 14px;
  height: 20px;
  margin: 0 -2px;
}
.d-tree-row.d-tree-on .d-badge-count {
  color: #fff;
  background: rgba(255, 255, 255, 0.25);
}
.d-tree-table {
  padding-left: 22px;
}
.d-tree-row:hover {
  background: var(--d-hover);
}
.d-tree-row.d-tree-on {
  background: var(--d-accent);
  color: #fff;
}
.d-tree-row.d-tree-on svg,
.d-tree-row.d-tree-on .d-faint {
  color: rgba(255, 255, 255, 0.85) !important;
}
/* SQLite copy download (ADR 0052): a determinate bar when the size is known, else a moving one */
.copy-bar { height: 4px; border-radius: 2px; background: var(--d-line, rgba(127, 127, 127, 0.25)); overflow: hidden; position: relative; }
.copy-bar-fill { height: 100%; background: var(--d-accent, #3b82f6); transition: width 0.3s; }
.copy-bar-busy { position: absolute; top: 0; bottom: 0; width: 30%; background: var(--d-accent, #3b82f6); animation: copy-busy 1.2s ease-in-out infinite; }
@keyframes copy-busy { from { left: -30%; } to { left: 100%; } }
</style>
