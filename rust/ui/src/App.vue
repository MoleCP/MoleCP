<script setup lang="ts">
import { computed, defineAsyncComponent } from "vue";
import { route } from "./lib/route";
import ContextMenuHost from "./components/ui/ContextMenuHost.vue";

// One bundle for all windows; each window only loads its own view.
const MainView = defineAsyncComponent(() => import("./views/MainView.vue"));
const PanelView = defineAsyncComponent(() => import("./views/PanelView.vue"));
const SettingsView = defineAsyncComponent(() => import("./views/SettingsView.vue"));
const BrowserView = defineAsyncComponent(() => import("./views/BrowserView.vue"));
const DialogView = defineAsyncComponent(() => import("./views/DialogView.vue"));
const DataWindow = defineAsyncComponent(() => import("./views/data/DataWindow.vue"));
const ActivityTab = defineAsyncComponent(() => import("./views/mcp/ActivityTab.vue"));
const SetupView = defineAsyncComponent(() => import("./views/SetupView.vue"));
const UpdateView = defineAsyncComponent(() => import("./views/UpdateView.vue"));
const PageWindow = defineAsyncComponent(() => import("./views/PageWindow.vue"));

const r = computed(() => route.value);
</script>

<template>
  <PanelView v-if="r.name === 'panel'" />
  <SettingsView v-else-if="r.name === 'settings'" :tab="r.tab" />
  <BrowserView v-else-if="r.name === 'browser'" :key="`${r.server}/${r.sftp}`" :server="r.server" :sftp="r.sftp" />
  <DialogView v-else-if="r.name === 'dialog'" :key="r.id" :id="r.id" />
  <div v-else-if="r.name === 'data'" class="data-window-root"><DataWindow :key="r.windowId" /></div>
  <div v-else-if="r.name === 'activity'" class="data-window-root"><ActivityTab standalone /></div>
  <PageWindow v-else-if="r.name === 'page'" :key="r.page" :page="r.page" />
  <SetupView v-else-if="r.name === 'setup'" />
  <UpdateView v-else-if="r.name === 'update'" />
  <MainView v-else :tab="r.tab" :section="r.section" :pin="r.pin" />
  <ContextMenuHost />
</template>

<style>
.data-window-root { height: 100vh; min-height: 0; display: flex; flex-direction: column; }
</style>
