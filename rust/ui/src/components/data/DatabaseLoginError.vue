<script setup lang="ts">
// A denied database login (ADR 0077): what is wrong in one sentence, the action that fixes it right here, a link to
// the module in Connections, and the server's own words small below. `compact`: the sidebar's few lines.
import { computed, onMounted } from "vue";
import { api } from "../../lib/api";
import { errorText, type LoginProblem } from "../../lib/api-data";
import { showDatabaseLogin } from "../../stores/navigation";
import { useSettings } from "../../stores/settings";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import { useBrowser } from "./browserKey";
import DIcon from "./DIcon.vue";
import { vDtip } from "./tooltip";

const props = defineProps<{ problem: LoginProblem; compact?: boolean }>();
const browser = useBrowser();
const st = useSettings();
const ACTION = { missing: "Set Up Login…", password: "Enter Password…", rejected: "Edit Login…" } as const;

// the other logins of the menu – Data windows do not load the settings on their own
onMounted(() => void (st.settings || st.load()));

async function assign(id: string) {
  try {
    await api.databaseLoginAssign(props.problem.source, id);
    await st.load();
    browser.loginChanged();
  } catch (e) {
    browser.message = errorText(e);
  }
}
const others = computed<MenuItem[]>(() => {
  const assigned = st.settings?.databaseLoginAssignments[props.problem.source];
  return (st.settings?.databaseLogins ?? [])
    .filter((l) => l.id !== assigned)
    .map((l) => ({ label: l.name ? `${l.name} (${l.user})` : l.user, icon: "key" as const, action: () => void assign(l.id) }));
});
</script>

<template>
  <div v-if="compact" class="d-col d-login-compact">
    <span class="d-muted">{{ problem.title }}</span>
    <button v-dtip="problem.detail" class="d-link d-row" style="gap: 4px" @click="browser.editLogin(problem.source)"><DIcon name="key" :size="12" />{{ ACTION[problem.issue] }}</button>
  </div>
  <template v-else>
    <b class="d-login-title">{{ problem.title }}</b>
    <span>{{ problem.text }}</span>
    <div class="d-row d-login-acts">
      <button class="d-btn d-primary" @click="browser.editLogin(problem.source)"><DIcon :name="problem.issue === 'rejected' ? 'pencil' : 'key'" :size="13" />{{ ACTION[problem.issue] }}</button>
      <MenuButton v-if="problem.issue === 'rejected' && others.length" :items="others" button-class="d-btn" align="left">Other Login<DIcon name="chevron-down" :size="11" /></MenuButton>
      <button v-dtip="'Shows the module with your login settings'" class="d-link d-row" style="gap: 4px" @click="showDatabaseLogin(problem.source)"><DIcon name="external" :size="12" />Open in Connections</button>
    </div>
    <span class="d-login-detail">{{ problem.detail }}</span>
  </template>
</template>

<style scoped>
.d-login-compact { align-items: center; gap: 6px; }
.d-login-title { font-size: 14px; }
.d-login-acts { flex-wrap: wrap; justify-content: center; gap: 6px 12px; padding: 2px 0; }
.d-login-acts :deep(svg) { color: inherit; }
.d-login-detail { align-self: stretch; border-top: 1px solid var(--d-line); padding-top: 8px; font: 11px/1.45 var(--d-mono); color: var(--d-muted); overflow-wrap: anywhere; white-space: pre-wrap; user-select: text; }
</style>
