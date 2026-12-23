<script setup lang="ts">
// Tab strip of the Data page (ADR 0075): status dot + badge, what the tab shows, its connection. A click activates the
// tab; only the arrow (active tab and on hover) opens the choice of its connection – the user wanted the server
// pull-down in the tab without losing the click on it. Middle click closes, right click has the rest.
import { nextTick, ref, watch } from "vue";
import { keys } from "../../lib/platform";
import { useDataBrowser } from "../../stores/dataBrowser";
import { useDataShared } from "../../stores/dataShared";
import { useDataTabs } from "../../stores/dataTabs";
import { menuIcon, openMenu, openMenuBelow, type MenuItem } from "./menu";
import { vDtip } from "./tooltip";
import ConnectionPicker, { type Picked } from "./ConnectionPicker.vue";
import DIcon from "./DIcon.vue";
import SourceIcon from "./SourceIcon.vue";

const props = defineProps<{ host: string }>();
const emit = defineEmits<{ split: [event: Event] }>();
const tabs = useDataTabs(props.host);
const shared = useDataShared();
const list = ref<HTMLElement | null>(null);
const plus = ref<HTMLElement | null>(null);
/** The open picker: for a new tab, or the connection of a tab */
const picker = ref<{ anchor: HTMLElement; tab: string | null } | null>(null);

const STATE = { connected: "connected", connecting: "connecting", failed: "failed", disconnected: "not connected" } as const;
function tip(id: string): string {
  const l = tabs.label(id);
  return `${l.name}\n${l.connection || "No connection"}${l.connection && l.kind !== "log" ? ` · ${STATE[l.tunnel]}` : ""}`;
}

function pick() {
  if (plus.value) picker.value = { anchor: plus.value, tab: null };
}
defineExpose({ pick });

function chooseConnection(event: MouseEvent, id: string) {
  tabs.activate(id);
  const anchor = (event.currentTarget as HTMLElement).closest<HTMLElement>(".dt-tab");
  if (anchor) picker.value = picker.value?.tab === id ? null : { anchor, tab: id };
}

function picked(choice: Picked) {
  const tab = picker.value?.tab;
  picker.value = null;
  if (tab) {
    if (choice.kind === "connection") void useDataBrowser(tab, props.host).chooseServer(choice.serverId);
  } else if (choice.kind === "connection") void tabs.openConnection(choice.serverId);
  else if (choice.kind === "table") tabs.open({ serverId: choice.serverId, table: choice.table, pane: "data" });
  else tabs.open({ serverId: choice.serverId, table: null, pane: "query", query: choice.query });
}

function items(id: string): MenuItem[] {
  const only = tabs.tabs.length < 2;
  const inSplit = !!tabs.split && tabs.visible.length > 1 && tabs.visible.includes(id);
  return [
    { label: only ? "Open in New Window" : "Move to New Window", icon: menuIcon("window-plus"), action: () => void tabs.moveToWindow(id) },
    { label: "Duplicate Tab", icon: menuIcon("copy"), action: () => void tabs.duplicate(id) },
    inSplit
      ? { label: "End Split View", icon: menuIcon("split"), action: () => tabs.endSplit() }
      : { label: "Show Side by Side", icon: menuIcon("split"), action: () => tabs.showBeside(id) },
    { separator: true },
    { label: "Close Tab", icon: menuIcon("x"), hint: keys("⌘W"), disabled: only, action: () => tabs.close(id) },
    { label: "Close Other Tabs", icon: menuIcon("x-circle"), disabled: only, action: () => tabs.closeOthers(id) },
    { label: "Reopen Closed Tab", icon: menuIcon("history"), hint: keys("⇧⌘T"), disabled: !tabs.closed.length, action: () => tabs.reopen() },
  ];
}

function key(event: KeyboardEvent, id: string) {
  if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
    event.preventDefault();
    tabs.step(event.key === "ArrowRight" ? 1 : -1);
    void nextTick(() => list.value?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus());
  } else if (event.key === "ArrowDown") {
    event.preventDefault();
    const anchor = event.currentTarget as HTMLElement;
    picker.value = { anchor, tab: id };
  } else if (event.key === "Enter" || event.key === " ") {
    event.preventDefault();
    tabs.activate(id);
  }
}

watch(
  () => [tabs.activeId, tabs.tabs.length],
  () => void nextTick(() => list.value?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" })),
);
</script>

<template>
  <div class="dt-strip">
    <div ref="list" class="dt-list" role="tablist" aria-label="Data tabs">
      <div
        v-for="t in tabs.tabs"
        :key="t.id"
        v-dtip="tip(t.id)"
        class="dt-tab"
        :class="{ 'dt-active': t.id === tabs.activeId, 'dt-beside': tabs.visible.length > 1 && tabs.visible.includes(t.id) && t.id !== tabs.activeId }"
        role="tab"
        :tabindex="t.id === tabs.activeId ? 0 : -1"
        :aria-selected="t.id === tabs.activeId"
        :aria-label="`${tabs.label(t.id).name}, ${tabs.label(t.id).connection}`"
        @click="tabs.activate(t.id)"
        @mousedown.middle.prevent
        @auxclick="$event.button === 1 && tabs.close(t.id)"
        @contextmenu.prevent="openMenu($event.clientX, $event.clientY, items(t.id))"
        @keydown.self="key($event, t.id)"
      >
        <SourceIcon :kind="tabs.label(t.id).kind" :tunnel="tabs.label(t.id).tunnel" />
        <span class="dt-text">
          <span class="dt-name" :class="{ 'd-muted': tabs.label(t.id).empty }">{{ tabs.label(t.id).name }}</span>
          <span class="dt-conn">{{ tabs.label(t.id).connection || "No connection" }}</span>
        </span>
        <button
          v-dtip="'Change this tab’s connection'"
          class="dt-btn dt-arrow"
          tabindex="-1"
          :aria-label="`Change the connection of ${tabs.label(t.id).name}`"
          :disabled="!shared.servers.length"
          @mousedown.stop
          @click.stop="chooseConnection($event, t.id)"
        >
          <DIcon name="chevron-down" :size="11" />
        </button>
        <button v-if="tabs.tabs.length > 1" v-dtip="`Close (${keys('⌘W')})`" class="dt-btn dt-close" tabindex="-1" :aria-label="`Close ${tabs.label(t.id).name}`" @click.stop="tabs.close(t.id)">
          <DIcon name="x" :size="11" />
        </button>
      </div>
      <button ref="plus" v-dtip="`New tab (${keys('⌘T')})`" class="d-icon-btn dt-plus" aria-label="New tab" :disabled="!shared.servers.length" @mousedown.stop @click="picker ? (picker = null) : pick()">
        <DIcon name="plus" :size="14" />
      </button>
    </div>
    <button v-dtip="tabs.visible.length > 1 ? 'End the split view' : 'Two tabs side by side'" class="d-icon-btn" :class="{ 'dt-on': tabs.visible.length > 1 }" aria-label="Two tabs side by side" :disabled="!shared.servers.length" @click="emit('split', $event)">
      <DIcon name="split" :size="15" />
    </button>
    <button v-dtip="'More: new window, duplicate, close, reopen'" class="d-icon-btn" aria-label="Tab actions" @click="openMenuBelow($event.currentTarget as HTMLElement, items(tabs.activeId))">
      <DIcon name="ellipsis" :size="15" />
    </button>
    <ConnectionPicker v-if="picker" :key="picker.tab ?? '+'" :anchor="picker.anchor" :host="host" :current="picker.tab ? tabs.label(picker.tab).connection : null" :only-connections="picker.tab !== null" @pick="picked" @close="picker = null" />
  </div>
</template>

<style>
.dt-strip {
  flex: none;
  display: flex;
  align-items: center;
  gap: 2px;
  height: 38px;
  padding: 0 6px 0 0;
  background: var(--d-bar);
  border-bottom: 1px solid var(--d-line);
}
.dt-list {
  flex: 1 1 0;
  min-width: 0;
  height: 100%;
  display: flex;
  align-items: stretch;
  overflow-x: auto;
  scrollbar-width: none;
}
.dt-list::-webkit-scrollbar {
  display: none;
}
.dt-tab {
  position: relative;
  flex: 0 1 230px;
  min-width: 132px;
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 0 4px 0 9px;
  border-right: 1px solid var(--d-line);
  cursor: default;
  user-select: none;
  outline: none;
}
.dt-tab:hover {
  background: var(--d-hover);
}
.dt-tab.dt-active {
  background: var(--d-bg);
  box-shadow: inset 0 2px 0 var(--d-accent), 0 1px 0 var(--d-bg);
}
.dt-tab.dt-beside {
  background: var(--d-bg);
}
.dt-tab:focus-visible {
  box-shadow: inset 0 0 0 2px var(--d-accent);
}
.dt-text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  line-height: 1.2;
}
.dt-name,
.dt-conn {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.dt-name {
  font-size: 12.5px;
}
.dt-active .dt-name {
  font-weight: 600;
}
.dt-conn {
  font-size: 10.5px;
  color: var(--d-muted);
}
.dt-btn {
  flex: none;
  display: none;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 20px;
  padding: 0;
  border: 0;
  border-radius: 4px;
  background: none;
  color: var(--d-muted);
}
.dt-tab:hover .dt-btn,
.dt-active .dt-btn {
  display: inline-flex;
}
.dt-btn:hover:not(:disabled) {
  background: var(--d-hover);
  color: var(--d-fg);
}
.dt-plus {
  flex: none;
  align-self: center;
  margin: 0 4px;
}
.dt-on {
  color: var(--d-accent);
}
</style>
