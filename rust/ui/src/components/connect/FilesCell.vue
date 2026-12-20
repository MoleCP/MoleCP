<script setup lang="ts">
// The file browser column of a Connect row. One target = one button; several (named files modules – ADR 0048 – or a
// mount whose SFTP endpoint is another host) = a count and a menu. Green while a browser is connected. Without a
// files module: the "unavailable" look with the reason (an SCP-only module has no SFTP for the browser).
import { computed } from "vue";
import { api, type BrowserConnState, type ServerView } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import Spinner from "../ui/Spinner.vue";

const props = defineProps<{ server: ServerView }>();
const o = useOverview();

interface Target {
  label: string;
  where: string;
  state: BrowserConnState | null;
  open: () => Promise<void>;
}
const targets = computed<Target[]>(() => {
  const s = props.server;
  const list: Target[] = [];
  if (s.modules.files) {
    const m = s.fileModules.find((x) => x.key === "files");
    list.push({ label: "Files", where: m?.path || m?.defaultPath || "home folder", state: s.browser.ssh, open: () => api.openBrowser(s.id, false) });
  }
  for (const m of s.fileModules.filter((x) => x.named && !x.scp)) {
    list.push({ label: m.key, where: m.path || m.defaultPath || "login folder", state: m.browser, open: () => api.openBrowser(m.serverRef, false) });
  }
  // the mount's SFTP endpoint: its own target when it is another host, or when there is no files module
  if (s.sftp && (s.sftp.ownHost || !s.modules.files)) {
    list.push({ label: "Mount endpoint", where: `${s.sftp.hostName}:${s.sftp.path}`, state: s.browser.sftp, open: () => api.openBrowser(s.id, true) });
  }
  return list;
});
const ready = computed(() => targets.value.some((t) => t.state === "ready"));
const connecting = computed(() => targets.value.some((t) => t.state === "connecting"));
const single = computed(() => (targets.value.length === 1 ? targets.value[0] : undefined));
const none = computed(() => props.server.modules.filesNote ?? "No files module – add one in Connections to browse files");
const items = computed<MenuItem[]>(() => [
  { header: "File browser" },
  ...targets.value.map((t) => ({ label: t.label, icon: "transfer" as const, meta: t.where, checked: t.state === "ready", action: () => void o.run(t.open) })),
]);
const tip = (t: Target) => o.blocker ?? (t.state === "ready" ? `File browser connected (${t.label}) – click to show it` : `Browse files: ${t.label} (${t.where})`);
</script>

<template>
  <span v-if="!targets.length" class="na-btn" :aria-label="none" v-tip="none"><Icon name="transfer" /></span>
  <button
    v-else-if="single"
    class="icon-btn"
    :class="{ on: single.state === 'ready' }"
    :disabled="!!o.blocker"
    :aria-label="tip(single)"
    v-tip="tip(single)"
    @click="o.run(single.open)"
  >
    <Spinner v-if="single.state === 'connecting'" />
    <Icon v-else name="transfer" />
  </button>
  <MenuButton
    v-else
    :items="items"
    :disabled="!!o.blocker"
    :button-class="ready ? 'icon-btn on many' : 'icon-btn many'"
    :tip="o.blocker ?? `File browser – ${targets.length} targets`"
    :aria-label="`File browser – ${targets.length} targets`"
  >
    <Spinner v-if="connecting" />
    <Icon v-else name="transfer" />
    <span class="badge">{{ targets.length }}</span>
  </MenuButton>
</template>

<style scoped>
:deep(.many) { position: relative; }
.badge { position: absolute; right: -2px; top: -2px; min-width: 12px; height: 12px; padding: 0 2px; border-radius: 6px; background: var(--accent);
  color: #fff; font-size: 9px; line-height: 12px; font-weight: 600; text-align: center; }
</style>
