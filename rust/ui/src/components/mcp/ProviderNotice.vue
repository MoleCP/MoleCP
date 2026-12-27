<script setup lang="ts">
// Where the data goes that an assistant reads (AI Assistants → Access, setup) – shown before AI access is switched on
// too: that is when people decide. MoleCP cannot know which model an assistant uses, so it names both cases.
import Icon from "../ui/Icon.vue";
</script>

<template>
  <div class="provider" role="note">
    <Icon name="cloud" :size="16" class="orange" />
    <div class="col">
      <b>What an assistant reads goes to its AI provider</b>
      <span>Rows, log lines, files and API answers leave this computer – unless the assistant uses a model that runs here.
        Read-only protects your data from changes, not from being passed on.</span>
      <span class="muted small">Share only what a task needs: exclude tables and columns, switch AI access off for a module, and use
        database and SSH users with few rights. Whether the provider may keep the data or train with it depends on your contract.</span>
      <slot />
    </div>
  </div>
</template>

<style scoped>
.provider {
  display: flex; align-items: flex-start; gap: 9px; width: 100%; max-width: 560px; padding: 9px 11px; border-radius: 8px;
  border: 0.5px solid color-mix(in srgb, var(--orange) 45%, transparent); background: color-mix(in srgb, var(--orange) 10%, transparent);
}
.provider > .icon { flex: none; margin-top: 1px; }
.col { gap: 4px; min-width: 0; align-items: flex-start; }
</style>
