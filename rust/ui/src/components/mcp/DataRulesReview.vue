<script setup lang="ts">
// Data rules (ADR 0083): an excluded table or column disappeared – everything new since then is closed for AI
// assistants until the user decided here. Or a rule names something this database never had: then all of it waits.
// "Later" keeps it closed.
import { computed, reactive, ref } from "vue";
import { api, type DataRulesPending, type DataRulesView } from "../../lib/api";
import { dateText } from "../data/dataFormat";
import { vDtip } from "../data/tooltip";
import DIcon from "../data/DIcon.vue";
import DModal from "../data/DModal.vue";
import "../data/data.css";

const props = defineProps<{ view: DataRulesView; pending: DataRulesPending }>();
const emit = defineEmits<{ close: []; done: [view: DataRulesView] }>();

const excluded = reactive<Record<string, boolean>>({});
for (const c of props.pending.waiting) excluded[c.name] = c.similar;
const team = ref(true);
/** Rules that name what is gone – useless now, removed unless the user keeps them */
const oldRules = computed(() =>
  props.view.rules.filter((r) => props.pending.lost.some((l) => l.toLowerCase() === r.text.toLowerCase()) || props.pending.unmatched.includes(r.text)),
);
const removeOld = ref(props.pending.lost.length > 0);
const busy = ref(false);
const error = ref<string | null>(null);
const chosen = computed(() => props.pending.waiting.filter((c) => excluded[c.name]).map((c) => c.name));

function setAll(value: boolean) {
  for (const c of props.pending.waiting) excluded[c.name] = value;
}
async function apply() {
  busy.value = true;
  error.value = null;
  try {
    const id = props.view.source;
    // rules first: nothing is open for a moment between the two steps
    if (chosen.value.length) await api.dataRulesChange(id, team.value, chosen.value, []);
    if (removeOld.value) {
      for (const scope of [true, false]) {
        const texts = oldRules.value.filter((r) => r.team === scope).map((r) => r.text);
        if (texts.length) await api.dataRulesChange(id, scope, [], texts);
      }
    }
    emit("done", await api.dataRulesConfirm(id, props.pending.database, props.pending.revision));
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <DModal :width="660" @close="emit('close')">
    <div class="d-col" style="gap: 10px">
      <template v-if="pending.unmatched.length">
        <strong>{{ view.title }}{{ pending.database ? ` · ${pending.database}` : "" }} – rules without a match</strong>
        <span class="d-muted">These data rules name a table or column this database does not have. They may be older than the database, so AI assistants cannot read any of it until you checked where the data is now (the list of tables is in Data Catalog).</span>
        <div v-for="r in pending.unmatched" :key="r" class="d-row d-mono"><DIcon name="lock" :size="12" />{{ r }}</div>
        <span class="d-caption d-muted">Your database login may also have no rights for that table – then keep the rule.</span>
      </template>
      <template v-else>
        <strong>{{ view.title }}{{ pending.database ? ` · ${pending.database}` : "" }} – {{ pending.lost.length ? "where did the excluded data go?" : "new tables and columns" }}</strong>
        <div v-for="l in pending.lost" :key="l" class="d-row rule-lost">
          <DIcon name="lock" :size="12" /><span class="d-mono">{{ l }}</span><span class="d-spacer" />
          <span class="d-caption d-muted">last seen {{ dateText(new Date(pending.lastSeen * 1000).toISOString()) }}</span>
        </div>
        <template v-if="pending.waiting.length">
          <div class="d-row">
            <span class="d-muted">New since then – closed for AI assistants until you apply:</span><span class="d-spacer" />
            <button class="d-link d-caption" @click="setAll(false)">allow all</button>
            <button class="d-link d-caption" @click="setAll(true)">exclude all</button>
          </div>
          <div class="d-struct-table rule-list">
            <table>
              <thead><tr><th>Column</th><th>Type</th><th style="width: 90px">Hint</th><th style="width: 110px">AI assistants</th></tr></thead>
              <tbody>
                <tr v-for="c in pending.waiting" :key="c.name">
                  <td>{{ c.name }}</td>
                  <td class="d-muted d-mono">{{ c.kind }}</td>
                  <td class="d-caption d-warn-text">{{ c.similar ? "similar name" : "" }}</td>
                  <td>
                    <select v-model="excluded[c.name]" class="d-select" :aria-label="`AI access of ${c.name}`">
                      <option :value="false">Allowed</option>
                      <option :value="true">Excluded</option>
                    </select>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <span class="d-caption d-muted">Hints compare names only. MoleCP did not read any values.</span>
        </template>
        <span v-else class="d-muted">Nothing new has appeared yet. If it was moved, wait with “Later” – new columns stay closed as soon as they show up.</span>
      </template>
      <label v-if="oldRules.length" class="d-row"><input v-model="removeOld" type="checkbox" /> Remove the rule{{ oldRules.length === 1 ? "" : "s" }} {{ oldRules.map((r) => r.text).join(", ") }}</label>
      <label v-if="chosen.length" v-dtip="'Saved in the connection and part of exports. Off = only on this computer'" class="d-row"><input v-model="team" type="checkbox" /> New rules for the team (in the connection)</label>
      <span v-if="error" class="d-warn-text">{{ error }}</span>
      <div class="d-row" style="gap: 8px; justify-content: flex-end">
        <button class="d-btn" :disabled="busy" @click="emit('close')">Later</button>
        <button class="d-btn d-primary" :disabled="busy" @click="apply()"><DIcon name="check" :size="12" />{{ pending.unmatched.length ? "Checked – Allow the Rest" : "Apply" }}</button>
      </div>
    </div>
  </DModal>
</template>

<style scoped>
.rule-lost { border: 1px solid var(--d-line); border-radius: 6px; padding: 6px 8px; color: var(--red); }
.rule-list { max-height: 320px; overflow: auto; }
</style>
