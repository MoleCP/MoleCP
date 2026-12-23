<script setup lang="ts">
// Gives the components inside the browser of one Data tab (ADR 0075) – its sidebar and its content are two places.
import { provide } from "vue";
import { useDataBrowser } from "../../stores/dataBrowser";
import { browserKey } from "./browserKey";

const props = defineProps<{ id: string; host: string }>();
provide(browserKey, useDataBrowser(props.id, props.host));
</script>

<template><slot /></template>
