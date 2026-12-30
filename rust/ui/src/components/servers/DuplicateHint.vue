<script setup lang="ts">
// Other connections to the same server (ADR 0086): a hint with "Merge…" and "It's Intended" while the login is the same
// too, a quiet line for those with another login or accepted by the user. Never a problem – nothing is blocked.
import { computed } from "vue";
import type { ConnectionDraft } from "../../lib/api";
import { titleOf, useConnections } from "../../stores/connections";
import Icon from "../ui/Icon.vue";

const props = defineProps<{ draft: ConnectionDraft }>();
const cs = useConnections();
const pairs = computed(() => cs.pairsOf(props.draft.id));
const open = computed(() => pairs.value.filter((p) => p.sameLogin && !p.intended));
const quiet = computed(() => pairs.value.filter((p) => !p.sameLogin || p.intended));
/** Both need their saved id. */
const saved = (other: ConnectionDraft) => props.draft.uid !== "" && other.uid !== "";
</script>

<template>
  <div v-for="p in open" :key="p.draft.id" class="hint" role="status">
    <Icon name="copy" class="accent" />
    <div class="col grow">
      <span><b>{{ titleOf(p.draft) }}</b> leads to the same server with the same login.</span>
      <span class="acts">
        <button class="btn" :disabled="cs.busy" @click="cs.openMerge(draft, p.draft)"><Icon name="mergeInto" />Merge…</button>
        <button v-if="saved(p.draft)" class="link" v-tip="'Keep both and hide this hint – only on this computer'" @click="cs.setIntended(draft, p.draft, true)">It's Intended</button>
        <button class="link" @click="cs.selectedId = p.draft.id">Show {{ titleOf(p.draft) }}</button>
      </span>
    </div>
  </div>
  <div v-for="p in quiet" :key="p.draft.id" class="quiet muted small">
    <Icon name="copy" :size="12" />
    <span>Also to this server: <button class="link small" @click="cs.selectedId = p.draft.id">{{ titleOf(p.draft) }}</button> ({{ p.sameLogin ? "intended" : "another login" }})</span>
    <button v-if="p.sameLogin" class="link small" @click="cs.setIntended(draft, p.draft, false)">Show Hint Again</button>
  </div>
</template>

<style scoped>
.hint { display: flex; align-items: flex-start; gap: 8px; margin-bottom: 10px; padding: 8px 10px; border-radius: 8px; background: var(--accent-soft); }
.accent { color: var(--accent); margin-top: 1px; }
.col { gap: 5px; }
.acts { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 14px; }
.quiet { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; margin: 0 4px 10px; }
</style>
