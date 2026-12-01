<script setup lang="ts">
// Data tab of the main window: the database browser (windowId "main" – the engine remembers its server and query tab)
// and, while MCP is on, what AI assistants know about the databases – the team's glossary and the data catalog the app
// collected (ADR 0045: content, so it sits next to the data; the MCP configuration is in Settings → MCP).
// The browser stays mounted while another section shows (its tunnel state, query tabs and scroll positions survive).
import { computed, defineAsyncComponent } from "vue";
import type { DataSection } from "../../lib/api";
import { useSettings } from "../../stores/settings";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import DataView from "../../components/data/DataView.vue";
import DIcon from "../../components/data/DIcon.vue";
import { vDtip } from "../../components/data/tooltip";
import "../../components/data/data.css";
const GlossaryView = defineAsyncComponent(() => import("../mcp/GlossaryView.vue"));
const CatalogBrowser = defineAsyncComponent(() => import("../mcp/CatalogBrowser.vue"));
const DatabaseLoginSheet = defineAsyncComponent(() => import("../mcp/DatabaseLoginSheet.vue"));

const st = useSettings();
const catalog = useMcpCatalog();
const mcpEnabled = computed(() => st.settings?.mcpEnabled ?? false);
const SECTIONS: DataSection[] = ["databases", "glossary", "catalog"];
const section = computed<DataSection>(() => {
  const s = st.ui("dataSection");
  if (!s || !SECTIONS.includes(s) || !mcpEnabled.value) return "databases";
  return s;
});
function select(s: DataSection) {
  st.setUi("dataSection", s);
}
const sections: { id: DataSection; title: string; icon: "cylinder" | "book" | "table"; tip: string }[] = [
  { id: "databases", title: "Databases", icon: "cylinder", tip: "Browse tables and run read-only queries" },
  { id: "glossary", title: "Glossary", icon: "book", tip: "Business terms for AI assistants: what a term means and where its data lives" },
  { id: "catalog", title: "Data Catalog", icon: "table", tip: "What AI assistants know about your databases – names, types, comments, row estimates; never contents" },
];
</script>

<template>
  <div class="data-tab">
    <div v-if="mcpEnabled" class="d-row sections">
      <span class="d-segmented">
        <button
          v-for="s in sections"
          :key="s.id"
          v-dtip="s.tip"
          :class="{ 'd-active': section === s.id }"
          @click="select(s.id)"
        >
          <DIcon :name="s.icon" :size="12" />{{ s.title }}
        </button>
      </span>
      <span v-if="section !== 'databases'" class="d-muted d-caption d-ellipsis">
        {{
          section === "glossary"
            ? "Business terms for AI assistants (Claude, Grok Build via MCP): what each term means and where its data lives."
            : "Collected automatically with your database login: names, types, comments and row estimates – never table contents."
        }}
      </span>
    </div>
    <div v-show="section === 'databases'" class="body"><DataView window-id="main" /></div>
    <div v-if="section !== 'databases'" class="body d-root" style="flex-direction: column">
      <GlossaryView v-if="section === 'glossary'" />
      <CatalogBrowser v-else />
      <DatabaseLoginSheet />
      <div v-if="catalog.error" class="d-float d-toast" @click="catalog.error = null">{{ catalog.error }}</div>
    </div>
  </div>
</template>

<style scoped>
.data-tab { display: flex; flex-direction: column; height: 100%; min-height: 0; }
.sections { gap: 12px; padding: 6px 10px; border-bottom: 1px solid var(--d-line); flex: none; background: var(--d-bg); }
.sections .d-segmented button { display: inline-flex; align-items: center; gap: 5px; }
.body { flex: 1; min-height: 0; display: flex; }
.body > :deep(*) { flex: 1; min-width: 0; }
</style>
