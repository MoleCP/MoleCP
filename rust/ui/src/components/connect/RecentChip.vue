<script setup lang="ts">
// A module that was up before and is not now: one click brings exactly that part back (the panel's "Recent", ADR 0071).
import { computed } from "vue";
import { api } from "../../lib/api";
import { agoText } from "../../lib/format";
import type { RecentRow } from "../../lib/recent";
import { forwardIcon } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";

const props = defineProps<{ row: RecentRow }>();
const o = useOverview();
const mount = computed(() => props.row.key.endsWith(":mount"));
const forward = computed(() => props.row.server.forwards[0]);
const label = computed(() => (mount.value ? "mount" : (forward.value?.label ?? "")));
const icon = computed(() => (mount.value || !forward.value ? "drive" : forwardIcon(forward.value)));
const blocked = computed(() => (mount.value ? o.mountBlocker : null) ?? o.blocker);
const tip = computed(() => blocked.value ?? `${mount.value ? "Mount" : "Connect"} – last connected ${agoText(props.row.use.at, Date.now())}`);
const start = () => void o.run(() => (mount.value ? api.mount(props.row.server.id) : api.connect(props.row.key)));
</script>

<template>
  <button class="rchip" :disabled="!!blocked" v-tip="tip" @click="start">
    <Icon :name="icon" :size="11" class="muted" />{{ row.server.displayName }}<span class="muted">{{ label }}</span>
  </button>
</template>

<style scoped>
.rchip { display: inline-flex; align-items: center; gap: 5px; height: 22px; padding: 0 8px; border: 0.5px solid var(--line-strong); border-radius: 11px;
  background: none; color: var(--fg); font-size: 11.5px; cursor: pointer; }
.rchip:hover:not(:disabled) { background: var(--row-hover); }
.rchip:disabled { opacity: 0.5; }
</style>
