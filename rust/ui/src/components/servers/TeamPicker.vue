<script setup lang="ts">
// Teams on the left of the matrix (ADR 0078): the ticked ones are its columns, at most `MAX_TEAM_COLUMNS` – so the
// matrix keeps its width however many teams there are. A click on a name shows only that team.
import { computed, ref } from "vue";
import { phraseQuery } from "../../lib/search";
import { MAX_TEAM_COLUMNS } from "../../stores/connections";
import Icon from "../ui/Icon.vue";

const props = defineProps<{ teams: { name: string; count?: number }[]; modelValue: string[]; renamable?: boolean; /** above the matrix instead of beside it */ wide?: boolean }>();
const emit = defineEmits<{ "update:modelValue": [columns: string[]]; rename: [old: string, name: string] }>();
const search = ref("");
const shown = computed(() => {
  const q = phraseQuery(search.value);
  return props.teams.filter((t) => q.matches(t.name));
});
const full = computed(() => props.modelValue.length >= MAX_TEAM_COLUMNS);
function toggle(name: string) {
  const on = props.modelValue.includes(name);
  if (on ? props.modelValue.length === 1 : full.value) return;
  emit("update:modelValue", props.teams.map((t) => t.name).filter((t) => (t === name ? !on : props.modelValue.includes(t))));
}
const editing = ref<string | null>(null);
const text = ref("");
function start(name: string) {
  editing.value = name;
  text.value = name;
}
function finish(apply: boolean) {
  const old = editing.value;
  editing.value = null; // first: removing the field fires its blur, which must not rename again
  if (apply && old !== null && text.value.trim() && text.value.trim() !== old) emit("rename", old, text.value.trim());
}
const vFocus = { mounted: (el: HTMLInputElement) => el.select() };
</script>

<template>
  <div class="picker" :class="{ wide }">
    <input v-if="teams.length > (wide ? 12 : 6)" v-model="search" type="search" placeholder="Filter teams" aria-label="Filter teams" />
    <div class="list scroll">
      <div v-for="t in shown" :key="t.name" class="row team" :class="{ on: modelValue.includes(t.name) }">
        <input
          type="checkbox"
          :checked="modelValue.includes(t.name)"
          :disabled="(!modelValue.includes(t.name) && full) || (modelValue.length === 1 && modelValue.includes(t.name))"
          :aria-label="`Show ${t.name} as a column`"
          v-tip="!modelValue.includes(t.name) && full ? `At most ${MAX_TEAM_COLUMNS} teams side by side – untick one first` : 'Show as a column'"
          @change="toggle(t.name)"
        />
        <input
          v-if="editing === t.name"
          v-model="text"
          v-focus
          class="grow"
          :aria-label="`New name of team ${t.name}`"
          @keydown.enter.prevent="finish(true)"
          @keydown.esc.stop.prevent="finish(false)"
          @blur="finish(true)"
        />
        <template v-else>
          <button class="pick grow ellipsis" v-tip="`Show only ${t.name}`" @click="emit('update:modelValue', [t.name])">{{ t.name }}</button>
          <button v-if="renamable" class="icon-btn pencil" :aria-label="`Rename team ${t.name}`" v-tip="'Rename team'" @click="start(t.name)"><Icon name="pencil" :size="12" /></button>
          <span v-if="t.count !== undefined" class="muted small" v-tip="'Modules this team gets'">{{ t.count }}</span>
        </template>
      </div>
      <span v-if="!shown.length" class="muted small">No team found</span>
    </div>
  </div>
</template>

<style scoped>
.picker { display: flex; flex-direction: column; gap: 6px; min-height: 0; }
.picker > input { flex: none; }
.list { display: flex; flex-direction: column; gap: 1px; }
.team { flex: none; gap: 6px; height: 24px; padding: 0 6px; border-radius: 5px; }
.team.on { background: var(--accent-soft); }
.wide .list { flex-direction: row; flex-wrap: wrap; gap: 3px; max-height: 80px; }
.pick { border: none; background: none; padding: 0; text-align: left; }
.pencil { width: 18px; height: 18px; opacity: 0; }
.team:hover .pencil, .pencil:focus-visible { opacity: 1; }
</style>
