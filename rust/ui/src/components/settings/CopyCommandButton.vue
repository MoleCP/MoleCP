<script setup lang="ts">
import { ref } from "vue";
import { api } from "../../lib/api";
const props = defineProps<{ command: string; title?: string }>();
const copied = ref(false);
async function copy() {
  await api.copyText(props.command);
  copied.value = true;
  window.setTimeout(() => (copied.value = false), 1500);
}
</script>

<template>
  <button class="btn" v-tip="command" @click="copy">{{ copied ? "Copied" : title ?? "Copy Command" }}</button>
</template>
