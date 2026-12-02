<script setup lang="ts">
// Tools from outside the app a feature needs: status + the install command in a terminal-like block (copy, "Open
// Terminal" = an empty window) with remarks below it. The app never runs brew/apt itself (user 2026-12-02: kept so).
import { onMounted, ref } from "vue";
import { api, type Requirement } from "../../lib/api";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";
import SettingsRow from "./SettingsRow.vue";
import TerminalCommand from "./TerminalCommand.vue";

const st = useSettings();
const list = ref<Requirement[]>([]);
const terminalError = ref<string | null>(null);
async function load() {
  list.value = await api.requirements().catch(() => []);
  await st.load();
}
onMounted(load);
</script>

<template>
  <SettingsRow v-for="r in list" :key="r.id" :label="r.name">
    <div class="row">
      <span v-if="r.installed" class="green row"><Icon name="checkCircle" />installed</span>
      <template v-else>
        <span class="row orange">
          <Icon name="warning" />
          {{ r.detail ? "outdated" : "missing" }}
        </span>
        <button v-if="r.actionTitle" class="btn" @click="api.requirementAction(r.id).then(load)">{{ r.actionTitle }}</button>
      </template>
    </div>
    <span class="muted">{{ r.detail ?? `for ${r.feature}` }}</span>
    <TerminalCommand v-if="!r.installed && r.command" :command="r.command" @error="terminalError = $event" />
    <span v-if="r.note" class="muted note">{{ r.note }}</span>
  </SettingsRow>
  <SettingsRow v-if="!list.length" label="">
    <span class="muted">Nothing needed right now. Tools show up here as soon as a connection you use in Connect needs them –
      e.g. sshfs for a mount module, a database client for a database module.</span>
  </SettingsRow>
  <SettingsRow label="">
    <div class="row">
      <button class="btn" @click="load">Check Again</button>
      <span class="muted">Paste the copied command into a terminal – it may ask for your password.</span>
    </div>
    <span v-if="terminalError" class="orange">{{ terminalError }}</span>
  </SettingsRow>
</template>

<style scoped>
.note { max-width: 560px; }
</style>
