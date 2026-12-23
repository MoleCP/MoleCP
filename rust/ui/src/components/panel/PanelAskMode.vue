<script setup lang="ts">
// "AI: ask once" with three icons (ADR 0076): how often AI assistants ask – one click in the menu bar.
import { computed } from "vue";
import type { AskMode } from "../../lib/api";
import { ASK_MODES } from "../../lib/askMode";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";

const o = useOverview();
const st = useSettings();
const mode = computed<AskMode>(() => o.data?.aiAskMode ?? "once");
const current = computed(() => ASK_MODES.find((m) => m.mode === mode.value));
</script>

<template>
  <div class="ask row">
    <Icon name="sparkles" :size="13" class="accent" />
    <span class="ellipsis">AI: {{ current?.short }}</span>
    <span class="spacer" />
    <span class="seg" role="radiogroup" aria-label="How often AI assistants ask">
      <button
        v-for="m in ASK_MODES"
        :key="m.mode"
        type="button"
        role="radio"
        :aria-checked="m.mode === mode"
        :aria-label="m.title"
        :class="{ on: m.mode === mode }"
        v-tip="[{ title: m.title }, { text: m.detail }]"
        @click="st.patch({ aiAskMode: m.mode })"
      ><Icon :name="m.icon" :size="15" /></button>
    </span>
  </div>
</template>

<style scoped>
.ask { padding: 6px 14px; gap: 7px; font-size: 12.5px; }
.accent { color: var(--accent); }
.seg { display: inline-flex; flex: none; background: rgba(128, 128, 128, 0.2); border-radius: 6px; padding: 1px; }
.seg button { display: inline-flex; align-items: center; justify-content: center; width: 32px; height: 22px; padding: 0; border: none; border-radius: 5px; background: none; color: var(--muted); }
.seg button.on { background: var(--button); color: var(--accent); box-shadow: 0 0.5px 2px rgba(0, 0, 0, 0.2); }
</style>
