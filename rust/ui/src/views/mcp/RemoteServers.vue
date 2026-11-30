<script setup lang="ts">
// Remote MCP servers (ADR 0034): every mcp module of the connections, one card each (RemoteServerCard – the same card
// as in Settings → Connections → MCP module → Your settings; each links to the other place).
import { nextTick, onMounted, ref } from "vue";
import { api, type RemoteServerView } from "../../lib/api";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import { showConnection } from "../../stores/navigation";
import RemoteServerCard from "../../components/mcp/RemoteServerCard.vue";
import Icon from "../../components/ui/Icon.vue";
import Spinner from "../../components/ui/Spinner.vue";

const mcp = useMcpCatalog();
const servers = ref<RemoteServerView[]>([]);
const loaded = ref(false);
const error = ref<string | null>(null);
const root = ref<HTMLElement | null>(null);

async function load() {
  try {
    servers.value = await api.remoteMcpList();
  } catch (e) {
    error.value = String(e);
  } finally {
    loaded.value = true;
  }
  // opened from Settings → Connections: show that server
  const key = mcp.remoteFocus;
  mcp.remoteFocus = null;
  if (key) {
    await nextTick();
    root.value?.querySelector(`[data-key="${CSS.escape(key)}"]`)?.scrollIntoView({ block: "start" });
  }
}
onMounted(load);

function replace(v: RemoteServerView) {
  servers.value = servers.value.map((s) => (s.key === v.key ? v : s));
}
</script>

<template>
  <div ref="root" class="remote scroll">
    <div v-if="!loaded" class="row"><Spinner /></div>
    <p v-else-if="!servers.length" class="muted empty">
      No remote MCP servers yet. Add an <b>MCP server</b> module to a connection in Settings → Connections (directly by URL or
      through the connection's tunnel).
    </p>
    <p v-if="error" class="red selectable row"><Icon name="xOctagon" />{{ error }}</p>
    <div v-for="s in servers" :key="s.key" :data-key="s.key">
      <RemoteServerCard :server="s" link="connection" @update="replace" @open="showConnection(s.connection)" />
    </div>
  </div>
</template>

<style scoped>
.remote { flex: 1; min-height: 0; padding: 12px 16px; }
.empty { max-width: 560px; }
</style>
