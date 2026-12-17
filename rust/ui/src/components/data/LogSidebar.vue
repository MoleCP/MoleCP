<script setup lang="ts">
// Data sidebar of a log (ADR 0062; user 2026-12-17, mockup `.ai/plan/mockups/data-sidebar.html` A): the session, the
// fields of the log catalog (kind, share – never values) and the files a run reads. A field's icons add a condition or
// show its top values, a double-click shows it as a column of Rows, the right-click menu has the rest. The actions are
// carried out by the LogPane (`browser.logAction`).
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { copyText } from "../../lib/api-data";
import type { LogFieldInfo, LogFileInfo } from "../../lib/api";
import { phraseQuery } from "../../lib/search";
import { useBrowser } from "./browserKey";
import { ageText, byteSize, dateText } from "./dataFormat";
import { menuIcon, openMenu, type MenuItem } from "./menu";
import { vDtip } from "./tooltip";
import DIcon from "./DIcon.vue";

const browser = useBrowser();
const search = ref("");
const fieldsOpen = ref(true);
const filesOpen = ref(true);

const source = computed(() => browser.logState?.source ?? null);
const catalog = computed(() => source.value?.catalog ?? null);
const isTable = computed(() => source.value?.format === "table");
const connected = computed(() => browser.logState?.connected === true);
const modeText = computed(() => {
  const mode = browser.logState?.mode;
  return mode === "full" ? "jq on the server" : mode === "reduced" ? "no jq – reduced" : mode === "minimal" ? "SFTP only" : "";
});
const busyText = computed(() => (browser.logBusy === "connect" ? "Connecting…" : browser.logBusy === "refresh" ? "Reading the fields…" : ""));

const fields = computed(() => {
  const query = phraseQuery(search.value);
  return (catalog.value?.fields ?? []).filter((f) => query.matches(f.name));
});
const files = computed(() => catalog.value?.files ?? []);
const chosen = computed(() => (browser.serverId ? (browser.logColumns[browser.serverId] ?? []) : []));

// age of the field list – a clock tick a minute is enough for that caption
const now = ref(Date.now());
let clock = 0;
onMounted(() => (clock = window.setInterval(() => (now.value = Date.now()), 60_000)));
onBeforeUnmount(() => window.clearInterval(clock));
const age = computed(() => {
  const updated = source.value?.updated;
  if (!updated) return null;
  const text = ageText(updated, now.value);
  if (!text) return null;
  const count = files.value.length;
  return {
    text: `Fields read ${text}${count ? ` · ${count} file${count === 1 ? "" : "s"}` : ""}`,
    tip: `The fields were read ${dateText(updated)} from a sample of the newest lines. Reload reads them again – connecting from the Data page does too.`,
    old: now.value - new Date(updated).getTime() > 24 * 3600 * 1000,
  };
});

const KIND: Record<LogFieldInfo["kind"], string> = { number: "num", text: "text", ip: "ip", time: "time", bool: "bool", list: "list", object: "obj" };
const isTime = (f: LogFieldInfo) => f.name === catalog.value?.timeField || f.kind === "time";
const fieldTip = (f: LogFieldInfo) =>
  `${f.name} · ${f.kind}${isTime(f) ? " · time field" : ""} · in ${f.percent} % of the sampled lines\n\nIcons: condition / ${isTime(f) ? "lines per hour" : "top values"} · double-click: ${chosen.value.includes(f.name) ? "hide as a column of Rows" : "show as a column of Rows"} · right-click: more`;

function topValues(f: LogFieldInfo) {
  browser.logDo(isTime(f) ? "perHour" : "top", f.name);
}

function fieldMenu(event: MouseEvent, f: LogFieldInfo) {
  event.preventDefault();
  const shown = chosen.value.includes(f.name);
  const items: MenuItem[] = isTime(f)
    ? [{ label: "Lines per Hour", hint: "Group by, per hour", icon: menuIcon("bars"), action: () => browser.logDo("perHour", f.name) }]
    : [{ label: "Top Values", hint: "Group by, top 10", icon: menuIcon("bars"), action: () => browser.logDo("top", f.name) }];
  items.push({ label: `Add Condition ${f.name} = …`, icon: menuIcon("filter"), action: () => browser.logDo("condition", f.name) });
  if (f.kind === "ip") items.push({ label: `Add Condition ${f.name} in Network …`, icon: menuIcon("filter"), action: () => browser.logDo("cidr", f.name) });
  if (!isTime(f)) {
    items.push({ label: "Add to Group by", icon: menuIcon("plus"), action: () => browser.logDo("group", f.name) });
    items.push({ label: "Top Values per Hour", icon: menuIcon("clock"), action: () => browser.logDo("topPerHour", f.name) });
  }
  if (f.kind === "number") items.push({ label: `Average of ${f.name} per Hour`, icon: menuIcon("clock"), action: () => browser.logDo("avgPerHour", f.name) });
  items.push(
    { separator: true },
    { label: shown ? "Hide as Column of Rows" : "Show as Column of Rows", hint: "Double-click", icon: menuIcon(shown ? "eye-off" : "eye"), action: () => browser.toggleLogColumn(f.name) },
    { label: "Copy Field Name", icon: menuIcon("copy"), action: () => void copyText(f.name) },
  );
  openMenu(event.clientX, event.clientY, items);
}

const fileName = (path: string) => path.slice(path.lastIndexOf("/") + 1);
function fileTip(f: LogFileInfo): string {
  const range = f.first !== null && f.last !== null ? `\nLines from ${new Date(f.first).toLocaleString()} to ${new Date(f.last).toLocaleString()}` : "";
  return `${f.path}\n${byteSize(f.size)}${f.compressed ? ", compressed" : ""}${range}`;
}
function fileMenu(event: MouseEvent, f: LogFileInfo) {
  event.preventDefault();
  openMenu(event.clientX, event.clientY, [{ label: "Copy Path", icon: menuIcon("copy"), action: () => void copyText(f.path) }]);
}
</script>

<template>
  <div class="d-col" style="flex: none; gap: 6px; padding: 0 8px 8px">
    <div v-if="busyText" class="d-row d-caption d-muted"><span class="d-spinner" style="width: 9px; height: 9px" /> {{ busyText }}</div>
    <div v-else-if="connected" class="d-row d-caption" style="gap: 4px">
      <span class="d-row d-ellipsis" style="color: var(--d-ok); gap: 4px"><DIcon name="dot" :size="9" fill /> Session open{{ modeText ? ` · ${modeText}` : "" }}</span>
      <button v-dtip="'Ends this log’s session in the Data tab'" class="d-link" @click="browser.logDisconnect()">Disconnect</button>
    </div>
    <div v-else-if="!isTable" class="d-row d-caption">
      <span class="d-muted">Not connected</span>
      <button v-dtip="'Logs in with the connection (possibly with your security key), checks what the server offers and reads the fields'" class="d-link" @click="browser.logConnect()">Connect</button>
    </div>
    <div v-if="!isTable" class="d-row">
      <input v-model="search" class="d-input d-grow" placeholder="Filter fields" />
      <button v-dtip="'Read the fields and files again (logs in when not connected)'" class="d-icon-btn" :disabled="browser.logBusy !== null" @click="browser.logRefresh()">
        <span v-if="browser.logBusy === 'refresh'" class="d-spinner" />
        <DIcon v-else name="reload" />
      </button>
    </div>
  </div>
  <div v-if="age && !isTable" v-dtip="age.tip" class="d-caption d-ellipsis" :class="age.old ? 'd-warn-text' : 'd-faint'" style="padding: 0 10px 4px">{{ age.text }}</div>
  <div v-if="isTable" class="d-caption d-muted" style="padding: 4px 10px; line-height: 1.4">A log table: it is read with SQL – open its database module in the server list.</div>
  <div v-else class="d-tree d-grow">
    <div v-if="browser.logError" class="d-error-text d-caption" style="padding: 4px 6px; white-space: pre-wrap; user-select: text">{{ browser.logError }}</div>
    <template v-if="catalog">
      <div class="d-tree-row log-sec" @click="fieldsOpen = !fieldsOpen">
        <DIcon :name="fieldsOpen || search ? 'chevron-down' : 'chevron-right'" :size="10" class="d-muted" />
        <span style="flex: 1">Fields</span>
        <span class="d-badge-count">{{ fields.length }}</span>
      </div>
      <template v-if="fieldsOpen || search">
        <div
          v-for="f in fields"
          :key="f.name"
          v-dtip="fieldTip(f)"
          class="d-tree-row log-field"
          :class="{ 'log-chosen': chosen.includes(f.name) }"
          @dblclick="browser.toggleLogColumn(f.name)"
          @contextmenu="fieldMenu($event, f)"
        >
          <span class="log-kind" :class="`log-kind-${f.kind}`">{{ KIND[f.kind] }}</span>
          <span class="d-ellipsis d-mono" style="flex: 1; font-size: 12px">{{ f.name }}</span>
          <DIcon v-if="isTime(f)" name="clock" :size="11" class="d-faint" />
          <DIcon v-if="chosen.includes(f.name)" name="eye" :size="11" style="color: var(--d-accent)" />
          <span class="log-share d-faint d-caption d-num">{{ f.percent }} %</span>
          <span class="log-acts">
            <button v-dtip="`Add a condition on ${f.name}`" class="d-icon-btn" :aria-label="`Add a condition on ${f.name}`" @click.stop="browser.logDo('condition', f.name)" @dblclick.stop>
              <DIcon name="filter" :size="12" />
            </button>
            <button v-dtip="isTime(f) ? 'Lines per hour' : `Top values of ${f.name} (Group by, top 10)`" class="d-icon-btn" :aria-label="isTime(f) ? 'Lines per hour' : `Top values of ${f.name}`" @click.stop="topValues(f)" @dblclick.stop>
              <DIcon name="bars" :size="12" />
            </button>
          </span>
        </div>
        <div v-if="!fields.length" class="d-caption d-muted" style="padding: 4px 22px">No matching fields</div>
      </template>
      <div v-if="files.length" class="d-tree-row log-sec" @click="filesOpen = !filesOpen">
        <DIcon :name="filesOpen ? 'chevron-down' : 'chevron-right'" :size="10" class="d-muted" />
        <span style="flex: 1">Files</span>
        <span class="d-badge-count">{{ files.length }}</span>
      </div>
      <template v-if="filesOpen">
        <div v-for="f in [...files].reverse()" :key="f.path" v-dtip="fileTip(f)" class="d-tree-row log-field" @contextmenu="fileMenu($event, f)">
          <DIcon name="lines" :size="12" class="d-muted" />
          <span class="d-ellipsis d-mono" style="flex: 1; font-size: 12px">{{ fileName(f.path) }}</span>
          <span class="d-faint d-caption d-num">{{ byteSize(f.size) }}</span>
        </div>
      </template>
    </template>
    <div v-else-if="!browser.logError" class="d-center d-caption">
      <span v-if="browser.logBusy" class="d-spinner" />
      <span v-else class="d-muted" style="text-align: center; line-height: 1.4">No field list yet – Connect or Reload reads the fields and files.</span>
    </div>
  </div>
</template>

<style>
.log-sec {
  font-size: 11px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.02em;
  color: var(--d-muted);
}
.log-field {
  padding-left: 20px;
}
.log-field .log-acts {
  display: none;
  gap: 1px;
}
.log-field:hover .log-acts {
  display: inline-flex;
}
.log-field:hover .log-share {
  display: none;
}
.log-acts .d-icon-btn {
  height: 18px;
  min-width: 18px;
  padding: 0;
}
.log-chosen .d-mono {
  color: var(--d-accent);
}
.log-kind {
  flex: none;
  width: 32px;
  text-align: center;
  border-radius: 3px;
  font-family: var(--d-mono);
  font-size: 10px;
  color: var(--d-muted);
  background: var(--d-hover);
}
.log-kind-number {
  color: #1c00cf;
  background: color-mix(in srgb, #1c00cf 9%, transparent);
}
.log-kind-text {
  color: #c41a16;
  background: color-mix(in srgb, #c41a16 9%, transparent);
}
.log-kind-time {
  color: #2f8f5b;
  background: color-mix(in srgb, #2f8f5b 11%, transparent);
}
.log-kind-ip {
  color: #9b2393;
  background: color-mix(in srgb, #9b2393 9%, transparent);
}
:root[data-theme="dark"] .log-kind-number {
  color: #8f9bff;
}
:root[data-theme="dark"] .log-kind-text {
  color: #ff8170;
}
:root[data-theme="dark"] .log-kind-time {
  color: #6fd39a;
}
:root[data-theme="dark"] .log-kind-ip {
  color: #e18ff0;
}
</style>
