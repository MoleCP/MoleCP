<script setup lang="ts">
// MCP tab (only while MCP is enabled): what AI assistants know about the databases – the glossary the team
// maintains and the data catalog the app collected per server (transparency: exactly what find_data searches),
// remote MCP servers and file sources. The activity log has its own main tab (ActivityTab, ADR 0040).
import { useMcpCatalog } from "../../stores/mcpCatalog";
import CatalogBrowser from "./CatalogBrowser.vue";
import DatabaseLoginSheet from "./DatabaseLoginSheet.vue";
import GlossaryView from "./GlossaryView.vue";
import RemoteServers from "./RemoteServers.vue";
import FileSources from "./FileSources.vue";
import "../../components/data/data.css";

const catalog = useMcpCatalog();
</script>

<template>
  <div class="d-root" style="flex-direction: column">
    <div class="d-row" style="padding: 10px; gap: 12px; border-bottom: 1px solid var(--d-line); flex: none">
      <span class="d-segmented">
        <button :class="{ 'd-active': catalog.section === 'glossary' }" @click="catalog.section = 'glossary'">Glossary</button>
        <button :class="{ 'd-active': catalog.section === 'catalog' }" @click="catalog.section = 'catalog'">Data Catalog</button>
        <button :class="{ 'd-active': catalog.section === 'remote' }" @click="catalog.section = 'remote'">Remote Servers</button>
        <button :class="{ 'd-active': catalog.section === 'files' }" @click="catalog.section = 'files'">File Sources</button>
      </span>
      <span class="d-muted" style="line-height: 1.35">
        {{
          catalog.section === "glossary"
            ? "Business terms for AI assistants (Claude, Cursor via MCP): what each term means and where its data lives."
            : catalog.section === "catalog"
              ? "What AI assistants (MCP) know about your servers – collected automatically with your database login: names, types, comments and row estimates, never table contents."
              : catalog.section === "remote"
                ? "Remote MCP servers of your connections: MoleCP passes their tools on to your AI assistant – only reviewed tools, and read-only by default."
                : "Folders AI assistants may read once you allow access: SFTP/SCP folders of your connections and local folders. Stored here: paths, sizes, times, checksums and AI summaries – never file contents."
        }}
      </span>
    </div>
    <GlossaryView v-if="catalog.section === 'glossary'" />
    <CatalogBrowser v-else-if="catalog.section === 'catalog'" />
    <RemoteServers v-else-if="catalog.section === 'remote'" />
    <FileSources v-else />
    <DatabaseLoginSheet />
    <div v-if="catalog.error" class="d-float d-toast" @click="catalog.error = null">{{ catalog.error }}</div>
  </div>
</template>
