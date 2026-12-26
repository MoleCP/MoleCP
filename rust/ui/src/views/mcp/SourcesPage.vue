<script setup lang="ts">
// AI Assistants → Sources (ADR 0061; before: Settings → MCP, ADR 0045): what AI assistants may reach besides the
// databases – the remote MCP servers, the APIs and the file sources of the connections, each reviewed once. The MCP
// settings themselves are the Access page.
import { computed } from "vue";
import type { SourcesSection } from "../../lib/api";
import { useSettings } from "../../stores/settings";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import Segmented from "../../components/ui/Segmented.vue";
import RemoteServers from "./RemoteServers.vue";
import ReviewQueue from "./ReviewQueue.vue";
import ApiModules from "./ApiModules.vue";
import FileSources from "./FileSources.vue";
import LogSources from "./LogSources.vue";
import "../../components/data/data.css";

const st = useSettings();
const catalog = useMcpCatalog();
const SECTIONS: SourcesSection[] = ["review", "remote", "apis", "files", "logs"];
const section = computed<SourcesSection>({
  // settings of builds before ADR 0061 may hold "general" (the former MCP settings section) under this key
  get: () => {
    const s = st.ui("mcpSection");
    return s && SECTIONS.includes(s) ? s : "remote";
  },
  set: (v) => st.setUi("mcpSection", v),
});
// the sections with reviews waiting carry their count (the same numbers as the sidebar badge); "To Review" collects
// them in one list and shows only while something waits – or while it is the open section (no jump after Confirm)
const waiting = computed(() => (st.status ? st.status.reviews.remote + st.status.reviews.apis + st.status.reviews.data : 0));
const options = computed<{ value: SourcesSection; label: string; count?: number }[]>(() => [
  ...(waiting.value || section.value === "review" ? [{ value: "review" as const, label: "To Review", count: waiting.value }] : []),
  { value: "remote", label: "Remote Servers", count: st.status?.reviews.remote },
  { value: "apis", label: "APIs", count: st.status?.reviews.apis },
  { value: "files", label: "File Sources" },
  { value: "logs", label: "Logs" },
]);
const off = computed(() => !st.settings?.mcpEnabled);
</script>

<template>
  <div class="sources">
    <div class="head row">
      <h1>Sources</h1>
      <Segmented v-model="section" :options="options" />
      <span class="muted ellipsis">{{
        section === "review"
          ? "New and changed tools, API operations and database columns of the sources you use – nothing is offered to AI assistants before you review it."
          : section === "remote"
          ? "Remote MCP servers of your connections: MoleCP passes their tools on to your AI assistant – only reviewed tools, and read-only by default."
          : section === "apis"
            ? "REST APIs of your connections: AI assistants see only the operations you reviewed – read-only by default; excluded operations stay invisible and are refused."
            : section === "files"
              ? "Folders AI assistants may read once you allow access. Stored here: paths, sizes, times, checksums and AI summaries – never file contents."
              : "Server logs AI assistants may evaluate once you allow access – filtered and counted on the server where possible. Stored here: fields and files – never log lines."
      }}</span>
    </div>
    <div class="d-root" :class="{ dim: off }" style="flex-direction: column">
      <ReviewQueue v-if="section === 'review'" />
      <RemoteServers v-else-if="section === 'remote'" />
      <ApiModules v-else-if="section === 'apis'" />
      <FileSources v-else-if="section === 'files'" />
      <LogSources v-else />
      <div v-if="catalog.error" class="d-float d-toast" @click="catalog.error = null">{{ catalog.error }}</div>
    </div>
  </div>
</template>

<style scoped>
.sources { display: flex; flex-direction: column; height: 100%; min-height: 0; }
.sources > :last-child { flex: 1; min-height: 0; }
.head { padding: 0 14px; height: 40px; gap: 12px; flex: none; border-bottom: 0.5px solid var(--line-strong); }
h1 { margin: 0; font-size: 14px; font-weight: 600; }
.dim { opacity: 0.6; }
</style>
