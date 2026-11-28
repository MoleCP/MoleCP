<script setup lang="ts">
// Opens the file browser window (over the SFTP endpoint or the server's SSH login). Green while connected.
import { computed } from "vue";
import { api, type ServerView } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import Spinner from "../ui/Spinner.vue";

const props = defineProps<{ server: ServerView; sftp?: boolean; grey?: boolean }>();
const emit = defineEmits<{ opened: [] }>();
const o = useOverview();
const state = computed(() => (props.sftp ? props.server.browser.sftp : props.server.browser.ssh));
const tip = computed(() =>
  o.blocker ??
  (state.value === "ready"
    ? "File browser connected – click to show it"
    : props.sftp
      ? `Browse files on the SFTP endpoint (${props.server.sftp?.hostName ?? ""})`
      : `Browse files over the server's SSH login (${props.server.host}, home folder)`),
);
function open() {
  emit("opened");
  void o.run(() => api.openBrowser(props.server.id, !!props.sftp));
}
</script>

<template>
  <button class="icon-btn" :class="{ on: state === 'ready', grey: grey && state !== 'ready' }" :disabled="!!o.blocker" v-tip="tip" @click="open">
    <Spinner v-if="state === 'connecting'" />
    <Icon v-else name="transfer" />
  </button>
</template>
