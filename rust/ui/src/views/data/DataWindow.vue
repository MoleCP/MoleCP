<script setup lang="ts">
// Extra Data window (route `#/data/<windowId>`): own server, table, pane, filter and results; query tabs and
// hidden columns are shared with every other Data window (DataStore). The engine sets the window title.
import { computed } from "vue";
import DataView from "../../components/data/DataView.vue";

const props = defineProps<{ windowId?: string }>();
const id = computed(() => props.windowId || decodeURIComponent(window.location.hash.replace(/^#\/data\/?/, "").split(/[/?]/)[0] ?? "") || "window");
</script>

<template>
  <div style="height: 100vh">
    <DataView :key="id" :window-id="id" />
  </div>
</template>
