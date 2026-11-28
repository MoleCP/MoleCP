<script setup lang="ts">
// Name prompt for "New Folder" / "Rename" – Rust checks the name again (SFTPPath.isSafeName).
import { ref } from "vue";
import Modal from "../ui/Modal.vue";

const props = defineProps<{ title: string; message: string; value: string; button: string }>();
const emit = defineEmits<{ ok: [name: string]; cancel: [] }>();
const name = ref(props.value);
const invalid = (n: string) => !n.trim() || n.includes("/") || /[\r\n]/.test(n) || n.trim() === "." || n.trim() === "..";
</script>

<template>
  <Modal :title="title" :width="360" escape @close="emit('cancel')">
    <p class="muted">{{ message }}</p>
    <input v-model="name" class="full" autofocus @keydown.enter="!invalid(name) && emit('ok', name.trim())" />
    <p v-if="name && invalid(name)" class="red small">Invalid name – no “/”, line breaks, “.” or “..”</p>
    <template #footer>
      <button class="btn" @click="emit('cancel')">Cancel</button>
      <button class="btn primary" :disabled="invalid(name)" @click="emit('ok', name.trim())">{{ button }}</button>
    </template>
  </Modal>
</template>

<style scoped>
.full { width: 100%; }
</style>
