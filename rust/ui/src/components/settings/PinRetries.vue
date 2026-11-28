<script setup lang="ts">
// Remaining PIN retries of the security key (fido2-token -I, read-only), checked when the tab opens.
import { onMounted, ref } from "vue";
import { api, type PinRetries } from "../../lib/api";
import Icon from "../ui/Icon.vue";

const info = ref<PinRetries | null>(null);
const checking = ref(false);
async function check() {
  checking.value = true;
  try {
    info.value = await api.pinRetriesCheck();
  } catch (e) {
    info.value = { checking: false, devices: null, max: 8, error: String(e), blocker: null };
  } finally {
    checking.value = false;
  }
}
onMounted(async () => {
  info.value = await api.pinRetries().catch(() => null);
  if (info.value && !info.value.devices && !info.value.blocker) await check();
});
</script>

<template>
  <div class="row">
    <span>PIN retries:</span>
    <span v-if="checking || info?.checking" class="muted">checking…</span>
    <template v-else-if="info?.devices?.length">
      <span
        v-for="dev in info.devices"
        :key="dev.name"
        class="row"
        :class="(dev.retries ?? info.max) < info.max ? 'orange' : 'muted'"
        v-tip="(dev.retries ?? info.max) < info.max
          ? `${info.max - (dev.retries ?? 0)} wrong PIN(s) since the last correct one. At 0 the FIDO PIN is blocked and only a reset helps, which deletes the SSH keys on the key. The next correct PIN resets the counter.`
          : dev.name"
      >
        <Icon :name="(dev.retries ?? info.max) < info.max ? 'warning' : 'checkCircle'" />
        {{ dev.retries === null ? "unknown" : `${dev.retries} of ${info.max}` }}
      </span>
    </template>
    <span v-else class="muted">{{ info?.error ?? info?.blocker ?? "not checked yet" }}</span>
    <button
      class="link"
      :disabled="checking || !!info?.blocker"
      v-tip="info?.blocker ?? 'Reads the counter from the key (fido2-token -I) – no PIN or touch needed'"
      @click="check"
    >Check</button>
  </div>
</template>
