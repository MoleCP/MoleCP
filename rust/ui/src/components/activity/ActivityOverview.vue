<script setup lang="ts">
// A past day at a glance (ADR 0087): calls per hour, busiest targets, slowest calls, size of the answers per assistant.
// Every bar is a filter of the list below. Computed in Rust from the whole day file (`mcp_log::overview`).
import { computed } from "vue";
import type { ActivityOverview } from "../../lib/api";
import { bytesText, targetKeyTitle, useMcpActivity } from "../../stores/mcpActivity";
import { vDtip } from "../data/tooltip";
import Icon from "../ui/Icon.vue";

const props = defineProps<{ data: ActivityOverview }>();
const act = useMcpActivity();

/** From the first to the last hour with calls, at least 8 bars – empty hours in between stay visible. */
const hours = computed(() => {
  const all = props.data.hours.map((h, hour) => ({ hour, ...h, total: h.ok + h.problems }));
  const used = all.filter((h) => h.total);
  if (!used.length) return [];
  let first = used[0]!.hour;
  let last = used[used.length - 1]!.hour;
  while (last - first < 7) {
    if (last < 23) last += 1;
    if (last - first < 7 && first > 0) first -= 1;
  }
  return all.slice(first, last + 1);
});
const most = computed(() => Math.max(1, ...hours.value.map((h) => h.total)));
const width = (n: number, list: { count: number }[]) => `${Math.max(1, (n / Math.max(1, list[0]?.count ?? 1)) * 100)}%`;
const duration = (ms = 0) => (ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`);
const span = (ms: number) => (ms < 90_000 ? `${Math.max(1, Math.round(ms / 1000))} seconds` : ms < 5_400_000 ? `${Math.round(ms / 60_000)} minutes` : `${Math.round(ms / 3_600_000)} hours`);
</script>

<template>
  <div class="ov">
    <section>
      <h3>Calls per hour<span class="key"><i class="ok" />OK</span><span class="key"><i class="bad" />Not OK</span></h3>
      <div class="bars">
        <button
          v-for="h in hours"
          :key="h.hour"
          :class="{ off: act.filter.hour !== null && act.filter.hour !== h.hour }"
          :aria-label="`${h.hour}:00, ${h.total} calls, ${h.problems} not OK`"
          :aria-pressed="act.filter.hour === h.hour"
          v-dtip="`${h.hour}:00–${h.hour + 1}:00 · ${h.total} call(s)${h.problems ? `, ${h.problems} not OK` : ''}`"
          @click="act.pickHour(h.hour)"
        >
          <em v-if="h.total === most">{{ h.total }}</em>
          <i v-if="h.ok" class="ok" :style="{ height: `${(h.ok / most) * 82}%` }" />
          <i v-if="h.problems" class="bad" :style="{ height: `${(h.problems / most) * 82}%` }" />
        </button>
      </div>
      <div class="axis"><span v-for="h in hours" :key="h.hour">{{ h.hour }}</span></div>
    </section>
    <section>
      <h3>Busiest targets<span>calls</span></h3>
      <button v-for="t in data.targets" :key="t.name" class="row" :class="{ on: act.filter.targets.includes(t.name) }" @click="act.pick('target', [t.name], false)">
        <span class="d-ellipsis" :title="targetKeyTitle(t.name)">{{ targetKeyTitle(t.name) }}</span><u :style="{ width: width(t.count, data.targets) }" /><span class="d-num">{{ t.count }}</span>
      </button>
    </section>
    <section>
      <h3>Slowest calls</h3>
      <button v-for="e in data.slowest" :key="e.id" class="slow" v-dtip="'Show this call in the list'" @click="act.showCall(e)">
        <b class="d-num">{{ duration(e.ms) }}</b><span class="d-muted name d-ellipsis">{{ e.tool }}</span><span class="d-ellipsis d-mono">{{ e.request ?? e.target ?? "" }}</span>
      </button>
    </section>
    <section>
      <h3>Answers per assistant<span>size</span></h3>
      <button v-for="c in data.clients" :key="c.name" class="row" :class="{ on: act.filter.clients.includes(c.name) }" @click="act.pick('client', [c.name], false)">
        <span class="d-ellipsis">{{ c.name }}</span><u :style="{ width: width(c.count, data.clients) }" /><span class="d-num">{{ bytesText(c.count) }}</span>
      </button>
      <button v-if="data.repeated" class="slow repeat" v-dtip="'Show these calls'" @click="act.pickRequest(data.repeated)">
        <Icon name="history" :size="13" /><span>{{ data.repeated.client }} sent the same <b>{{ data.repeated.tool }}</b> request {{ data.repeated.count }} times within {{ span(data.repeated.spanMs) }}</span>
      </button>
    </section>
  </div>
</template>

<style scoped>
.ov { flex: none; display: grid; grid-template-columns: 1.6fr 1fr; border-bottom: 1px solid var(--d-line); max-height: 46%; overflow-y: auto; }
section { padding: 9px 14px 10px; min-width: 0; border-bottom: 1px solid var(--d-line-soft); }
section:nth-child(odd) { border-right: 1px solid var(--d-line-soft); }
section:nth-last-child(-n + 2) { border-bottom: none; }
h3 { display: flex; align-items: baseline; gap: 10px; margin: 0 0 6px; font-size: 12px; font-weight: 600; }
h3 span { font-weight: 400; font-size: 11px; color: var(--d-muted); }
.key { display: inline-flex; align-items: center; gap: 5px; }
.key i { width: 8px; height: 8px; border-radius: 2px; }
i.ok { background: var(--d-accent); }
i.bad { background: var(--d-error); }
.bars { display: flex; align-items: flex-end; gap: 3px; height: 104px; }
.bars button { flex: 1; min-width: 0; height: 100%; padding: 0; border: none; background: none; display: flex; flex-direction: column; justify-content: flex-end; align-items: center; gap: 2px; cursor: pointer; border-radius: 4px 4px 0 0; }
.bars button:hover { background: var(--d-hover); }
.bars i { display: block; width: 100%; max-width: 24px; min-height: 2px; }
.bars i:first-of-type { border-radius: 3px 3px 0 0; }
.bars .off i { opacity: 0.3; }
.bars em { font-style: normal; font-size: 11px; color: var(--d-fg); }
.axis { display: flex; gap: 3px; border-top: 1px solid var(--d-line); padding-top: 2px; font-size: 10.5px; color: var(--d-muted); }
.axis span { flex: 1; text-align: center; min-width: 0; }
.row, .slow { width: 100%; border: none; background: none; color: inherit; font: inherit; font-size: 12px; text-align: left; padding: 2px 4px; border-radius: 4px; cursor: pointer; }
.row:hover, .slow:hover, .row.on { background: var(--d-accent-soft); }
.row { display: grid; grid-template-columns: 120px minmax(0, 1fr) 58px; align-items: center; gap: 8px; }
.row u { display: block; height: 8px; border-radius: 0 4px 4px 0; background: var(--d-accent); }
.row span:last-child { text-align: right; }
.slow { display: flex; align-items: center; gap: 8px; min-width: 0; }
.slow > b { flex: none; width: 48px; text-align: right; font-weight: 600; }
.slow .name { flex: none; width: 96px; }
.repeat { margin-top: 5px; align-items: flex-start; }
@media (max-width: 760px) {
  .ov { grid-template-columns: minmax(0, 1fr); }
  section { border-right: none !important; border-bottom: 1px solid var(--d-line-soft) !important; }
}
</style>
