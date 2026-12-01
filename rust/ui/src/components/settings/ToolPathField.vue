<script setup lang="ts">
// Path of an external tool with "Choose…"; when missing, the warning and the install command on a line of their own.
import { computed, ref } from "vue";
import type { PathField } from "../../lib/api";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";
import CopyCommandButton from "./CopyCommandButton.vue";

const props = defineProps<{ field: PathField; placeholder: string; found: boolean; missing: string; install: string; important?: boolean; disabled?: boolean }>();
const st = useSettings();
/** Found on its own and no own path: one line – the path field only on request (user, 2026-12-01). */
const choosing = ref(false);
const compact = computed(() => props.found && !st.settings?.[props.field] && !choosing.value);
function input(e: Event) {
  void st.patch({ [props.field]: (e.target as HTMLInputElement).value });
}
</script>

<template>
  <div v-if="compact" class="row">
    <span class="green row"><Icon name="checkCircle" />found</span>
    <button class="link" :disabled="disabled" @click="choosing = true">Use Another…</button>
  </div>
  <div v-else class="row">
    <input class="path" :value="st.settings?.[field] ?? ''" :placeholder="placeholder" :disabled="disabled" @input="input" />
    <button class="btn" :disabled="disabled" @click="st.choosePath(field)">Choose…</button>
  </div>
  <div v-if="!found" class="row">
    <span class="row" :class="important === false ? 'muted' : 'orange'"><Icon name="warning" />{{ missing }}</span>
    <CopyCommandButton :command="install" title="Copy Install Command" />
  </div>
</template>

<style scoped>
.path { width: 260px; }
</style>
