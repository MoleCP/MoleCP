<script setup lang="ts">
// Tunnel status dot + data source badge (SourceIcon): green connected, orange connecting, red failed, grey ring off;
// MY = MySQL / MariaDB, PG = PostgreSQL, CH = ClickHouse, SQ = SQLite, MG = MongoDB, RD = Redis (ADR 0054), ES = Elasticsearch (ADR 0084), SQL = not recognized, MCP = remote MCP server (ADR 0036), LOG = a server log (ADR 0062). Letter badges, no vendor
// logos (ADR 0027).
import { computed } from "vue";
import type { SourceKind, TunnelStatus } from "../../lib/api-data";

const props = defineProps<{ kind: SourceKind; tunnel: TunnelStatus["state"] }>();
const badge = computed(() => ({ mysql: "MY", postgresql: "PG", clickhouse: "CH", sqlite: "SQ", mongodb: "MG", redis: "RD", elasticsearch: "ES", sql: "SQL", mcp: "MCP", log: "LOG" })[props.kind]);
const badgeColor = computed(
  () => ({ mysql: "var(--d-badge-mysql)", postgresql: "var(--d-badge-pg)", clickhouse: "var(--d-badge-ch)", sqlite: "var(--d-badge-lite)", mongodb: "var(--d-badge-mongo)", redis: "var(--d-badge-redis)", elasticsearch: "var(--d-badge-elastic)", sql: "var(--d-badge-sql)", mcp: "var(--d-badge-mcp)", log: "var(--d-badge-log)" })[props.kind],
);
const dot = computed(() => ({ connected: "var(--d-ok)", connecting: "var(--d-orange)", failed: "var(--d-error)", disconnected: "" })[props.tunnel]);
</script>

<template>
  <svg width="36" height="16" viewBox="0 0 36 16" style="flex: none" aria-hidden="true">
    <circle v-if="dot" cx="5" cy="8" r="4" :fill="dot" />
    <circle v-else cx="5" cy="8" r="3.4" fill="none" stroke="var(--d-faint)" stroke-width="1.2" />
    <rect x="12" y="1.5" width="23" height="13" rx="3.5" :fill="badgeColor" />
    <text x="23.5" y="11" text-anchor="middle" font-size="8.5" font-weight="800" fill="#fff" font-family="-apple-system, system-ui, sans-serif">{{ badge }}</text>
  </svg>
</template>
