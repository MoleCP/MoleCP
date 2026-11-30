<script setup lang="ts">
import { useBrowser } from "./browserKey";
import DIcon from "./DIcon.vue";

// Data pages and the Query tab of a remote MCP server both run through its query tool (ADR 0036): without one
// confirmed for read they can only fail – one message for both panes, with the way out (Tools pane)
defineProps<{ pane: "data" | "query" }>();
const browser = useBrowser();
</script>

<template>
  <div class="d-empty">
    <DIcon name="wrench" :size="34" />
    <h3>No query tool confirmed for reading</h3>
    <p>
      {{ pane === "data" ? "Rows of a table are read" : "SELECT queries run" }} through a tool like “query” with one SQL
      argument.
      <template v-if="browser.server?.mcp?.pending">
        {{ browser.server.mcp.pending }} {{ browser.server.mcp.pending === 1 ? "tool waits" : "tools wait" }} for the review – confirm the query tool for read in the Tools pane.
      </template>
      <template v-else>{{ browser.server?.title }} has none – call its tools directly in the Tools pane.</template>
      <template v-if="pane === 'data'"> Structure works without it.</template>
    </p>
    <button class="d-btn d-primary" style="margin-top: 6px" @click="browser.setPane('tools')"><DIcon name="wrench" /> Open Tools</button>
  </div>
</template>
