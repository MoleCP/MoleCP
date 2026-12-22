<script setup lang="ts">
// Everything a connection has to say, each as a line over the full width with what to do about it: failures (red) and
// their faded notes (grey – "Last attempt failed at 14:32: …") with Try Again / Show Log / ✕, progress with its log,
// the last upload, a known_hosts entry that bypasses the pinned key (ADR 0023). ✕ dismisses every failure of the
// connection – tunnels, mount, terminal login (`molecp_engine::failures`); the logs stay.
import { computed } from "vue";
import { api, type ServerView } from "../../lib/api";
import { useConnectActions } from "../../lib/connectActions";
import { statusLines, type StatusLine } from "../../lib/connectState";
import { useSecondsUntil, withCountdown } from "../../lib/countdown";
import { useOverview } from "../../stores/overview";
import KnownHostConflicts from "../KnownHostConflicts.vue";
import Icon from "../ui/Icon.vue";
import Spinner from "../ui/Spinner.vue";

/** hideProgress: "Running now" shows the progress in the module's own line. */
const props = defineProps<{ server: ServerView; hideProgress?: boolean }>();
const o = useOverview();
const act = useConnectActions();
const lines = computed(() => statusLines(props.server).filter((l) => !props.hideProgress || l.kind !== "progress"));
const retryIn = useSecondsUntil(() => props.server.mount.retryAt);
const text = (l: StatusLine) => (l.countdown ? withCountdown(l.text, retryIn.value) : l.text);
const blocked = (l: StatusLine) => (l.mount ? o.mountBlocker : null) ?? o.blocker;
const upload = computed(() => props.server.upload);
const LOOK = { progress: "busy", failed: "err", note: "note" } as const;
</script>

<template>
  <div v-for="l in lines" :key="l.key" class="cmsg" :class="LOOK[l.kind]">
    <Spinner v-if="l.kind === 'progress'" />
    <Icon v-else :name="l.kind === 'failed' ? 'warning' : 'info'" :size="13" class="sign" />
    <span class="text selectable">{{ text(l) }}</span>
    <span class="acts">
      <button
        v-if="l.retry && l.kind !== 'progress'"
        class="link small"
        :disabled="!!blocked(l)"
        v-tip="blocked(l) ?? undefined"
        @click="o.run(l.retry)"
      ><Icon name="refresh" :size="12" />Try Again</button>
      <button v-if="l.log" class="link small" @click="act.log(l.log.server, l.log.channel)"><Icon name="log" :size="12" />Show Log</button>
      <button
        v-if="l.kind !== 'progress'"
        class="icon-btn grey x"
        aria-label="Dismiss"
        v-tip="'Dismiss – the log stays'"
        @click="o.run(() => api.failuresDismiss(server.id))"
      ><Icon name="x" :size="11" /></button>
    </span>
  </div>
  <div v-if="upload" class="cmsg" :class="upload.state === 'failed' ? 'err' : upload.state === 'done' ? 'ok' : 'note'">
    <Icon :name="upload.state === 'uploading' ? 'upload' : upload.state === 'done' ? 'checkCircle' : 'xOctagon'" :size="13" class="sign" />
    <span class="text selectable">{{ upload.message }}</span>
  </div>
  <KnownHostConflicts :conflicts="server.knownHostConflicts" compact />
</template>
