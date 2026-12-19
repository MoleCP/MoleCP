<script setup lang="ts">
// One connection in Connect (plan 2026-12-19, ADR 0061 addendum): ☆ · status · name (host on hover) and status lines ·
// module chips (each tunnel, the mount, AI access of logs / files) · terminal · file browser · Finder · upload ·
// one main action · "…". Every row shares the grid of `.cgrid`, so a kind of button never moves. A connection without
// a module shows that column's button in the "unavailable" look (`.na-btn`); Finder waits for the mount.
// Keyboard: ↑ / ↓ between rows, Return = main action, Space / context menu key = the "…" menu.
import { computed, ref } from "vue";
import { api, type ServerView } from "../../lib/api";
import { aiKinds } from "../../lib/aiRows";
import { showContextMenu } from "../../lib/contextMenu";
import { useSecondsUntil, withCountdown } from "../../lib/countdown";
import { coveringEntry, favoriteEntries, hasTunnel, rowFavorite, toggleFavorite } from "../../lib/favorites";
import { fileManager } from "../../lib/platform";
import { useOverview } from "../../stores/overview";
import KnownHostConflicts from "../KnownHostConflicts.vue";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import AiChip from "./AiChip.vue";
import FailureLine from "./FailureLine.vue";
import FilesCell from "./FilesCell.vue";
import ForwardChip from "./ForwardChip.vue";
import MountChip from "./MountChip.vue";
import TerminalButton from "./TerminalButton.vue";

const props = defineProps<{ server: ServerView; dropTarget?: boolean }>();
const emit = defineEmits<{
  log: [server: string, channel: "tunnel" | "mount"];
  newGroup: [entry: string];
  port: [server: string, index: number];
  mountSettings: [server: string];
}>();
const o = useOverview();
const s = computed(() => props.server);
const tunnels = computed(() => s.value.forwards.filter(hasTunnel));
const tunnelUp = computed(() => tunnels.value.some((f) => f.tunnel.state === "connecting" || f.tunnel.state === "connected"));
const m = computed(() => s.value.mount);
const mounted = computed(() => m.value.state === "mounted");
const kinds = computed(() => aiKinds(s.value));

const dot = computed(() => {
  const t = tunnels.value.map((f) => f.tunnel.state);
  const mount = s.value.sftp ? m.value.state : null;
  if (t.includes("failed") || mount === "failed") return "red";
  if (t.includes("connecting") || mount === "busy" || s.value.ai.some((a) => a.state === "busy")) return "orange";
  if (t.includes("connected") || mounted.value || s.value.session.terminalReady || s.value.ai.some((a) => a.state === "on")) return "green";
  return "";
});

// ---- status lines under the name -------------------------------------------------------------------------------
const retryIn = useSecondsUntil(() => m.value.retryAt);
interface Line {
  key: string;
  text: string;
  failed: boolean;
  faded: boolean;
}
const lines = computed<Line[]>(() => {
  const out: Line[] = [];
  const named = tunnels.value.length > 1 || !!s.value.sftp;
  for (const f of tunnels.value) {
    const pre = named ? `${f.label}: ` : "";
    const t = f.tunnel;
    if (t.state === "failed") out.push({ key: f.key, text: pre + (t.message ?? "Failed"), failed: true, faded: false });
    else if (t.state === "connecting" && t.message) out.push({ key: f.key, text: pre + t.message, failed: false, faded: false });
    else if (t.state === "disconnected" && t.note) out.push({ key: f.key, text: pre + t.note, failed: true, faded: true });
  }
  if (s.value.sftp) {
    const pre = named ? "mount: " : "";
    if (m.value.state === "busy") out.push({ key: "mount", text: pre + withCountdown(m.value.message ?? "", retryIn.value), failed: false, faded: false });
    else if (m.value.state === "failed") out.push({ key: "mount", text: pre + (m.value.message ?? "Failed"), failed: true, faded: false });
    else if (m.value.state === "unmounted" && m.value.note) out.push({ key: "mount", text: pre + m.value.note, failed: true, faded: true });
  }
  const ses = s.value.session;
  if (ses.terminalRequested) {
    if (ses.state === "connecting") out.push({ key: "term", text: `Terminal: ${ses.message ?? "Logging in…"}`, failed: false, faded: false });
    else if (ses.state === "failed") out.push({ key: "term", text: `Terminal: ${ses.message ?? "failed"}`, failed: true, faded: false });
    else if (ses.note) out.push({ key: "term", text: `Terminal: ${ses.note}`, failed: true, faded: true });
  }
  return out;
});
const upload = computed(() => s.value.upload);

// ---- favorites: the ☆ list of every entry of the connection ----------------------------------------------------
const groups = computed(() => o.data?.favorites ?? []);
const entries = computed(() => favoriteEntries(s.value));
const star = computed(() => rowFavorite(s.value, groups.value));
const pickedGroup = ref<string | null>(null);
const group = computed(() => groups.value.find((g) => g.id === pickedGroup.value) ?? groups.value[0]);
const starMenu = ref<InstanceType<typeof MenuButton> | null>(null);
const starItems = computed<MenuItem[]>(() => {
  const list: MenuItem[] = [];
  const g = group.value;
  if (g) {
    list.push({ header: groups.value.length > 1 ? `Favorites “${g.name}”` : "Favorites" });
    for (const e of entries.value) {
      list.push({
        label: e.label,
        icon: e.icon,
        meta: e.meta,
        checked: coveringEntry(s.value, g, e.entry) !== undefined,
        keepOpen: true,
        action: () => void o.run(() => toggleFavorite(s.value, g, e.entry, api.favoriteToggle)),
      });
    }
    if (groups.value.length > 1) {
      list.push({ divider: true }, { header: "Group" });
      for (const x of groups.value) {
        const n = x.serverIDs.filter((e) => entries.value.some((y) => coveringEntry(s.value, x, y.entry) === e)).length;
        list.push({ label: x.name, icon: "star", checked: x.id === g.id, meta: n ? `${n} here` : undefined, keepOpen: true, action: () => (pickedGroup.value = x.id) });
      }
    }
    list.push({ divider: true });
  }
  list.push({ label: "New Favorites Group…", icon: "plus", action: () => emit("newGroup", s.value.id) });
  return list;
});
const starTip = computed(() =>
  star.value === "whole" ? "Favorites – the whole connection" : star.value === "some" ? "Favorites – some of its modules" : "Add to favorites – the whole connection or single modules",
);
function showFavorites() {
  starMenu.value?.show();
}

// ---- main action and the "…" menu ------------------------------------------------------------------------------
interface Main {
  label: string;
  disabled: boolean;
  tip?: string;
  run: () => Promise<unknown>;
}
const main = computed<Main | null>(() => {
  const id = s.value.id;
  if (tunnels.value.length) {
    return tunnelUp.value
      ? { label: "Disconnect", disabled: false, run: () => api.disconnect(id) }
      : { label: "Connect", disabled: !!o.blocker || !s.value.hasTunnel, tip: s.value.hasTunnel ? undefined : "Every module is turned off – set a local port", run: () => api.connect(id) };
  }
  if (s.value.sftp) {
    if (mounted.value) return { label: "Unmount", disabled: false, run: () => api.unmount(id) };
    if (m.value.waitingForKey || m.value.reconnecting) return { label: "Cancel", disabled: false, run: () => api.unmount(id) };
    const blocked = m.value.state === "busy" || !!o.mountBlocker || s.value.sftp.mountPath === null;
    return { label: "Mount", disabled: blocked, tip: o.mountBlocker ?? "Mount with sshfs", run: () => api.mount(id) };
  }
  if (s.value.modules.terminal) return { label: "Terminal", disabled: !!o.blocker, run: () => api.openTerminal(id) };
  return null;
});
const host = computed(() => s.value.host + (s.value.proxy ? ` (via ${s.value.proxy})` : ""));
const rowItems = computed<MenuItem[]>(() => {
  const list: MenuItem[] = [];
  const mm = main.value;
  if (mm) list.push({ label: mm.label, disabled: mm.disabled, meta: "↩", action: () => void o.run(mm.run) });
  if (tunnels.value.length > 1) {
    list.push({ header: "Modules" });
    for (const f of tunnels.value) {
      const up = f.tunnel.state === "connecting" || f.tunnel.state === "connected";
      list.push({
        label: `${up ? "Disconnect" : "Connect"} ${f.label}`,
        meta: f.portText ? `:${f.portText}` : "off",
        disabled: !up && (!f.portText || !!o.blocker),
        action: () => void o.run(() => (up ? api.disconnect(f.key) : api.connect(f.key))),
      });
    }
  }
  if (s.value.sftp && tunnels.value.length) {
    list.push({ label: mounted.value ? "Unmount" : "Mount", icon: mounted.value ? "eject" : "drive", disabled: !mounted.value && (m.value.state === "busy" || !!o.mountBlocker), action: () => void o.run(() => (mounted.value ? api.unmount(s.value.id) : api.mount(s.value.id))) });
  }
  list.push({ divider: true });
  if (s.value.modules.terminal) list.push({ label: "Open Terminal", icon: "terminal", disabled: !!o.blocker, action: () => void o.run(() => api.openTerminal(s.value.id)) });
  if (s.value.sftp) {
    list.push({ label: `Show in ${fileManager()}`, icon: "folder", disabled: !mounted.value, action: () => void o.run(() => api.openMountFolder(s.value.id)) });
    list.push({ label: "Upload…", icon: "upload", disabled: !!o.blocker, action: () => void o.run(() => api.uploadChoose(s.value.id)) });
  }
  list.push({ divider: true });
  list.push({ label: "Copy Host", icon: "copy", meta: s.value.host, action: () => void api.copyText(s.value.host) });
  if (entries.value.length) list.push({ label: "Favorites…", icon: "star", action: showFavorites });
  if (tunnels.value.length === 1) list.push({ label: "Show Log", icon: "log", disabled: !s.value.logs.tunnel, action: () => emit("log", s.value.id, "tunnel") });
  return list;
});
const rowMenu = ref<InstanceType<typeof MenuButton> | null>(null);

function key(e: KeyboardEvent) {
  if (e.target !== e.currentTarget) return;
  const row = e.currentTarget as HTMLElement;
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    const rows = [...(row.closest("[data-connect-list]")?.querySelectorAll<HTMLElement>(".crow") ?? [])];
    rows[rows.indexOf(row) + (e.key === "ArrowDown" ? 1 : -1)]?.focus();
    e.preventDefault();
  } else if (e.key === "Enter" && main.value && !main.value.disabled) {
    void o.run(main.value.run);
    e.preventDefault();
  } else if (e.key === " " || e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
    rowMenu.value?.show();
    e.preventDefault();
  }
}
</script>

<template>
  <div
    class="cgrid crow"
    :class="{ target: dropTarget }"
    tabindex="0"
    :data-drop-server="server.sftp ? server.id : undefined"
    :aria-label="server.displayName"
    @keydown="key"
    @contextmenu="showContextMenu($event, rowItems)"
  >
    <span class="cell">
      <MenuButton
        v-if="entries.length"
        ref="starMenu"
        :items="starItems"
        align="left"
        :button-class="`icon-btn star ${star}`"
        :tip="starTip"
        aria-label="Favorites"
      ><Icon name="star" :filled="star === 'whole'" /></MenuButton>
    </span>
    <span class="cell"><span class="dot" :class="dot" /></span>
    <div class="info">
      <span class="name">
        <Icon v-if="server.jumpHost" name="branch" :size="12" class="muted" v-tip="'Jump host – other connections log in through it'" />
        <span class="ellipsis nm">{{ server.displayName }}</span>
        <Icon v-if="server.personal" name="person" :size="11" class="muted" v-tip="'Personal connection'" />
        <span class="host muted small ellipsis selectable">{{ host }}</span>
      </span>
      <template v-for="l in lines" :key="l.key">
        <FailureLine v-if="l.failed" :server="server.id" :text="l.text" :faded="l.faded" />
        <span v-else class="small muted selectable two">{{ l.text }}</span>
      </template>
      <span v-if="upload" class="small up" :class="{ muted: upload.state === 'uploading', green: upload.state === 'done', red: upload.state === 'failed' }">
        <Icon :name="upload.state === 'uploading' ? 'upload' : upload.state === 'done' ? 'checkCircle' : 'xOctagon'" :size="12" />
        <span class="selectable ellipsis">{{ upload.message }}</span>
      </span>
      <KnownHostConflicts :conflicts="server.knownHostConflicts" compact />
    </div>
    <div class="chips">
      <ForwardChip
        v-for="f in server.forwards"
        :key="f.key"
        :server="server"
        :forward="f"
        @log="emit('log', $event, 'tunnel')"
        @port="emit('port', server.id, $event)"
        @favorites="showFavorites"
      />
      <MountChip
        v-if="server.sftp"
        :server="server"
        @log="emit('log', server.id, 'mount')"
        @settings="emit('mountSettings', server.id)"
        @favorites="showFavorites"
      />
      <AiChip v-for="k in kinds" :key="k.key" :server="server" :kind="k.kind" :sources="k.sources" @favorites="showFavorites" />
    </div>
    <span class="cell fx" :class="{ keep: server.session.terminalReady }">
      <TerminalButton v-if="server.modules.terminal" :server="server" />
      <span v-else class="na-btn" aria-label="No terminal module" v-tip="'No terminal module – this connection is for files or tunnels'"><Icon name="terminal" /></span>
    </span>
    <span class="cell fx" :class="{ keep: server.browser.ssh === 'ready' || server.browser.sftp === 'ready' }"><FilesCell :server="server" /></span>
    <span class="cell fx" :class="{ keep: mounted }">
      <button
        v-if="server.sftp"
        class="icon-btn"
        :disabled="!mounted"
        :aria-label="`Show in ${fileManager()}`"
        v-tip="mounted ? `Show ${server.sftp.mountPath ?? 'the mount'} in ${fileManager()}` : `Show in ${fileManager()} – after the mount`"
        @click="o.run(() => api.openMountFolder(server.id))"
      ><Icon name="folder" /></button>
      <span v-else class="na-btn" aria-label="No mount module" v-tip="'No mount module'"><Icon name="folder" /></span>
    </span>
    <span class="cell fx">
      <button
        v-if="server.sftp"
        class="icon-btn"
        :disabled="!!o.blocker"
        aria-label="Upload"
        v-tip="o.blocker ?? `Upload files or folders to ${server.sftp.path} (or drop them on this row)`"
        @click="o.run(() => api.uploadChoose(server.id))"
      ><Icon name="upload" /></button>
      <span v-else class="na-btn" aria-label="No mount module" v-tip="'No mount module – uploads go to its SFTP endpoint'"><Icon name="upload" /></span>
    </span>
    <span class="cell">
      <button v-if="main" class="btn main" :disabled="main.disabled" v-tip="main.tip" @click="o.run(main.run)">{{ main.label }}</button>
    </span>
    <span class="cell">
      <MenuButton ref="rowMenu" :items="rowItems" button-class="icon-btn grey" tip="More actions (right click)" aria-label="More actions">
        <Icon name="ellipsis" />
      </MenuButton>
    </span>
  </div>
</template>

<style scoped>
.crow { min-height: 34px; padding: 4px 0; border-radius: 4px; outline: none; }
.crow:hover, .crow:focus-within { background: var(--row-hover); }
.crow:focus-visible { box-shadow: inset 0 0 0 1.5px var(--accent); }
.crow.target { background: var(--accent-soft); }
.info { display: flex; flex-direction: column; gap: 1px; min-width: 0; overflow: hidden; }
.name { display: flex; align-items: center; gap: 4px; min-width: 0; white-space: nowrap; }
.nm { flex: none; max-width: 100%; }
.host { min-width: 0; margin-left: 4px; font-size: 11px; opacity: 0; transition: opacity 0.12s; }
.crow:hover .host, .crow:focus-within .host { opacity: 1; }
.chips { display: flex; flex-wrap: wrap; align-items: center; gap: 4px; min-width: 0; }
.up { display: flex; align-items: center; gap: 4px; min-width: 0; }
.two { display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
.main { width: 88px; }
:deep(.star) { color: var(--muted); }
:deep(.star.whole), :deep(.star.some) { color: var(--yellow); }
.crow :deep(.star.none) { opacity: 0; }
.crow:hover :deep(.star.none), .crow:focus-within :deep(.star.none), .crow :deep(.star.none[aria-expanded="true"]) { opacity: 1; }
</style>
