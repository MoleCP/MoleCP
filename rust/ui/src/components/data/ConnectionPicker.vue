<script lang="ts">
export type Picked = { kind: "connection"; serverId: string } | { kind: "table"; serverId: string; table: string } | { kind: "query"; serverId: string; query: string };
</script>

<script setup lang="ts">
// Choice below a tab or the "+" of the Data page (ADR 0075): the sources, and for a new tab also tables (from the data
// catalogs on this computer) and saved queries by name. ↑/↓ and Return choose, Esc closes. Nothing is read from a
// server here.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { mcpApi, type DataServer, type IndexedTable } from "../../lib/api-data";
import { phraseQuery } from "../../lib/search";
import { useDataShared } from "../../stores/dataShared";
import { engineTitle } from "./dataFormat";
import DIcon from "./DIcon.vue";
import SourceIcon from "./SourceIcon.vue";

const props = defineProps<{ anchor: HTMLElement; host: string; current: string | null; onlyConnections: boolean }>();
const emit = defineEmits<{ pick: [choice: Picked]; close: [] }>();
const shared = useDataShared();

/** Tables / queries listed at once – more need a longer text */
const AT_MOST = 30;
const WIDTH = 340;
const search = ref("");
const active = ref(0);
const box = ref<HTMLElement | null>(null);
const input = ref<HTMLInputElement | null>(null);
const index = ref<IndexedTable[]>([]);

const rect = props.anchor.getBoundingClientRect();
const place = { left: `${Math.max(6, Math.min(rect.left, window.innerWidth - WIDTH - 6))}px`, top: `${rect.bottom + 3}px`, width: `${WIDTH}px`, maxHeight: `${Math.max(160, Math.min(460, window.innerHeight - rect.bottom - 12))}px` };

const typeOf = (s: DataServer) => (s.kind === "mcp" ? "MCP server" : s.kind === "log" ? "Log" : engineTitle(s.engine));
interface Row {
  key: string;
  server: DataServer;
  title: string;
  detail: string;
  icon: string | null;
  choice: Picked;
}
const sections = computed(() => {
  const query = phraseQuery(search.value);
  const connections = shared.servers
    .filter((s) => query.matches(s.title, typeOf(s)))
    .map<Row>((s) => ({ key: `c${s.id}`, server: s, title: s.title, detail: typeOf(s), icon: null, choice: { kind: "connection", serverId: s.id } }));
  const out = [{ title: "Connections", rows: connections }];
  if (props.onlyConnections || query.empty) return out;
  const tables: Row[] = [];
  for (const t of index.value) {
    if (tables.length >= AT_MOST) break;
    if (!query.matches(t.name)) continue;
    for (const id of t.servers) {
      const server = shared.server(id);
      if (server) tables.push({ key: `t${id}|${t.name}`, server, title: t.name, detail: server.title, icon: "table", choice: { kind: "table", serverId: id, table: t.name } });
    }
  }
  const queries: Row[] = [];
  for (const server of shared.servers) {
    for (const q of shared.list(server.id)) {
      if (queries.length < AT_MOST && q.sql.trim() && query.matches(q.name)) queries.push({ key: `q${q.id}`, server, title: q.name, detail: server.title, icon: "cursor", choice: { kind: "query", serverId: server.id, query: q.id } });
    }
  }
  out.push({ title: "Tables", rows: tables.slice(0, AT_MOST) }, { title: "Queries", rows: queries });
  return out;
});
const rows = computed(() => sections.value.flatMap((s) => s.rows));
watch(search, () => (active.value = 0));

function choose(row: Row | undefined) {
  if (row) emit("pick", row.choice);
}
function key(event: KeyboardEvent) {
  if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    emit("close");
  } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    const count = rows.value.length;
    if (count) active.value = (active.value + (event.key === "ArrowDown" ? 1 : -1) + count) % count;
    void nextTick(() => box.value?.querySelector(".cp-on")?.scrollIntoView({ block: "nearest" }));
  } else if (event.key === "Enter") {
    event.preventDefault();
    choose(rows.value[active.value]);
  }
}

const outside = (event: MouseEvent) => {
  if (!(event.target instanceof Node && box.value?.contains(event.target))) emit("close");
};
const close = () => emit("close");
onMounted(async () => {
  window.addEventListener("mousedown", outside);
  window.addEventListener("resize", close);
  await nextTick();
  input.value?.focus();
  if (props.onlyConnections) return;
  index.value = await mcpApi.catalogIndex().catch(() => []);
  // saved queries of connections no tab has shown yet
  for (const s of shared.servers) if (s.kind !== "log" && !shared.list(s.id).length) void shared.loadQueries(props.host, s.id).catch(() => undefined);
});
onBeforeUnmount(() => {
  window.removeEventListener("mousedown", outside);
  window.removeEventListener("resize", close);
});
</script>

<template>
  <Teleport to="body">
    <div ref="box" class="d-float cp-box" :style="place" @keydown="key">
      <div style="padding: 8px 8px 6px">
        <input ref="input" v-model="search" class="d-input" style="width: 100%" :placeholder="onlyConnections ? 'Search connection' : 'Search connection, table or query'" />
      </div>
      <div class="cp-list" role="listbox">
        <template v-for="section in sections" :key="section.title">
          <div v-if="section.rows.length && !onlyConnections" class="d-menu-header">{{ section.title }}</div>
          <div
            v-for="row in section.rows"
            :key="row.key"
            class="cp-row"
            :class="{ 'cp-on': rows[active]?.key === row.key }"
            role="option"
            :aria-selected="rows[active]?.key === row.key"
            :title="row.title"
            @mousemove="active = rows.findIndex((r) => r.key === row.key)"
            @click="choose(row)"
          >
            <SourceIcon v-if="!row.icon" :kind="row.server.kind" :tunnel="row.server.tunnel.state" />
            <DIcon v-else :name="row.icon" :size="13" />
            <span class="d-ellipsis" style="flex: 1">{{ row.title }}</span>
            <DIcon v-if="onlyConnections && row.title === current" name="check" :size="12" />
            <span class="cp-detail d-ellipsis">{{ row.detail }}</span>
          </div>
        </template>
        <div v-if="!rows.length" class="d-caption d-muted" style="padding: 8px 10px">Nothing found</div>
      </div>
    </div>
  </Teleport>
</template>

<style>
.cp-box {
  position: fixed;
  z-index: 7000;
  display: flex;
  flex-direction: column;
  background: var(--d-control);
  border-radius: 9px;
  box-shadow: var(--d-shadow);
}
.cp-list {
  overflow-y: auto;
  padding: 0 5px 6px;
}
.cp-row {
  display: flex;
  align-items: center;
  gap: 7px;
  height: 25px;
  padding: 0 7px;
  border-radius: 5px;
  cursor: default;
  user-select: none;
}
.cp-detail {
  flex: 0 1 auto;
  max-width: 45%;
  font-size: 11px;
  color: var(--d-muted);
}
.cp-row.cp-on {
  background: var(--d-accent);
  color: #fff;
}
.cp-row.cp-on .cp-detail {
  color: rgba(255, 255, 255, 0.85);
}
</style>
