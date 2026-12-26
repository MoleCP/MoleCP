<script setup lang="ts">
// Data Catalog → "n columns look like personal data" (ADR 0083): suggestions by column name, one rule per column name.
// Nothing changes before Apply.
import { computed, reactive, ref } from "vue";
import { api, type DataRulesView } from "../../lib/api";
import { columnOf, inEveryTable, isRule, ruleWords } from "../../lib/dataRules";
import DIcon from "../data/DIcon.vue";
import DModal from "../data/DModal.vue";
import "../data/data.css";

const props = defineProps<{ view: DataRulesView; columns: DataRulesView["suggestions"] }>();
const emit = defineEmits<{ close: []; done: [view: DataRulesView]; dismiss: [] }>();

const redis = props.view.engine === "redis";
const words = ruleWords(props.view.engine);
const tableOf = (name: string) => name.slice(0, name.lastIndexOf(redis ? "->" : "."));
/** allow = leave open, every = the column in every table, here = only these tables */
type Choice = "allow" | "every" | "here";
const groups = computed(() => {
  const map = new Map<string, { column: string; kind: string; names: string[] }>();
  for (const c of props.columns) {
    const column = columnOf(c.name).toLowerCase();
    const g = map.get(column) ?? { column, kind: c.kind, names: [] };
    g.names.push(c.name);
    map.set(column, g);
  }
  return [...map.values()];
});
const choice = reactive<Record<string, Choice>>({});
for (const g of groups.value) choice[g.column] = "every";
const rules = computed(() =>
  groups.value.flatMap((g) => (choice[g.column] === "every" ? [inEveryTable(g.column, props.view.engine)] : choice[g.column] === "here" ? g.names : [])),
);
const team = ref(true);
const busy = ref(false);
const error = ref<string | null>(null);
async function apply() {
  busy.value = true;
  try {
    emit("done", await api.dataRulesChange(props.view.source, team.value, rules.value, []));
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
      <strong>{{ words.column }}s that look like personal data</strong>
      <span class="d-muted">Found by name only – MoleCP did not read any values. Nothing changes before you apply.</span>
      <div class="d-struct-table" style="max-height: 340px; overflow: auto">
        <table>
          <thead><tr><th style="width: 24%">{{ words.column }}</th><th>In</th><th style="width: 180px">AI assistants</th></tr></thead>
          <tbody>
            <tr v-for="g in groups" :key="g.column">
              <td>{{ g.column }}</td>
              <td class="d-muted">{{ g.names.map((n) => tableOf(n)).join(", ") }}</td>
              <td>
                <select v-model="choice[g.column]" class="d-select" :aria-label="`AI access of ${g.column}`">
                  <option value="every">Excluded in every {{ words.table.toLowerCase() }}</option>
                  <option v-if="g.names.every((n) => isRule(n, view.engine))" value="here">Excluded only here</option>
                  <option value="allow">Allowed</option>
                </select>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
      <label class="d-row"><input v-model="team" type="checkbox" /> For the team (saved in the connection, part of exports) – off = only on this computer</label>
      <span v-if="error" class="d-warn-text">{{ error }}</span>
      <div class="d-row" style="gap: 8px">
        <button class="d-link" @click="emit('dismiss')">Don't suggest these again</button>
        <span class="d-spacer" />
        <button class="d-btn" @click="emit('close')">Cancel</button>
        <button class="d-btn d-primary" :disabled="busy || !rules.length" @click="apply()"><DIcon name="check" :size="12" />Apply {{ rules.length }} Rule{{ rules.length === 1 ? "" : "s" }}</button>
      </div>
    </div>
  </DModal>
</template>
