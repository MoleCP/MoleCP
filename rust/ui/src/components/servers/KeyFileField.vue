<script setup lang="ts">
// Key file (IdentityFile) with a menu of the keys in ~/.ssh and "Choose File…" (native panel in Rust).
import { computed } from "vue";
import { api } from "../../lib/api";
import { useConnections } from "../../stores/connections";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";

const model = defineModel<string>({ required: true });
// `keys`: the key list where the servers store is not loaded (Settings window)
const props = defineProps<{ placeholder: string; disabled?: boolean; keys?: string[] }>();
const sv = useConnections();
const items = computed<MenuItem[]>(() => {
  const list: MenuItem[] = (props.keys ?? sv.availableKeys).map((k) => ({ label: k, checked: k === model.value, action: () => (model.value = k) }));
  if (list.length) list.push({ divider: true });
  list.push({
    label: "Choose File…",
    action: async () => {
      const path = await api.chooseKeyFile();
      if (path) model.value = path;
    },
  });
  return list;
});
</script>

<template>
  <input v-model="model" :placeholder="placeholder" :disabled="disabled" />
  <MenuButton :items="items" button-class="btn" :disabled="disabled">Keys</MenuButton>
</template>
