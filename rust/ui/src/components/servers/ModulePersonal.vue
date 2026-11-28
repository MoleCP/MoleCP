<script setup lang="ts">
// "Your settings" of one module (ADR 0035): database login, own local port, SFTP user and mount point – where the
// module is defined, so nobody has to look for them under the connection. Only for this machine: never written to
// connections.yaml or exports, applied immediately (no Save). Shown for the saved module only – the settings are
// keyed by the saved connection and module name.
import { computed, ref, watch } from "vue";
import { api, type ConnectionDraft, type ForwardView, type ModuleDraft } from "../../lib/api";
import { useConnections } from "../../stores/connections";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import ForwardPortField from "../connect/ForwardPortField.vue";
import FormRow from "../ui/FormRow.vue";
import Icon from "../ui/Icon.vue";
import DatabaseLoginPicker from "./DatabaseLoginPicker.vue";

/** compact: one summary line for the module tile instead of the fields */
const props = defineProps<{ draft: ConnectionDraft; module: ModuleDraft; compact?: boolean }>();
const o = useOverview();
const st = useSettings();
const cs = useConnections();
const server = computed(() => {
  const id = cs.savedId(props.draft);
  return id ? (o.byId.get(id) ?? null) : null;
});

/** Module types with settings of their own on this machine. */
const relevant = computed(() => {
  const m = props.module;
  return m.type === "database" || m.type === "forward" || m.type === "mount" || (m.type === "mcp" && m.tunnel);
});

/** Name the engine gives an unnamed forward (`ForwardEntry::label`). */
function label(m: ModuleDraft): string {
  if (m.name.trim()) return m.name.trim();
  const target = m.target.trim();
  if (target.endsWith("mysqld.sock")) return "mysql";
  return target.split("/").filter(Boolean).pop() ?? target;
}

/** The saved forward of this module – none while the module is new or renamed and not saved yet. */
const forward = computed<ForwardView | null>(() => {
  const m = props.module;
  if (m.type !== "database" && m.type !== "forward" && m.type !== "mcp") return null;
  const name = label(m);
  return server.value?.forwards.find((f) => f.kind === m.type && f.label === name) ?? null;
});
const sftp = computed(() => (props.module.type === "mount" ? (server.value?.sftp ?? null) : null));
const available = computed(() => (props.module.type === "mount" ? !!sftp.value : !!forward.value));
const portBusy = computed(() => {
  const state = forward.value?.tunnel.state;
  return state === "connecting" || state === "connected";
});
const mountBusy = computed(() => !!server.value && (server.value.mount.state === "mounted" || server.value.mount.state === "busy"));

/** Tile line: the login and anything that differs from the connection's defaults. */
const summary = computed(() => {
  const parts: string[] = [];
  const f = forward.value;
  if (f?.engine && f.source) {
    const id = st.settings?.databaseLoginAssignments[f.source];
    const login = st.settings?.databaseLogins.find((l) => l.id === id);
    parts.push(login ? `login ${login.name || login.user}` : `login: SSH user ${server.value?.sshUser ?? ""}`);
  }
  if (f && f.portText !== (f.defaultPort?.toString() ?? "")) parts.push(f.portText ? `local port ${f.portText}` : "forward off");
  const s = sftp.value;
  if (s && s.user !== s.defaultUser) parts.push(`SFTP user ${s.user}`);
  if (s && s.mountText && s.mountText !== s.defaultMount) parts.push(`mount ${s.mountText}`);
  return parts.join(" · ");
});

const sftpUser = ref("");
const mountText = ref("");
watch(
  sftp,
  (s) => {
    if (!s) return;
    if (!document.activeElement?.classList.contains("p-user")) sftpUser.value = s.user === s.defaultUser ? "" : s.user;
    if (!document.activeElement?.classList.contains("p-mount")) mountText.value = s.mountText;
  },
  { immediate: true },
);
</script>

<template>
  <span v-if="compact" v-show="relevant && summary" class="muted small ellipsis row compact" v-tip="'Your settings – only on this machine, not exported'">
    <Icon name="person" :size="11" />{{ summary }}
  </span>
  <!-- .stop: these fields are not part of the connection draft – they must not mark it unsaved -->
  <div v-else-if="relevant" class="mine" @input.stop @change.stop>
    <div class="row mine-head">
      <Icon name="person" :size="12" />
      <b>Your settings</b>
      <span class="muted small">only on this machine – not saved in the connection or exported; changes apply immediately</span>
    </div>
    <template v-if="server && available">
      <FormRow v-if="forward?.engine && forward.source" label="Login" hint="Data tab, AI assistants, data catalog">
        <DatabaseLoginPicker :server="forward.source" :engine="forward.engine" :ssh-user="server.sshUser" />
      </FormRow>
      <FormRow v-if="forward" label="Local port" hint="empty = this forward is off">
        <ForwardPortField :server="server.id" :forward="forward" :disabled="portBusy" show-reset hide-label />
        <span v-if="portBusy" class="muted small">disconnect the tunnel to change it</span>
      </FormRow>
      <template v-if="sftp">
        <FormRow v-if="mountBusy"><span class="muted small">Unmount to change the SFTP user or the mount point.</span></FormRow>
        <FormRow label="SFTP user">
          <input v-model="sftpUser" class="p-user" :placeholder="sftp.defaultUser" :disabled="mountBusy" @input="o.run(() => api.setSftpUser(server!.id, sftpUser))" />
        </FormRow>
        <FormRow label="Mount point">
          <input v-model="mountText" class="p-mount" :placeholder="sftp.defaultMount" :disabled="mountBusy" @input="o.run(() => api.setMountText(server!.id, mountText))" />
        </FormRow>
      </template>
    </template>
    <FormRow v-else>
      <span class="muted small">
        Save the connection first – then you set {{ module.type === "database" ? "your login and local port" : module.type === "mount" ? "your SFTP user and mount point" : "your local port" }} here.
      </span>
    </FormRow>
  </div>
</template>

<style scoped>
.mine {
  margin: 6px -4px 2px;
  padding: 4px 8px 2px;
  border-radius: 6px;
  background: var(--accent-soft);
}
.compact {
  gap: 4px;
}
.mine-head {
  gap: 5px;
  min-height: 22px;
  font-size: 12px;
}
.mine-head .small {
  margin-left: 4px;
}
</style>
