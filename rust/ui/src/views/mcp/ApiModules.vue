<script setup lang="ts">
// API modules (ADR 0060): every api module of the connections, one card each (ApiModuleCard).
import { nextTick, onMounted, onUnmounted, ref } from "vue";
import { api, type ApiModuleView } from "../../lib/api";
import { onDataEvent } from "../../lib/api-data";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import { showConnection } from "../../stores/navigation";
import ApiModuleCard from "../../components/mcp/ApiModuleCard.vue";
import Icon from "../../components/ui/Icon.vue";
import Spinner from "../../components/ui/Spinner.vue";

const mcp = useMcpCatalog();
const modules = ref<ApiModuleView[]>([]);
const loaded = ref(false);
const error = ref<string | null>(null);
const root = ref<HTMLElement | null>(null);
/** Device login: the code the user confirms in the browser (key → code). */
const deviceCodes = ref<Record<string, { userCode: string; url: string }>>({});

async function load() {
  try {
    modules.value = await api.apiModules();
  } catch (e) {
    error.value = String(e);
  } finally {
    loaded.value = true;
  }
  const key = mcp.remoteFocus;
  if (key && modules.value.some((m) => m.key === key)) {
    mcp.remoteFocus = null;
    await nextTick();
    root.value?.querySelector(`[data-key="${CSS.escape(key)}"]`)?.scrollIntoView({ block: "start" });
  }
}
onMounted(load);
const stop = onDataEvent("api-device-code", (p) => {
  deviceCodes.value = { ...deviceCodes.value, [p.key]: { userCode: p.userCode, url: p.url } };
});
onUnmounted(stop);

function replace(v: ApiModuleView) {
  modules.value = modules.value.map((m) => (m.key === v.key ? v : m));
  const { [v.key]: _done, ...rest } = deviceCodes.value;
  deviceCodes.value = rest;
}
</script>

<template>
  <div ref="root" class="apis scroll">
    <div v-if="!loaded" class="row"><Spinner /></div>
    <p v-else-if="!modules.length" class="muted empty">
      No APIs yet. Add an <b>API</b> module to a connection in Settings → Connections – a REST API with an OpenAPI or
      Swagger description, directly by URL or through the connection's tunnel.
    </p>
    <p v-if="error" class="red selectable row"><Icon name="xOctagon" />{{ error }}</p>
    <div v-for="m in modules" :key="m.key" :data-key="m.key">
      <ApiModuleCard :module="m" :device-code="deviceCodes[m.key] ?? null" @update="replace" @open="showConnection(m.connection)" />
    </div>
  </div>
</template>

<style scoped>
.apis { flex: 1; min-height: 0; padding: 12px 16px; }
.empty { max-width: 560px; }
</style>
