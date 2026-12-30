<script setup lang="ts">
// Connections section (ADR 0033): toolbar (New… wizard, Duplicate, Delete, Groups, team filter, Import / Export),
// list with module chips and "Connect" checkboxes, flat form for the selected connection, footer with Save (⌘S).
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { primaryMod, shortcut } from "../lib/platform";
import { onEvent } from "../stores/events";
import { useOverview } from "../stores/overview";
import { titleOf, useConnections } from "../stores/connections";
import ConnectionForm from "../components/servers/ConnectionForm.vue";
import ConnectionList from "../components/servers/ConnectionList.vue";
import ExportDialog from "../components/servers/ExportDialog.vue";
import GroupManager from "../components/servers/GroupManager.vue";
import ImportDialog from "../components/servers/ImportDialog.vue";
import MergeDialog from "../components/servers/MergeDialog.vue";
import NewConnectionWizard from "../components/servers/NewConnectionWizard.vue";
import TeamMatrix from "../components/servers/TeamMatrix.vue";
import SshConfigImport from "../components/servers/SshConfigImport.vue";
import VersionsDialog from "../components/servers/VersionsDialog.vue";
import Empty from "../components/ui/Empty.vue";
import Icon from "../components/ui/Icon.vue";
import Modal from "../components/ui/Modal.vue";

const cs = useConnections();
const o = useOverview();
const showGroups = ref(false);
/** The team matrix (ADR 0078); "unassigned" = opened from "Assign…" with the modules without team. */
const showTeams = ref<false | "all" | "unassigned">(false);
const showWizard = ref(false);
const showImport = ref(false);
const showSshImport = ref(false);
/** Blocks from the ~/.ssh/config import, reviewed by the import dialog. */
const importPreset = ref<{ fileName: string; blocks: string[] } | undefined>(undefined);
const showExport = ref(false);
/** Versions… (ADR 0082); "newest" = opened by the Undo… link, the state before the last change is selected. */
const showVersions = ref<"list" | "newest" | null>(null);
const UNDO = { import: "Imported", ai: "Changed by an AI assistant", merge: "Merged", restore: "Restored", undo: "AI change undone or applied again" } as const;
const undoText = computed(() => (cs.undoable && cs.undoable in UNDO && !cs.dirty ? UNDO[cs.undoable as keyof typeof UNDO] : null));
const newGroup = ref<string | null>(null);

onMounted(async () => {
  window.addEventListener("keydown", key);
  if (!cs.dirty) await cs.reset();
  // opened by "Open in Editor…" of an AI proposal (ADR 0065) – nothing waiting = nothing happens
  await cs.takeProposal();
});
watch(
  () => cs.versionsWanted,
  (wanted) => {
    if (!wanted) return;
    cs.versionsWanted = false;
    showVersions.value = "list";
  },
  { immediate: true },
);
// ADR 0065: an applied AI proposal (reload or warn), a proposal sent to the editor while this page is open
const offEvents = onEvent((e) => {
  if (e.kind === "connectionsChanged") cs.savedElsewhere(e.reason);
  else if (e.kind === "connectionsProposal") void cs.takeProposal();
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", key);
  offEvents();
});
// connections.yaml changed elsewhere (import in another window) → refresh unless the user is editing
watch(() => o.data?.servers.map((s) => s.id).join(","), () => {
  if (!cs.dirty && cs.loaded) void cs.reset();
});

function key(e: KeyboardEvent) {
  if (primaryMod(e) && e.key.toLowerCase() === "s") {
    e.preventDefault();
    void cs.save();
  }
}
const usedBy = computed(() => (cs.selected ? cs.usagesOf(cs.selected) : []));
const firstProblem = computed(() => {
  const first = cs.problemList[0];
  if (!first) return null;
  const more = cs.problemList.length > 1 ? ` (+${cs.problemList.length - 1} more)` : "";
  return `${titleOf(first.draft)}: ${first.problems.join(", ")}${more}`;
});
function confirmNewGroup() {
  const name = cs.addGroup(newGroup.value ?? "");
  newGroup.value = null;
  if (name && cs.selected) {
    cs.selected.group = name;
    cs.touch();
  }
}
function sshConfigImport() {
  showWizard.value = false;
  showSshImport.value = true;
}
function reviewSshConfig(fileName: string, blocks: string[]) {
  showSshImport.value = false;
  importPreset.value = { fileName, blocks };
  showImport.value = true;
}
function closeImport() {
  showImport.value = false;
  importPreset.value = undefined;
}
function wizardImport() {
  showWizard.value = false;
  showImport.value = true;
}
</script>

<template>
  <div class="editor">
    <div class="toolbar row">
      <button class="btn" @click="showWizard = true"><Icon name="plus" />New…</button>
      <button class="btn" :disabled="!cs.selected" @click="cs.duplicate()"><Icon name="copy" />Duplicate</button>
      <button
        class="btn"
        :disabled="!cs.selected || usedBy.length > 0"
        v-tip="usedBy.length ? `Used as jump host by: ${usedBy.join(', ')} – change those connections first` : 'Delete the selected connection'"
        @click="cs.remove()"
      ><Icon name="trash" />Delete</button>
      <span class="vdivider" />
      <button class="btn" @click="showGroups = true"><Icon name="folder" />Groups…</button>
      <button
        v-if="cs.allTeams.length"
        class="btn"
        v-tip="cs.unassignedCount ? `Which team gets which module – ${cs.unassignedCount} without a team yet` : 'Which team gets which module'"
        @click="showTeams = 'all'"
      ><Icon name="people" />Teams…<span v-if="cs.unassignedCount" class="orange">{{ cs.unassignedCount }}</span></button>
      <select v-if="cs.allTeams.length" v-model="cs.teamFilter" class="team" v-tip="'Show only the connections of one team'">
        <option value="">All teams</option>
        <option v-for="t in cs.allTeams" :key="t" :value="t">Team {{ t }}</option>
      </select>
      <span class="spacer" />
      <button class="btn" v-tip="'Earlier versions of your connections – compare and restore'" @click="showVersions = 'list'"><Icon name="history" />Versions…</button>
      <button class="btn" @click="showImport = true"><Icon name="download" />Import…</button>
      <button class="btn" :disabled="!cs.drafts.length" @click="showExport = true"><Icon name="upload" />Export…</button>
    </div>
    <div class="divider" />
    <div class="split">
      <div class="left"><ConnectionList /></div>
      <div class="vdivider" />
      <div class="right">
        <Empty
          v-if="cs.loaded && !cs.drafts.length"
          icon="server"
          title="No connections yet"
          description="Import the connections file you received, or create jump hosts, servers, databases or MCP servers yourself."
        >
          <button class="btn primary" @click="showImport = true"><Icon name="download" />Import…</button>
          <button class="btn" @click="showWizard = true"><Icon name="plus" />New connection…</button>
          <button class="btn" @click="showSshImport = true"><Icon name="terminal" />From ~/.ssh/config…</button>
        </Empty>
        <ConnectionForm v-else-if="cs.selected" :key="cs.selected.id" :draft="cs.selected" @new-group="newGroup = ''" />
        <Empty v-else icon="server" title="No connection selected" description="Select a connection on the left or create a new one." />
      </div>
    </div>
    <div class="divider" />
    <div class="footer row">
      <div class="col grow">
        <span v-if="firstProblem" class="orange row ellipsis"><Icon name="warning" /><span class="ellipsis">{{ firstProblem }}</span></span>
        <span class="muted small ellipsis">Saved to: {{ cs.storePath }}</span>
      </div>
      <span v-if="undoText" class="row small undo"><Icon name="check" :size="12" />{{ undoText }}<button class="link small" @click="showVersions = 'newest'">Undo…</button></span>
      <button class="btn" :disabled="!cs.dirty" @click="cs.reset()"><Icon name="undo" />Revert</button>
      <button class="btn primary" :disabled="!cs.dirty || cs.problemList.length > 0 || cs.busy" v-tip="`Save (${shortcut('s')})`" @click="cs.save()"><Icon name="check" />Save</button>
    </div>

    <NewConnectionWizard v-if="showWizard" @close="showWizard = false" @import="wizardImport" @import-ssh-config="sshConfigImport" />
    <ImportDialog v-if="showImport" :preset="importPreset" @close="closeImport" />
    <SshConfigImport v-if="showSshImport" @close="showSshImport = false" @review="reviewSshConfig" />
    <ExportDialog v-if="showExport" @close="showExport = false" @assign="showExport = false, showTeams = 'unassigned'" />
    <TeamMatrix v-if="showTeams" :start-unassigned="showTeams === 'unassigned'" @close="showTeams = false" />
    <VersionsDialog v-if="showVersions" :newest="showVersions === 'newest'" @close="showVersions = null" />
    <MergeDialog v-if="cs.merging" :keep="cs.merging.keep" :other="cs.merging.other" @close="cs.merging = null" />
    <GroupManager v-if="showGroups" @close="showGroups = false" />
    <Modal v-if="newGroup !== null" title="New group" :width="340" escape @close="newGroup = null">
      <input v-model="newGroup" class="full" placeholder="Name, e.g. marketing" autofocus @keydown.enter="confirmNewGroup" />
      <template #footer>
        <button class="btn" @click="newGroup = null">Cancel</button>
        <button class="btn primary" :disabled="!newGroup.trim()" @click="confirmNewGroup">Add</button>
      </template>
    </Modal>
    <Modal v-if="cs.message" :title="cs.message.title" :width="400" escape @close="cs.message = null">
      <p class="selectable pre">{{ cs.message.text }}</p>
      <template #footer><button class="btn primary" @click="cs.message = null">OK</button></template>
    </Modal>
  </div>
</template>

<style scoped>
.editor { display: flex; flex-direction: column; height: 100%; min-height: 0; }
/* wraps: with Teams… and Versions… the row is wider than a small window (minimum 760 px) */
.toolbar { padding: 8px 12px; flex-wrap: wrap; gap: 6px 5px; }
.team { width: 92px; flex: none; }
.split { flex: 1; display: flex; min-height: 0; }
.left { width: 320px; min-width: 240px; flex: none; min-height: 0; }
.right { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
.right > * { flex: 1; min-height: 0; }
.footer { padding: 8px 12px; }
.undo { gap: 5px; color: var(--muted); white-space: nowrap; }
.full { width: 100%; }
.pre { white-space: pre-line; }
</style>
