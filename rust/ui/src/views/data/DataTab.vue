<script setup lang="ts">
// Data page of the main window: the database browser (windowId "main" – the engine remembers its server and query
// tab). Glossary and Data Catalog are pages of their own under AI Assistants since ADR 0061 (`AiContentPage.vue`).
import DataView from "../../components/data/DataView.vue";
import "../../components/data/data.css";
</script>

<template>
  <div class="data-tab"><DataView window-id="main" /></div>
</template>

<style scoped>
.data-tab { display: flex; height: 100%; min-height: 0; }
.data-tab > :deep(*) { flex: 1; min-width: 0; }
</style>
