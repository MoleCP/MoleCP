<script setup lang="ts">
// Dev-only harness: Data page, AI Assistants → Sources or an extra Data window (#/data/<id>) on the mock – for layout/perf checks.
import { ref } from "vue";
import DataTab from "./DataTab.vue";
import DataWindow from "./DataWindow.vue";
import SourcesPage from "../mcp/SourcesPage.vue";

const isWindow = window.location.hash.startsWith("#/data/");
const tab = ref<"data" | "mcp">(window.location.hash === "#mcp" ? "mcp" : "data");
</script>

<template>
  <DataWindow v-if="isWindow" />
  <div v-else style="height: 100%; display: flex; flex-direction: column">
    <div style="display: flex; gap: 8px; padding: 6px 10px; font: 12px -apple-system, sans-serif; border-bottom: 1px solid #8884">
      <b>Harness</b>
      <a href="#data" @click="tab = 'data'">Data</a>
      <a href="#mcp" @click="tab = 'mcp'">Sources</a>
    </div>
    <div style="flex: 1; min-height: 0">
      <DataTab v-if="tab === 'data'" />
      <SourcesPage v-else />
    </div>
  </div>
</template>
