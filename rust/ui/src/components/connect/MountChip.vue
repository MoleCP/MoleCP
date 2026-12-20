<script setup lang="ts">
// The mount module of a Connect row as a chip: click = mount / unmount (Cancel while it waits for the key or a
// remount); ▾ or right click = Show in Finder, Upload, the SFTP endpoint's file browser, user and mount point (your
// settings), favorites, the SFTP log.
import { computed } from "vue";
import { api, type ServerView } from "../../lib/api";
import { showContextMenu } from "../../lib/contextMenu";
import { inAnyGroup } from "../../lib/favorites";
import { fileManager } from "../../lib/platform";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";

const props = defineProps<{ server: ServerView }>();
const emit = defineEmits<{ log: []; settings: []; favorites: [] }>();
const o = useOverview();
const sftp = computed(() => props.server.sftp!);
const m = computed(() => props.server.mount);
const mounted = computed(() => m.value.state === "mounted");
const canCancel = computed(() => m.value.waitingForKey || m.value.reconnecting);
const look = computed(() => ({ unmounted: "", busy: "busy", mounted: "on", failed: "err" })[m.value.state]);
const fav = computed(() => inAnyGroup(props.server, o.data?.favorites ?? [], `${props.server.id}:mount`));
const endpoint = computed(() => {
  const s = sftp.value;
  return `${s.hostName}${s.port ? `:${s.port}` : ""}:${s.path}${s.auth === "password" ? " (password)" : ""}`;
});
const mountDisabled = computed(() => m.value.state === "busy" || !!o.mountBlocker || sftp.value.mountPath === null);
const action = computed(() =>
  mounted.value
    ? { label: "Unmount", icon: "eject" as const, disabled: false, run: () => api.unmount(props.server.id) }
    : canCancel.value
      ? { label: "Cancel", icon: "x" as const, disabled: false, run: () => api.unmount(props.server.id) }
      : { label: "Mount", icon: "drive" as const, disabled: mountDisabled.value, run: () => api.mount(props.server.id) },
);
const tip = computed(() => {
  const where = `SFTP ${endpoint.value} → ${sftp.value.mountPath ?? "invalid mount point"}`;
  if (action.value.disabled && !mounted.value) return `${where}\n${o.mountBlocker ?? (sftp.value.mountPath === null ? "Set a valid mount point (▾)" : "")}`;
  return `${where}\nClick: ${action.value.label.toLowerCase()}`;
});
const items = computed<MenuItem[]>(() => [
  { header: `Mount ${endpoint.value}` },
  { label: action.value.label, icon: action.value.icon, disabled: action.value.disabled, action: () => void o.run(action.value.run) },
  { label: `Show in ${fileManager()}`, icon: "folder", disabled: !mounted.value, action: () => void o.run(() => api.openMountFolder(props.server.id)) },
  { label: "Upload…", icon: "upload", disabled: !!o.blocker, action: () => void o.run(() => api.uploadChoose(props.server.id)) },
  { label: "Browse Files", icon: "transfer", meta: sftp.value.hostName, disabled: !!o.blocker, action: () => void o.run(() => api.openBrowser(props.server.id, true)) },
  { divider: true },
  { label: "User and Mount Point…", icon: "pencil", meta: sftp.value.mountText || sftp.value.defaultMount, action: () => emit("settings") },
  { label: "Favorites…", icon: "star", checked: fav.value, action: () => emit("favorites") },
  { label: "Show SFTP Log", icon: "log", disabled: !props.server.logs.mount, action: () => emit("log") },
]);
</script>

<template>
  <span class="mchip" :class="look" @contextmenu="showContextMenu($event, items)">
    <button type="button" :disabled="action.disabled" v-tip="tip" @click.stop="o.run(action.run)">
      <Icon name="drive" :size="12" />mount<Icon v-if="fav" name="star" :size="9" filled class="favmark" />
    </button>
    <MenuButton :items="items" align="left" button-class="car" aria-label="Mount menu" tip="Finder, upload, user and mount point, favorites, log">
      <Icon name="chevronRight" :size="9" />
    </MenuButton>
  </span>
</template>
