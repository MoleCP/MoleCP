<script setup lang="ts">
// One connection: status, host → target, status/terminal texts, forwards with local ports, ☆, log, and one button per
// module (ADR 0033): Open (web forwards), files, terminal, Connect/Disconnect.
import { computed } from "vue";
import { api, type ServerView } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import KnownHostConflicts from "../KnownHostConflicts.vue";
import Icon from "../ui/Icon.vue";
import BrowserButton from "./BrowserButton.vue";
import FavoriteMenu from "./FavoriteMenu.vue";
import ModuleTunnelRow from "./ModuleTunnelRow.vue";
import FailureLine from "./FailureLine.vue";
import ForwardPortField from "./ForwardPortField.vue";
import TerminalButton from "./TerminalButton.vue";

const props = defineProps<{ server: ServerView }>();
const emit = defineEmits<{ log: [key: string]; newGroup: [server: string] }>();
const o = useOverview();
const t = computed(() => props.server.tunnel);
const active = computed(() => t.value.state === "connecting" || t.value.state === "connected");
const dot = computed(() => ({ disconnected: "", connecting: "orange", connected: "green", failed: "red" })[t.value.state]);
const statusText = computed(() =>
  t.value.state === "connected" || t.value.state === "connecting" ? (t.value.state === "connected" ? "Connected" : t.value.message ?? null) : null,
);
/** A failure (red) or a faded one's grey note, with ✕. */
const failure = computed(() =>
  t.value.state === "failed" ? { text: t.value.message ?? "Failed", faded: false } : t.value.note ? { text: t.value.note, faded: true } : null,
);
const sub = computed(() => props.server.host + (props.server.forwards.length === 1 ? `  →  ${props.server.forwards[0]?.target}` : ""));
const sessionText = computed(() => {
  const s = props.server.session;
  if (!s.terminalRequested) return null;
  if (s.state === "connecting") return { text: `Terminal: ${s.message ?? "Logging in…"}`, failed: false, faded: false };
  if (s.state === "failed") return { text: `Terminal: ${s.message ?? "failed"}`, failed: true, faded: false };
  if (s.note) return { text: `Terminal: ${s.note}`, failed: true, faded: true };
  return null;
});
const conflicts = computed(() => props.server.knownHostConflicts.filter((c) => !c.sftp));
/** Several forwards: one row per module, each with its own tunnel (ADR 0033). */
const modular = computed(() => props.server.forwards.length > 1);
</script>

<template>
  <div class="conn">
    <span class="dot" :class="dot" :style="{ opacity: server.canForward && !modular ? 1 : 0 }" />
    <div class="col grow info">
      <span class="row name">
        <Icon v-if="server.jumpHost" name="branch" :size="12" class="muted" v-tip="'Jump host – other connections log in through it'" />
        <span class="ellipsis">{{ server.displayName }}</span>
        <Icon v-if="server.personal" name="person" :size="11" class="muted" v-tip="'Personal connection'" />
      </span>
      <span class="muted small ellipsis">{{ sub }}</span>
      <span v-if="statusText && !modular" class="small selectable two muted">{{ statusText }}</span>
      <FailureLine v-if="failure && !modular" :server="server.id" :text="failure.text" :faded="failure.faded" />
      <template v-if="sessionText">
        <FailureLine v-if="sessionText.failed" :server="server.id" :text="sessionText.text" :faded="sessionText.faded" />
        <span v-else class="small selectable two muted">{{ sessionText.text }}</span>
      </template>
      <KnownHostConflicts :conflicts="conflicts" compact />
    </div>
    <ForwardPortField v-for="f in modular ? [] : server.forwards" :key="f.index" :server="server.id" :forward="f" :disabled="active">
      <template v-if="f.open" #default>
        <button
          class="icon-btn"
          :disabled="!active"
          v-tip="active ? `Open ${f.label}: ${f.open}` : `Open ${f.label} – connect the tunnel first`"
          @click="o.run(() => api.forwardOpen(server.id, f.index))"
        ><Icon name="openExternal" /></button>
      </template>
    </ForwardPortField>
    <!-- ☆ belongs to what this row connects: its one module tunnel (the mount row and module rows have their own ☆) -->
    <FavoriteMenu
      v-if="server.canForward && !modular && server.forwards[0]"
      :server="server"
      :entry="server.forwards[0].key"
      @new-group="emit('newGroup', $event)"
    />
    <span v-else class="icon-btn invisible" />
    <button
      class="icon-btn"
      :class="{ invisible: modular || !server.logs.tunnel }"
      :disabled="modular || !server.logs.tunnel"
      v-tip="'Show the ssh log'"
      @click="emit('log', server.id)"
    >
      <Icon name="log" />
    </button>
    <BrowserButton v-if="server.modules.files" :server="server" />
    <span
      v-else-if="server.modules.filesNote"
      v-tip="server.modules.filesNote"
      :aria-label="server.modules.filesNote"
    ><button class="icon-btn grey" disabled><Icon name="transfer" /></button></span>
    <span v-else class="icon-btn invisible" />
    <!-- further, named files modules (ADR 0048): one browser button each, the name in the tooltip -->
    <BrowserButton v-for="m in server.fileModules.filter((x) => x.named && !x.scp)" :key="`files-${m.key}`" :server="server" :module="m" />
    <TerminalButton v-if="server.modules.terminal" :server="server" />
    <span v-else class="icon-btn invisible" />
    <div class="action">
      <template v-if="!modular">
        <button v-if="active" class="btn" @click="o.run(() => api.disconnect(server.id))">Disconnect</button>
        <button v-else-if="server.canForward" class="btn" :disabled="!!o.blocker || !server.hasTunnel" @click="o.run(() => api.connect(server.id))">Connect</button>
      </template>

    </div>
  </div>
  <template v-if="modular">
    <ModuleTunnelRow
      v-for="f in server.forwards"
      :key="f.key"
      :server="server"
      :forward="f"
      @log="emit('log', $event)"
      @new-group="emit('newGroup', $event)"
    />
  </template>
</template>

<style scoped>
.conn { display: flex; align-items: center; gap: 8px; padding: 5px 0; min-width: 0; }
.info { gap: 1px; overflow: hidden; }
.name { gap: 4px; min-width: 0; }
.two { display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
.action { width: 92px; display: flex; justify-content: center; flex: none; }
</style>
