<script setup lang="ts">
// One sidebar page without the sidebar (ADR 0061): the main window shows it next to the sidebar, a page window
// (`#/page/<page>`, right click on a sidebar entry → Open in New Window) on its own. The Data page is not here – the
// main window keeps it mounted, and it has its own Data windows.
import { defineAsyncComponent } from "vue";
import type { MainPage } from "../../lib/api";
import PageHeader from "../ui/PageHeader.vue";
import ConnectTab from "../../views/ConnectTab.vue";
// Pages with CodeMirror or big views load on first use, not with the window.
const ActivityTab = defineAsyncComponent(() => import("../../views/mcp/ActivityTab.vue"));
const MonitorTab = defineAsyncComponent(() => import("../../views/MonitorTab.vue"));
const AiContentPage = defineAsyncComponent(() => import("../../views/mcp/AiContentPage.vue"));
const SourcesPage = defineAsyncComponent(() => import("../../views/mcp/SourcesPage.vue"));
const McpPane = defineAsyncComponent(() => import("../settings/McpPane.vue"));
const ConnectionsEditor = defineAsyncComponent(() => import("../../views/ConnectionsEditor.vue"));
const ExportSection = defineAsyncComponent(() => import("../../views/ExportSection.vue"));
const RequirementsPane = defineAsyncComponent(() => import("../settings/RequirementsPane.vue"));

defineProps<{ page: MainPage }>();
const emit = defineEmits<{ openServers: [] }>();
</script>

<template>
  <ConnectTab v-if="page === 'connect'" @open-servers="emit('openServers')" />
  <MonitorTab v-else-if="page === 'monitor'" />
  <ActivityTab v-else-if="page === 'activity'" />
  <AiContentPage v-else-if="page === 'glossary' || page === 'catalog'" :section="page" />
  <SourcesPage v-else-if="page === 'sources'" />
  <div v-else-if="page === 'access'" class="page-col">
    <PageHeader title="Access" description="What AI assistants (Claude, Codex, Copilot, …) may do through MoleCP, and where they are set up." />
    <div class="page scroll"><McpPane /></div>
  </div>
  <div v-else-if="page === 'connections'" class="page-col">
    <PageHeader title="Connections" description="Your team's connections and your own – each with the modules you use (terminal, files, databases, MCP …)." />
    <ConnectionsEditor />
  </div>
  <div v-else-if="page === 'export'" class="page-col">
    <PageHeader
      title="SSH Export"
      description="Optional: writes the connections ticked here to your own ssh config, so “ssh <name>” works in your terminal, IDE or database tool. The app itself does not need it."
    />
    <ExportSection />
  </div>
  <div v-else-if="page === 'requirements'" class="page-col">
    <PageHeader title="Requirements" description="Tools from outside the app your connections need – each with the command to install it." />
    <div class="page scroll"><RequirementsPane /></div>
  </div>
</template>

<style scoped>
.page-col { display: flex; flex-direction: column; min-height: 0; }
.page-col > :last-child { flex: 1; min-height: 0; }
.page { padding: 20px 24px; display: flex; flex-direction: column; gap: 14px; }
</style>
