<script setup lang="ts">
// Server line in the panel: status dot, name, ports (or mount folder), mount/browser/terminal buttons, one switch.
import { computed, ref } from "vue";
import { api, type ServerView } from "../../lib/api";
import type { MenuItem } from "../ui/MenuButton.vue";
import { showContextMenu } from "../../lib/contextMenu";
import { useSecondsUntil, withCountdown } from "../../lib/countdown";
import { basename, portsText } from "../../lib/format";
import { grantText } from "../../lib/askMode";
import { aiAccessItems } from "../../lib/connectMenus";
import { fileManager } from "../../lib/platform";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import BrowserButton from "../connect/BrowserButton.vue";
import PanelAiRows from "./PanelAiRows.vue";
import Icon from "../ui/Icon.vue";
import Spinner from "../ui/Spinner.vue";
import Switch from "../ui/Switch.vue";

const props = defineProps<{ server: ServerView }>();
const o = useOverview();
const st = useSettings();
const s = computed(() => props.server);
const active = computed(() => s.value.tunnel.state === "connecting" || s.value.tunnel.state === "connected");
const mounted = computed(() => s.value.mount.state === "mounted");
/** SFTP-only servers: the switch mounts, the port column shows the mount folder. */
const mountIsMain = computed(() => s.value.sftp !== null && !s.value.canForward);
const ports = computed(() => portsText(s.value));
const dot = computed(() => {
  const v = s.value;
  if (v.tunnel.state === "failed" || v.mount.state === "failed") return "red";
  if (v.tunnel.state === "connecting" || v.mount.state === "busy") return "orange";
  if (v.tunnel.state === "connected" || mounted.value || v.session.state === "ready" || o.aiOpen(v)) return "green";
  return "";
});
/** A failure or a faded one's note on this row – right click offers to dismiss them. */
const hasFailure = computed(() => {
  const v = s.value;
  const tunnels = [v.tunnel, ...v.forwards.map((f) => f.tunnel)];
  return tunnels.some((t) => t.state === "failed" || !!t.note) || v.mount.state === "failed" || !!v.mount.note || v.session.state === "failed" || !!v.session.note;
});
const retryIn = useSecondsUntil(() => s.value.mount.retryAt);
const help = computed(() => {
  const v = s.value;
  const lines: string[] = [];
  if (v.tunnel.state === "connected") lines.push(`Tunnel connected (localhost:${portsText(v, ", ")})`);
  else if (v.tunnel.state === "connecting") lines.push(`Tunnel: ${v.tunnel.message ?? ""}`);
  else if (v.tunnel.state === "failed") lines.push(`Tunnel failed: ${v.tunnel.message ?? ""}`);
  else if (v.tunnel.note) lines.push(`Tunnel: ${v.tunnel.note}`);
  if (mounted.value) lines.push(`Mounted at ${v.sftp?.mountPath ?? ""}`);
  else if (v.mount.state === "busy") lines.push(withCountdown(v.mount.message ?? "", retryIn.value));
  else if (v.mount.state === "failed") lines.push(`Mount failed: ${v.mount.message ?? ""}`);
  else if (v.mount.note) lines.push(`Mount: ${v.mount.note}`);
  if (v.session.state === "ready") lines.push("Terminal connection open");
  if (v.upload) lines.push(v.upload.message);
  if (!lines.length) lines.push(v.host);
  if (v.sftp) lines.push("Right-click: Upload Files…");
  if (v.forwards.some((f) => f.engine)) lines.push("Right-click: copy the database command or JDBC URL");
  return lines.join("\n");
});

// ADR 0071: "Retry" on a failed row – the same as switching it off and on again
const tunnelFailed = computed(() => s.value.tunnel.state === "failed" || s.value.forwards.some((f) => f.tunnel.state === "failed"));
const mountFailed = computed(() => s.value.mount.state === "failed");
function retry() {
  const id = s.value.id;
  void o.run(async () => {
    if (tunnelFailed.value) await api.connect(id);
    if (mountFailed.value) await api.mount(id);
  });
}
const retryTip = computed(() =>
  [tunnelFailed.value ? s.value.tunnel.message ?? s.value.forwards.find((f) => f.tunnel.state === "failed")?.tunnel.message : null, mountFailed.value ? s.value.mount.message : null]
    .filter(Boolean)
    .join("\n") + "\nClick to try again",
);

// ADR 0071: copy `127.0.0.1:<port>` of a connected forward (shown on hover, Settings → General → Menu bar panel)
const copyOn = computed(() => st.settings?.panel?.copyButton ?? true);
const copied = ref<string | null>(null);
function copyAddress(key: string, port: string) {
  const address = `127.0.0.1:${port}`;
  void api.copyText(address).then(() => {
    copied.value = key;
    window.setTimeout(() => {
      if (copied.value === key) copied.value = null;
    }, 1500);
  });
}
/** The one forward of a row without module lines, when it is up. */
const single = computed(() => {
  const f = s.value.forwards[0];
  return !modular.value && f && f.portText && s.value.tunnel.state === "connected" ? f : null;
});

function toggleTunnel(on: boolean) {
  void o.run(() => (on ? api.connect(s.value.id) : api.disconnect(s.value.id)));
}
/** Several forwards: one line per module, each with its own tunnel switch (ADR 0033). */
const modular = computed(() => s.value.forwards.length > 1);
const moduleActive = (state: string) => state === "connecting" || state === "connected";
const moduleDot = (state: string) => ({ disconnected: "", connecting: "orange", connected: "green", failed: "red" })[state] ?? "";
function toggleModule(key: string, on: boolean) {
  void o.run(() => (on ? api.connect(key) : api.disconnect(key)));
}
function toggleMount(on: boolean) {
  void o.run(() => (on ? api.mount(s.value.id) : api.unmount(s.value.id)));
}
function context(e: MouseEvent) {
  const v = s.value;
  const items: MenuItem[] = [];
  if (v.modules.files) {
    items.push({ label: v.sftp ? "Browse Files (SSH Login)…" : "Browse Files…", icon: "folder", disabled: !!o.blocker, action: () => void api.openBrowser(v.id, false) });
  }
  for (const m of v.fileModules.filter((x) => x.named && !x.scp)) {
    items.push({ label: `Browse Files: ${m.key}…`, icon: "folder", disabled: !!o.blocker, action: () => void api.openBrowser(m.serverRef, false) });
  }
  if (v.sftp) {
    items.push({ label: "Browse Files (SFTP)…", disabled: !!o.blocker, action: () => void api.openBrowser(v.id, true) });
    items.push({ label: "Upload Files…", disabled: !!o.blocker, action: () => void o.run(() => api.uploadChoose(v.id)) });
  }
  for (const f of v.forwards) for (const c of f.copyItems) items.push({ label: `Copy ${c.title}`, action: () => void api.copyText(c.value) });
  items.push(...aiAccessItems(o, v));
  if (hasFailure.value) items.push({ label: "Dismiss Errors", icon: "x", action: () => void o.run(() => api.failuresDismiss(v.id)) });
  showContextMenu(e, items);
}
</script>

<template>
  <div class="prow" @contextmenu="context">
    <span class="dot small-dot" :class="dot" />
    <Icon v-if="server.jumpHost" name="branch" :size="11" class="muted" v-tip="'Jump host'" />
    <span class="name ellipsis" v-tip="help">{{ server.id }}</span>
    <span v-if="server.sftp" class="muted" v-tip="'SFTP – mountable'"><Icon name="drive" :size="11" /></span>
    <span class="spacer" />
    <span v-for="g in o.grantsOf(server.id)" :key="g.client" class="muted ai-access ellipsis" v-tip="`AI access: ${grantText(g)}`"><Icon name="sparkles" :size="10" />{{ g.client }}</span>
    <span v-if="o.blockedSince(server.id) !== null" class="muted" v-tip="'Blocked for AI assistants'"><Icon name="lock" :size="10" /></span>
    <button
      v-if="mountIsMain"
      class="link folder ellipsis"
      :class="{ off: !mounted }"
      :disabled="!mounted"
      v-tip="mounted ? `Show in ${fileManager()}` : `Mount point: ${server.sftp?.mountPath ?? '–'}`"
      @click="o.run(() => api.openMountFolder(server.id))"
    >{{ server.sftp?.mountPath ? basename(server.sftp.mountPath) : "mount" }}</button>
    <span v-else-if="!modular" class="ports muted ellipsis" :class="{ off: !active }" v-tip="`Local port(s): localhost:${ports}`">{{ ports }}</span>
    <button
      v-if="copyOn && single"
      class="icon-btn grey copy"
      :class="{ shown: copied === single.key }"
      :aria-label="`Copy 127.0.0.1:${single.portText}`"
      v-tip="copied === single.key ? 'Copied' : `Copy 127.0.0.1:${single.portText}`"
      @click="copyAddress(single.key, single.portText)"
    ><Icon :name="copied === single.key ? 'check' : 'copy'" /></button>
    <button v-if="tunnelFailed || mountFailed" class="link small retry" :disabled="!!o.blocker" v-tip="retryTip" @click="retry">Retry</button>
    <button
      v-if="server.sftp && server.canForward"
      class="icon-btn"
      :class="mounted ? 'on' : 'grey'"
      :disabled="!mounted && !!o.mountBlocker"
      v-tip="mounted ? 'Unmount' : o.mountBlocker ?? 'Mount'"
      @click="toggleMount(!(mounted || server.mount.waitingForKey || server.mount.reconnecting))"
    ><Icon :name="mounted ? 'eject' : 'drive'" /></button>
    <button
      v-for="f in modular ? [] : server.forwards.filter((x) => x.open)"
      :key="`open-${f.index}`"
      class="icon-btn grey"
      :disabled="!active"
      v-tip="active ? `Open ${f.label}` : `Open ${f.label} – connect first`"
      @click="o.run(() => api.forwardOpen(server.id, f.index))"
    ><Icon name="openExternal" /></button>
    <BrowserButton v-if="server.modules.files || server.sftp" :server="server" :sftp="!!server.sftp" grey />
    <button
      v-if="server.modules.terminal"
      class="icon-btn"
      :class="server.session.terminalReady ? 'on' : 'grey'"
      :disabled="!!o.blocker"
      v-tip="'Open an ssh session'"
      @click="o.run(() => api.openTerminal(server.id))"
    >
      <Spinner v-if="server.session.state === 'connecting' && server.session.terminalRequested" :size="10" />
      <Icon v-else name="terminal" />
    </button>
    <span class="sw">
      <Switch
        v-if="server.canForward && !modular"
        small
        :model-value="active"
        :disabled="!active && (!server.hasTunnel || !!o.blocker)"
        v-tip="'Tunnel'"
        @update:model-value="toggleTunnel"
      />
      <Switch
        v-else-if="mountIsMain"
        small
        :model-value="mounted || server.mount.state === 'busy'"
        :disabled="!mounted && !!o.mountBlocker"
        v-tip="o.mountBlocker ?? 'Mount (SFTP)'"
        @update:model-value="toggleMount"
      />
    </span>
  </div>
  <template v-if="modular">
    <div v-for="f in server.forwards" :key="f.key" class="prow pmod">
      <span class="dot small-dot" :class="moduleDot(f.tunnel.state)" />
      <span class="muted ellipsis mname">{{ f.label }}</span>
      <span class="spacer" />
      <span class="ports muted" :class="{ off: !moduleActive(f.tunnel.state) }" v-tip="`localhost:${f.portText || '–'} → ${f.target}`">{{ f.portText || "off" }}</span>
      <button
        v-if="copyOn && f.portText && f.tunnel.state === 'connected'"
        class="icon-btn grey copy"
        :class="{ shown: copied === f.key }"
        :aria-label="`Copy 127.0.0.1:${f.portText}`"
        v-tip="copied === f.key ? 'Copied' : `Copy 127.0.0.1:${f.portText}`"
        @click="copyAddress(f.key, f.portText)"
      ><Icon :name="copied === f.key ? 'check' : 'copy'" /></button>
      <button v-if="f.tunnel.state === 'failed'" class="link small retry" :disabled="!!o.blocker" v-tip="`${f.tunnel.message ?? ''}\nClick to try again`" @click="o.run(() => api.connect(f.key))">Retry</button>
      <button
        v-if="f.open"
        class="icon-btn grey"
        :disabled="f.tunnel.state !== 'connected'"
        v-tip="`Open ${f.label}`"
        @click="o.run(() => api.forwardOpen(server.id, f.index))"
      ><Icon name="openExternal" /></button>
      <span class="sw">
        <Switch
          small
          :model-value="moduleActive(f.tunnel.state)"
          :disabled="!moduleActive(f.tunnel.state) && (!f.portText || !!o.blocker)"
          v-tip="`Tunnel ${f.label}`"
          @update:model-value="toggleModule(f.key, $event)"
        />
      </span>
    </div>
  </template>
  <!-- log and file sources AI assistants may read (ADR 0066) -->
  <PanelAiRows v-if="server.ai.length" :server="server" />
</template>

<style scoped>
.ai-access { display: inline-flex; align-items: center; gap: 3px; font-size: 11px; }
.prow { display: flex; align-items: center; gap: 6px; height: 24px; min-width: 0; }
.small-dot { width: 8px; height: 8px; }
.name { flex: 0 1 auto; }
.ports { font-size: 11.5px; font-variant-numeric: tabular-nums; max-width: 110px; }
.folder { font-size: 11.5px; color: var(--fg); max-width: 110px; }
.off { opacity: 0.6; }
.sw { width: 30px; display: flex; justify-content: flex-end; flex: none; }
.prow :deep(.icon-btn) { width: 20px; height: 20px; }
.pmod { height: 20px; padding-left: 14px; }
.mname { font-size: 11.5px; }
/* the copy button appears on hover (keyboard focus too) – its place is kept, so the row never shifts */
.copy { visibility: hidden; }
.prow:hover .copy, .copy:focus-visible, .copy.shown { visibility: visible; }
.retry { flex: none; }
</style>
