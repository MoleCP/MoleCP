<script setup lang="ts">
// Database login per server (for MCP and the data catalog) – the password stays in the secret store.
import { computed, ref } from "vue";
import { api, type DatabaseEngine, type DatabaseLogin } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import DatabaseLoginModal from "./DatabaseLoginModal.vue";

const props = defineProps<{ server: string; engine: DatabaseEngine; sshUser: string }>();
const emit = defineEmits<{ changed: [] }>();
const o = useOverview();
const st = useSettings();
const editing = ref<{ login: DatabaseLogin | null } | null>(null);
const logins = computed(() => st.settings?.databaseLogins ?? []);
const assigned = computed(() => st.settings?.databaseLoginAssignments[props.server] ?? "");
const current = computed(() => logins.value.find((l) => l.id === assigned.value) ?? null);
const title = (l: DatabaseLogin) => (l.name ? `${l.name} (${l.user})` : l.user);

function change(e: Event) {
  const value = (e.target as HTMLSelectElement).value;
  if (value === "new") {
    (e.target as HTMLSelectElement).value = assigned.value;
    editing.value = { login: null };
    return;
  }
  void o.run(async () => {
    await api.databaseLoginAssign(props.server, value || null);
    await st.load();
    emit("changed");
  });
}
</script>

<template>
  <select :value="assigned" class="picker" @change="change">
    <option value="">{{ engine === "mysql" ? `SSH user ${sshUser} (auth_socket)` : engine === "mongodb" || engine === "redis" || engine === "elasticsearch" ? "No login (no password)" : `SSH user ${sshUser}, no password` }}</option>
    <option v-for="l in logins" :key="l.id" :value="l.id">{{ title(l) }}</option>
    <option value="new">New Login…</option>
  </select>
  <button v-if="current" class="link" @click="editing = { login: current }">Edit…</button>
  <DatabaseLoginModal v-if="editing" :login="editing.login" :server="server" :engine="engine" @saved="emit('changed')" @close="(editing = null), st.load()" />
</template>

<style scoped>
.picker { max-width: 280px; }
</style>
