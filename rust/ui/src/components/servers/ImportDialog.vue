<script setup lang="ts">
// Import connections (ADR 0033). First: "My file – import" or "Foreign file – review". The review lists every
// connection with what would change and what to look at (URLs to open, MCP endpoints, jump hosts, missing host key
// pins); each block can be edited as YAML before importing. Rust checks every block in both paths – the review is a
// help, not the guard. A personal module whose connection is not here: Skip or Take over (as a personal copy).
import { otherDevice } from "../../lib/platform";
import { computed, onMounted, ref, watch } from "vue";
import { api, type FileScope, type ImportDecision, type ReviewEntry } from "../../lib/api";
import { useConnections } from "../../stores/connections";
import Icon, { type IconName } from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import Spinner from "../ui/Spinner.vue";

const emit = defineEmits<{ close: [] }>();
/** Blocks made elsewhere (Import from ~/.ssh/config) – reviewed right away instead of picking a file. */
const props = defineProps<{ preset?: { fileName: string; blocks: string[] } }>();
const cs = useConnections();
const stage = ref<"picking" | "ask" | "review">("picking");
const fileName = ref("");
const scope = ref<FileScope>("complete");
const team = ref<string | null>(null);
const blocks = ref<string[]>([]);
const review = ref<ReviewEntry[]>([]);
const decisions = ref<ImportDecision[]>([]);
const editing = ref<number | null>(null);
const error = ref<string | null>(null);
const busy = ref(false);

onMounted(async () => {
  try {
    if (props.preset) {
      fileName.value = props.preset.fileName;
      blocks.value = [...props.preset.blocks];
      await refresh();
      decisions.value = review.value.map(defaultDecision);
      stage.value = "review";
      return;
    }
    const r = await api.connectionsImportPick();
    if (r.state === "cancelled") return emit("close");
    fileName.value = r.fileName;
    scope.value = r.scope;
    team.value = r.team;
    blocks.value = r.blocks;
    await refresh();
    decisions.value = review.value.map(defaultDecision);
    // nothing there yet (first start): your own file – import right away
    stage.value = cs.drafts.length === 0 ? "review" : "ask";
    if (cs.drafts.length === 0 && !hasProblems.value) await apply();
  } catch (e) {
    error.value = String(e);
    stage.value = "ask";
  }
});

async function refresh() {
  review.value = await api.connectionsImportReview(cs.drafts, scope.value, team.value, blocks.value);
}
let timer: number | undefined;
watch(blocks, () => {
  window.clearTimeout(timer);
  timer = window.setTimeout(() => void refresh(), 300);
}, { deep: true });

const defaultDecision = (r: ReviewEntry): ImportDecision =>
  r.action === "invalid" || r.action === "unchanged" || r.action === "merged" || r.undoesMerge ? "skip" : r.action === "missingParent" ? "takeOver" : "import";
const hasProblems = computed(() => review.value.some((r, i) => decisions.value[i] !== "skip" && r.problems.length > 0));
const importing = computed(() => decisions.value.filter((d) => d !== "skip").length);

/** "Replace all": connections that are not in the file are removed – team ones always, personal ones only when ticked
 *  (user 2026-12-04: list them, nothing ticked by default, "select all"). A connection counts as in the file when an
 *  entry names it or replaces it – also an entry that is skipped. */
const replaceAll = ref(false);
const inFile = computed(() => new Set(review.value.filter((r) => r.action !== "invalid").flatMap((r) => [r.name, r.local ?? ""]).filter(Boolean)));
const nameOf = (d: { aliasList: string[] }) => (d.aliasList[0] ?? "").trim();
const missing = computed(() => cs.drafts.filter((d) => nameOf(d) && !inFile.value.has(nameOf(d))));
const missingTeam = computed(() => missing.value.filter((d) => d.scope !== "personal").map(nameOf));
const missingPersonal = computed(() => missing.value.filter((d) => d.scope === "personal").map(nameOf));
const removePersonal = ref<string[]>([]);
const removing = computed(() => (replaceAll.value ? [...missingTeam.value, ...removePersonal.value] : []));
function togglePersonal(name: string) {
  removePersonal.value = removePersonal.value.includes(name) ? removePersonal.value.filter((n) => n !== name) : [...removePersonal.value, name];
}
const ACTION: Record<ReviewEntry["action"], { icon: IconName; text: string; cls: string }> = {
  new: { icon: "plus", text: "new", cls: "green" },
  update: { icon: "refresh", text: "changes", cls: "accent" },
  unchanged: { icon: "check", text: "unchanged", cls: "muted" },
  missingParent: { icon: "warning", text: "connection not here", cls: "orange" },
  merged: { icon: "mergeInto", text: "merged", cls: "muted" },
  invalid: { icon: "xOctagon", text: "invalid", cls: "red" },
};

async function mine() {
  // own file: nothing to review – unless something blocks it, or "Replace all" has to show what goes
  if (hasProblems.value || replaceAll.value) {
    stage.value = "review";
    return;
  }
  await apply();
}
async function apply() {
  busy.value = true;
  error.value = null;
  try {
    const merged = await api.connectionsImportApply(cs.drafts, scope.value, team.value, blocks.value, decisions.value);
    const gone = new Set(removing.value);
    await cs.applyImport(gone.size ? merged.filter((d) => !gone.has(nameOf(d))) : merged);
    emit("close");
  } catch (e) {
    error.value = String(e);
    stage.value = "review";
  } finally {
    busy.value = false;
  }
}
const scopeText = computed(() =>
  scope.value === "team" ? `Team file${team.value ? ` “${team.value}”` : ""}` : scope.value === "personal" ? `Personal file${team.value ? ` “${team.value}”` : ""}` : "Complete file",
);
</script>

<template>
  <Modal :title="stage === 'review' ? `Review ${fileName}` : 'Import connections'" :width="stage === 'review' ? 720 : 460" escape @close="emit('close')">
    <div v-if="stage === 'picking'" class="row"><Spinner /><span class="muted">Choose a file…</span></div>

    <template v-else-if="stage === 'ask'">
      <p v-if="error" class="red selectable">{{ error }}</p>
      <template v-else>
        <p><b>{{ fileName }}</b> – {{ scopeText }}, {{ blocks.length }} connection{{ blocks.length === 1 ? "" : "s" }}.</p>
        <div class="choices">
          <button class="choice" @click="mine">
            <Icon name="person" :size="22" />
            <span class="ctitle">My file – import</span>
            <span class="muted small">Exported by you (e.g. on {{ otherDevice() }}). Imported right away.</span>
          </button>
          <button class="choice" @click="stage = 'review'">
            <Icon name="shield" :size="22" />
            <span class="ctitle">Foreign file – review</span>
            <span class="muted small">From a colleague or a chat. Shows what changes and what to check; you can edit it before importing.</span>
          </button>
        </div>
        <label v-if="cs.drafts.length" class="check ask-replace">
          <input v-model="replaceAll" type="checkbox" />
          Replace all connections <span class="muted small">– remove the ones that are not in this file (you see the list first)</span>
        </label>
      </template>
    </template>

    <div v-else class="review scroll">
      <p class="muted small">{{ scopeText }}. Your personal modules are kept; team parts follow the file. Passwords are never part of a file.</p>
      <p v-if="error" class="red selectable">{{ error }}</p>
      <div v-if="cs.drafts.length" class="replace">
        <label class="check">
          <input v-model="replaceAll" type="checkbox" />
          <b>Replace all connections</b>
          <span class="muted small">– connections that are not in this file are removed</span>
        </label>
        <template v-if="replaceAll">
          <div v-if="!missing.length" class="muted small">Every connection you have is in this file – nothing is removed.</div>
          <div v-if="missingTeam.length" class="small orange row top"><Icon name="trash" :size="12" /><span>Removed (team, not in the file): {{ missingTeam.join(", ") }}</span></div>
          <template v-if="missingPersonal.length">
            <div class="row small">
              <span class="muted grow">Your personal connections are not in this file. Tick the ones to remove – the others stay:</span>
              <button class="link small" @click="removePersonal = [...missingPersonal]">Select all</button>
              <button class="link small" @click="removePersonal = []">None</button>
            </div>
            <label v-for="n in missingPersonal" :key="n" class="check personal">
              <input type="checkbox" :checked="removePersonal.includes(n)" @change="togglePersonal(n)" /><Icon name="person" :size="12" />{{ n }}
            </label>
          </template>
        </template>
      </div>
      <div v-for="(r, i) in review" :key="i" class="entry" :class="{ skipped: decisions[i] === 'skip' }">
        <div class="row ehead">
          <span class="row" :class="ACTION[r.action].cls"><Icon :name="ACTION[r.action].icon" />{{ ACTION[r.action].text }}</span>
          <span class="ename ellipsis grow">{{ r.name }}<span v-if="r.local && r.local !== r.name" class="muted"> (replaces {{ r.local }})</span></span>
          <template v-if="r.action === 'missingParent'">
            <button class="btn" :class="{ primary: decisions[i] === 'skip' }" v-tip="'Leave it out'" @click="decisions[i] = 'skip'"><Icon name="skip" />Skip</button>
            <button class="btn" :class="{ primary: decisions[i] === 'takeOver' }" v-tip="'Import the connection as your personal copy'" @click="decisions[i] = 'takeOver'"><Icon name="download" />Take over connection</button>
          </template>
          <template v-else-if="r.action !== 'invalid'">
            <button class="btn" :class="{ primary: decisions[i] === 'skip' }" @click="decisions[i] = 'skip'"><Icon name="skip" />Skip</button>
            <button class="btn" :class="{ primary: decisions[i] === 'import' }" :disabled="r.action === 'unchanged'" @click="decisions[i] = 'import'"><Icon name="download" />Import</button>
          </template>
          <button class="icon-btn" v-tip="editing === i ? 'Close the editor' : 'Edit this block before importing'" @click="editing = editing === i ? null : i"><Icon name="log" /></button>
        </div>
        <div v-if="r.action === 'missingParent'" class="muted small">This connection is not in your app – the file only carries personal modules for it.</div>
        <div v-if="r.action === 'merged'" class="small">You merged this connection into <b>{{ r.local }}</b>, which still has its name. Leave it out – importing it needs another name.</div>
        <div v-if="r.undoesMerge" class="small">You merged <b>{{ r.undoesMerge }}</b> into this connection; the file still has both. Importing it removes the merged modules here.</div>
        <div v-if="r.sameServer" class="row small same"><Icon name="copy" :size="12" />{{ r.sameServer }}</div>
        <div v-if="r.changes.length" class="small"><span class="muted">Changes: </span>{{ r.changes.join(", ") }}</div>
        <div v-if="r.kept.length" class="row small green kept" v-tip="'The file is team ' + (team ?? '') + '\'s – it leaves the modules of other teams alone'"><Icon name="checkCircle" :size="12" />Keeps your modules of other teams: {{ r.kept.join(" · ") }}</div>
        <div v-for="risk in r.risks" :key="risk" class="row small risk"><Icon name="shield" :size="12" />{{ risk }}</div>
        <div v-for="p in r.problems" :key="p" class="row small red"><Icon name="xOctagon" :size="12" />{{ p }}</div>
        <textarea v-if="editing === i" v-model="blocks[i]" class="mono block" spellcheck="false" rows="12" />
      </div>
    </div>

    <template #footer>
      <button class="btn" @click="emit('close')">Cancel</button>
      <button
        v-if="stage === 'review'"
        class="btn primary"
        :disabled="busy || importing === 0 || hasProblems"
        v-tip="hasProblems ? 'Fix or skip the connections with problems first' : ''"
        @click="apply"
      ><Icon name="download" />Import {{ importing }}<template v-if="removing.length">, remove {{ removing.length }}</template></button>
    </template>
  </Modal>
</template>

<style scoped>
.choices { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin-top: 8px; }
.choice {
  display: flex; flex-direction: column; align-items: flex-start; gap: 4px; padding: 12px; border-radius: 8px; text-align: left;
  border: 0.5px solid var(--line-strong); background: var(--pane);
}
.choice:hover { border-color: var(--accent); }
.ctitle { font-weight: 600; }
.review { max-height: 62vh; }
.entry { border: 0.5px solid var(--line-strong); border-radius: 8px; padding: 6px 10px; margin: 6px 0; display: flex; flex-direction: column; gap: 3px; }
.entry.skipped { opacity: 0.6; }
.ehead { gap: 8px; }
.ename { font-weight: 600; }
.same { gap: 4px; }
.risk { color: var(--orange, #c77700); gap: 4px; }
.block { width: 100%; font-size: 11px; margin-top: 4px; }
.accent { color: var(--accent); }
.ask-replace { margin-top: 10px; gap: 6px; }
.replace { border: 0.5px solid var(--line-strong); border-radius: 8px; padding: 8px 10px; margin: 6px 0; display: flex; flex-direction: column; gap: 5px; }
.replace .personal { padding-left: 20px; gap: 5px; }
.row.top { align-items: flex-start; gap: 5px; }
</style>
