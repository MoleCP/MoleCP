<script setup lang="ts">
// Which servers use an SSH identity, by group (file order).
import { computed } from "vue";
import type { IdentityStatus } from "../../lib/api";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";

const props = defineProps<{ identity: IdentityStatus }>();
const emit = defineEmits<{ close: [] }>();

const groups = computed(() => {
  const map = new Map<string, IdentityStatus["usedBy"]>();
  for (const use of props.identity.usedBy) {
    const list = map.get(use.group) ?? [];
    list.push(use);
    map.set(use.group, list);
  }
  return [...map.entries()].map(([group, servers]) => ({ group, servers }));
});
const assigned = computed(() => props.identity.usedBy.filter((u) => u.assigned).length);
</script>

<template>
  <Modal :title="`Connections using “${identity.name || identity.user || 'Identity'}”`" :width="440" escape @close="emit('close')">
    <p class="muted small summary">
      <template v-if="identity.usedBy.length">
        {{ identity.usedBy.length }} {{ identity.usedBy.length === 1 ? "server" : "servers" }}
        <template v-if="identity.isDefault && assigned"> · {{ assigned }} chosen personally, {{ identity.usedBy.length - assigned }} as default</template>
        <template v-else-if="identity.isDefault"> · all as default (no login of their own in the connection)</template>
      </template>
      <template v-else>Not used by any server.</template>
    </p>
    <div v-for="g in groups" :key="g.group" class="group">
      <div class="group-name">{{ g.group }} <span class="count">{{ g.servers.length }}</span></div>
      <div v-for="s in g.servers" :key="s.id" class="server">
        <Icon name="server" />
        <span class="name selectable">{{ s.name }}</span>
        <span v-if="s.assigned" class="tag" v-tip="'Chosen in Connections → Personal settings'">personal</span>
        <span v-else class="tag faint" v-tip="'No login of its own in the connection – uses the default identity'">default</span>
      </div>
    </div>
    <template #footer>
      <button class="btn primary" @click="emit('close')">Close</button>
    </template>
  </Modal>
</template>

<style scoped>
.summary { margin: 0 0 8px; }
.group { margin-bottom: 10px; }
.group-name {
  font-size: 11px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.04em; color: var(--muted);
  padding: 4px 0; border-bottom: 1px solid var(--line); margin-bottom: 2px;
}
.count { font-weight: 400; color: var(--faint); margin-left: 4px; }
.server { display: flex; align-items: center; gap: 7px; padding: 4px 2px; border-radius: 5px; }
.server:hover { background: var(--row-hover); }
.server :deep(svg) { color: var(--muted); flex: none; }
.name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.tag { font-size: 10.5px; padding: 1px 6px; border-radius: 9px; background: var(--accent-soft); color: var(--accent); }
.tag.faint { background: var(--row-hover); color: var(--muted); }
</style>
