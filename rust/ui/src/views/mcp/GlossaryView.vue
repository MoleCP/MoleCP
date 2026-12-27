<script setup lang="ts">
// AI Assistants → Glossary: business terms → tables for AI assistants (glossary.yaml). Only what the data catalog cannot
// know belongs here (meaning, the right table, how to count); which server has a table is found automatically.
// Several glossary files: the main one plus further ones, each optionally dedicated to a connection/database (ADR 0044).
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import type { MenuItem } from "../../components/data/menu";
import { openMenuBelow } from "../../components/data/menu";
import { vDtip } from "../../components/data/tooltip";
import { shortcut } from "../../lib/platform";
import { aliasList, problemsOf, scopeList, titleOf, useGlossary } from "../../stores/mcpGlossary";
import DIcon from "../../components/data/DIcon.vue";
import DModal from "../../components/data/DModal.vue";
import DSplitter from "../../components/data/DSplitter.vue";
import { openGaps } from "../../lib/glossaryGaps";
import { useGlossaryGaps } from "../../stores/glossaryGaps";
import GlossaryForm from "./GlossaryForm.vue";
import GlossaryGaps from "./GlossaryGaps.vue";

const store = useGlossary();
const gaps = useGlossaryGaps();
const listWidth = ref(290);
/** Badge of "Asked, but not explained" – without the words unsaved terms explain already */
const gapCount = computed(() => openGaps(gaps.repeated, store.drafts).length);
function select(id: string) {
  store.selectedId = id;
  gaps.open = false;
}
const fileScopes = computed(() => store.draftScopes.filter((s) => s.trim()));
const isMain = computed(() => (store.state?.fileIndex ?? 0) === 0);
const scopeText = (scopes: string[]) => (scopes.length ? scopes.map(store.scopeLabel).join(", ") : "everywhere");

onMounted(() => {
  void store.start();
  gaps.start();
  window.addEventListener("keydown", key);
});
onBeforeUnmount(() => window.removeEventListener("keydown", key));

function key(event: KeyboardEvent) {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
    event.preventDefault();
    if (store.dirty && !store.blocked) void store.save();
  }
}
function moreMenu(event: MouseEvent) {
  openMenuBelow(event.currentTarget as HTMLElement, [
    { label: "Duplicate", action: store.selectedId ? () => store.duplicate() : undefined },
    { separator: true },
    { label: "Import Terms…", action: () => void store.importFile() },
    { label: "Export…", action: () => void store.exportFile() },
  ]);
}
function fileMenu(event: MouseEvent) {
  openMenuBelow(event.currentTarget as HTMLElement, [
    { label: "Use Existing File…", action: () => void store.useExistingFile() },
    { label: "Save to New File…", action: () => void store.saveToNewFile() },
    ...(isMain.value && store.state && !store.state.isOwnCopy ? [{ label: "Use the App's Own Copy", action: () => void store.useOwnCopy() }] : []),
  ]);
}
/** Glossary files: switch (not while there are unsaved changes), add, remove the edited further file */
function glossariesMenu(event: MouseEvent) {
  const files = store.state?.files ?? [];
  const items: MenuItem[] = files.map((file, index) => ({
    label: `${file.name} – ${scopeText(file.scopes)}`,
    checked: index === store.state?.fileIndex,
    action: store.dirty ? undefined : () => void store.openFile(index),
  }));
  if (store.dirty) items.push({ label: "Save or revert to switch", disabled: true });
  items.push(
    { separator: true },
    { label: "New Glossary File…", action: store.dirty ? undefined : () => void store.addFile(true) },
    { label: "Add Existing Glossary File…", action: store.dirty ? undefined : () => void store.addFile(false) },
  );
  if (!isMain.value) items.push({ separator: true }, { label: "Remove This Glossary from the List", action: () => void store.removeFile() });
  openMenuBelow(event.currentTarget as HTMLElement, items);
}
/** "Used for" of the whole file: everywhere or the chosen connections/databases */
function fileScopeMenu(event: MouseEvent) {
  const chosen = fileScopes.value.map((s) => s.toLowerCase());
  const items: MenuItem[] = [{ label: "Everywhere", checked: !chosen.length, action: () => (store.draftScopes = []) }, { separator: true }];
  for (const option of store.scopeOptions) {
    const on = chosen.includes(option.value.toLowerCase());
    items.push({
      label: option.label,
      checked: on,
      action: () => (store.draftScopes = on ? store.draftScopes.filter((s) => s.trim().toLowerCase() !== option.value.toLowerCase()) : [...fileScopes.value, option.value]),
    });
  }
  for (const value of fileScopes.value) if (!store.scopeOptions.some((o) => o.value.toLowerCase() === value.toLowerCase())) items.push({ label: value, checked: true, action: () => (store.draftScopes = store.draftScopes.filter((s) => s !== value)) });
  if (!store.scopeOptions.length) items.push({ label: "No databases in your connections yet", disabled: true });
  openMenuBelow(event.currentTarget as HTMLElement, items);
}
</script>

<template>
  <div class="d-col d-grow">
    <div class="d-row g-filebar">
      <button v-dtip="'Glossary files – one can be dedicated to a connection or database'" class="d-btn d-row" style="gap: 5px" @click="glossariesMenu">
        <DIcon name="book" :size="12" /> {{ store.state?.files[store.state.fileIndex]?.name ?? "glossary.yaml" }} <DIcon name="chevron-down" :size="10" />
      </button>
      <span class="d-muted">Used for</span>
      <span v-if="!fileScopes.length" class="d-muted">everywhere</span>
      <span v-for="scope in fileScopes" :key="scope" class="g-chip"><DIcon name="cylinder" :size="11" /> {{ store.scopeLabel(scope) }}</span>
      <button v-dtip="'Dedicate the whole glossary to connections or databases: its terms and team rules count only there.'" class="d-link" @click="fileScopeMenu">Change…</button>
      <span v-if="(store.state?.files.length ?? 0) > 1" class="d-muted d-caption" style="margin-left: auto">{{ store.state?.files.length }} glossaries – AI assistants read all of them</span>
    </div>
    <div class="d-row d-grow" style="align-items: stretch">
      <div class="d-col" :style="{ width: `${listWidth}px`, flex: 'none', background: 'var(--d-side)' }">
        <div style="padding: 8px"><input v-model="store.filter" class="d-input" style="width: 100%" placeholder="Search terms" /></div>
        <button class="g-list-row g-gaps" :class="{ 'g-on': gaps.open }" :aria-pressed="gaps.open" @click="gaps.open = true">
          <DIcon name="search" :size="13" /> <span class="d-grow">Asked, but not explained</span>
          <span v-if="gapCount" v-dtip="'Words asked more than once'" class="d-num">{{ gapCount }}</span>
          <span v-else-if="gaps.state && !gaps.state.enabled" class="d-caption g-sub">Off</span>
        </button>
        <div class="d-grow g-list">
          <template v-for="section in store.sections" :key="section.name">
            <div class="g-list-section">{{ section.name }}</div>
            <div v-for="entry in section.entries" :key="entry.id" class="g-list-row" :class="{ 'g-on': !gaps.open && entry.id === store.selectedId }" @click="select(entry.id)">
              <div class="d-col d-grow">
                <span class="d-ellipsis">{{ titleOf(entry) }}</span>
                <span v-if="aliasList(entry).length" class="d-caption d-ellipsis g-sub">{{ aliasList(entry).join(", ") }}</span>
              </div>
              <span
                v-if="entry.instructions.trim()"
                v-dtip="entry.always ? 'Team rule: instructions for every question' : 'Has instructions for AI assistants'"
                :style="{ color: entry.always ? 'var(--d-accent)' : 'var(--d-muted)' }"
              ><DIcon name="sparkles" :size="13" /></span>
              <span v-if="scopeList(entry).length" v-dtip="`Used only for ${scopeList(entry).map(store.scopeLabel).join(', ')}`" style="color: var(--d-muted)"><DIcon name="cylinder" :size="13" /></span>
              <span v-if="problemsOf(entry, store.drafts, store.draftScopes).length" style="color: var(--d-orange)"><DIcon name="warning" :size="13" /></span>
            </div>
          </template>
        </div>
        <div class="d-row" style="flex: none; padding: 5px 6px; border-top: 1px solid var(--d-line); gap: 2px">
          <button v-dtip="'Add a term'" class="d-icon-btn" @click="store.add()"><DIcon name="plus" /></button>
          <button v-dtip="'Delete the selected term'" class="d-icon-btn" :disabled="!store.selectedId || gaps.open" @click="store.remove()"><DIcon name="minus" /></button>
          <button class="d-icon-btn" @click="moreMenu"><DIcon name="ellipsis" /></button>
        </div>
      </div>
      <DSplitter v-model:size="listWidth" axis="x" :min="220" :max="420" />
      <div class="d-col d-grow">
        <GlossaryGaps v-if="gaps.open" />
        <div v-else-if="!store.drafts.length" class="d-empty">
          <DIcon name="book" :size="34" />
          <h3>No terms yet</h3>
          <p>Explain the words your team uses in questions, e.g. which table holds the orders and how to count them. Claude reads this before it picks a server or table.</p>
          <div class="d-row" style="margin-top: 8px">
            <button class="d-btn d-primary" @click="store.add()">Add Term</button>
            <button class="d-btn" @click="store.useExistingFile()">Use Existing File…</button>
          </div>
        </div>
        <GlossaryForm v-else-if="store.selected" :key="store.selected.id" :entry="store.selected" class="d-grow" />
        <div v-else class="d-empty">
          <DIcon name="book" :size="34" />
          <h3>No term selected</h3>
          <p>Select a term on the left or add a new one.</p>
        </div>
      </div>
    </div>
    <div class="d-row" style="flex: none; padding: 10px; border-top: 1px solid var(--d-line); align-items: flex-end">
      <div class="d-col d-grow" style="gap: 3px">
        <span v-if="store.state?.loadError" class="d-warn-text d-row" style="gap: 5px"><DIcon name="warning" :size="12" /> {{ store.state.loadError }}</span>
        <span v-else-if="store.changedOnDisk" class="d-row" style="gap: 8px">
          <span class="d-warn-text d-row" style="gap: 5px"><DIcon name="warning" :size="12" /> The file was changed by someone else.</span>
          <button class="d-link" @click="store.reload()">Reload (discard my changes)</button>
        </span>
        <span v-else-if="store.fileProblems[0]" class="d-warn-text d-row d-ellipsis" style="gap: 5px"><DIcon name="warning" :size="12" /> Used for: {{ store.fileProblems[0] }}</span>
        <span v-else-if="store.problems[0]" class="d-warn-text d-row d-ellipsis" style="gap: 5px">
          <DIcon name="warning" :size="12" /> {{ titleOf(store.problems[0].entry) }}: {{ store.problems[0].problems.join(", ") }}{{ store.problems.length > 1 ? ` (+${store.problems.length - 1} more)` : "" }}
        </span>
        <span class="d-row d-caption" style="gap: 6px">
          <span class="d-muted d-ellipsis">File: {{ store.state?.displayPath ?? "…" }}</span>
          <button v-dtip="'A file in a shared folder or git repo: changes by others are picked up automatically.'" class="d-link" @click="fileMenu">Change…</button>
        </span>
      </div>
      <button class="d-btn" :disabled="!store.dirty" @click="store.resetDrafts()">Revert</button>
      <button v-dtip="`Save (${shortcut('s')})`" class="d-btn d-primary" :disabled="!store.dirty || store.blocked" @click="store.save()">Save</button>
    </div>
    <DModal v-if="store.alert" :width="420" @close="store.alert = null">
      <h2>{{ store.alert.title }}</h2>
      <p style="margin: 0; white-space: pre-wrap; user-select: text">{{ store.alert.message }}</p>
      <div class="d-actions"><button class="d-btn d-primary" @click="store.alert = null">OK</button></div>
    </DModal>
  </div>
</template>

<style scoped>
.g-gaps { flex: none; margin: 0 6px 2px; border: 1px solid var(--d-line); font: inherit; text-align: left; }
.g-gaps:not(.g-on) { background: var(--d-control); color: var(--d-fg); }
</style>
