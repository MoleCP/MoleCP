<script setup lang="ts">
// Connections list (ADR 0033): groups (jump host groups first), one compact row per connection with its module icons
// (details as tooltip), personal marker, team tags, and a "Connect" checkbox per saved SSH connection. Rows sort by drag
// and drop inside their group (handle at the left edge) – the file keeps the order, so Connect and the menu bar follow.
import { computed } from "vue";
import { useDragSort } from "../../lib/dragSort";
import { plural } from "../../lib/format";
import { api, type ConnectionDraft, type ModuleDraft } from "../../lib/api";
import { showContextMenu } from "../../lib/contextMenu";
import { useOverview } from "../../stores/overview";
import { MODULE_INFO, deviceKey, hasPersonal, hostlessIcon, moduleForTeam, moduleScope, moduleSummary, titleOf, unassigned, useConnections } from "../../stores/connections";
import Icon from "../ui/Icon.vue";
import type { MenuItem } from "../ui/MenuButton.vue";
import TriCheckbox from "../ui/TriCheckbox.vue";

const cs = useConnections();
const o = useOverview();
const visible = computed(() =>
  cs.drafts.filter((d) => !cs.teamFilter || d.teams.includes(cs.teamFilter)),
);
const sections = computed(() => {
  const result: { name: string; drafts: ConnectionDraft[] }[] = [];
  for (const d of visible.value) {
    const name = d.group || "Ungrouped";
    const s = result.find((x) => x.name === name);
    if (s) s.drafts.push(d);
    else result.push({ name, drafts: [d] });
  }
  // groups with a jump host first (like the file)
  return result.sort((a, b) => Number(b.drafts.some((d) => d.jumpHost)) - Number(a.drafts.some((d) => d.jumpHost)));
});
/** Same server and login as … (ADR 0086) – not the ones the user accepted. */
const sameAs = (d: ConnectionDraft) => cs.pairsOf(d.id).filter((p) => p.sameLogin && !p.intended).map((p) => titleOf(p.draft));
const duplicateIds = computed(() => [...new Set(cs.openDuplicates.map((p) => p.a))]);
/** Each click shows the next one. */
function showDuplicate() {
  const ids = duplicateIds.value;
  const next = ids[(ids.indexOf(cs.selectedId ?? "") + 1) % ids.length];
  cs.teamFilter = "";
  if (next) cs.selectedId = next;
}
function menu(e: MouseEvent, d: ConnectionDraft) {
  cs.selectedId = d.id;
  const usedBy = cs.usagesOf(d);
  const items: MenuItem[] = [
    { label: "Duplicate", icon: "copy", action: () => cs.duplicate() },
    { label: "Merge with…", icon: "mergeInto", disabled: cs.drafts.length < 2, tip: "Make one connection out of two", action: () => void cs.openMerge(d, null) },
    { divider: true },
    { label: "Delete", icon: "trash", danger: true, disabled: usedBy.length > 0, tip: usedBy.length ? `Used as jump host by: ${usedBy.join(", ")}` : undefined, action: () => cs.remove() },
  ];
  showContextMenu(e, items);
}
const inConnect = (id: string) => o.byId.get(id)?.inConnect ?? false;
/** A module switched off on this device (ADR 0053) – shown dimmed; an SSH connection's checkbox is mixed then. */
const moduleOff = (d: ConnectionDraft, m: ModuleDraft) => {
  // a connection without host has no Connect checkbox – its modules are switched on their own (ADR 0053 addendum)
  if (!d.host.trim()) return (o.data?.localModulesOff[cs.savedId(d) ?? ""] ?? []).includes(deviceKey(m));
  const s = o.byId.get(cs.savedId(d) ?? "");
  return !!s && s.inConnect && s.modulesOff.includes(deviceKey(m));
};
/** One state per module: on = the connection is in Connect and the module not switched off. */
const moduleStates = (d: ConnectionDraft) => {
  const on = inConnect(cs.savedId(d) ?? "");
  return d.modules.length ? d.modules.map((m) => on && !moduleOff(d, m)) : [on];
};
const connectable = (d: ConnectionDraft) => d.host.trim() !== "" && cs.savedId(d) !== null && !!o.byId.get(cs.savedId(d) ?? "");
const savedIds = (drafts: ConnectionDraft[]) =>
  drafts.filter(connectable).map((d) => cs.savedId(d)).filter((x): x is string => x !== null);
const allIds = computed(() => savedIds(visible.value));
function setConnect(ids: string[], on: boolean) {
  void o.run(() => api.setConnect(ids, on));
}
const rowIcon = (d: ConnectionDraft) =>
  d.jumpHost ? "branch" : !d.host.trim() ? hostlessIcon(d) : d.modules.length && d.modules.every((m) => m.type === "files" || m.type === "mount") ? "folder" : "server";

function moduleTip(d: ConnectionDraft, m: ModuleDraft): string {
  const info = MODULE_INFO[m.type];
  const teams = m.ownTeams && moduleScope(d, m) === "team" ? [`Only for team${m.teams.length === 1 ? "" : "s"} ${m.teams.join(", ")}`] : [];
  if (unassigned(d, m)) teams.push("No team yet – in no single team's export");
  return [m.name ? `${info.title} “${m.name}”` : info.title, ...moduleSummary(d, m), ...teams].join("\n");
}
/** Team filter (ADR 0063): modules of other teams – and personal ones – are dimmed, so the row keeps its shape. */
const otherTeam = (d: ConnectionDraft, m: ModuleDraft) => !!cs.teamFilter && !moduleForTeam(d, m, cs.teamFilter);
// one sorter for every group: `sortSection` = the group of the row being moved
let sortSection: ConnectionDraft[] = [];
let sortName = "";
const sorter = useDragSort((from, to) => {
  const moving = sortSection[from];
  const target = sortSection[to];
  if (moving && target) cs.moveDraft(moving.id, target.id, to > from);
});
function startSort(e: PointerEvent, sec: { name: string; drafts: ConnectionDraft[] }, i: number) {
  sortSection = sec.drafts;
  sortName = sec.name;
  sorter.start(e, i);
}
function keySort(e: KeyboardEvent, sec: { name: string; drafts: ConnectionDraft[] }, i: number) {
  sortSection = sec.drafts;
  sortName = sec.name;
  sorter.key(e, i, sec.drafts.length);
}
const sortClass = (name: string, i: number) =>
  sortName === name && sorter.state.value
    ? { "sort-moving": sorter.state.value.from === i, "sort-before": sorter.lineBefore(i), "sort-after": sorter.lineAfter(i) }
    : {};

/** Modules shown as icons; several of one type stay separate (several databases). */
const chips = (d: ConnectionDraft) => d.modules;
</script>

<template>
  <div class="slist scroll">
    <div v-if="allIds.length" class="shead all row">
      <span class="muted small grow">{{ allIds.filter(inConnect).length }} of {{ allIds.length }} in Connect</span>
      <button
        v-if="cs.openDuplicates.length"
        class="link small dup"
        v-tip="'Connections to the same server with the same login – click to look at them'"
        @click="showDuplicate"
      ><Icon name="copy" :size="11" />{{ plural(cs.openDuplicates.length, "possible duplicate") }}</button>
      <TriCheckbox
        :states="allIds.map(inConnect)"
        label="Connect all"
        v-tip="'Show all connections in the Connect tab and the menu bar – only for you'"
        @change="setConnect(allIds, $event)"
      />
    </div>
    <section v-for="sec in sections" :key="sec.name" data-sort-list>
      <div class="shead row">
        <span class="section-title grow">{{ sec.name }}</span>
        <TriCheckbox
          v-if="savedIds(sec.drafts).length"
          :states="savedIds(sec.drafts).map(inConnect)"
          label="Connect"
          v-tip="'Show these connections in the Connect tab and the menu bar – only for you'"
          @change="setConnect(savedIds(sec.drafts), $event)"
        />
      </div>
      <div
        v-for="(d, i) in sec.drafts"
        :key="d.id"
        class="srow"
        data-sort-row
        :class="{ selected: d.id === cs.selectedId, ...sortClass(sec.name, i) }"
        @click="cs.selectedId = d.id"
        @contextmenu="menu($event, d)"
      >
        <button
          v-if="sec.drafts.length > 1"
          class="sort-handle"
          v-tip="'Drag to sort inside the group (↑ / ↓) – Connect and the menu bar follow after Save'"
          aria-label="Move connection"
          @click.stop
          @pointerdown.stop="startSort($event, sec, i)"
          @keydown="keySort($event, sec, i)"
        ><Icon name="grip" :size="12" /></button>
        <Icon :name="rowIcon(d)" class="muted" />
        <div class="col grow">
          <span class="row name">
            <span class="ellipsis">{{ titleOf(d) }}</span>
            <Icon v-if="hasPersonal(d)" name="person" :size="12" class="muted" v-tip="d.scope === 'personal' ? 'Personal connection – only in personal exports' : 'Has personal modules'" />
          </span>
          <span class="muted small ellipsis">{{ d.host || d.modules.find((m) => m.type === "mcp" || m.type === "api")?.url || d.modules.find((m) => m.type === "folder")?.path || "–" }}{{ d.cloud === "awsSsm" ? " · AWS Session Manager" : d.via ? ` · via ${d.via}` : "" }}</span>
          <span class="chips row">
            <span
              v-for="m in chips(d)"
              :key="m.id"
              class="chip"
              :class="{ personal: moduleScope(d, m) === 'personal', off: moduleOff(d, m), other: otherTeam(d, m) }"
              v-tip="moduleOff(d, m) ? `${moduleTip(d, m)}\nSwitched off on this computer` : moduleTip(d, m)"
            ><Icon :name="MODULE_INFO[m.type].icon" :size="11" /><span v-if="m.type === 'database' || m.type === 'forward' || m.type === 'mcp' || m.type === 'api' || m.type === 'folder' || m.type === 'logs'">{{ m.name }}</span><span v-if="m.ownTeams && moduleScope(d, m) === 'team' && m.teams.length" class="mteams">· {{ m.teams.join(", ") }}</span><span v-else-if="unassigned(d, m)" class="orange">· no team</span></span>
            <span v-for="t in d.teams" :key="`t-${t}`" class="chip team" v-tip="`Team ${t}`"><Icon name="tag" :size="11" />{{ t }}</span>
          </span>
        </div>
        <span v-if="sameAs(d).length" class="muted" v-tip="`Same server as ${sameAs(d).join(', ')}`"><Icon name="copy" /></span>
        <span v-if="(cs.problems[d.id] ?? []).length" class="orange" v-tip="(cs.problems[d.id] ?? []).join('\n')"><Icon name="warning" /></span>
        <TriCheckbox
          v-if="connectable(d)"
          :states="moduleStates(d)"
          v-tip="moduleStates(d).some((x) => !x) && inConnect(cs.savedId(d)!) ? 'In the Connect tab with some modules switched off – click to use all modules' : 'Show in the Connect tab and the menu bar – only for you'"
          @change="setConnect([cs.savedId(d)!], $event)"
        />
      </div>
    </section>
  </div>
</template>

<style scoped>
.slist { height: 100%; padding: 4px 8px 10px; background: var(--pane); }
.shead { padding: 10px 6px 4px; }
.shead.all { padding: 6px 6px 4px; border-bottom: 0.5px solid var(--line-strong); }
.dup { display: inline-flex; align-items: center; gap: 3px; }
.srow { display: flex; align-items: center; gap: 8px; padding: 4px 8px; border-radius: 6px; position: relative; }
.srow .sort-handle { position: absolute; left: -7px; top: 50%; transform: translateY(-50%); }
.srow:hover { background: var(--row-hover); }
.srow.selected { background: var(--row-select); }
.name { gap: 4px; min-width: 0; }
.chips { gap: 3px; flex-wrap: wrap; margin-top: 2px; }
.chip {
  display: inline-flex; align-items: center; gap: 2px; padding: 0 4px; border-radius: 4px; font-size: 10px;
  line-height: 15px; color: var(--muted); background: var(--row-hover);
}
.chip.personal { outline: 0.5px dashed var(--muted); }
.chip.team { background: none; }
.chip.off { opacity: 0.45; text-decoration: line-through; }
.chip.other { opacity: 0.35; }
.chip .mteams { color: var(--accent); }
</style>
