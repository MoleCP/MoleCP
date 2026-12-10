<script setup lang="ts">
// Connections list (ADR 0033): groups (jump host groups first), one compact row per connection with its module icons
// (details as tooltip), personal marker, team tags, and a "Connect" checkbox per saved SSH connection.
import { computed } from "vue";
import { api, type ConnectionDraft, type ModuleDraft } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import { MODULE_INFO, deviceKey, hasPersonal, moduleScope, moduleSummary, titleOf, useConnections } from "../../stores/connections";
import Icon from "../ui/Icon.vue";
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
const inConnect = (id: string) => o.byId.get(id)?.inConnect ?? false;
/** A module switched off on this device (ADR 0053) – shown dimmed; the connection's checkbox is mixed then. */
const moduleOff = (d: ConnectionDraft, m: ModuleDraft) => {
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
  d.jumpHost ? "branch" : !d.host.trim() ? (d.modules.some((m) => m.type === "folder") ? "folderLocal" : "sparkles") : d.modules.length && d.modules.every((m) => m.type === "files" || m.type === "mount") ? "folder" : "server";

function moduleTip(d: ConnectionDraft, m: ModuleDraft): string {
  const info = MODULE_INFO[m.type];
  return [m.name ? `${info.title} “${m.name}”` : info.title, ...moduleSummary(d, m)].join("\n");
}
/** Modules shown as icons; several of one type stay separate (several databases). */
const chips = (d: ConnectionDraft) => d.modules;
</script>

<template>
  <div class="slist scroll">
    <div v-if="allIds.length" class="shead all row">
      <span class="muted small grow">{{ allIds.filter(inConnect).length }} of {{ allIds.length }} in Connect</span>
      <TriCheckbox
        :states="allIds.map(inConnect)"
        label="Connect all"
        v-tip="'Show all connections in the Connect tab and the menu bar – only for you'"
        @change="setConnect(allIds, $event)"
      />
    </div>
    <section v-for="sec in sections" :key="sec.name">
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
        v-for="d in sec.drafts"
        :key="d.id"
        class="srow"
        :class="{ selected: d.id === cs.selectedId }"
        @click="cs.selectedId = d.id"
      >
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
              :class="{ personal: moduleScope(d, m) === 'personal', off: moduleOff(d, m) }"
              v-tip="moduleOff(d, m) ? `${moduleTip(d, m)}\nSwitched off on this computer` : moduleTip(d, m)"
            ><Icon :name="MODULE_INFO[m.type].icon" :size="11" /><span v-if="m.type === 'database' || m.type === 'forward' || m.type === 'mcp' || m.type === 'api' || m.type === 'folder'">{{ m.name }}</span></span>
            <span v-for="t in d.teams" :key="`t-${t}`" class="chip team" v-tip="`Team ${t}`"><Icon name="tag" :size="11" />{{ t }}</span>
          </span>
        </div>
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
.srow { display: flex; align-items: center; gap: 8px; padding: 4px 8px; border-radius: 6px; }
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
</style>
