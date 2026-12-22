<script setup lang="ts">
// The state sign at the end of a module chip – connected, on its way, failed – so it does not depend on the color.
import Icon from "../ui/Icon.vue";
import Spinner from "../ui/Spinner.vue";

defineProps<{ look: string }>();
</script>

<template>
  <Icon v-if="look === 'on'" name="check" :size="10" />
  <Spinner v-else-if="look === 'busy'" class="spin" />
  <Icon v-else-if="look === 'err'" name="warning" :size="11" />
</template>

<style scoped>
.spin { transform: scale(0.75); margin: 0 -2px; }
</style>
