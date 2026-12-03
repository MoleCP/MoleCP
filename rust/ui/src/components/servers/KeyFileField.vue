<script setup lang="ts">
// Key file (IdentityFile) with a menu: "Choose File…" (native panel in Rust) and "Show Keys in ~/.ssh". The folder is
// listed only on that click and the list lives only while the menu is open – asked every time (ADR 0055).
import { computed, nextTick, ref } from "vue";
import { api } from "../../lib/api";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";

const model = defineModel<string>({ required: true });
defineProps<{ placeholder: string; disabled?: boolean }>();
const menu = ref<InstanceType<typeof MenuButton> | null>(null);
/** Keys found by the last "Show Keys in ~/.ssh" – null = not asked (again) yet. */
const found = ref<string[] | null>(null);

async function showKeys() {
  const keys = await api.listSshKeys().catch(() => [] as string[]);
  found.value = keys;
  await nextTick();
  menu.value?.show();
}

const items = computed<MenuItem[]>(() => {
  const list: MenuItem[] = [];
  if (found.value) {
    if (found.value.length) list.push(...found.value.map((k) => ({ label: k, checked: k === model.value, action: () => (model.value = k) })));
    else list.push({ label: "No keys in ~/.ssh", disabled: true });
    list.push({ divider: true });
  }
  list.push({
    label: "Choose File…",
    icon: "folder",
    action: async () => {
      const path = await api.chooseKeyFile();
      if (path) model.value = path;
    },
  });
  if (!found.value) {
    list.push({ label: "Show Keys in ~/.ssh", icon: "search", tip: "Lists the key files in ~/.ssh now – only their names", action: () => void showKeys() });
  }
  return list;
});
</script>

<template>
  <input v-model="model" :placeholder="placeholder" :disabled="disabled" />
  <MenuButton ref="menu" :items="items" button-class="btn" :disabled="disabled" @close="found = null">Keys</MenuButton>
</template>
