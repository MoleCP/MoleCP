<script setup lang="ts">
// Settings → Connections: segmented "Connections | SSH Export" (ADR 0021, 0033).
import { computed } from "vue";
import type { ServersSection } from "../lib/api";
import { useSettings } from "../stores/settings";
import Segmented from "../components/ui/Segmented.vue";
import ExportSection from "./ExportSection.vue";
import ConnectionsEditor from "./ConnectionsEditor.vue";

const st = useSettings();
const section = computed<ServersSection>({
  get: () => st.ui("serversSection") ?? "servers",
  set: (v) => st.setUi("serversSection", v),
});
const options: { value: ServersSection; label: string }[] = [
  { value: "servers", label: "Connections" },
  { value: "export", label: "SSH Export" },
];
</script>

<template>
  <div class="servers">
    <div class="head row">
      <Segmented v-model="section" :options="options" />
      <span class="muted">{{
        section === "servers"
          ? "Your team's connections and your own – each with the modules you use (terminal, files, databases, MCP …)."
          : "Optional: writes the servers ticked here to your own ssh config, so “ssh <name>” works in your terminal, IDE or database tool. The app itself does not need it."
      }}</span>
    </div>
    <div class="divider" />
    <ConnectionsEditor v-if="section === 'servers'" />
    <ExportSection v-else />
  </div>
</template>

<style scoped>
.servers { display: flex; flex-direction: column; height: 100%; min-height: 0; }
.servers > :last-child { flex: 1; min-height: 0; }
.head { padding: 9px 12px; gap: 12px; }
</style>
