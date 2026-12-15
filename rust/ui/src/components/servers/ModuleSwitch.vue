<script setup lang="ts">
// "Use on this computer" of one module (ADR 0053): a personal switch like the connection's Connect checkbox. A module
// switched on in an unticked connection ticks it with only this module; the last module switched off unticks it.
// Connections without host (MCP by URL, APIs, local folders, SQLite files) have no Connect checkbox: their modules are
// switched on their own (addendum 2026-12-15). Only for saved modules of saved connections – keyed by the saved names.
import { computed } from "vue";
import { api, type ConnectionDraft, type ModuleDraft } from "../../lib/api";
import { deviceKey, useConnections } from "../../stores/connections";
import { useOverview } from "../../stores/overview";

const props = defineProps<{ draft: ConnectionDraft; module: ModuleDraft }>();
const o = useOverview();
const cs = useConnections();
const saved = computed(() => cs.savedId(props.draft));
const local = computed(() => !props.draft.host.trim());
const server = computed(() => (saved.value && !local.value ? (o.byId.get(saved.value) ?? null) : null));
/** The switch is shown for a saved module of a saved connection (SSH: known to the overview). */
const shown = computed(() => !!saved.value && !!o.data && (local.value || !!server.value));
const on = computed(() =>
  local.value
    ? !(o.data?.localModulesOff[saved.value ?? ""] ?? []).includes(deviceKey(props.module))
    : !!server.value?.inConnect && !server.value.modulesOff.includes(deviceKey(props.module)),
);
const tip = computed(() => {
  if (local.value)
    return on.value
      ? "Used on this computer: in the Data tab and for AI assistants – only for you"
      : "Switched off on this computer – not in the Data tab or for AI assistants (only for you)";
  return on.value
    ? "Used on this computer: in the Connect tab, the menu bar and for AI assistants – only for you"
    : "Switched off on this computer – not in the Connect tab, the menu bar or for AI assistants (only for you)";
});
function toggle(e: Event) {
  const id = saved.value;
  if (id) void o.run(() => api.setModule(id, deviceKey(props.module), (e.target as HTMLInputElement).checked));
}
</script>

<template>
  <!-- .stop: a personal setting – it must not mark the connection draft unsaved -->
  <input
    v-if="shown"
    type="checkbox"
    :checked="on"
    v-tip="tip"
    :aria-label="`Use ${module.type} on this computer`"
    @click.stop
    @input.stop
    @change.stop="toggle"
  />
</template>
