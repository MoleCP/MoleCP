<script setup lang="ts">
// Terminal: logs in via the app first, then opens the terminal app. Green while a terminal connection exists;
// right-click closes it.
import { computed } from "vue";
import { api, type ServerView } from "../../lib/api";
import { showContextMenu } from "../../lib/contextMenu";
import { dragFavorite } from "../../lib/favoriteDrag";
import { favModules } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import Spinner from "../ui/Spinner.vue";

const props = defineProps<{ server: ServerView; grey?: boolean }>();
const o = useOverview();
const app = computed(() => o.data?.terminalAppName ?? "Terminal");
const s = computed(() => props.server.session);
const connecting = computed(() => s.value.state === "connecting" && s.value.terminalRequested);
const tip = computed(() =>
  o.blocker ??
  (s.value.terminalReady
    ? `Logged in – opens an ssh session in ${app.value} immediately (right-click to close)`
    : s.value.state === "ready"
      ? `Already logged in (file browser / mount) – opens an ssh session in ${app.value} immediately`
      : `Log in and open an ssh session in ${app.value}`),
);
function context(e: MouseEvent) {
  showContextMenu(e, [
    { label: "Close terminal connection", disabled: !s.value.terminalReady, action: () => void o.run(() => api.closeTerminal(props.server.id)) },
  ]);
}
</script>

<template>
  <button
    class="icon-btn"
    :class="{ on: s.terminalReady, grey: grey && !s.terminalReady }"
    :disabled="!!o.blocker"
    v-tip="tip"
    @click="o.run(() => api.openTerminal(server.id))"
    @contextmenu="context"
    @pointerdown="dragFavorite($event, favModules(server).find((m) => m.window === 'terminal'))"
  >
    <Spinner v-if="connecting" />
    <Icon v-else name="terminal" />
  </button>
</template>
