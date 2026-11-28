<script setup lang="ts">
// Path of an external tool with "Choose…"; when missing, the warning and the install command on a line of their own.
import type { PathField } from "../../lib/api";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";
import CopyCommandButton from "./CopyCommandButton.vue";

const props = defineProps<{ field: PathField; placeholder: string; found: boolean; missing: string; install: string; important?: boolean; disabled?: boolean }>();
const st = useSettings();
function input(e: Event) {
  void st.patch({ [props.field]: (e.target as HTMLInputElement).value });
}
</script>

<template>
  <div class="row">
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
