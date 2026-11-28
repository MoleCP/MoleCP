<script setup lang="ts">
// "Test Login" with the values of the draft (also unsaved); offers to pin the host key it saw.
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { api, type LoginTestResult, type ConnectionDraft } from "../../lib/api";
import { onEvent } from "../../stores/events";
import { useOverview } from "../../stores/overview";
import { useConnections } from "../../stores/connections";
import FormRow from "../ui/FormRow.vue";
import FormSection from "../ui/FormSection.vue";
import Icon from "../ui/Icon.vue";
import Spinner from "../ui/Spinner.vue";

const props = defineProps<{ draft: ConnectionDraft; canTest: boolean }>();
const o = useOverview();
const sv = useConnections();
const result = ref<LoginTestResult | null>(null);

async function load() {
  result.value = await api.loginTestResult(props.draft.id).catch(() => null);
}
watch(() => props.draft.id, load, { immediate: true });
const off = onEvent((e) => {
  // the engine reports progress as `login-test:<draftId>` (the mock as `test:<draftId>`)
  if (e.kind === "status" && (e.server === `login-test:${props.draft.id}` || e.server === `test:${props.draft.id}`)) void load();
});
onBeforeUnmount(off);

async function start() {
  await o.run(() => api.loginTestStart(props.draft, sv.drafts));
  await load();
}
const keys = computed(() => {
  const r = result.value;
  if (!r) return [];
  const rows: { fp: string; sftp: boolean; pinned: string[] }[] = [];
  if (r.hostKey) rows.push({ fp: r.hostKey, sftp: false, pinned: r.pinned });
  if (r.sftpHostKey) rows.push({ fp: r.sftpHostKey, sftp: true, pinned: r.sftpPinned });
  return rows;
});
</script>

<template>
  <FormSection title="Test" footer="May ask for passphrase, PIN, password or a touch of the security key – like a real connection.">
    <FormRow>
      <button
        class="btn"
        :disabled="!canTest || !!result?.running || !!o.blocker"
        v-tip="o.blocker ?? 'Logs in once with these settings (ssh, and sftp into the remote path)'"
        @click="start"
      >Test Login</button>
      <template v-if="result?.running"><Spinner /><span class="muted">{{ result.running }}</span></template>
    </FormRow>
    <FormRow v-for="(step, i) in result?.steps ?? []" :key="i">
      <span class="row selectable" :class="step.ok ? 'green' : 'red'"><Icon :name="step.ok ? 'checkCircle' : 'xOctagon'" />{{ step.text }}</span>
    </FormRow>
    <FormRow v-for="k in keys" :key="k.fp">
      <span class="mono small ellipsis grow selectable">{{ k.sftp ? "Mount host key" : "Host key" }}  {{ k.fp }}</span>
      <span v-if="k.pinned.includes(k.fp)" class="muted">pinned</span>
      <button
        v-else
        class="btn"
        v-tip="k.pinned.length ? 'The server shows a different key than the pinned one – only add it if the server\'s admin confirms the change' : 'Trust only this host key from now on (saved with the connection)'"
        @click="sv.pin(draft, k.fp, k.sftp)"
      >{{ k.pinned.length ? "Pin (differs!)" : "Pin" }}</button>
    </FormRow>
  </FormSection>
</template>
