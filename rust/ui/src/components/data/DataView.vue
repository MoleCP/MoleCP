<script setup lang="ts">
// Data page of the main window / a Data window (ADR 0027, 0075): the tabs, and below them the active tab's sidebar and
// content – or two tabs side by side. Tabs stay mounted once shown (scroll positions, editors, results survive).
// `windowId` is the Data window; each tab has its own browser. Shortcuts: ⌘T new, ⌘W close (the last tab leaves it to
// the window), ⇧⌘T reopen, Ctrl+Tab next.
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { primaryMod } from "../../lib/platform";
import { useDataBrowser } from "../../stores/dataBrowser";
import { useDataTabs } from "../../stores/dataTabs";
import { useSettings } from "../../stores/settings";
import DataSidebar from "./DataSidebar.vue";
import DataTabBody from "./DataTabBody.vue";
import DataTabScope from "./DataTabScope.vue";
import DataTabStrip from "./DataTabStrip.vue";
import DSplitter from "./DSplitter.vue";
import "./data.css";

const props = defineProps<{ windowId: string }>();
const tabs = useDataTabs(props.windowId);
const root = ref<HTMLElement | null>(null);
const strip = ref<InstanceType<typeof DataTabStrip> | null>(null);
const sidebarWidth = ref(270);
/** Share of the left tab while two are shown */
const leftWidth = ref(480);
const shown = computed(() => tabs.tabs.filter((t) => tabs.opened.includes(t.id)));
const two = computed(() => tabs.visible.length > 1);

function key(event: KeyboardEvent) {
  // the main window keeps this page mounted behind the others
  if (event.defaultPrevented || event.altKey || !root.value?.getClientRects().length) return;
  if (event.ctrlKey && event.key === "Tab") {
    event.preventDefault();
    tabs.step(event.shiftKey ? -1 : 1);
    return;
  }
  if (!primaryMod(event)) return;
  const name = event.key.toLowerCase();
  if (name === "t") {
    event.preventDefault();
    if (event.shiftKey) tabs.reopen();
    else strip.value?.pick();
  } else if (name === "w" && !event.shiftKey && tabs.tabs.length > 1) {
    event.preventDefault();
    tabs.close(tabs.activeId);
  }
}

const flush = () => {
  for (const id of tabs.opened) useDataBrowser(id, props.windowId).stop();
};
onMounted(() => {
  // the remembered tabs and tool choices are settings; an extra Data window has no other reason to load them
  useSettings().start();
  void tabs.start();
  window.addEventListener("keydown", key, true);
  window.addEventListener("beforeunload", flush);
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", key, true);
  window.removeEventListener("beforeunload", flush);
  flush();
});

function split(event: Event) {
  leftWidth.value = Math.round(((event.currentTarget as HTMLElement).closest(".d-root")?.querySelector(".dt-bodies")?.clientWidth ?? 960) / 2);
  if (two.value) tabs.endSplit();
  else tabs.showBeside(tabs.activeId);
}
</script>

<template>
  <div ref="root" class="d-root" style="flex-direction: column">
    <DataTabStrip ref="strip" :host="windowId" @split="split" />
    <div class="d-row d-grow" style="align-items: stretch; gap: 0">
      <div :style="{ width: `${sidebarWidth}px`, flex: 'none' }">
        <DataTabScope v-for="t in shown" :id="t.id" :key="t.id" :host="windowId">
          <DataSidebar v-show="t.id === tabs.activeId" />
        </DataTabScope>
      </div>
      <DSplitter v-model:size="sidebarWidth" axis="x" :min="220" :max="420" />
      <div class="d-row d-grow dt-bodies" style="align-items: stretch; gap: 0">
        <template v-for="t in shown" :key="t.id">
          <div
            v-show="tabs.visible.includes(t.id)"
            class="d-col"
            :class="[two && tabs.split?.left === t.id ? 'dt-left' : 'd-grow', { 'dt-pane': two, 'dt-current': two && t.id === tabs.activeId }]"
            :style="two ? { order: tabs.split?.left === t.id ? 1 : 3, ...(tabs.split?.left === t.id ? { width: `${leftWidth}px` } : {}) } : {}"
            @pointerdown.capture="two && tabs.activate(t.id)"
            @focusin="two && tabs.activate(t.id)"
          >
            <DataTabScope :id="t.id" :host="windowId"><DataTabBody :shown="tabs.visible.includes(t.id)" /></DataTabScope>
          </div>
        </template>
        <DSplitter v-if="two" v-model:size="leftWidth" axis="x" :min="300" :max="1600" style="order: 2" />
      </div>
    </div>
  </div>
</template>

<style>
.dt-pane.dt-left {
  flex: 0 1 auto;
}
/* half the width: bars wrap instead of drawing over each other */
.dt-pane .d-bar {
  flex-wrap: wrap;
}
.dt-pane .d-segmented button {
  min-width: 0 !important;
}
.dt-pane {
  flex-basis: 0;
  min-width: 260px;
  border-top: 2px solid transparent;
}
/* which of the two the sidebar belongs to */
.dt-pane.dt-current {
  border-top-color: var(--d-accent);
}
</style>
