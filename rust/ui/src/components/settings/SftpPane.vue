<script setup lang="ts">
// Mount settings in two parts (ADR 0061): `mounts` – the mount folder and, folded away, sshfs options (Settings →
// Network & Mounts); `tools` – the sshfs path (Settings → Tools). Shown only once a connection has a mount module; the
// file browser needs none of this (user, 2026-12-01).
import { computed } from "vue";
import { api } from "../../lib/api";
import { isMac, isWindows } from "../../lib/platform";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";
import SettingsRow from "./SettingsRow.vue";
import ToolPathField from "./ToolPathField.vue";

defineProps<{ part: "mounts" | "tools" }>();
const st = useSettings();
const s = computed(() => st.settings);
const status = computed(() => st.status);
</script>

<template>
  <template v-if="s && status && part === 'tools'">
    <SettingsRow label="sshfs">
      <ToolPathField
        field="sshfsPath"
        :placeholder="isWindows() ? 'C:\\Program Files\\SSHFS-Win\\bin\\sshfs.exe' : '/usr/local/bin/sshfs'"
        :found="status.tools.sshfs.found"
        :missing="isMac() ? 'not found – mounts need sshfs (FUSE-T or macFUSE)' : isWindows() ? 'not found – mounts need SSHFS-Win and WinFsp' : 'not found – mounts need sshfs and fuse3'"
        :install="status.tools.sshfs.install"
      />
    </SettingsRow>
  </template>
  <template v-if="s && status && part === 'mounts'">
    <SettingsRow label="Mount folder">
      <div class="row">
        <input class="w260" :value="s.mountBase" placeholder="~/mnt" @input="st.patch({ mountBase: ($event.target as HTMLInputElement).value })" />
        <button class="btn" @click="st.choosePath('mountBase')">Choose…</button>
        <button class="btn" v-tip="isMac() ? 'Opens the mount folder in the Finder' : 'Opens the mount folder in the file manager'" @click="api.mountFolderOpen()">
          <Icon name="folder" />{{ isMac() ? "Show in Finder" : "Open" }}
        </button>
      </div>
      <span class="muted">Mounts without their own location appear here, one folder per connection.</span>
    </SettingsRow>
    <SettingsRow label="Advanced">
      <details class="advanced">
        <summary class="muted">sshfs options</summary>
        <div class="row">
          <input class="w420" :value="s.sshfsOptions" :placeholder="status.defaultSshfsOptions" @input="st.patch({ sshfsOptions: ($event.target as HTMLInputElement).value })" />
          <button class="btn" :disabled="s.sshfsOptions === status.defaultSshfsOptions" @click="st.patch({ sshfsOptions: status.defaultSshfsOptions })">Default</button>
        </div>
        <span class="muted small">Passed to sshfs with -o. Change them only if a mount misbehaves – wrong options can make mounts fail.</span>
      </details>
    </SettingsRow>
  </template>
</template>

<style scoped>
.w260 { width: 260px; }
.w420 { width: 420px; }
.advanced { display: flex; flex-direction: column; gap: 6px; }
.advanced summary { cursor: default; }
.advanced[open] summary { margin-bottom: 6px; }
</style>
