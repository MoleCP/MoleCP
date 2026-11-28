<script setup lang="ts">
// Engine alerts (failed logins with a hint, dropped tunnels, …) in the corner of the window.
import { useOverview } from "../stores/overview";
import Icon from "./ui/Icon.vue";
const o = useOverview();
</script>

<template>
  <div class="toasts">
    <div v-for="t in o.toasts" :key="t.id" class="toast">
      <Icon name="warning" class="orange" />
      <div class="col grow">
        <strong>{{ t.title }}</strong>
        <span class="selectable msg">{{ t.message }}</span>
      </div>
      <button class="icon-btn grey" @click="o.dismissToast(t.id)" v-tip="'Dismiss'"><Icon name="x" /></button>
    </div>
  </div>
</template>

<style scoped>
.toasts { position: fixed; right: 12px; bottom: 40px; z-index: 800; display: flex; flex-direction: column; gap: 8px; width: 360px; max-width: calc(100vw - 24px); }
.toast { display: flex; gap: 8px; align-items: flex-start; padding: 10px; border-radius: 8px; background: var(--pane); box-shadow: var(--shadow); }
.msg { white-space: pre-line; font-size: 12px; }
</style>
