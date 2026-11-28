<script setup lang="ts">
// "New favorites group" / "Rename favorites group".
import { ref } from "vue";
import Modal from "../ui/Modal.vue";

const props = defineProps<{ title: string; initial?: string }>();
const emit = defineEmits<{ ok: [name: string]; cancel: [] }>();
const name = ref(props.initial ?? "");
</script>

<template>
  <Modal :title="title" :width="340" escape @close="emit('cancel')">
    <input v-model="name" class="full" placeholder="Name, e.g. Replicas" autofocus @keydown.enter="name.trim() && emit('ok', name.trim())" />
    <template #footer>
      <button class="btn" @click="emit('cancel')">Cancel</button>
      <button class="btn primary" :disabled="!name.trim()" @click="emit('ok', name.trim())">OK</button>
    </template>
  </Modal>
</template>

<style scoped>
.full { width: 100%; }
</style>
