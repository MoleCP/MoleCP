<script setup lang="ts">
// Settings → MCP (ADR 0045): the MCP settings themselves, the remote MCP servers of the connections and the file
// sources – configuration, so it lives in the Settings window. Glossary and Data Catalog are content and live in the
// Data tab; the activity is a main tab of its own (ADR 0040).
import { computed } from "vue";
import type { McpSettingsSection } from "../../lib/api";
import { useSettings } from "../../stores/settings";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import McpPane from "../../components/settings/McpPane.vue";
import Segmented from "../../components/ui/Segmented.vue";
import RemoteServers from "./RemoteServers.vue";
import ApiModules from "./ApiModules.vue";
import FileSources from "./FileSources.vue";
import "../../components/data/data.css";

const st = useSettings();
const catalog = useMcpCatalog();
const SECTIONS: McpSettingsSection[] = ["general", "remote", "apis", "files"];
const section = computed<McpSettingsSection>({
  // settings of builds before 2026-11-30 may hold another value under this key
  get: () => {
    const s = st.ui("mcpSection");
    return s && SECTIONS.includes(s) ? s : "general";
  },
  set: (v) => st.setUi("mcpSection", v),
});
const options: { value: McpSettingsSection; label: string }[] = [
  { value: "general", label: "General" },
  { value: "remote", label: "Remote Servers" },
  { value: "apis", label: "APIs" },
  { value: "files", label: "File Sources" },
];
const off = computed(() => !st.settings?.mcpEnabled);
</script>

<template>
  <div class="mcp-settings">
    <div class="head row">
      <Segmented v-model="section" :options="options" />
      <span class="muted">{{
        section === "general"
          ? "What AI assistants (Claude, Grok Build) may do through MoleCP."
          : section === "remote"
            ? "Remote MCP servers of your connections: MoleCP passes their tools on to your AI assistant – only reviewed tools, and read-only by default."
            : section === "apis"
              ? "REST APIs of your connections: AI assistants see only the operations you reviewed – read-only by default; excluded operations stay invisible and are refused."
            : "Folders AI assistants may read once you allow access. Stored here: paths, sizes, times, checksums and AI summaries – never file contents."
      }}</span>
    </div>
    <div class="divider" />
    <div v-if="section === 'general'" class="page scroll"><McpPane @section="section = $event" /></div>
    <div v-else class="d-root" :class="{ dim: off }" style="flex-direction: column">
      <RemoteServers v-if="section === 'remote'" />
      <ApiModules v-else-if="section === 'apis'" />
      <FileSources v-else />
      <div v-if="catalog.error" class="d-float d-toast" @click="catalog.error = null">{{ catalog.error }}</div>
    </div>
  </div>
</template>

<style scoped>
.mcp-settings { display: flex; flex-direction: column; height: 100%; min-height: 0; }
.mcp-settings > :last-child { flex: 1; min-height: 0; }
.head { padding: 9px 12px; gap: 12px; flex: none; }
.page { padding: 20px 24px; display: flex; flex-direction: column; gap: 14px; }
.dim { opacity: 0.6; }
</style>
