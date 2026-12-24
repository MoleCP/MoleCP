<script setup lang="ts">
// One module with its state and the next step (ADR 0072): in "Running now" every module that is up or on its way, in
// the details pane every tunnel and the mount, whatever their state. A local address / mount path copies itself with
// a click; the rest is in the module's own menu (▾ – the chip's menu).
import { computed } from "vue";
import { api, type ServerView } from "../../lib/api";
import { aiKindLabel, aiSourceLabel } from "../../lib/aiRows";
import { useConnectActions } from "../../lib/connectActions";
import { LOGIN_ACTION, LOGIN_ISSUE, address, aiEnd, aiItems, canOpenData, forwardItems, mountAction, mountEndpoint, mountItems, openData, portOff } from "../../lib/connectMenus";
import { tunnelUp, type RunItem } from "../../lib/connectState";
import { useSecondsUntil, withCountdown } from "../../lib/countdown";
import { forwardIcon } from "../../lib/favorites";
import { fileManager } from "../../lib/platform";
import { useOverview } from "../../stores/overview";
import Icon, { type IconName } from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import Spinner from "../ui/Spinner.vue";

/** stacked: the details pane – address and buttons under the name, with the target. */
const props = defineProps<{ server: ServerView; item: RunItem; stacked?: boolean }>();
const emit = defineEmits<{ favorites: [] }>();
const o = useOverview();
const act = useConnectActions();
const s = computed(() => props.server);
const forward = computed(() => (props.item.kind === "tunnel" ? props.item.forward : null));
const files = computed(() => (props.item.kind === "files" ? props.item.target : null));
const ai = computed(() => (props.item.kind === "ai" ? props.item : null));
const mount = computed(() => (props.item.kind === "mount" ? mountAction(o, s.value) : null));
const retryIn = useSecondsUntil(() => (props.item.kind === "mount" ? s.value.mount.retryAt : null));

const icon = computed<IconName>(() => {
  if (forward.value) return forwardIcon(forward.value);
  return ({ mount: "drive", terminal: "terminal", files: "transfer", ai: "sparkles", tunnel: "transfer" } as const)[props.item.kind];
});
const label = computed(() => {
  if (forward.value) return forward.value.label;
  if (files.value) return files.value.label;
  if (ai.value) return `AI ${aiKindLabel(ai.value.ai)}`;
  return props.item.kind === "mount" ? "mount" : "terminal";
});
const on = computed(() => {
  if (forward.value) return forward.value.tunnel.state === "connected";
  if (props.item.kind === "mount") return s.value.mount.state === "mounted";
  return !props.item.busy;
});
const failed = computed(() => (forward.value ? forward.value.tunnel.state === "failed" : props.item.kind === "mount" && s.value.mount.state === "failed"));
const target = computed(() => (forward.value ? `→ ${forward.value.target}` : props.item.kind === "mount" ? mountEndpoint(s.value) : ""));
/** What to use the module with – copied with a click. */
const copy = computed(() => {
  if (forward.value) return portOff(forward.value) ? null : address(forward.value);
  return props.item.kind === "mount" ? (s.value.sftp?.mountPath ?? null) : null;
});
const text = computed(() => {
  if (ai.value) {
    const open = ai.value.sources.filter((a) => a.state !== "off");
    return open.map((a) => (a.state === "busy" ? `${aiSourceLabel(a)} (${a.message ?? "Logging in…"})` : aiSourceLabel(a))).join(", ");
  }
  if (!props.item.busy) return files.value ? files.value.where : props.item.kind === "terminal" ? "Logged in – new terminals open without a login" : "";
  if (forward.value) return forward.value.tunnel.message ?? "Connecting…";
  if (props.item.kind === "mount") return withCountdown(s.value.mount.message ?? "Mounting…", retryIn.value);
  if (props.item.kind === "terminal") return s.value.session.message ?? "Logging in…";
  return "Connecting…";
});
const logOf = computed(() => {
  if (!props.item.busy) return null;
  if (forward.value) return forward.value.hasLog ? () => act.log(forward.value?.key ?? s.value.id, "tunnel") : null;
  return props.item.kind === "mount" && s.value.logs.mount ? () => act.log(s.value.id, "mount") : null;
});
const up = computed(() => !!forward.value && tunnelUp(forward.value.tunnel));
const menu = computed<MenuItem[]>(() => {
  const fav = () => emit("favorites");
  if (forward.value) return forwardItems(o, s.value, forward.value, act, fav);
  if (props.item.kind === "mount") return mountItems(o, s.value, act, fav);
  return ai.value ? aiItems(o, s.value, ai.value.ai, ai.value.sources, fav) : [];
});
const run = (action: () => Promise<unknown>) => void o.run(action);
</script>

<template>
  <div class="mline" :class="{ stacked }">
    <span class="what">
      <Spinner v-if="item.busy" />
      <Icon v-else-if="failed" name="warning" :size="13" class="red" />
      <Icon v-else-if="on" name="check" :size="13" class="green" />
      <span v-else class="dot" />
      <Icon :name="icon" :size="12" class="muted" />
      <span class="ellipsis" v-tip="target || undefined">{{ label }}</span>
      <span v-if="stacked" class="muted small ellipsis selectable target">{{ target }}</span>
    </span>
    <span class="mid">
      <button v-if="copy && (on || stacked)" type="button" class="addr" v-tip="`Copy ${copy}`" @click="api.copyText(copy)">
        <span class="ellipsis">{{ copy }}</span><Icon name="copy" :size="11" />
      </button>
      <span v-else-if="stacked && forward" class="muted small">Off – no local port</span>
      <span v-if="forward?.loginIssue && !item.busy" class="small orange">{{ LOGIN_ISSUE[forward.loginIssue] }}</span>
      <span v-if="text" class="muted small msg selectable">{{ text }}</span>
    </span>
    <span class="acts">
      <template v-if="forward">
        <button v-if="forward.loginIssue" class="btn denied" v-tip="'The database refused access – the login stays only on this computer'" @click="act.login(server.id, forward.index)">
          <Icon name="key" :size="12" />{{ LOGIN_ACTION[forward.loginIssue] }}
        </button>
        <button v-if="canOpenData(forward)" class="btn next" @click="run(() => openData(forward!))"><Icon name="stack3d" :size="12" />Open in Data</button>
        <button v-if="forward.open && on" class="btn next" v-tip="forward.open" @click="run(() => api.forwardOpen(server.id, forward!.index))"><Icon name="openExternal" :size="12" />Open in Browser</button>
        <button v-if="logOf" class="btn" @click="logOf()"><Icon name="log" :size="12" />Show Log</button>
        <button v-if="up" class="btn" @click="run(() => api.disconnect(forward!.key))">
          <Icon :name="on ? 'stop' : 'x'" :size="12" :filled="on" />{{ on ? "Disconnect" : "Cancel" }}
        </button>
        <button v-else class="btn" :disabled="portOff(forward) || !!o.blocker" v-tip="o.blocker ?? undefined" @click="run(() => api.connect(forward!.key))">
          <Icon name="boltHorizontal" :size="12" />Connect
        </button>
      </template>
      <template v-else-if="mount">
        <button v-if="on" class="btn next" @click="run(() => api.openMountFolder(server.id))"><Icon name="folder" :size="12" />Show in {{ fileManager() }}</button>
        <button v-if="on" class="btn" :disabled="!!o.blocker" v-tip="o.blocker ?? 'Upload files or folders – or drop them here'" @click="run(() => api.uploadChoose(server.id))"><Icon name="upload" :size="12" />Upload…</button>
        <button v-if="logOf" class="btn" @click="logOf()"><Icon name="log" :size="12" />Show Log</button>
        <button class="btn" :disabled="mount.disabled" v-tip="mount.disabled ? mount.tip : undefined" @click="run(mount.run)"><Icon :name="mount.icon" :size="12" />{{ mount.label }}</button>
      </template>
      <template v-else-if="item.kind === 'terminal'">
        <button v-if="on" class="btn next" :disabled="!!o.blocker" @click="run(() => api.openTerminal(server.id))"><Icon name="terminal" :size="12" />Open Terminal</button>
        <button class="btn" v-tip="on ? 'Closes the logged-in connection and ends the terminal sessions running on it' : undefined" @click="run(() => api.closeTerminal(server.id))">
          <Icon name="x" :size="12" />{{ on ? "Close" : "Cancel" }}
        </button>
      </template>
      <button v-else-if="files" class="btn next" @click="run(files.open)"><Icon name="transfer" :size="12" />Show Files</button>
      <button v-else-if="ai" class="btn" v-tip="'AI assistants can no longer read it until access is given again'" @click="aiEnd(o, ai.sources.filter((a) => a.state !== 'off').map((a) => a.id))">
        <Icon name="stop" :size="12" filled />End Access
      </button>
      <MenuButton v-if="menu.length" :items="menu" button-class="icon-btn grey" :tip="`More for ${label}`" :aria-label="`More for ${label}`"><Icon name="ellipsis" /></MenuButton>
      <span v-else class="nomenu" />
    </span>
  </div>
</template>

<style scoped>
.mline { display: flex; align-items: center; flex-wrap: wrap; gap: 3px 10px; min-height: 28px; min-width: 0; }
.what { display: flex; align-items: center; gap: 6px; width: 128px; min-width: 0; }
.mid { flex: 1 1 150px; display: flex; align-items: center; gap: 8px; min-width: 0; }
.acts { display: flex; align-items: center; gap: 5px; margin-left: auto; }
.addr { display: inline-flex; align-items: center; gap: 5px; min-width: 0; max-width: 100%; height: 22px; padding: 0 7px; border: none; border-radius: 5px;
  background: var(--row-hover); color: var(--fg); font: 11.5px ui-monospace, Menlo, monospace; cursor: pointer; }
.addr:hover { background: var(--line-strong); }
.msg { min-width: 0; overflow-wrap: anywhere; }
.next { color: var(--accent); }
.denied { color: var(--orange); }
.nomenu { width: 22px; }
.stacked { padding: 7px 0; border-bottom: 0.5px solid var(--line); }
.stacked:last-child { border-bottom: none; }
.stacked .what, .stacked .mid { width: 100%; flex: none; flex-wrap: wrap; }
.stacked .what { flex-wrap: nowrap; }
.stacked .target { flex: 1; }
.stacked .acts { margin-left: 0; flex-wrap: wrap; }
</style>
