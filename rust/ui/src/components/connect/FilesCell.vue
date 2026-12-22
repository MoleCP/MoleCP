<script setup lang="ts">
// The file browser column of a Connect row. One target = one button; several (named files modules – ADR 0048 – or a
// mount whose SFTP endpoint is another host) = a count and a menu. Green while a browser is connected. Without a
// files module: the "unavailable" look with the reason (an SCP-only module has no SFTP for the browser).
import { computed } from "vue";
import type { ServerView } from "../../lib/api";
import { browserTargets, type BrowserTarget } from "../../lib/connectState";
import { dragFavorite } from "../../lib/favoriteDrag";
import { favModules } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import Spinner from "../ui/Spinner.vue";

const props = defineProps<{ server: ServerView }>();
const o = useOverview();

const targets = computed(() => browserTargets(props.server));
const ready = computed(() => targets.value.some((t) => t.state === "ready"));
const connecting = computed(() => targets.value.some((t) => t.state === "connecting"));
const single = computed(() => (targets.value.length === 1 ? targets.value[0] : undefined));
const none = computed(() => props.server.modules.filesNote ?? "No files module – add one in Connections to browse files");
const items = computed<MenuItem[]>(() => [
  { header: "File browser" },
  ...targets.value.map((t) => ({ label: t.label, icon: "transfer" as const, meta: t.where, checked: t.state === "ready", action: () => void o.run(t.open) })),
]);
/** Dragged onto a favorite: the first target – the others are in its editor. */
const dragItem = computed(() => favModules(props.server).find((m) => m.window === "files"));
const tip = (t: BrowserTarget) => o.blocker ?? (t.state === "ready" ? `File browser connected (${t.label}) – click to show it` : `Browse files: ${t.label} (${t.where})`);
</script>

<template>
  <span v-if="!targets.length" class="na-btn" :aria-label="none" v-tip="none"><Icon name="transfer" /></span>
  <button
    v-else-if="single"
    class="icon-btn"
    :class="{ on: single.state === 'ready' }"
    :disabled="!!o.blocker"
    :aria-label="tip(single)"
    v-tip="tip(single)"
    @click="o.run(single.open)"
    @pointerdown="dragFavorite($event, dragItem)"
  >
    <Spinner v-if="single.state === 'connecting'" />
    <Icon v-else name="transfer" />
  </button>
  <MenuButton
    v-else
    @pointerdown="dragFavorite($event, dragItem)"
    :items="items"
    :disabled="!!o.blocker"
    :button-class="ready ? 'icon-btn on many' : 'icon-btn many'"
    :tip="o.blocker ?? `File browser – ${targets.length} targets`"
    :aria-label="`File browser – ${targets.length} targets`"
  >
    <Spinner v-if="connecting" />
    <Icon v-else name="transfer" />
    <span class="badge">{{ targets.length }}</span>
  </MenuButton>
</template>

<style scoped>
:deep(.many) { position: relative; }
.badge { position: absolute; right: -2px; top: -2px; min-width: 12px; height: 12px; padding: 0 2px; border-radius: 6px; background: var(--accent);
  color: #fff; font-size: 9px; line-height: 12px; font-weight: 600; text-align: center; }
</style>
