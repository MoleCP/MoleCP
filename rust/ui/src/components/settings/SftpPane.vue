<script setup lang="ts">
import { computed } from "vue";
import { isMac } from "../../lib/platform";
import { useSettings } from "../../stores/settings";
import SettingsRow from "./SettingsRow.vue";
import ToolPathField from "./ToolPathField.vue";

const st = useSettings();
const s = computed(() => st.settings);
const status = computed(() => st.status);
</script>

<template>
  <template v-if="s && status">
    <SettingsRow label="sshfs">
      <ToolPathField
        field="sshfsPath"
        placeholder="/usr/local/bin/sshfs"
        :found="status.tools.sshfs.found"
        :missing="isMac() ? 'not found – SFTP mounts need sshfs (FUSE-T or macFUSE)' : 'not found – SFTP mounts need sshfs and fuse3'"
        :install="status.tools.sshfs.install"
      />
    </SettingsRow>
    <SettingsRow label="Mount folder">
      <div class="row">
        <input class="w260" :value="s.mountBase" placeholder="~/mnt" @input="st.patch({ mountBase: ($event.target as HTMLInputElement).value })" />
        <button class="btn" @click="st.choosePath('mountBase')">Choose…</button>
        <span class="muted">default location for SFTP mounts</span>
      </div>
    </SettingsRow>
    <SettingsRow label="sshfs options">
      <div class="row">
        <input class="w420" :value="s.sshfsOptions" :placeholder="status.defaultSshfsOptions" @input="st.patch({ sshfsOptions: ($event.target as HTMLInputElement).value })" />
        <button class="btn" :disabled="s.sshfsOptions === status.defaultSshfsOptions" @click="st.patch({ sshfsOptions: status.defaultSshfsOptions })">Default</button>
      </div>
    </SettingsRow>
  </template>
</template>

<style scoped>
.w260 { width: 260px; }
.w420 { width: 420px; }
</style>
