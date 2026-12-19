<script setup lang="ts">
// Monitor import (ADR 0058): which checks the file brings, what changes, which hosts they will call. New checks
// start paused – a file from a chat never makes MoleCP call hosts on its own. Login values are never in a file.
import { computed, ref } from "vue";
import { api, type MonitorImportReview } from "../../lib/api";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";

const props = defineProps<{ review: MonitorImportReview }>();
const emit = defineEmits<{ close: []; done: [count: number] }>();
const chosen = ref<Set<string>>(new Set(props.review.items.filter((i) => i.change !== "same").map((i) => i.id)));
const error = ref<string | null>(null);
const hosts = computed(() => [...new Set(props.review.items.filter((i) => chosen.value.has(i.id)).flatMap((i) => i.hosts))]);

function toggle(id: string) {
  const next = new Set(chosen.value);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  chosen.value = next;
}
async function apply() {
  try {
    emit("done", await api.monitorImportApply([...chosen.value]));
  } catch (e) {
    error.value = String(e);
  }
}
const CHANGE = { new: "New", changed: "Changed", same: "Same" } as const;
</script>

<template>
  <Modal :title="`Import Checks – ${review.fileName}`" :width="560" escape @close="emit('close')">
    <div class="list">
      <label v-for="i in review.items" :key="i.id" class="item">
        <input type="checkbox" :checked="chosen.has(i.id)" @change="toggle(i.id)" />
        <span class="name ellipsis">{{ i.name }}</span>
        <span class="chip" :class="i.change">{{ CHANGE[i.change] }}</span>
        <span class="muted small ellipsis">{{ i.hosts.join(", ") }}</span>
        <span v-if="i.folder && i.change === 'new'" class="muted small row" v-tip="'Goes into this folder – it is added when there is none of that name'"><Icon name="folder" :size="11" />{{ i.folder }}</span>
        <span v-else />
        <span v-if="i.needsLogin" class="orange small row" v-tip="'Login values are never part of a file – enter it in the check after the import'"><Icon name="key" :size="11" />login</span>
        <span v-if="i.broken" class="muted small row" v-tip="'The module it depends on does not exist here – choose another one after the import'"><Icon name="linkOff" :size="11" />broken</span>
      </label>
    </div>
    <p class="muted small">New checks start <b>paused</b> and hidden from AI assistants – switch them on in the list once you trust the hosts.
      <template v-if="hosts.length"> Hosts: {{ hosts.join(", ") }}.</template></p>
    <p v-if="error" class="red small">{{ error }}</p>
    <template #footer>
      <span class="spacer" />
      <button class="btn" @click="emit('close')">Cancel</button>
      <button class="btn primary" :disabled="!chosen.size" @click="apply"><Icon name="download" />Import {{ chosen.size }}</button>
    </template>
  </Modal>
</template>

<style scoped>
.list { display: flex; flex-direction: column; border: 0.5px solid var(--line); border-radius: 6px; max-height: 320px; overflow: auto; }
.item { display: grid; grid-template-columns: 18px minmax(120px, 1fr) 64px minmax(80px, 1fr) auto auto auto; gap: 8px; align-items: center; padding: 6px 8px; border-bottom: 0.5px solid var(--line); }
.item:last-child { border-bottom: none; }
.name { font-weight: 500; }
.chip { font-size: 10.5px; padding: 1px 6px; border-radius: 4px; text-align: center; background: var(--row-hover); color: var(--muted); }
.chip.new { color: var(--green); }
.chip.changed { color: var(--orange); }
</style>
