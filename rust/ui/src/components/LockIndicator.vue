<script setup lang="ts">
// Countdown until passphrase/PIN are locked again (only while the timeout lock is enabled).
import { computed, ref } from "vue";
import { api } from "../lib/api";
import { clock } from "../lib/format";
import { unlockWith } from "../lib/platform";
import { useOverview } from "../stores/overview";
import Icon from "./ui/Icon.vue";

const o = useOverview();
const lock = computed(() => o.data?.lock ?? null);
const unlocking = ref(false);
/** The answer arrives as a state change (overview event); a declined dialog simply leaves it locked. */
async function unlock() {
  unlocking.value = true;
  await api.secretsUnlock().catch(() => undefined);
  unlocking.value = false;
}
const fraction = computed(() => {
  const l = lock.value;
  if (!l || o.lockRemaining === null) return 0;
  return Math.max(0, Math.min(1, o.lockRemaining / (l.minutes * 60)));
});
</script>

<template>
  <template v-if="lock?.enabled">
    <span v-if="o.lockRemaining !== null" class="row lock" v-tip="'Passphrase/PIN are unlocked – they are forgotten when the time runs out'">
      <svg width="14" height="14" viewBox="0 0 16 16" class="ring">
        <circle cx="8" cy="8" r="6" fill="none" stroke="var(--line-strong)" stroke-width="2" />
        <circle cx="8" cy="8" r="6" fill="none" stroke="var(--accent)" stroke-width="2"
          :stroke-dasharray="`${fraction * 37.7} 37.7`" transform="rotate(-90 8 8)" />
      </svg>
      <Icon name="lockOpen" />
      <span class="mono-digits">{{ clock(o.lockRemaining) }}</span>
      <button class="link" @click="api.lockNow()">Lock</button>
    </span>
    <span v-else class="row lock muted" v-tip="`Passphrase/PIN are locked – the next login asks for ${unlockWith()} or the passphrase`">
      <Icon name="lock" /> Locked
      <button class="link" v-tip="'Unlock the saved values now'" :disabled="unlocking" @click="unlock">Unlock…</button>
    </span>
  </template>
</template>

<style scoped>
.lock { gap: 5px; flex: none; }
.mono-digits { font-variant-numeric: tabular-nums; }
</style>
