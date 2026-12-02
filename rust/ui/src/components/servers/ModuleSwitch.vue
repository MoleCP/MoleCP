<script setup lang="ts">
// "Use on this computer" of one module (ADR 0053): a personal switch like the connection's Connect checkbox. A module
// switched on in an unticked connection ticks it with only this module; the last module switched off unticks it.
// Only for saved modules of saved SSH connections – the switch is keyed by the saved names.
import { computed } from "vue";
import { api, type ConnectionDraft, type ModuleDraft } from "../../lib/api";
import { deviceKey, useConnections } from "../../stores/connections";
import { useOverview } from "../../stores/overview";

const props = defineProps<{ draft: ConnectionDraft; module: ModuleDraft }>();
const o = useOverview();
const cs = useConnections();
const server = computed(() => {
  const id = cs.savedId(props.draft);
  return id && props.draft.host.trim() ? (o.byId.get(id) ?? null) : null;
});
const on = computed(() => !!server.value?.inConnect && !server.value.modulesOff.includes(deviceKey(props.module)));
function toggle(e: Event) {
  const s = server.value;
  if (s) void o.run(() => api.setModule(s.id, deviceKey(props.module), (e.target as HTMLInputElement).checked));
}
</script>

<template>
  <!-- .stop: a personal setting – it must not mark the connection draft unsaved -->
  <input
    v-if="server"
    type="checkbox"
    :checked="on"
    v-tip="on ? 'Used on this computer: in the Connect tab, the menu bar and for AI assistants – only for you' : 'Switched off on this computer – not in the Connect tab, the menu bar or for AI assistants (only for you)'"
    :aria-label="`Use ${module.type} on this computer`"
    @click.stop
    @input.stop
    @change.stop="toggle"
  />
</template>
