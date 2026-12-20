<script setup lang="ts">
// Your settings of a mount, opened from its chip in Connect (▾ → User and Mount Point…): the SFTP user and the local
// mount point, applied on input like every setting, and Reset to the defaults. Locked while mounted.
import { computed, ref } from "vue";
import { api, type ServerView } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";

const props = defineProps<{ server: ServerView }>();
const emit = defineEmits<{ close: [] }>();
const o = useOverview();
const sftp = computed(() => props.server.sftp);
const user = ref(sftp.value && sftp.value.user !== sftp.value.defaultUser ? sftp.value.user : "");
const mountText = ref(sftp.value?.mountText ?? "");
const locked = computed(() => props.server.mount.state === "mounted" || props.server.mount.state === "busy");
const customized = computed(() => user.value.trim() !== "" || mountText.value.trim() !== "");
function reset() {
  user.value = "";
  mountText.value = "";
  void o.run(() => api.resetSftp(props.server.id));
}
</script>

<template>
  <Modal :title="`Mount of ${server.displayName}`" :width="440" escape @close="emit('close')">
    <template v-if="sftp">
      <p class="muted small intro">Only on this computer. {{ locked ? "Unmount first to change them." : "Used from the next mount." }}</p>
      <label class="field">
        <span class="muted small">SFTP user</span>
        <input
          v-model="user"
          :placeholder="sftp.defaultUser"
          :disabled="locked"
          @input="o.run(() => api.setSftpUser(server.id, user))"
        />
      </label>
      <label class="field">
        <span class="muted small">Mount point</span>
        <input
          v-model="mountText"
          :placeholder="sftp.defaultMount"
          :disabled="locked"
          @input="o.run(() => api.setMountText(server.id, mountText))"
        />
      </label>
      <p v-if="sftp.mountPath === null" class="red small">The mount point is not valid.</p>
    </template>
    <template #footer>
      <button class="btn" :disabled="!customized || locked" @click="reset"><Icon name="undo" />Reset to Defaults</button>
      <span class="spacer" />
      <button class="btn" @click="emit('close')">Done</button>
    </template>
  </Modal>
</template>

<style scoped>
.intro { margin: 0 0 8px; }
.field { display: grid; grid-template-columns: 90px 1fr; align-items: center; gap: 8px; margin: 6px 0; }
</style>
