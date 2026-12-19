<script setup lang="ts">
// Monitor tab (ADR 0058): the checks with their level (own color + icon), filter by level and text (`|` = or),
// per check notifications and AI access, details of the selected check with its messages (distinct results, ADR 0058
// addendum 2026-12-18), a right-click menu per check (Edit, Use as Template, Open in Browser, …) and a double-click
// that shows the messages (or opens the editor when the check cannot run). The checks run in Rust (`molecp_data::monitor`); this view only shows the state the "monitor" event brings.
// Folders (ADR 0058 addendum 2026-12-19): a folder line with its summary (counts, worst level, combined history) that
// expands / collapses on click; a collapsed folder keeps its "always show" checks visible. A selected folder shows its
// overview below the list. A filter or level chip shows every match, collapsed or not.
import { computed, ref } from "vue";
import { api, type MonitorCheckView, type MonitorFolderNotify, type MonitorFolderView, type MonitorImportReview, type MonitorMcp, type MonitorState } from "../lib/api";
import { barColor, seenSpan, STATE_LOOK } from "../lib/monitorLevels";
import { groupChecks, shownFrom, showsCollapsed, SHOW_FROM_TITLE, summarize, type FolderGroup } from "../lib/monitorFolders";
import { useSettings } from "../stores/settings";
import { showContextMenu } from "../lib/contextMenu";
import { phraseQuery } from "../lib/search";
import { moved, useDragSort } from "../lib/dragSort";
import { STATE_ORDER, useMonitor } from "../stores/monitor";
import CheckEditor from "../components/monitor/CheckEditor.vue";
import ExportDialog from "../components/monitor/ExportDialog.vue";
import FolderEditor from "../components/monitor/FolderEditor.vue";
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
/** The editor: an existing check (`id`), a new one, or a new one prefilled from `template` ("Use as Template");
 *  `folder` = the folder a new check starts in. */
const editing = ref<{ id: string | null; template?: string; folder?: string | null } | null>(null);
/** The folder dialog: an existing folder (`id`) or a new one. */
const editingFolder = ref<{ id: string | null } | null>(null);
/** A selected folder shows its overview below the list (instead of a check's details). */
const selectedFolderId = ref<string | null>(null);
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
// Folders: expanded ones are remembered (settings → ui), a filter shows every match
const st = useSettings();
const openIds = computed(() => new Set(st.ui("monitorFoldersOpen") ?? []));
const hasFolders = computed(() => (m.view?.folders.length ?? 0) > 0);
const filtering = computed(() => !!filter.value.trim() || level.value !== "all");
const isOpen = (g: FolderGroup) => !g.folder || filtering.value || openIds.value.has(g.folder.id);
function setOpen(ids: string[]) {
  st.setUi("monitorFoldersOpen", ids);
}
function toggleFolder(f: MonitorFolderView) {
  const next = new Set(openIds.value);
  if (next.has(f.id)) next.delete(f.id);
  else next.add(f.id);
  setOpen([...next]);
}
const groups = computed(() =>
  groupChecks(m.view, rows.value)
    // while filtering, folders without a match drop out
    .filter((g) => !filtering.value || g.checks.length)
    .map((g) => {
      const all = g.folder ? m.checks.filter((c) => c.folder === g.folder?.id) : [];
      const open = isOpen(g);
      const visible = open ? g.checks : g.checks.filter((c) => showsCollapsed(c, g.folder));
      return { ...g, open, visible, hidden: g.checks.length - visible.length, summary: summarize(g.folder ? all : g.checks), total: all.length };
    }),
);
type Group = (typeof groups.value)[number];
const looseTitle = computed(() => (hasFolders.value ? "No folder" : ""));

// Checks sort by drag and drop inside their folder (handle at the row's left edge) – only while every check is shown;
// folders sort by their own handle. A check changes folders by dropping it onto a folder line (or "No folder"), with
// Edit → Folder or "Move to" – it lands at the end of that folder, which opens.
const dragGroup = ref<string | null>(null);
const dropTargets = {
  at(x: number, y: number): string | null {
    const el = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-drop-folder]");
    const target = el?.dataset.dropFolder;
    // over its own folder line the row sorts as usual
    return target === undefined || target === dragGroup.value ? null : target;
  },
  drop(target: string, from: number) {
    const g = groups.value.find((x) => (x.folder?.id ?? "") === dragGroup.value);
    const c = g?.visible[from];
    if (!c) return;
    if (target && !openIds.value.has(target)) setOpen([...openIds.value, target]);
    selectCheck(c);
    void m.run(() => api.monitorMove([c.id], target || null));
  },
};
const sorter = useDragSort((from, to) => {
  const g = groups.value.find((x) => (x.folder?.id ?? "") === dragGroup.value);
  if (!g) return;
  const order = moved(g.checks, from, to);
  let i = 0;
  // the group's checks take their new order in the places they had in the file
  const ids = m.checks.map((c) => (g.checks.some((x) => x.id === c.id) ? (order[i++]?.id ?? c.id) : c.id));
  void m.run(() => api.monitorOrder(ids));
}, dropTargets);
const canSort = (g: Group) => !filtering.value && g.open && g.visible.length > 1;
/** The handle shows when the row can be sorted or moved onto another folder. */
const canDrag = (g: Group) => canSort(g) || (hasFolders.value && !filtering.value);
function startSort(e: PointerEvent, g: Group, i: number) {
  dragGroup.value = g.folder?.id ?? "";
  sorter.start(e, i, canSort(g));
}
function keySort(e: KeyboardEvent, g: Group, i: number) {
  if (!canSort(g)) return;
  dragGroup.value = g.folder?.id ?? "";
  sorter.key(e, i, g.visible.length);
}
const sorting = (g: Group) => !!sorter.state.value && dragGroup.value === (g.folder?.id ?? "");
/** The folder (id, "" = no folder) a dragged check would be moved to. */
const dropOn = computed(() => sorter.state.value?.target ?? null);
/** "No folder" as a drop target while a check of a folder is dragged and no loose check exists. */
const looseDropZone = computed(() => hasFolders.value && !!sorter.state.value && dragGroup.value !== "" && !groups.value.some((g) => !g.folder));
const folderSorter = useDragSort((from, to) => {
  const list = m.view?.folders ?? [];
  void m.run(() => api.monitorFolderOrder(moved(list, from, to).map((f) => f.id)));
});
const canSortFolders = computed(() => !filtering.value && (m.view?.folders.length ?? 0) > 1);

const selected = computed(() => (selectedFolderId.value ? null : (m.checks.find((c) => c.id === selectedId.value) ?? rows.value[0] ?? null)));
const selectedGroup = computed(() => groups.value.find((g) => g.folder && g.folder.id === selectedFolderId.value) ?? null);
const folderOf = (c: MonitorCheckView) => m.view?.folders.find((f) => f.id === c.folder) ?? null;
function selectCheck(c: MonitorCheckView) {
  selectedId.value = c.id;
  selectedFolderId.value = null;
}
function selectFolder(f: MonitorFolderView) {
  selectedFolderId.value = f.id;
  toggleFolder(f);
}
/** "shown ≥ Warning" under a collapsed folder – the check's own choice says so. */
function pinNote(c: MonitorCheckView, f: MonitorFolderView | null) {
  const from = shownFrom(c, f);
  const what = from === "always" ? "always shown" : `shown ≥ ${STATE_LOOK[from as Exclude<typeof from, "never" | "always">]?.title ?? ""}`;
  return c.showFrom ? `${what} (own)` : what;
}
const FOLDER_NOTIFY_NEXT: Record<MonitorFolderNotify, MonitorFolderNotify> = { checks: "bundled", bundled: "off", off: "checks" };
const FOLDER_NOTIFY_TIP: Record<MonitorFolderNotify, string> = {
  checks: "Notifications as set per check – click for one per folder",
  bundled: "One notification per folder – click to switch them off",
  off: "Notifications off for this folder – click for as set per check",
};
const PANEL_TEXT: Record<MonitorFolderView["panel"], string> = { expanded: "Expanded – every check", dropdown: "Drop-down, collapsed", line: "Only the folder line", hidden: "Hidden" };
const NOTIFY_TEXT: Record<MonitorFolderNotify, string> = { checks: "As set per check", off: "Off for all checks", bundled: "One notification per folder" };
function setFolderNotify(f: MonitorFolderView, notify: MonitorFolderNotify) {
  void m.run(() => api.monitorFolderSave({ ...f, notify }));
}
/** The folder icon's color: the worst level's when the folder says so. */
function folderColor(g: Group) {
  const w = g.summary.worst;
  return g.folder?.color && w && w !== "ok" ? STATE_LOOK[w].color : "var(--muted)";
}
function moveItems(ids: string[], current: string | null): MenuItem[] {
  const list: MenuItem[] = (m.view?.folders ?? []).map((f) => ({ label: `Move to ${f.name}`, icon: "folder" as const, disabled: f.id === current, action: () => void m.run(() => api.monitorMove(ids, f.id)) }));
  if (current) list.push({ label: "Remove from Folder", icon: "x", action: () => void m.run(() => api.monitorMove(ids, null)) });
  return list;
}
function folderMuteItems(f: MonitorFolderView): MenuItem[] {
  const until = untilTomorrow();
  return [
    { label: "Mute Folder 1 hour", icon: "bellOff", action: () => void m.run(() => api.monitorFolderMute(f.id, 60)) },
    { label: "Mute Folder 4 hours", action: () => void m.run(() => api.monitorFolderMute(f.id, 240)) },
    { label: "Mute Folder until tomorrow 8:00", action: () => void m.run(() => api.monitorFolderMute(f.id, until)) },
    { label: "Unmute Folder", action: () => void m.run(() => api.monitorFolderMute(f.id, null)) },
  ];
}
function folderItems(g: Group): MenuItem[] {
  const f = g.folder;
  if (!f) return [];
  const all = m.checks.filter((c) => c.folder === f.id);
  const anyActive = all.some((c) => c.active);
  return [
    { label: g.open ? "Collapse" : "Expand", icon: g.open ? "chevronLeft" : "chevronRight", action: () => toggleFolder(f) },
    { label: "Folder Settings…", icon: "gear", action: () => (editingFolder.value = { id: f.id }) },
    { label: "New Check in this Folder…", icon: "plus", action: () => (editing.value = { id: null, folder: f.id }) },
    { divider: true },
    { label: "Check Folder Now", icon: "refresh", disabled: !anyActive, action: () => void m.run(() => api.monitorFolderCheckNow(f.id)) },
    { label: anyActive ? "Pause Folder" : "Resume Folder", icon: anyActive ? "pause" : "play", disabled: !all.length, action: () => void m.run(() => api.monitorFolderSetActive(f.id, !anyActive)) },
    ...folderMuteItems(f),
    { divider: true },
    { label: "Delete Folder (checks stay)", icon: "trash", action: () => (confirmFolderDelete.value = f.id, selectedFolderId.value = f.id) },
  ];
}
function folderMenu(e: MouseEvent, g: Group) {
  if (g.folder) selectedFolderId.value = g.folder.id;
  showContextMenu(e, folderItems(g));
}
const confirmFolderDelete = ref<string | null>(null);
async function removeFolder(f: MonitorFolderView) {
  if (confirmFolderDelete.value !== f.id) {
    confirmFolderDelete.value = f.id;
    return;
  }
  confirmFolderDelete.value = null;
  selectedFolderId.value = null;
  await m.run(() => api.monitorFolderDelete(f.id));
}

const MCP_NEXT: Record<MonitorMcp, MonitorMcp> = { off: "status", status: "content", content: "off" };
const MCP_TIP: Record<MonitorMcp, string> = {
  off: "AI assistants: off – click for status only",
  status: "AI assistants: status only – click for status + page text",
  content: "AI assistants: status + page text – click for off",
};

const time = (unix: number | null) => (unix ? new Date(unix * 1000).toLocaleTimeString() : "–");
const every = (s: number) => (s < 60 ? `${s} s` : s < 3600 ? `${s / 60} min` : `${s / 3600} h`);

function untilTomorrow() {
  const tomorrow = new Date();
  tomorrow.setDate(tomorrow.getDate() + 1);
  tomorrow.setHours(8, 0, 0, 0);
  return Math.min(1440, Math.max(1, Math.round((tomorrow.getTime() - Date.now()) / 60000)));
}
function muteItems(c: MonitorCheckView): MenuItem[] {
  const until = untilTomorrow();
  const items: MenuItem[] = [
    { label: "Mute 1 hour", action: () => void m.run(() => api.monitorMute(c.id, 60)) },
    { label: "Mute 4 hours", action: () => void m.run(() => api.monitorMute(c.id, 240)) },
    { label: "Mute until tomorrow 8:00", action: () => void m.run(() => api.monitorMute(c.id, until)) },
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
  selectCheck(c);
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
  selectCheck(c);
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
  const move = moveItems([c.id], c.folder);
  if (move.length) items.push({ divider: true }, ...move);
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
      <template v-if="hasFolders">
        <button class="icon-btn grey" aria-label="Expand all folders" v-tip="'Expand all folders'" @click="setOpen((m.view?.folders ?? []).map((f) => f.id))"><Icon name="chevronRight" class="rot-down" /></button>
        <button class="icon-btn grey" aria-label="Collapse all folders" v-tip="'Collapse all folders – the “always show” checks stay'" @click="setOpen([])"><Icon name="chevronLeft" class="rot-up" /></button>
      </template>
      <button class="btn" @click="editingFolder = { id: null }"><Icon name="folderPlus" />New Folder</button>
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
          v-for="g in groups"
          :key="g.folder?.id ?? '-'"
          class="group"
          v-bind="g.folder ? { 'data-sort-row': '' } : {}"
          :class="g.folder ? { 'sort-moving': folderSorter.state.value?.from === (m.view?.folders ?? []).indexOf(g.folder), 'sort-before': folderSorter.lineBefore((m.view?.folders ?? []).indexOf(g.folder)), 'sort-after': folderSorter.lineAfter((m.view?.folders ?? []).indexOf(g.folder)) } : {}"
        >
          <div
            v-if="g.folder"
            class="fline"
            :class="{ sel: selectedFolderId === g.folder.id, 'drop-on': dropOn === g.folder.id }"
            :data-drop-folder="g.folder.id"
            role="button"
            tabindex="0"
            :aria-expanded="g.open"
            @click="selectFolder(g.folder)"
            @keydown.enter.prevent="selectFolder(g.folder)"
            @keydown.space.prevent="selectFolder(g.folder)"
            @contextmenu="folderMenu($event, g)"
          >
            <button
              v-if="canSortFolders"
              class="sort-handle"
              :class="{ active: folderSorter.state.value?.from === (m.view?.folders ?? []).indexOf(g.folder) }"
              v-tip="'Drag to sort folders (↑ / ↓)'"
              aria-label="Move folder"
              @click.stop
              @pointerdown.stop="folderSorter.start($event, (m.view?.folders ?? []).indexOf(g.folder))"
              @keydown.stop="folderSorter.key($event, (m.view?.folders ?? []).indexOf(g.folder), m.view?.folders.length ?? 0)"
            ><Icon name="grip" :size="12" /></button>
            <span class="ficon">
              <Icon name="chevronRight" :size="11" class="chev" :class="{ open: g.open }" />
              <Icon name="folder" :size="15" :style="{ color: folderColor(g) }" />
            </span>
            <span class="fname-line">
              <span class="fname ellipsis">{{ g.folder.name }}</span>
              <span v-if="g.folder.counts" class="fcounts row">
                <span v-for="k in g.summary.counts.filter((x) => x.state !== 'paused' && x.state !== 'pending')" :key="k.state" class="row fcount" :style="{ color: STATE_LOOK[k.state].color }" v-tip="STATE_LOOK[k.state].title">
                  <Icon :name="STATE_LOOK[k.state].icon" :size="11" />{{ k.count }}
                </span>
              </span>
            </span>
            <span class="summary small ellipsis" :style="{ color: g.summary.worst && g.summary.worst !== 'ok' ? STATE_LOOK[g.summary.worst].color : 'var(--muted)' }">{{ g.summary.text }}</span>
            <span v-if="g.folder.history" class="spark" v-tip="'Worst result of the folder per check run, oldest first'">
              <i v-for="(h, i) in g.summary.history" :key="i" :style="{ background: barColor(h), height: h === 'none' ? '3px' : h === 'ok' ? '10px' : '15px' }" />
            </span>
            <span v-else />
            <span class="every muted small" v-tip="'Checks in this folder'">{{ g.total }}</span>
            <button
              class="icon-btn"
              :class="g.folder.notify === 'off' ? 'grey' : ''"
              :aria-label="FOLDER_NOTIFY_TIP[g.folder.notify]"
              v-tip="FOLDER_NOTIFY_TIP[g.folder.notify]"
              @click.stop="setFolderNotify(g.folder, FOLDER_NOTIFY_NEXT[g.folder.notify])"
            ><Icon :name="g.folder.notify === 'off' ? 'bellOff' : 'bell'" /><span v-if="g.folder.notify === 'bundled'" class="bundled">1</span></button>
            <span class="fmenu" @click.stop @dblclick.stop><MenuButton :items="folderItems(g)" button-class="icon-btn grey" tip="Folder actions"><Icon name="ellipsis" /></MenuButton></span>
          </div>
          <div v-else-if="looseTitle && g.checks.length" class="fline loose" :class="{ 'drop-on': dropOn === '' }" data-drop-folder="">
            <span class="ficon"><Icon name="folder" :size="15" class="faint" /></span>
            <span class="fname muted">{{ looseTitle }}</span>
          </div>
          <div class="checks" data-sort-list>
            <div
              v-for="(c, i) in g.visible"
              :key="c.id"
              class="item"
              data-sort-row
              :class="{ sel: selected?.id === c.id, nested: !!g.folder, 'sort-moving': sorting(g) && sorter.state.value?.from === i, 'sort-before': sorting(g) && sorter.lineBefore(i), 'sort-after': sorting(g) && sorter.lineAfter(i) }"
              @click="selectCheck(c)"
              @dblclick="quick(c)"
              @contextmenu="rowMenu($event, c)"
            >
              <button
                v-if="canDrag(g)"
                class="sort-handle"
                :class="{ active: sorting(g) && sorter.state.value?.from === i }"
                v-tip="canSort(g) ? (hasFolders ? 'Drag to sort or onto a folder (↑ / ↓)' : 'Drag to sort (↑ / ↓)') : 'Drag onto a folder to move it'"
                aria-label="Move check"
                @click.stop
                @pointerdown.stop="startSort($event, g, i)"
                @keydown="keySort($event, g, i)"
              ><Icon name="grip" :size="12" /></button>
              <span class="state" v-tip="STATE_LOOK[c.state].title">
                <Icon :name="STATE_LOOK[c.state].icon" :size="16" :style="{ color: STATE_LOOK[c.state].color }" />
              </span>
              <span class="what">
                <span class="row name-line">
                  <span class="name ellipsis">{{ c.name }}</span>
                  <span v-if="g.folder && !g.open" class="pin small" v-tip="'Shown while the folder is collapsed'">{{ pinNote(c, g.folder) }}</span>
                  <span v-if="c.dependency" class="dep small row" v-tip="'Depends on this module'"><Icon name="link" :size="10" />{{ c.dependency }}</span>
                  <span v-if="c.checking" class="muted small">checking…</span>
                </span>
                <span class="muted small ellipsis mono">{{ c.url }}</span>
              </span>
              <span class="summary small ellipsis" :style="{ color: ['ok', 'paused', 'pending', 'waiting', 'broken', 'locked'].includes(c.state) ? 'var(--muted)' : STATE_LOOK[c.state].color }">{{ c.summary }}</span>
              <span class="spark" v-tip="'Last checks, oldest first'">
                <i v-for="(h, j) in c.history" :key="j" :style="{ background: barColor(h.state), height: h.state === 'none' ? '3px' : h.state === 'ok' ? '10px' : '15px' }" />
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
          <div v-if="g.folder && g.hidden" class="more muted small">
            <button class="link small" @click="toggleFolder(g.folder)">{{ g.visible.length ? `+ ${g.hidden} more` : `${g.hidden} check${g.hidden === 1 ? "" : "s"} – nothing to show` }}</button>
          </div>
          <div v-else-if="g.folder && !g.checks.length" class="more muted small">
            Empty – <button class="link small" @click="editing = { id: null, folder: g.folder.id }">New Check in this Folder…</button>
          </div>
        </div>
        <div v-if="looseDropZone" class="fline loose" :class="{ 'drop-on': dropOn === '' }" data-drop-folder="">
          <span class="ficon"><Icon name="folder" :size="15" class="faint" /></span>
          <span class="fname muted">{{ looseTitle }} – drop here to take it out of its folder</span>
        </div>
      </div>
      <div v-if="selectedGroup && selectedGroup.folder" class="detail">
        <div class="row dhead">
          <Icon name="folder" :size="16" :style="{ color: folderColor(selectedGroup) }" />
          <strong class="ellipsis">{{ selectedGroup.folder.name }}</strong>
          <span class="muted ellipsis">· folder overview · {{ selectedGroup.total }} check{{ selectedGroup.total === 1 ? "" : "s" }}</span>
        </div>
        <div class="tiles">
          <div v-for="t in (['blocker', 'failure', 'warning', 'notice', 'ok', 'paused'] as const)" :key="t" class="tile">
            <span class="row tlabel"><Icon :name="STATE_LOOK[t].icon" :size="12" :style="{ color: STATE_LOOK[t].color }" />{{ STATE_LOOK[t].title }}</span>
            <span class="tnum" :style="{ color: t !== 'ok' && t !== 'paused' && selectedGroup.summary.counts.some((k) => k.state === t) ? STATE_LOOK[t].color : undefined }">{{ selectedGroup.summary.counts.find((k) => k.state === t)?.count ?? 0 }}</span>
          </div>
        </div>
        <div class="facts wide">
          <span class="muted">Needs attention</span>
          <span class="attention">
            <template v-for="c in m.checks.filter((x) => x.folder === selectedGroup?.folder?.id && !['ok', 'paused', 'pending'].includes(x.state))" :key="c.id">
              <button class="link" @click="selectCheck(c)"><Icon :name="STATE_LOOK[c.state].icon" :size="11" :style="{ color: STATE_LOOK[c.state].color }" />{{ c.name }}</button>
            </template>
            <span v-if="!m.checks.some((x) => x.folder === selectedGroup?.folder?.id && !['ok', 'paused', 'pending'].includes(x.state))" class="muted">Nothing – all checks OK</span>
          </span>
          <span class="muted">Last checks</span><span>{{ selectedGroup.summary.okShare === null ? "–" : `${selectedGroup.summary.okShare} % of the kept results OK` }}</span>
          <span class="muted">Always show</span><span>{{ SHOW_FROM_TITLE[selectedGroup.folder.showFrom] }}{{ selectedGroup.folder.showFrom === "never" ? "" : " – such checks stay visible while the folder is collapsed" }}</span>
          <span class="muted">Menu bar panel</span><span>{{ PANEL_TEXT[selectedGroup.folder.panel] }}</span>
          <span class="muted">Notifications</span><span>{{ NOTIFY_TEXT[selectedGroup.folder.notify] }}</span>
        </div>
        <div class="row actions">
          <button class="link" @click="toggleFolder(selectedGroup.folder)"><Icon :name="selectedGroup.open ? 'chevronLeft' : 'chevronRight'" />{{ selectedGroup.open ? "Collapse" : "Expand" }}</button>
          <button class="link" :disabled="!m.checks.some((c) => c.folder === selectedGroup?.folder?.id && c.active)" @click="m.run(() => api.monitorFolderCheckNow(selectedGroup!.folder!.id))"><Icon name="refresh" />Check Folder Now</button>
          <MenuButton :items="folderMuteItems(selectedGroup.folder)" button-class="link" align="left"><Icon name="bellOff" />Mute Folder</MenuButton>
          <button class="link" @click="editingFolder = { id: selectedGroup.folder.id }"><Icon name="gear" />Folder Settings</button>
          <button class="link" @click="editing = { id: null, folder: selectedGroup.folder.id }"><Icon name="plus" />New Check Here</button>
          <span class="spacer" />
          <button class="link red" @click="removeFolder(selectedGroup.folder)"><Icon name="trash" />{{ confirmFolderDelete === selectedGroup.folder.id ? "Delete Folder – sure? (checks stay)" : "Delete Folder" }}</button>
        </div>
      </div>
      <div v-else-if="selected" class="detail">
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
          <template v-if="hasFolders">
            <span class="muted">Folder</span>
            <span class="row">
              <span>{{ folderOf(selected)?.name ?? "No folder" }}</span>
              <MenuButton :items="moveItems([selected.id], selected.folder)" button-class="link" align="left"><Icon name="folder" />Move to…</MenuButton>
            </span>
            <template v-if="selected.folder">
              <span class="muted">Always show</span>
              <span>{{ SHOW_FROM_TITLE[shownFrom(selected, folderOf(selected))] }}{{ selected.showFrom ? " (own setting)" : " (folder default)" }}</span>
            </template>
          </template>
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

    <CheckEditor v-if="editing" :id="editing.id" :template="editing.template" :folder="editing.folder" @close="editing = null" @saved="(id) => { editing = null; selectedId = id; selectedFolderId = null; }" />
    <FolderEditor v-if="editingFolder" :id="editingFolder.id" @close="editingFolder = null" @saved="(id) => { editingFolder = null; selectedFolderId = id; }" />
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
.group { position: relative; }
.fline {
  display: grid; grid-template-columns: 34px minmax(160px, 1.4fr) minmax(120px, 1.3fr) 82px 44px 24px 24px; gap: 8px; align-items: center;
  padding: 6px 6px; border-bottom: 0.5px solid var(--line); background: var(--row-hover); cursor: default; position: relative;
}
.fline.sel { background: var(--row-select); }
.fline.loose { grid-template-columns: 34px 1fr; background: none; }
.fline.drop-on { background: var(--row-select); box-shadow: inset 0 0 0 1.5px var(--accent); }
.fline .sort-handle { position: absolute; left: -8px; top: 50%; transform: translateY(-50%); }
.group[data-sort-row]:hover .fline:not(:hover) .sort-handle:not(.active),
.group[data-sort-row]:hover .item:not(:hover) .sort-handle:not(.active) { opacity: 0; }
.ficon { display: inline-flex; align-items: center; gap: 2px; color: var(--muted); }
.chev { transition: transform 0.12s; }
.chev.open { transform: rotate(90deg); }
.fname-line { display: flex; align-items: center; gap: 8px; min-width: 0; }
.fname { font-weight: 600; }
.fcounts { gap: 7px; flex: none; font-size: 11.5px; }
.fcount { gap: 2px; }
.bundled { font-size: 8px; font-weight: 700; margin-left: -4px; margin-top: 8px; }
.item.nested { padding-left: 34px; }
.item.nested .sort-handle { left: 14px; }
.pin { flex: none; color: var(--muted); border: 0.5px solid var(--line-strong); border-radius: 4px; padding: 0 4px; font-size: 10.5px; }
.more { padding: 3px 6px 6px 40px; border-bottom: 0.5px solid var(--line); }
.more .link { padding: 0; }
.rot-down { transform: rotate(90deg); }
.rot-up { transform: rotate(90deg); }
.facts.wide { grid-template-columns: 120px 1fr; }
.tiles { display: grid; grid-template-columns: repeat(6, minmax(0, 1fr)); gap: 8px; }
.tile { border: 0.5px solid var(--line); border-radius: 8px; padding: 5px 10px; display: flex; flex-direction: column; gap: 1px; }
.tlabel { gap: 5px; font-size: 11.5px; color: var(--muted); }
.tnum { font-size: 18px; font-weight: 600; }
.attention { display: flex; flex-wrap: wrap; gap: 4px 12px; }
.attention .link { display: inline-flex; align-items: center; gap: 4px; padding: 0; }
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
