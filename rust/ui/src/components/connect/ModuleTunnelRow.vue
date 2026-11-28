<script setup lang="ts">
// One module tunnel of a connection with several forwards (ADR 0033): own status, port, ☆, log, "Open" and
// Connect/Disconnect – each module connects on its own (one login each).
import { computed } from "vue";
import { api, type ForwardView, type ServerView } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import FavoriteMenu from "./FavoriteMenu.vue";
import ForwardPortField from "./ForwardPortField.vue";

const props = defineProps<{ server: ServerView; forward: ForwardView }>();
const emit = defineEmits<{ log: [key: string]; newGroup: [entry: string] }>();
const o = useOverview();
const f = computed(() => props.forward);
const t = computed(() => f.value.tunnel);
const active = computed(() => t.value.state === "connecting" || t.value.state === "connected");
const dot = computed(() => ({ disconnected: "", connecting: "orange", connected: "green", failed: "red" })[t.value.state]);
const statusText = computed(() => (t.value.state === "connected" ? "Connected" : t.value.state === "disconnected" ? null : t.value.message ?? null));
const icon = computed(() => (f.value.kind === "database" ? "database" : f.value.kind === "mcp" ? "sparkles" : "transfer"));
</script>

<template>
  <div class="mod">
    <span class="dot" :class="dot" />
    <Icon :name="icon" :size="14" class="muted" />
    <div class="col grow info">
      <span class="ellipsis">{{ f.label }} <span class="muted small">→ {{ f.target }}</span></span>
      <span v-if="statusText" class="small selectable two" :class="t.state === 'failed' ? 'red' : 'muted'">{{ statusText }}</span>
    </div>
    <ForwardPortField :server="server.id" :forward="f" :disabled="active" hide-label />
    <FavoriteMenu :server="server" :module="f.key" @new-group="emit('newGroup', $event)" />
    <button class="icon-btn" :class="{ invisible: !f.hasLog }" :disabled="!f.hasLog" v-tip="'Show the ssh log of this module'" @click="emit('log', f.key)">
      <Icon name="log" />
    </button>
    <button
      v-if="f.open"
      class="icon-btn"
      :disabled="t.state !== 'connected'"
      v-tip="t.state === 'connected' ? `Open ${f.label}: ${f.open}` : `Open ${f.label} – connect first`"
      @click="o.run(() => api.forwardOpen(server.id, f.index))"
    ><Icon name="openExternal" /></button>
    <span v-else class="icon-btn invisible" />
    <span class="icon-btn invisible" />
    <div class="action">
      <button v-if="active" class="btn" @click="o.run(() => api.disconnect(f.key))">Disconnect</button>
      <button v-else class="btn" :disabled="!!o.blocker || !f.portText" v-tip="f.portText ? `Connect ${f.label} only` : 'Turned off – set a local port'" @click="o.run(() => api.connect(f.key))">Connect</button>
    </div>
  </div>
</template>

<style scoped>
.mod { display: flex; align-items: center; gap: 8px; padding: 2px 0 4px 20px; min-width: 0; }
.info { gap: 1px; overflow: hidden; }
.two { display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
.action { width: 92px; display: flex; justify-content: center; flex: none; }
</style>
