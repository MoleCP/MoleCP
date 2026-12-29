<script setup lang="ts">
// Two connections become one (ADR 0086): the user picks the one that stays and every value that differs; what happens to
// the modules is decided by `molecp_core::merge` and shown here before anything changes. No shortcut on the decision.
import { computed, onBeforeUnmount, reactive, ref, watch } from "vue";
import { api, type MergeChoices, type MergePreview, type MergeRow, type MergeSide } from "../../lib/api";
import { plural } from "../../lib/format";
import { MODULE_INFO, titleOf, useConnections } from "../../stores/connections";
import FormRow from "../ui/FormRow.vue";
import FormSection from "../ui/FormSection.vue";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";

const props = defineProps<{ keep: string; other: string | null }>();
const emit = defineEmits<{ close: [] }>();
const cs = useConnections();
/** The two in a fixed order – choosing the other one to stay must not swap their places on screen. */
const first = props.keep;
const second = ref(props.other ?? "");
const keep = ref(props.keep);
const gone = computed(() => (keep.value === first ? second.value : first));
const fresh = (): MergeChoices => ({ address: "kept", login: null, group: "kept", hostKey: "kept", mount: "kept", names: {} });
const choices = reactive<MergeChoices>(fresh());
const preview = ref<MergePreview | null>(null);
const error = ref<string | null>(null);
/** Connections "Merge with…" offers: those to the same server first. */
const others = computed(() => {
  const id = cs.drafts.find((d) => d.uid === first)?.id ?? "";
  const same = new Set(cs.pairsOf(id).map((p) => p.draft.id));
  return cs.drafts
    .filter((d) => d.uid && d.uid !== first)
    .map((d) => ({ uid: d.uid, title: titleOf(d), same: same.has(d.id) }))
    .sort((a, b) => Number(b.same) - Number(a.same));
});

let asked = 0;
let timer: number | undefined;
async function load() {
  const mine = ++asked;
  if (!second.value) return;
  try {
    const p = await api.connectionsMergePreview(keep.value, gone.value, choices);
    // an older answer must not replace a newer one
    if (mine === asked) [preview.value, error.value] = [p, null];
  } catch (e) {
    if (mine === asked) [preview.value, error.value] = [null, String(e)];
  }
}
// the answers belong to one direction – "kept" means the other one after a switch
watch([keep, second], () => {
  Object.assign(choices, fresh());
  preview.value = null;
  void load();
}, { immediate: true });
function choose(what: "address" | "login" | "group" | "hostKey" | "mount", side: MergeSide) {
  choices[what] = side;
  void load();
}
function rename(r: MergeRow, name: string) {
  if (r.index === null) return;
  if (name.trim()) choices.names[r.index] = name.trim();
  else delete choices.names[r.index];
  window.clearTimeout(timer);
  timer = window.setTimeout(() => void load(), 250);
}
onBeforeUnmount(() => window.clearTimeout(timer));

const side = (uid: string) => (preview.value ? (uid === keep.value ? preview.value.kept : preview.value.other) : null);
const nameOf = (uid: string) => side(uid)?.name ?? cs.drafts.filter((d) => d.uid === uid).map(titleOf)[0] ?? "";
type Question = { what: "address" | "login" | "group" | "hostKey" | "mount"; label: string; kept: string; other: string };
const questions = computed<Question[]>(() => {
  const p = preview.value;
  if (!p) return [];
  const list: (Question & { on: boolean })[] = [
    { on: p.addressDiffers, what: "address", label: "Address", kept: p.kept.address, other: p.other.address },
    { on: p.loginDiffers, what: "login", label: "Login", kept: p.kept.login, other: p.other.login },
    { on: p.groupDiffers, what: "group", label: "Group", kept: p.kept.group || "no group", other: p.other.group || "no group" },
    { on: p.hostKeyDiffers, what: "hostKey", label: "Pinned host key", kept: p.kept.hostKeys.join(", "), other: p.other.hostKeys.join(", ") },
    { on: p.mountDiffers, what: "mount", label: "Mount", kept: p.kept.mount ?? "", other: p.other.mount ?? "" },
  ];
  return list.filter((q) => q.on);
});
function fate(r: MergeRow): { text: string; cls: string } {
  if (r.fate === "both") return { text: `in both → one${r.droppedPort ? `, port ${r.droppedPort} is dropped` : ""}`, cls: "muted" };
  if (r.fate === "added") return { text: `from ${preview.value?.other.name}`, cls: "green" };
  if (r.fate === "renamed") return { text: `new name – “${r.from}” exists`, cls: "orange" };
  if (r.fate === "dropped") return { text: "dropped – only one mount is possible", cls: "orange" };
  return { text: "stays", cls: "muted" };
}
const openText = computed(() => {
  const x = preview.value?.open;
  if (!x) return "";
  return [x.tunnels ? plural(x.tunnels, "tunnel") : "", x.mount ? "the mount" : "", x.logins ? "terminals and file browsers" : ""].filter(Boolean).join(", ");
});
const moved = computed(() => {
  const m = preview.value?.moves;
  if (!m) return [];
  return [
    m.favorites.length ? `${plural(m.favorites.length, "favorite")} (${m.favorites.join(", ")})` : "",
    m.databaseLogins ? plural(m.databaseLogins, "database login") : "",
    m.queries ? plural(m.queries, "saved query", "saved queries") : "",
  ].filter(Boolean);
});
const missingLogin = computed(() => !!preview.value?.loginDiffers && choices.login === null);
async function apply() {
  error.value = null;
  try {
    await cs.merge(keep.value, gone.value, choices);
    emit("close");
  } catch (e) {
    error.value = String(e);
  }
}
</script>

<template>
  <Modal title="Merge connections" :width="720" escape @close="emit('close')">
    <div class="merge">
      <label v-if="other === null" class="row with">
        Merge <b>{{ nameOf(first) }}</b> with
        <select v-model="second" aria-label="Merge with" class="grow">
          <option value="" disabled>Choose a connection…</option>
          <option v-for="x in others" :key="x.uid" :value="x.uid">{{ x.title }}{{ x.same ? " – same server" : "" }}</option>
        </select>
      </label>
      <template v-if="second">
        <p class="muted">Which connection stays?</p>
        <div class="keep">
          <template v-for="(uid, i) in [first, second]" :key="uid">
            <Icon v-if="i" :name="keep === first ? 'arrowLeft' : 'arrowRight'" :size="18" />
            <label class="pick" :class="{ on: keep === uid }">
              <input v-model="keep" type="radio" name="keep" :value="uid" />
              <span class="col">
                <b>{{ nameOf(uid) }}</b>
                <span class="muted small">{{ keep === uid ? "stays" : `is merged into ${nameOf(keep)}` }}<template v-if="side(uid)"> · {{ plural(side(uid)!.modules, "module") }}</template></span>
              </span>
            </label>
          </template>
        </div>
      </template>
      <p v-if="error" class="red selectable">{{ error }}</p>

      <template v-if="preview">
        <div v-if="preview.addressDiffers" class="warnbox"><Icon name="warning" class="orange" /><div><b>The addresses differ.</b> All modules use the chosen one afterwards. Merge only if both lead to the same server.</div></div>
        <div v-if="preview.loginDiffers" class="warnbox"><Icon name="warning" class="orange" /><div><b>The logins differ.</b> A connection has one login, so one of them is dropped for all modules. If you need both, keep two connections.</div></div>
        <div v-if="preview.becomesTeam" class="warnbox"><Icon name="people" class="orange" /><div><b>It becomes a team connection.</b> Both names, the address and the chosen login can be part of team exports; personal modules stay personal.</div></div>

        <FormSection v-if="questions.length" title="Different in the two" class="gap">
          <FormRow v-for="q in questions" :key="q.what" :label="q.label">
            <label v-for="s in (['kept', 'other'] as const)" :key="s" class="opt">
              <input type="radio" :name="q.what" :checked="choices[q.what] === s" @change="choose(q.what, s)" /><span>{{ q[s] }}</span>
            </label>
          </FormRow>
        </FormSection>

        <FormSection title="Modules after merging">
          <div v-for="(r, i) in preview.rows" :key="i" class="mrow" :class="{ gone: r.fate === 'dropped' }">
            <Icon :name="MODULE_INFO[r.type].icon" class="muted" />
            <div class="what">
              <input v-if="r.fate === 'renamed'" :value="r.name" :aria-label="`New name of ${r.from}`" @input="rename(r, ($event.target as HTMLInputElement).value)" />
              <b v-else>{{ r.name || MODULE_INFO[r.type].title }}</b>
              <span class="muted small detail">{{ r.detail }}{{ r.localPort ? ` · local port ${r.localPort}` : "" }}</span>
              <span v-if="r.personal" class="chip"><Icon name="person" :size="11" />personal</span>
              <span v-for="t in r.teams" :key="t" class="chip"><Icon name="tag" :size="11" />{{ t }}</span>
            </div>
            <span class="small" :class="fate(r).cls">{{ fate(r).text }}</span>
          </div>
        </FormSection>

        <FormSection :title="`Also moves to ${preview.kept.name}`">
          <ul class="plain">
            <li>The ssh name <span class="mono">{{ preview.other.name }}</span> – keeps working as a further name</li>
            <li v-for="m in moved" :key="m">{{ m }}</li>
            <li>Data rules and AI blocks of both add up – AI assistants never see more than before</li>
          </ul>
        </FormSection>
        <div v-if="openText" class="row small orange"><Icon name="plug" :size="12" />Closed by merging: {{ openText }} of {{ preview.other.name }}</div>
        <div v-if="preview.notTaken.length" class="row small orange"><Icon name="warning" :size="12" />Not taken over from {{ preview.other.name }}: {{ preview.notTaken.join(", ") }}</div>
        <div v-if="preview.glossaryTerms" class="row small orange"><Icon name="book" :size="12" />{{ plural(preview.glossaryTerms, "glossary term") }} limited to {{ preview.other.name }} – change them to {{ preview.kept.name }} in the Glossary afterwards</div>
        <p class="muted small">Undo brings back both connections. Favorites, database logins and other settings that moved stay with {{ preview.kept.name }}.</p>
        <p v-if="preview.problem" class="row small red"><Icon name="xOctagon" :size="12" />{{ preview.problem }}</p>
      </template>
    </div>
    <template #footer>
      <span v-if="missingLogin" class="orange small need">Choose the login that stays</span>
      <button class="btn" @click="emit('close')">Cancel</button>
      <button class="btn primary" :disabled="!preview || missingLogin || !!preview.problem || cs.busy" @click="apply"><Icon name="mergeInto" />Merge and Save</button>
    </template>
  </Modal>
</template>

<style scoped>
.merge { max-height: 64vh; }
.merge p { margin: 6px 0; }
.with { gap: 6px; }
.keep { display: grid; grid-template-columns: minmax(0, 1fr) 24px minmax(0, 1fr); align-items: center; gap: 6px; margin-bottom: 12px; }
.pick { display: flex; align-items: flex-start; gap: 9px; padding: 9px 11px; border: 0.5px solid var(--line-strong); border-radius: 8px; }
.pick.on { border-color: var(--accent); background: var(--accent-soft); }
.pick .col { overflow-wrap: anywhere; }
.pick input, .opt input { margin: 2px 0 0; accent-color: var(--accent); flex: none; }
.opt { display: inline-flex; align-items: flex-start; gap: 6px; margin-right: 8px; overflow-wrap: anywhere; }
.warnbox { display: flex; gap: 8px; padding: 9px 11px; margin-bottom: 10px; border: 0.5px solid var(--orange); border-radius: 8px; }
.mrow { display: grid; grid-template-columns: 16px minmax(0, 1fr) 190px; align-items: center; gap: 8px; padding: 6px 0; }
.mrow.gone .what { opacity: 0.5; text-decoration: line-through; }
.what { display: flex; flex-wrap: wrap; align-items: center; gap: 3px 6px; }
.what input { width: 130px; }
.detail { overflow-wrap: anywhere; }
.chip { display: inline-flex; align-items: center; gap: 3px; padding: 0 5px; border-radius: 4px; background: var(--row-hover); color: var(--muted); font-size: 10.5px; line-height: 16px; }
.plain { margin: 0; padding: 7px 0 7px 17px; }
.need { align-self: center; margin-right: auto; }
</style>
