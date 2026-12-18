<script setup lang="ts">
// Monitor tab (ADR 0058): the checks with their level (own color + icon), filter by level and text (`|` = or),
// per check notifications and AI access, details of the selected check with its messages (distinct results, ADR 0058
// addendum 2026-12-18), a right-click menu per check (Edit, Use as Template, Open in Browser, …) and a double-click
// that shows the messages (or opens the editor when the check cannot run). The checks run in Rust (`molecp_data::monitor`); this view only shows the state the "monitor" event brings.
import { computed, ref } from "vue";
import { api, type MonitorCheckView, type MonitorImportReview, type MonitorMcp, type MonitorState } from "../lib/api";
import { barColor, seenSpan, STATE_LOOK } from "../lib/monitorLevels";
import { showContextMenu } from "../lib/contextMenu";
import { phraseQuery } from "../lib/search";
import { moved, useDragSort } from "../lib/dragSort";
import { STATE_ORDER, useMonitor } from "../stores/monitor";
import CheckEditor from "../components/monitor/CheckEditor.vue";
import ExportDialog from "../components/monitor/ExportDialog.vue";
import ImportReview from "../components/monitor/ImportReview.vue";
import Messages from "../components/monitor/Messages.vue";
import Empty from "../components/ui/Empty.vue";
import Icon from "../components/ui/Icon.vue";
import MenuButton, { type MenuItem } from "../components/ui/MenuButton.vue";

const m = useMonitor();
m.start();

const filter = ref("");
const level = ref<MonitorState | "all">("all");
const selectedId = ref<string | null>(null);
/** The editor: an existing check (`id`), a new one, or a new one prefilled from `template` ("Use as Template"). */
const editing = ref<{ id: string | null; template?: string } | null>(null);
const exporting = ref(false);
const importing = ref<MonitorImportReview | null>(null);
/** The messages dialog: a check and the message to open on (`null` = its last result). */
const messagesOf = ref<{ id: string; seq: number | null } | null>(null);
// the live check – its messages count up while the dialog is open; a deleted check closes it
const messagesCheck = computed(() => m.checks.find((c) => c.id === messagesOf.value?.id) ?? null);
const notice = ref<string | null>(null);
const confirmDelete = ref<string | null>(null);

const counts = computed(() => {
  const map = new Map<MonitorState, number>();
  for (const c of m.checks) map.set(c.state, (map.get(c.state) ?? 0) + 1);
  return STATE_ORDER.filter((s) => map.get(s)).map((s) => ({ state: s, count: map.get(s) ?? 0 }));
});
const rows = computed(() => {
  const q = phraseQuery(filter.value);
  return m.checks
    .filter((c) => level.value === "all" || c.state === level.value)
    .filter((c) => q.matches(c.name, c.url, c.summary, c.dependency, STATE_LOOK[c.state].title));
});
// Checks sort by drag and drop (handle at the row's left edge) – only while every check is shown
const sorter = useDragSort((from, to) => void m.run(() => api.monitorOrder(moved(m.checks, from, to).map((c) => c.id))));
const canSort = computed(() => rows.value.length > 1 && rows.value.length === m.checks.length);
const selected = computed(() => m.checks.find((c) => c.id === selectedId.value) ?? rows.value[0] ?? null);

const MCP_NEXT: Record<MonitorMcp, MonitorMcp> = { off: "status", status: "content", content: "off" };
const MCP_TIP: Record<MonitorMcp, string> = {
  off: "AI assistants: off – click for status only",
  status: "AI assistants: status only – click for status + page text",
  content: "AI assistants: status + page text – click for off",
};

const time = (unix: number | null) => (unix ? new Date(unix * 1000).toLocaleTimeString() : "–");
const every = (s: number) => (s < 60 ? `${s} s` : s < 3600 ? `${s / 60} min` : `${s / 3600} h`);

function muteItems(c: MonitorCheckView): MenuItem[] {
  const tomorrow = new Date();
  tomorrow.setDate(tomorrow.getDate() + 1);
  tomorrow.setHours(8, 0, 0, 0);
  const untilTomorrow = Math.min(1440, Math.max(1, Math.round((tomorrow.getTime() - Date.now()) / 60000)));
  const items: MenuItem[] = [
    { label: "Mute 1 hour", action: () => void m.run(() => api.monitorMute(c.id, 60)) },
    { label: "Mute 4 hours", action: () => void m.run(() => api.monitorMute(c.id, 240)) },
    { label: "Mute until tomorrow 8:00", action: () => void m.run(() => api.monitorMute(c.id, untilTomorrow)) },
  ];
  if (c.mutedUntil) items.unshift({ label: "Unmute", action: () => void m.run(() => api.monitorMute(c.id, null)) }, { divider: true });
  return items;
}

/** The check runs on a request only while it is active and has what it needs (dependency, login value). */
const canCheck = (c: MonitorCheckView) => c.active && !c.checking && c.state !== "broken" && c.state !== "login";
const canOpen = (c: MonitorCheckView) => c.state !== "broken";

/** Double-click: the messages – what the check saw and its result, the usual question after an error (user,
 *  2026-12-11). A check that cannot run (dependency gone, login missing) opens the editor instead, where the missing
 *  piece is set. */
function quick(c: MonitorCheckView) {
  selectedId.value = c.id;
  if (c.state === "broken" || c.state === "login") editing.value = { id: c.id };
  else showMessages(c);
}

function showMessages(c: MonitorCheckView, seq: number | null = null) {
  messagesOf.value = { id: c.id, seq };
}

function openPage(c: MonitorCheckView) {
  void m.run(() => api.monitorOpenPage(c.id));
}

/** Right-click menu of a check – flat: the actions below the list plus "Use as Template" and the URL. */
function rowMenu(e: MouseEvent, c: MonitorCheckView) {
  selectedId.value = c.id;
  confirmDelete.value = null;
  const broken = c.state === "broken";
  const items: MenuItem[] = [
    { label: broken ? "Choose Dependency…" : "Edit…", icon: broken ? "link" : "pencil", action: () => (editing.value = { id: c.id }) },
    { label: "Use as Template for a New Check…", icon: "copy", action: () => (editing.value = { id: null, template: c.id }) },
    { divider: true },
    { label: "Check Now", icon: "refresh", disabled: !canCheck(c), action: () => void m.run(() => api.monitorCheckNow(c.id)) },
    { label: "Show Messages", icon: "log", action: () => showMessages(c) },
    { label: "Open in Browser", icon: "openExternal", disabled: !canOpen(c), action: () => openPage(c) },
    { label: "Copy URL", icon: "copy", action: () => void api.copyText(c.url) },
    { divider: true },
    { label: c.active ? "Pause" : "Resume", icon: c.active ? "pause" : "play", action: () => void m.run(() => api.monitorSetActive(c.id, !c.active)) },
    ...muteItems(c),
  ];
  showContextMenu(e, items);
}

async function pickImport() {
  try {
    importing.value = await api.monitorImportPick();
  } catch (e) {
    m.error = String(e);
  }
}
async function remove(c: MonitorCheckView) {
  if (confirmDelete.value !== c.id) {
    confirmDelete.value = c.id;
    return;
  }
  confirmDelete.value = null;
  await m.run(() => api.monitorDelete(c.id));
}
</script>

<template>
  <div class="tab">
    <div class="toolbar row">
      <label class="search row">
        <Icon name="search" class="muted" />
        <input v-model="filter" type="search" placeholder="Filter checks – a|b finds either" />
      </label>
      <div class="chips row">
        <button class="chip" :class="{ on: level === 'all' }" @click="level = 'all'">All {{ m.checks.length }}</button>
        <button v-for="c in counts" :key="c.state" class="chip" :class="{ on: level === c.state }" v-tip="STATE_LOOK[c.state].title" @click="level = level === c.state ? 'all' : c.state">
          <Icon :name="STATE_LOOK[c.state].icon" :style="{ color: STATE_LOOK[c.state].color }" :size="12" />{{ c.count }}
        </button>
      </div>
      <span class="spacer" />
      <button class="btn" :disabled="!m.checks.some((c) => c.active)" @click="m.run(() => api.monitorCheckNow(null))"><Icon name="refresh" />Check All Now</button>
      <button class="btn" @click="editing = { id: null }"><Icon name="plus" />New Check</button>
      <button class="icon-btn grey" aria-label="Import checks" v-tip="'Import checks from a file'" @click="pickImport"><Icon name="download" /></button>
      <button class="icon-btn grey" aria-label="Export checks" v-tip="'Export checks to a file (never login values)'" :disabled="!m.checks.length" @click="exporting = true"><Icon name="upload" /></button>
    </div>
    <div v-if="m.error || notice" class="msg row" :class="m.error ? 'red' : 'muted'">
      <Icon :name="m.error ? 'warning' : 'checkCircle'" /><span class="selectable grow">{{ m.error ?? notice }}</span>
      <button class="icon-btn grey" aria-label="Close" @click="m.error = null; notice = null"><Icon name="x" /></button>
    </div>
    <div class="divider" />

    <Empty v-if="!m.view" title="Loading…" />
    <Empty v-else-if="m.view.loadError" icon="warning" title="monitors.yaml could not be read" :description="`${m.view.loadError}\n\nNothing runs and nothing is saved until the file is fixed.`" />
    <Empty v-else-if="!m.checks.length" icon="heartbeat" title="Watch your web pages" description="A check calls a status or HTML page on a schedule – directly or through a connection's tunnel – and raises notice, warning, failure or blocker by your rules.">
      <button class="btn primary" @click="editing = { id: null }"><Icon name="plus" />New Check</button>
      <button class="link" @click="pickImport"><Icon name="download" />Import checks…</button>
    </Empty>
    <Empty v-else-if="!rows.length" icon="search" :title="`No checks match`" description="Change the filter or the level." />
    <template v-else>
      <div class="list" data-sort-list>
        <div
          v-for="(c, i) in rows"
          :key="c.id"
          class="item"
          data-sort-row
          :class="{ sel: selected?.id === c.id, 'sort-moving': sorter.state.value?.from === i, 'sort-before': sorter.lineBefore(i), 'sort-after': sorter.lineAfter(i) }"
          @click="selectedId = c.id"
          @dblclick="quick(c)"
          @contextmenu="rowMenu($event, c)"
        >
          <button
            v-if="canSort"
            class="sort-handle"
            :class="{ active: sorter.state.value?.from === i }"
            v-tip="'Drag to sort (↑ / ↓)'"
            aria-label="Move check"
            @click.stop
            @pointerdown.stop="sorter.start($event, i)"
            @keydown="sorter.key($event, i, rows.length)"
          ><Icon name="grip" :size="12" /></button>
          <span class="state" v-tip="STATE_LOOK[c.state].title">
            <Icon :name="STATE_LOOK[c.state].icon" :size="16" :style="{ color: STATE_LOOK[c.state].color }" />
          </span>
          <span class="what">
            <span class="row name-line">
              <span class="name ellipsis">{{ c.name }}</span>
              <span v-if="c.dependency" class="dep small row" v-tip="'Depends on this module'"><Icon name="link" :size="10" />{{ c.dependency }}</span>
              <span v-if="c.checking" class="muted small">checking…</span>
            </span>
            <span class="muted small ellipsis mono">{{ c.url }}</span>
          </span>
          <span class="summary small ellipsis" :style="{ color: ['ok', 'paused', 'pending', 'waiting', 'broken', 'locked'].includes(c.state) ? 'var(--muted)' : STATE_LOOK[c.state].color }">{{ c.summary }}</span>
          <span class="spark" v-tip="'Last checks, oldest first'">
            <i v-for="(h, i) in c.history" :key="i" :style="{ background: barColor(h.state), height: h.state === 'none' ? '3px' : h.state === 'ok' ? '10px' : '15px' }" />
          </span>
          <span class="every muted small">{{ every(c.interval) }}</span>
          <button
            class="icon-btn"
            :class="c.notify ? '' : 'grey'"
            :aria-label="c.notify ? 'Notifications on' : 'Notifications off'"
            v-tip="c.mutedUntil ? `Muted until ${time(c.mutedUntil)}` : c.notify ? 'Notifications on – click to switch off' : 'Notifications off – click to switch on'"
            @click.stop="m.run(() => api.monitorSetNotify(c.id, !c.notify))"
          ><Icon :name="c.notify && !c.mutedUntil ? 'bell' : 'bellOff'" /></button>
          <button
            class="icon-btn mcp"
            :class="c.mcp"
            :aria-label="MCP_TIP[c.mcp]"
            v-tip="MCP_TIP[c.mcp]"
            @click.stop="m.run(() => api.monitorSetMcp(c.id, MCP_NEXT[c.mcp]))"
          ><Icon name="sparkles" /></button>
        </div>
      </div>

      <div v-if="selected" class="detail">
        <div class="row dhead">
          <Icon :name="STATE_LOOK[selected.state].icon" :size="16" :style="{ color: STATE_LOOK[selected.state].color }" />
          <strong class="ellipsis">{{ selected.name }}</strong>
          <span class="muted ellipsis">· {{ STATE_LOOK[selected.state].title }}</span>
        </div>
        <div class="facts">
          <span class="muted">URL</span>
          <span class="row url">
            <button
              v-if="canOpen(selected)"
              class="link mono ellipsis"
              v-tip="selected.dependency ? `Open in the browser – {port} is the local port of ${selected.dependency} (needs its tunnel)` : 'Open in the browser'"
              @click="openPage(selected)"
            >{{ selected.url }}</button>
            <span v-else class="selectable mono ellipsis">{{ selected.url }}</span>
            <span v-if="selected.dependency" class="muted nowrap">&nbsp;– {port} from {{ selected.dependency }}</span>
          </span>
          <span class="muted">Result</span><span class="selectable">{{ selected.summary }}<template v-if="selected.matched.length > 1"> · also: {{ selected.matched.slice(1).join(" · ") }}</template></span>
          <span class="muted">Checked</span><span>{{ time(selected.checkedAt) }} · every {{ every(selected.interval) }}</span>
          <template v-if="selected.messages.length">
            <span class="muted">Messages</span>
            <div class="messages">
              <button
                v-for="msg in selected.messages"
                :key="msg.seq"
                class="message"
                :aria-label="`Show message: ${STATE_LOOK[msg.level].title}, ${msg.matched[0] ?? 'no rule matched'}, ${msg.count} times`"
                @click="showMessages(selected!, msg.seq)"
              >
                <Icon :name="STATE_LOOK[msg.level].icon" :size="12" :style="{ color: STATE_LOOK[msg.level].color }" />
                <span class="ellipsis"><span class="mtitle">{{ STATE_LOOK[msg.level].title }}</span> · {{ msg.matched[0] ?? "No rule matched" }}</span>
                <span class="muted count">×{{ msg.count }}</span>
                <span class="muted small nowrap">{{ seenSpan(msg.first, msg.last) }}</span>
                <Icon name="chevronRight" :size="10" class="faint" />
              </button>
            </div>
          </template>
          <template v-if="selected.cert">
            <span class="muted">Certificate</span>
            <span class="selectable" :class="{ orange: selected.cert.days < 14, red: selected.cert.days < 0 }">expires {{ selected.cert.expires }} ({{ selected.cert.days }} days) · {{ selected.cert.issuer }}</span>
          </template>
          <template v-if="selected.scriptRendered">
            <span class="muted">Note</span><span class="orange">The page shows almost no text – it is built with JavaScript, which checks don't run. Check a status or API URL instead.</span>
          </template>
          <span class="muted">Notifications</span><span>{{ selected.notify ? (selected.mutedUntil ? `muted until ${time(selected.mutedUntil)}` : "on") : "off" }}</span>
          <span class="muted">AI assistants</span><span>{{ selected.mcp === "off" ? "off" : selected.mcp === "status" ? "status only" : "status + page text" }}</span>
        </div>
        <div class="row actions">
          <template v-if="selected.state === 'broken'">
            <button class="link" @click="editing = { id: selected.id }"><Icon name="link" />Choose Dependency</button>
          </template>
          <template v-else>
            <button class="link" v-tip="'Or double-click the check'" @click="showMessages(selected!)"><Icon name="log" />Show Messages</button>
            <button class="link" :disabled="!selected.active || selected.checking" @click="m.run(() => api.monitorCheckNow(selected!.id))"><Icon name="refresh" />Check Now</button>
            <MenuButton :items="muteItems(selected)" button-class="link" align="left"><Icon name="bellOff" />Mute</MenuButton>
            <button class="link" @click="editing = { id: selected.id }"><Icon name="pencil" />Edit</button>
            <button class="link" @click="m.run(() => api.monitorSetActive(selected!.id, !selected!.active))">
              <Icon :name="selected.active ? 'pause' : 'play'" />{{ selected.active ? "Pause" : "Resume" }}
            </button>
          </template>
          <span class="spacer" />
          <button class="link red" @click="remove(selected)"><Icon name="trash" />{{ confirmDelete === selected.id ? "Delete – sure?" : "Delete" }}</button>
        </div>
      </div>
    </template>

    <CheckEditor v-if="editing" :id="editing.id" :template="editing.template" @close="editing = null" @saved="(id) => { editing = null; selectedId = id; }" />
    <ExportDialog v-if="exporting" :checks="m.checks" @close="exporting = false" @done="(p) => { exporting = false; notice = `Exported to ${p}`; }" />
    <ImportReview v-if="importing" :review="importing" @close="importing = null" @done="(n) => { importing = null; notice = `Imported ${n} check(s) – new ones are paused`; }" />
    <Messages
      v-if="messagesOf && messagesCheck"
      :key="messagesCheck.id"
      :check="messagesCheck"
      :seq="messagesOf.seq"
      :can-open="canOpen(messagesCheck)"
      @open="openPage(messagesCheck!)"
      @close="messagesOf = null"
    />
  </div>
</template>

<style scoped>
.tab { display: flex; flex-direction: column; height: 100%; min-height: 0; }
.toolbar { padding: 9px 12px; flex-wrap: wrap; row-gap: 6px; }
.search { gap: 6px; padding: 0 8px; height: 26px; width: 240px; border-radius: 7px; background: var(--field); border: 0.5px solid var(--line); }
.search input { border: none; background: none; box-shadow: none; padding: 0; height: 24px; flex: 1; }
.chips { gap: 4px; flex-wrap: wrap; }
.chip { display: inline-flex; align-items: center; gap: 4px; height: 22px; padding: 0 8px; border-radius: 6px; border: 0.5px solid var(--line); background: none; color: var(--muted); font-size: 11.5px; }
.chip.on { border-color: var(--line-strong); color: var(--fg); background: var(--row-hover); }
.msg { padding: 0 14px 8px; }
.list { flex: 1; min-height: 120px; overflow: auto; background: var(--pane); padding: 0 8px; }
.item {
  display: grid; grid-template-columns: 22px minmax(160px, 1.4fr) minmax(120px, 1.3fr) 82px 44px 24px 24px; gap: 8px; align-items: center;
  padding: 6px 6px; border-bottom: 0.5px solid var(--line); cursor: default;
}
.item:hover { background: var(--row-hover); }
.item { position: relative; }
.item .sort-handle { position: absolute; left: -8px; top: 50%; transform: translateY(-50%); }
.item.sel { background: var(--row-select); }
.state { display: inline-flex; justify-content: center; }
.what { display: flex; flex-direction: column; min-width: 0; }
.name-line { gap: 6px; }
.name { font-weight: 500; }
.dep { gap: 3px; color: var(--muted); flex: none; }
.spark { display: flex; gap: 1.5px; align-items: flex-end; height: 16px; }
.spark i { display: block; width: 3px; border-radius: 1px; }
.every { text-align: right; }
.mcp.off { color: var(--faint); }
.mcp.status { color: var(--lvl-notice); }
.mcp.content { color: var(--lvl-blocker); }
.detail { flex: none; border-top: 0.5px solid var(--line-strong); padding: 10px 14px 12px; display: flex; flex-direction: column; gap: 8px; max-height: 45%; overflow: auto; }
.dhead { gap: 6px; }
.facts { display: grid; grid-template-columns: 96px 1fr; gap: 3px 10px; }
.actions { gap: 14px; flex-wrap: wrap; }
.url { gap: 0; min-width: 0; }
.url .link { padding: 0; text-align: left; min-width: 0; }
.nowrap { white-space: nowrap; }
.actions .link { display: inline-flex; align-items: center; gap: 4px; }
.messages { display: flex; flex-direction: column; border: 0.5px solid var(--line); border-radius: 6px; overflow: hidden; min-width: 0; }
.message {
  display: grid; grid-template-columns: 12px minmax(0, 1fr) auto minmax(80px, auto) 10px; gap: 8px; align-items: center;
  padding: 3px 8px; border: none; border-bottom: 0.5px solid var(--line); background: none; color: var(--fg); text-align: left; font: inherit;
}
.message:last-child { border-bottom: none; }
.message:hover { background: var(--row-hover); }
.mtitle { font-weight: 500; }
.count { text-align: right; }
.faint { color: var(--faint); }
</style>
