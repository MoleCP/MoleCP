<script setup lang="ts">
// Settings → Connections: login and tool review of the connection's MCP modules (ADR 0034), right below the modules – the
// same card as MCP → Remote Servers, each links to the other place (user's wish 2026-11-26: Settings → MCP was hard to
// find). Only on this machine, applied immediately; shown for saved modules (keyed `<connection id>/<module>`).
import { computed, ref, watch } from "vue";
import { api, type ConnectionDraft, type RemoteServerView } from "../../lib/api";
import { showRemoteMcpServer } from "../../stores/navigation";
import RemoteServerCard from "../mcp/RemoteServerCard.vue";
import FormSection from "../ui/FormSection.vue";

const props = defineProps<{ draft: ConnectionDraft }>();
const views = ref<RemoteServerView[]>([]);
const modules = computed(() => props.draft.modules.filter((m) => m.type === "mcp"));
const keys = computed(() => (props.draft.uid ? modules.value.map((m) => `${props.draft.uid}/${m.name.trim()}`) : []));

async function load() {
  if (!keys.value.length) {
    views.value = [];
    return;
  }
  try {
    const all = await api.remoteMcpList();
    views.value = keys.value.map((k) => all.find((v) => v.key === k)).filter((v): v is RemoteServerView => !!v);
  } catch {
    views.value = [];
  }
}
watch(() => keys.value.join("\n"), () => void load(), { immediate: true });

function replace(v: RemoteServerView) {
  views.value = views.value.map((x) => (x.key === v.key ? v : x));
}
/** MCP modules that are new or renamed – their login exists only after saving. */
const unsaved = computed(() => modules.value.length - views.value.length);
</script>

<template>
  <FormSection
    v-if="modules.length"
    title="MCP login and tools"
    footer="Only on this machine – not saved in the connection or exported. Only tools you confirmed reach your AI assistant and the Data tab."
  >
    <RemoteServerCard v-for="v in views" :key="v.key" :server="v" link="mcpTab" @update="replace" @open="showRemoteMcpServer(v.key)" />
    <span v-if="unsaved > 0" class="muted small">Save the connection first – then you can log in and review the tools of {{ unsaved === 1 ? "the new MCP module" : "the new MCP modules" }} here.</span>
  </FormSection>
</template>
