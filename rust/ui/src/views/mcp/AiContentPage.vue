<script setup lang="ts">
// AI Assistants → Glossary / Data Catalog (ADR 0061; before: sections of the Data tab, ADR 0045): what AI assistants
// know about the databases – the team's glossary and the data catalog the app collected.
import { defineAsyncComponent } from "vue";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import PageHeader from "../../components/ui/PageHeader.vue";
import "../../components/data/data.css";
const GlossaryView = defineAsyncComponent(() => import("./GlossaryView.vue"));
const CatalogBrowser = defineAsyncComponent(() => import("./CatalogBrowser.vue"));
const DatabaseLoginSheet = defineAsyncComponent(() => import("./DatabaseLoginSheet.vue"));

defineProps<{ section: "glossary" | "catalog" }>();
const catalog = useMcpCatalog();
</script>

<template>
  <div class="ai-content">
    <PageHeader
      v-if="section === 'glossary'"
      title="Glossary"
      description="Business terms for AI assistants (Claude, Grok Build via MCP): what each term means and where its data lives."
    />
    <PageHeader
      v-else
      title="Data Catalog"
      description="Collected automatically with your database login: names, types, comments and row estimates – never table contents."
    />
    <div class="body d-root" style="flex-direction: column">
      <GlossaryView v-if="section === 'glossary'" />
      <CatalogBrowser v-else />
      <DatabaseLoginSheet />
      <div v-if="catalog.error" class="d-float d-toast" @click="catalog.error = null">{{ catalog.error }}</div>
    </div>
  </div>
</template>

<style scoped>
.ai-content { display: flex; flex-direction: column; height: 100%; min-height: 0; }
.body { flex: 1; min-height: 0; display: flex; }
.body > :deep(*) { flex: 1; min-width: 0; }
</style>
