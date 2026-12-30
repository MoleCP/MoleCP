<script setup lang="ts">
// "Add Data Rule…" of a database call (ADR 0083, 0087): excludes a table or column the assistant asked for, without the
// way through the Data Catalog. The names come from its statement; Rust checks the rule.
import { computed, ref } from "vue";
import { api, type McpLogEntry } from "../../lib/api";
import { errorText } from "../../lib/api-data";
import { ruleSuggestions } from "../../lib/ruleSuggestions";
import { useMcpActivity } from "../../stores/mcpActivity";
import DModal from "../data/DModal.vue";
import Icon from "../ui/Icon.vue";

const props = defineProps<{ entry: McpLogEntry }>();
const emit = defineEmits<{ close: [] }>();
const act = useMcpActivity();
const names = computed(() => ruleSuggestions(props.entry.request ?? "", props.entry.details?.engine ?? "", props.entry.details?.database));
const rule = ref(names.value[0] ?? "");
const team = ref(false);
const busy = ref(false);
const error = ref<string | null>(null);

async function add() {
  const text = rule.value.trim();
  if (!text || !props.entry.target) return;
  busy.value = true;
  error.value = null;
  try {
    const view = await api.dataRulesChange(props.entry.target, team.value, [text], []);
    const found = view.rules.find((r) => r.text === text);
    // a rule that names nothing keeps the whole database closed until the user looked at it (ADR 0083)
    act.notice =
      found && found.matches === 0
        ? { text: `The rule ${text} names nothing in the data catalog of ${view.title} – assistants wait for your review there.` }
        : { text: `${text} is excluded for AI assistants from the next call on.` };
    emit("close");
  } catch (e) {
    error.value = errorText(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <DModal :width="440" @close="emit('close')">
    <form class="d-col" style="gap: 10px" @submit.prevent="add">
      <strong>Exclude data of {{ entry.target }} for AI assistants</strong>
      <span class="d-muted">Assistants can no longer read it and are only told that it is not available. The Data page still shows it.</span>
      <div v-if="names.length > 1" class="d-row" style="flex-wrap: wrap">
        <button v-for="n in names" :key="n" type="button" class="d-btn" :class="{ 'd-on': rule === n }" @click="rule = n">{{ n }}</button>
      </div>
      <label class="d-col" style="gap: 4px">
        <span class="d-caption d-muted">Table or column: schema.table, schema.table.column, * for any</span>
        <input v-model="rule" class="d-input d-mono" aria-label="Rule" spellcheck="false" autocomplete="off" />
      </label>
      <label class="d-check"><input v-model="team" type="checkbox" /> For the team too (saved in the connection, part of exports)</label>
      <span v-if="error" class="d-error-text">{{ error }}</span>
      <div class="d-row" style="justify-content: flex-end; gap: 8px">
        <button type="button" class="d-btn" @click="emit('close')">Cancel</button>
        <button type="submit" class="d-btn d-primary" :disabled="busy || !rule.trim()"><Icon name="eyeOff" :size="12" />Add Rule</button>
      </div>
    </form>
  </DModal>
</template>
