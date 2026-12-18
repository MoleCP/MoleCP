<script setup lang="ts">
// SFTP endpoint of a server: mount with sshfs, open the folder, upload (button or drop), browse, user/mount fields.
// `standalone`: a connection with only files/mount (an SFTP account) – one row with its name instead of a header row
// plus this row (ADR 0033).
import { computed, ref, watch } from "vue";
import { api, type ServerView } from "../../lib/api";
import { useSecondsUntil, withCountdown } from "../../lib/countdown";
import { fileManager } from "../../lib/platform";
import { useOverview } from "../../stores/overview";
import KnownHostConflicts from "../KnownHostConflicts.vue";
import Icon from "../ui/Icon.vue";
import BrowserButton from "./BrowserButton.vue";
import FailureLine from "./FailureLine.vue";
import FavoriteMenu from "./FavoriteMenu.vue";

const props = defineProps<{ server: ServerView; dropTarget?: boolean; standalone?: boolean }>();
const emit = defineEmits<{ log: [channel: "mount"]; newGroup: [server: string] }>();
const o = useOverview();
const sftp = computed(() => props.server.sftp!);
const m = computed(() => props.server.mount);
const mounted = computed(() => m.value.state === "mounted");
const busy = computed(() => m.value.state === "busy");
/** Waiting for the next automatic mount attempt after a lost connection: the status text plus a countdown. */
const retryIn = useSecondsUntil(() => m.value.retryAt);
const busyText = computed(() => withCountdown(m.value.message ?? "", retryIn.value));
const color = computed(() => ({ unmounted: "muted", busy: "orange", mounted: "green", failed: "red" })[m.value.state]);
const endpoint = computed(() => {
  const s = sftp.value;
  return `${s.hostName}${s.port ? `:${s.port}` : ""}:${s.path}${s.auth === "password" ? "  (password)" : ""}`;
});
const title = computed(() => `SFTP  ${endpoint.value}`);
const dot = computed(() => ({ unmounted: "", busy: "orange", mounted: "green", failed: "red" })[m.value.state]);

// local edit text, sent on input (applied immediately, like all settings)
const user = ref(sftp.value.user === sftp.value.defaultUser ? "" : sftp.value.user);
const mountText = ref(sftp.value.mountText);
watch(() => sftp.value.user, (v) => {
  if (document.activeElement?.getAttribute("data-field") !== `user-${props.server.id}`) user.value = v === sftp.value.defaultUser ? "" : v;
});
watch(() => sftp.value.mountText, (v) => {
  if (document.activeElement?.getAttribute("data-field") !== `mount-${props.server.id}`) mountText.value = v;
});
const customized = computed(() => user.value.trim() !== "" || mountText.value.trim() !== "");
const upload = computed(() => props.server.upload);
const conflicts = computed(() => (sftp.value.ownHost ? props.server.knownHostConflicts.filter((c) => c.sftp) : []));
</script>

<template>
  <div class="sftp" :class="{ target: dropTarget, standalone }" :data-drop-server="server.id">
    <span v-if="standalone" class="dot" :class="dot" />
    <Icon v-else name="drive" :class="color" />
    <div class="col grow info">
      <template v-if="standalone">
        <span class="row name">
          <Icon name="drive" :size="13" class="muted" />
          <span class="ellipsis">{{ server.displayName }}</span>
          <Icon v-if="server.personal" name="person" :size="11" class="muted" v-tip="'Personal connection'" />
        </span>
        <span class="muted small ellipsis" v-tip="title">{{ endpoint }}</span>
      </template>
      <span v-else class="muted small ellipsis">{{ title }}</span>
      <span v-if="m.state === 'busy'" class="muted small">{{ busyText }}</span>
      <FailureLine v-if="m.state === 'failed'" :server="server.id" :text="m.message ?? 'Failed'" />
      <FailureLine v-else-if="m.state === 'unmounted' && m.note" :server="server.id" :text="m.note" faded />
      <span v-if="upload" class="small row up" :class="{ muted: upload.state === 'uploading', green: upload.state === 'done', red: upload.state === 'failed' }">
        <Icon :name="upload.state === 'uploading' ? 'upload' : upload.state === 'done' ? 'checkCircle' : 'xOctagon'" />
        <span class="selectable">{{ upload.message }}</span>
      </span>
      <KnownHostConflicts :conflicts="conflicts" compact />
    </div>
    <span class="muted small">user</span>
    <input
      v-model="user"
      class="user"
      :data-field="`user-${server.id}`"
      :placeholder="sftp.defaultUser"
      :disabled="mounted || busy"
      v-tip="`SFTP user (default: ${sftp.defaultUser})`"
      @input="o.run(() => api.setSftpUser(server.id, user))"
    />
    <span class="muted small">mount</span>
    <input
      v-model="mountText"
      class="mount"
      :data-field="`mount-${server.id}`"
      :placeholder="sftp.defaultMount"
      :disabled="mounted || busy"
      v-tip="`Local mount point (default: ${sftp.defaultMount})`"
      @input="o.run(() => api.setMountText(server.id, mountText))"
    />
    <button
      class="icon-btn"
      :class="{ invisible: !customized }"
      :disabled="!customized || mounted || busy"
      v-tip="'Reset user and mount point to the defaults'"
      @click="(user = ''), (mountText = ''), o.run(() => api.resetSftp(server.id))"
    ><Icon name="undo" /></button>
    <!-- same columns as a connection row (☆, log, browser, terminal slot = folder, action); the ☆ is the mount's -->
    <button
      class="icon-btn"
      :disabled="!!o.blocker"
      v-tip="o.blocker ?? `Upload files or folders to ${sftp.path} (or drop them on this row)`"
      @click="o.run(() => api.uploadChoose(server.id))"
    ><Icon name="upload" /></button>
    <FavoriteMenu :server="server" :entry="`${server.id}:mount`" @new-group="emit('newGroup', $event)" />
    <button class="icon-btn" :class="{ invisible: !server.logs.mount }" :disabled="!server.logs.mount" v-tip="'Show the SFTP log'" @click="emit('log', 'mount')">
      <Icon name="log" />
    </button>
    <BrowserButton :server="server" sftp />
    <button class="icon-btn" :disabled="!mounted" v-tip="`Show in ${fileManager()}`" @click="o.run(() => api.openMountFolder(server.id))">
      <Icon name="folder" />
    </button>
    <div class="action">
      <button v-if="mounted" class="btn" @click="o.run(() => api.unmount(server.id))">Unmount</button>
      <button v-else-if="m.waitingForKey || m.reconnecting" class="btn" @click="o.run(() => api.unmount(server.id))">Cancel</button>
      <button
        v-else
        class="btn"
        :disabled="busy || !!o.mountBlocker || sftp.mountPath === null"
        v-tip="o.mountBlocker ?? 'Mount with sshfs'"
        @click="o.run(() => api.mount(server.id))"
      >Mount</button>
    </div>
  </div>
</template>

<style scoped>
.sftp { display: flex; align-items: center; gap: 8px; padding: 2px 0 5px 20px; border-radius: 5px; min-width: 0; }
.sftp.target { background: var(--accent-soft); }
.sftp.standalone { padding: 5px 0; }
.name { gap: 5px; min-width: 0; }
.info { gap: 1px; overflow: hidden; }
.up { gap: 4px; }
.user { width: 130px; }
.mount { width: 170px; }
.action { width: 92px; display: flex; justify-content: center; flex: none; }
</style>
