<script setup lang="ts">
// Database login of a server: the SSH user (MySQL auth_socket / PostgreSQL without password) or a saved login
// (reusable for several servers). "New Login…" / "Edit…" open the login sheet. Reusable in Connections.
import { computed } from "vue";
import type { Engine } from "../../lib/api-data";
import { useMcpCatalog } from "../../stores/mcpCatalog";

const props = defineProps<{ serverId: string; engine: Engine; sshUser: string }>();
const store = useMcpCatalog();
const current = computed(() => store.logins.assignments[props.serverId] ?? "");
const login = computed(() => store.loginFor(props.serverId));

function change(value: string) {
  if (value === "new") {
    store.newLogin(props.serverId, props.engine);
    return;
  }
  // the catalog is collected again by the engine (access may differ with the other login)
  if (value !== current.value) void store.assign(props.serverId, value || null);
}
</script>

<template>
  <span class="d-row" style="gap: 8px">
    <select class="d-select" :value="current" @change="change(($event.target as HTMLSelectElement).value)">
      <option value="">{{ engine === "mysql" ? `SSH user ${sshUser} (auth_socket)` : engine === "mongodb" || engine === "redis" || engine === "elasticsearch" ? "No login (no password)" : `SSH user ${sshUser}, no password` }}</option>
      <option v-for="l in store.logins.logins" :key="l.id" :value="l.id">{{ l.title }}</option>
      <option value="new">New Login…</option>
    </select>
    <button v-if="login" class="d-link" @click="store.editLogin(login, engine)">Edit…</button>
  </span>
</template>
