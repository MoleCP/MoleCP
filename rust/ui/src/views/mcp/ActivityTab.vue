<script setup lang="ts">
// Main tab "Activity" (ADR 0040): the MCP activity on its own – shown in the tab bar while MCP access is on (live
// without log files, addendum 2026-11-30) – and in its own window (`#/activity`, App.vue). The data flow, list and filters are
// McpActivity.
import { onMounted, watch } from "vue";
import { useSettings } from "../../stores/settings";
import { useMcpActivity } from "../../stores/mcpActivity";
import { setWindowPage } from "../../stores/navigation";
import { useOverview } from "../../stores/overview";
import Icon from "../../components/ui/Icon.vue";
import McpActivity from "./McpActivity.vue";
import "../../components/data/data.css";

/** In its own window (`#/activity`) – no "open in a window" button there. */
const props = defineProps<{ standalone?: boolean }>();
const act = useMcpActivity();
// jumps to other pages open them in the main window
if (props.standalone) setWindowPage("activity");
onMounted(() => {
  if (!props.standalone) return;
  // the window has no MainView that loads them (blocked connections come from the overview)
  useSettings().start();
  useOverview().start();
});
/** The note goes by itself; an error stays until it is clicked away. */
let timer: number | undefined;
watch(
  () => act.notice,
  (n) => {
    window.clearTimeout(timer);
    if (n) timer = window.setTimeout(() => (act.notice = null), 8000);
  },
);
function undo() {
  act.notice?.undo?.();
  act.notice = null;
}
</script>

<template>
  <div class="d-root" style="flex-direction: column">
    <McpActivity :standalone="standalone" />
    <div v-if="act.error" class="d-float d-toast" @click="act.error = null">{{ act.error }}</div>
    <div v-else-if="act.notice" class="d-float d-toast d-toast-ok" role="status">
      <Icon name="check" :size="13" /><span>{{ act.notice.text }}</span>
      <button v-if="act.notice.undo" class="d-link" @click="undo">Undo</button>
    </div>
  </div>
</template>
