<script setup lang="ts">
// Copy menu next to a database forward: client command, JDBC URL, URL for DBeaver, DataGrip, TablePlus, …
import { computed } from "vue";
import { api, type CopyItem } from "../../lib/api";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";

const props = defineProps<{ items: CopyItem[] }>();
const menu = computed<MenuItem[]>(() =>
  props.items.map((i) => ({ label: `Copy ${i.title}`, tip: i.value, action: () => void api.copyText(i.value) })),
);
const tip = computed(() => {
  const first = props.items[0];
  return first ? `Copy for DB tools, e.g. ${first.value} (no password)` : "Set a local port first";
});
</script>

<template>
  <MenuButton :items="menu" :disabled="!items.length" :tip="tip"><Icon name="copy" /></MenuButton>
</template>
