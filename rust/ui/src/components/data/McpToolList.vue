<script setup lang="ts">
// Tools of an MCP server in the sidebar (ADR 0075): what can run here, what waits for the review, what only AI
// assistants may call and what is excluded. A click shows the tool's form, "+" / ⌘-click / middle click in a new tab.
import { computed } from "vue";
import type { McpDataRole, McpTool } from "../../lib/api-data";
import { primaryMod } from "../../lib/platform";
import { phraseQuery } from "../../lib/search";
import { useDataTabs } from "../../stores/dataTabs";
import { useMcpTools } from "../../stores/mcpTools";
import { useBrowser } from "./browserKey";
import { menuIcon, openMenu, type MenuItem } from "./menu";
import { vDtip } from "./tooltip";
import DIcon from "./DIcon.vue";
import DModal from "./DModal.vue";

const browser = useBrowser();
const tools = useMcpTools(browser.windowId);
const tabs = useDataTabs(browser.host);

const ROLE: Record<string, string> = { tables: "table list", structure: "structure", query: "query" };
const groups = computed(() => {
  const query = phraseQuery(browser.search);
  const list = (tools.tools?.tools ?? []).filter((t) => query.matches(t.name, t.description));
  return [
    { title: "Tools", tip: "Confirmed for reading – run here and for AI assistants", icon: "wrench", rows: list.filter((t) => t.runnable) },
    { title: "Waiting for your review", tip: "New or changed – excluded until you decide", icon: "warning", rows: list.filter((t) => t.state !== "confirmed") },
    { title: "Write tools – not run here", tip: "Only AI assistants may call them, with your approval per call", icon: "lock", rows: list.filter((t) => t.state === "confirmed" && t.access === "write") },
    { title: "Excluded", tip: "Not offered to AI assistants, and refused when called", icon: "x-circle", rows: list.filter((t) => t.state === "confirmed" && t.access === "excluded") },
  ].filter((g) => g.rows.length);
});

function openTab(tool: string) {
  tabs.open({ serverId: browser.serverId, table: null, pane: "tools", tool });
}
function click(event: MouseEvent, tool: string) {
  if (primaryMod(event)) openTab(tool);
  else browser.selectTool(tool);
}
function toolMenu(event: MouseEvent, t: McpTool) {
  event.preventDefault();
  const items: MenuItem[] = [
    { label: "Open in New Tab", icon: menuIcon("plus"), action: () => openTab(t.name) },
    { label: "Open in New Window", icon: menuIcon("window-plus"), action: () => void tabs.openInWindow({ serverId: browser.serverId, table: null, pane: "tools", tool: t.name }) },
  ];
  const role = (label: string, icon: string, name: McpDataRole, on: boolean) => items.push({ label, icon: menuIcon(icon), disabled: tools.busy !== null, action: () => void tools.setRole(t.name, name, on) });
  if (t.runnable) {
    items.push({ separator: true });
    if (t.role === "tables") role("Not a Table List", "x-circle", "tables", false);
    else if (t.canList) role("Use as Table List", "table", "tables", true);
    if (t.role === "query") role("Not a Query Tool", "x-circle", "query", false);
    else if (t.canQuery) role("Use as Query Tool", "cursor", "query", true);
    if (items.at(-1) && "separator" in (items.at(-1) as object)) items.pop();
  }
  openMenu(event.clientX, event.clientY, items);
}
</script>

<template>
  <div>
    <template v-for="g in groups" :key="g.title">
      <div v-dtip="g.tip" class="d-tree-group">{{ g.title }}</div>
      <div
        v-for="t in g.rows"
        :key="t.name"
        v-dtip="t.description || t.name"
        class="d-tree-row"
        :class="{ 'd-tree-on': t.name === tools.toolName && browser.pane === 'tools' }"
        @click="click($event, t.name)"
        @mousedown.middle.prevent
        @auxclick="$event.button === 1 && openTab(t.name)"
        @contextmenu="toolMenu($event, t)"
      >
        <DIcon :name="g.icon" :size="12" class="d-muted" />
        <span class="d-ellipsis" style="flex: 1" :class="{ 'd-muted': !t.runnable && !(t.name === tools.toolName && browser.pane === 'tools') }">{{ t.name }}</span>
        <span v-if="t.role && t.runnable" class="d-chip d-tree-count">{{ ROLE[t.role] }}</span>
        <button v-dtip="'Open in a new tab'" class="d-icon-btn d-tree-plus" :aria-label="`Open ${t.name} in a new tab`" @click.stop="openTab(t.name)"><DIcon name="plus" :size="12" /></button>
      </div>
    </template>
    <div v-if="!groups.length" class="d-center d-caption">
      <span v-if="tools.loading" class="d-spinner" />
      <span v-else class="d-muted">{{ tools.tools?.tools.length ? "No matching tools" : "No tools yet – Connect, or Fetch Tools." }}</span>
    </div>
    <DModal v-if="tools.roleProblem" :width="560" @close="tools.roleProblem = null">
      <h3 style="margin: 0 0 8px; font-size: 14px">Tool not used</h3>
      <p style="margin: 0; white-space: pre-wrap; user-select: text; max-height: 320px; overflow: auto">{{ tools.roleProblem }}</p>
      <p class="d-muted d-caption" style="margin: 8px 0 0">Nothing was changed.</p>
      <div class="d-row" style="margin-top: 12px"><span class="d-spacer" /><button class="d-btn d-primary" @click="tools.roleProblem = null">Close</button></div>
    </DModal>
  </div>
</template>

<style>
.d-tree-group {
  padding: 8px 8px 3px;
  font-size: 11px;
  font-weight: 600;
  color: var(--d-muted);
  user-select: none;
}
</style>
