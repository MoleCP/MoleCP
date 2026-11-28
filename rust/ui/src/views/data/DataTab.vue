<script setup lang="ts">
// Data tab of the main window (no props): the engine remembers its server and query tab (windowId "main").
import DataView from "../../components/data/DataView.vue";
</script>

<template>
  <DataView window-id="main" />
</template>
