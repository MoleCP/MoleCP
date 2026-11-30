<script setup lang="ts">
// Main tab "Activity" (ADR 0040): the MCP activity on its own – shown in the tab bar while MCP access is on (live
// without log files, addendum 2026-11-30) – and in its own window (`#/activity`, App.vue). The data flow, list and filters are
// McpActivity.
import { onMounted } from "vue";
import { useSettings } from "../../stores/settings";
import { useMcpActivity } from "../../stores/mcpActivity";
import McpActivity from "./McpActivity.vue";
import "../../components/data/data.css";

/** In its own window (`#/activity`) – no "open in a window" button there. */
const props = defineProps<{ standalone?: boolean }>();
const act = useMcpActivity();
onMounted(() => {
  if (props.standalone) useSettings().start(); // the window has no MainView that loads the settings
});
</script>

<template>
  <div class="d-root" style="flex-direction: column">
    <McpActivity :standalone="standalone" />
    <div v-if="act.error" class="d-float d-toast" @click="act.error = null">{{ act.error }}</div>
  </div>
</template>
