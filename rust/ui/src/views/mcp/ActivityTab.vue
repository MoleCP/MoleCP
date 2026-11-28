<script setup lang="ts">
// Main tab "Activity" (ADR 0040): the MCP activity log on its own – shown in the tab bar while MCP access and
// "Record activity" are on – and in its own window (`#/activity`, App.vue). The data flow, list and filters are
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
