<script setup lang="ts">
// Verbose output of a connection / mount attempt (magnifier button). Refresh, Copy, Close.
import { nextTick, onMounted, ref } from "vue";
import { api, type LogChannel } from "../lib/api";
import Icon from "./ui/Icon.vue";
import Modal from "./ui/Modal.vue";

const props = defineProps<{ server: string; channel: LogChannel }>();
const emit = defineEmits<{ close: [] }>();
const title = ref("");
const text = ref("");
const box = ref<HTMLElement | null>(null);

async function load() {
  try {
    const log = await api.readLog(props.server, props.channel);
    title.value = log.title;
    text.value = log.text;
  } catch (e) {
    text.value = String(e);
  }
  await nextTick();
  if (box.value) box.value.scrollTop = box.value.scrollHeight;
}
onMounted(load);
</script>

<template>
  <Modal :width="820" escape @close="emit('close')">
    <div class="row head">
      <strong class="grow ellipsis">{{ title }}</strong>
      <button class="btn" @click="load">Refresh</button>
      <button class="btn" @click="api.copyText(text)"><Icon name="copy" />Copy</button>
      <button class="btn" @click="emit('close')">Close</button>
    </div>
    <pre ref="box" class="log selectable">{{ text }}</pre>
  </Modal>
</template>

<style scoped>
.head { margin-bottom: 8px; }
.log { margin: 0; height: min(520px, 65vh); overflow: auto; padding: 10px; background: var(--field); border: 0.5px solid var(--line); border-radius: 6px; font-family: var(--mono); font-size: 11px; white-space: pre; }
</style>
