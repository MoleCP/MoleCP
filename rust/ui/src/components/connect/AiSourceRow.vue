<script setup lang="ts">
// One log / file source AI assistants may read (ADR 0066): a module row like a module tunnel – state, ☆ and
// Access / End Access. The same access as AI Assistants → Sources: logs in now, no approval dialog when an assistant
// reads it later.
import { computed } from "vue";
import { api, type AiSourceView, type ServerView } from "../../lib/api";
import { aiDot, aiIcon, aiSourceLabel, aiStateText } from "../../lib/aiRows";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import FavoriteMenu from "./FavoriteMenu.vue";

const props = defineProps<{ server: ServerView; source: AiSourceView; nested?: boolean }>();
const emit = defineEmits<{ newGroup: [entry: string] }>();
const o = useOverview();
const a = computed(() => props.source);
const target = computed(() => a.value.target || (a.value.kind === "files" ? "login folder" : ""));
const second = computed(() => (a.value.state === "busy" || (a.value.state === "on" && a.value.message) ? aiStateText(a.value) : null));
const accessTip = computed(() =>
  a.value.kind === "logs"
    ? "Let AI assistants read this log – logs in now, no approval dialog later"
    : "Let AI assistants read these files – logs in now, no approval dialog later",
);
</script>

<template>
  <div class="mod" :class="{ nested }">
    <span class="dot" :class="aiDot(a)" />
    <Icon :name="aiIcon(a.kind)" :size="14" class="muted" />
    <div class="col grow info">
      <span class="ellipsis">{{ aiSourceLabel(a) }} <span v-if="target" class="muted small">→ {{ target }}</span></span>
      <span v-if="second" class="small muted selectable ellipsis">{{ second }}</span>
    </div>
    <span class="aifld"><span class="ai-pill" :class="a.state" v-tip="aiStateText(a)">AI</span></span>
    <FavoriteMenu :server="server" :entry="a.entry" @new-group="emit('newGroup', $event)" />
    <span class="icon-btn invisible" />
    <span class="icon-btn invisible" />
    <span class="icon-btn invisible" />
    <div class="action">
      <button v-if="a.state === 'on'" class="btn" v-tip="'AI assistants can no longer read it'" @click="o.run(() => api.aiEndAccess([a.id]))">End Access</button>
      <button
        v-else
        class="btn"
        :disabled="a.state === 'busy' || !!o.blocker"
        v-tip="accessTip"
        @click="o.run(() => api.aiAccess([a.id]), 'AI access failed')"
      >{{ a.state === "busy" ? "Access…" : "Access" }}</button>
    </div>
  </div>
</template>

<style scoped>
.mod { display: flex; align-items: center; gap: 8px; padding: 2px 0 4px 20px; min-width: 0; }
.mod.nested { padding-left: 40px; }
.info { gap: 1px; overflow: hidden; }
.aifld { width: 84px; display: flex; justify-content: flex-end; flex: none; }
.action { width: 92px; display: flex; justify-content: center; flex: none; }
</style>
