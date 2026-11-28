<script setup lang="ts">
// Groups: add, rename (Return), remove – a group in use cannot be removed (tooltip shows where).
import { ref } from "vue";
import { useConnections } from "../../stores/connections";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";

const emit = defineEmits<{ close: [] }>();
const sv = useConnections();
const newName = ref("");
const names = ref<Record<string, string>>({});
function add() {
  sv.addGroup(newName.value);
  newName.value = "";
}
function rename(dep: string) {
  const n = names.value[dep];
  if (n !== undefined) sv.renameGroup(dep, n);
  delete names.value[dep];
}
</script>

<template>
  <Modal title="Groups" :width="480" escape @close="emit('close')">
    <div class="deps">
      <div v-for="dep in sv.allGroups" :key="dep" class="row dep" v-tip="names[dep] !== undefined && names[dep] !== dep ? 'Press Return to rename' : ''">
        <input class="grow" :value="names[dep] ?? dep" @input="names[dep] = ($event.target as HTMLInputElement).value" @keydown.enter="rename(dep)" @blur="rename(dep)" />
        <span class="muted small count">{{ sv.connectionsIn(dep).length ? `${sv.connectionsIn(dep).length} connection${sv.connectionsIn(dep).length === 1 ? "" : "s"}` : "empty" }}</span>
        <button
          class="icon-btn"
          :disabled="sv.connectionsIn(dep).length > 0"
          v-tip="sv.connectionsIn(dep).length ? `Used by: ${sv.connectionsIn(dep).join(', ')}` : 'Remove group'"
          @click="sv.removeGroup(dep)"
        ><Icon name="trash" /></button>
      </div>
    </div>
    <div class="row add">
      <input v-model="newName" class="grow" placeholder="New group" @keydown.enter="add" />
      <button class="btn" :disabled="!newName.trim()" @click="add">Add</button>
    </div>
    <p class="muted small">Renaming changes all connections of the group (written on Save). Empty groups are kept until a connection uses them.</p>
    <template #footer>
      <button class="btn primary" @click="emit('close')">Done</button>
    </template>
  </Modal>
</template>

<style scoped>
.deps { max-height: 260px; overflow: auto; display: flex; flex-direction: column; gap: 4px; }
.count { width: 70px; text-align: right; }
.add { margin-top: 10px; }
</style>
