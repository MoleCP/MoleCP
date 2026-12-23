<script setup lang="ts">
// Details of one connection beside the list (ADR 0072) – an extra: everything here is also in the row and its menus.
// The way the login takes (`connect_topology`, like the map), every module with address and log, AI access per source.
import { computed, ref, watch } from "vue";
import { api, type ServerView, type TopologyNode } from "../../lib/api";
import { aiKindLabel, aiKinds, aiSourceLabel, aiStateText } from "../../lib/aiRows";
import { aiAccess, aiEnd } from "../../lib/connectMenus";
import { browserTargets, dotOf, tunnelsOf, type RunItem } from "../../lib/connectState";
import { chain } from "../../lib/topology";
import { showConnection } from "../../stores/navigation";
import { useOverview } from "../../stores/overview";
import Icon, { type IconName } from "../ui/Icon.vue";
import Switch from "../ui/Switch.vue";
import AiAccessState from "./AiAccessState.vue";
import ConnectMessages from "./ConnectMessages.vue";
import FavoriteStar from "./FavoriteStar.vue";
import ModuleLine from "./ModuleLine.vue";

const props = defineProps<{ server: ServerView | null }>();
const emit = defineEmits<{ close: [] }>();
const o = useOverview();
const star = ref<InstanceType<typeof FavoriteStar> | null>(null);
const favorites = () => star.value?.show();

const route = ref<TopologyNode[]>([]);
let asked = 0;
watch(
  () => (props.server ? `${props.server.id} ${props.server.host} ${props.server.proxy ?? ""}` : ""),
  async () => {
    const id = props.server?.id;
    const n = ++asked;
    route.value = [];
    if (!id) return;
    const map = await api.connectTopology().catch(() => null);
    if (n !== asked || !map) return;
    const node = map.nodes.find((x) => x.server === id && (x.kind === "server" || x.kind === "jump"));
    route.value = node ? chain(map, node.key) : [];
  },
  { immediate: true },
);
const stepIcon = (n: TopologyNode): IconName => (n.kind === "this" ? "laptop" : n.kind === "cloud" ? "cloud" : n.kind === "jump" ? "branch" : "server");

const state = computed(() => (props.server ? { "": "Not connected", green: "Connected", orange: "Connecting…", red: "Problem" }[dotOf(props.server)] : ""));
const modules = computed<RunItem[]>(() => {
  const s = props.server;
  if (!s) return [];
  const list: RunItem[] = tunnelsOf(s).map((f) => ({ key: f.key, kind: "tunnel", busy: f.tunnel.state === "connecting", forward: f }));
  if (s.sftp) list.push({ key: `${s.id}:mount`, kind: "mount", busy: s.mount.state === "busy" });
  return list;
});
const sqlite = computed(() => props.server?.forwards.filter((f) => f.engine === "sqlite") ?? []);
const browsers = computed(() => (props.server ? browserTargets(props.server) : []));
</script>

<template>
  <aside class="details" aria-label="Connection details" @keydown.esc="emit('close')">
    <header class="row">
      <template v-if="server">
        <FavoriteStar ref="star" :server="server" />
        <strong class="ellipsis grow selectable">{{ server.displayName }}</strong>
        <button class="icon-btn" aria-label="Edit in Connections" v-tip="'Edit in Connections'" @click="showConnection(server.id)"><Icon name="pencil" /></button>
      </template>
      <strong v-else class="grow">Details</strong>
      <button class="icon-btn grey" aria-label="Close the details" v-tip="'Close the details'" @click="emit('close')"><Icon name="x" /></button>
    </header>
    <p v-if="!server" class="muted small pad">Click a connection to see its details here – click it again to close them.</p>
    <div v-else class="content">
      <div class="row state"><span class="dot" :class="dotOf(server)" />{{ state }}<span class="muted small ellipsis">{{ server.group }}</span></div>
      <div class="msgs"><ConnectMessages :server="server" /></div>
      <div v-if="o.grantsOf(server.id).length || o.blockedSince(server.id) !== null" class="row wrap ai-line"><AiAccessState :server="server" end /></div>
      <div class="row wrap">
        <button v-if="server.modules.terminal" class="btn" :disabled="!!o.blocker" v-tip="o.blocker ?? undefined" @click="o.run(() => api.openTerminal(server!.id))">
          <Icon name="terminal" :size="12" />Terminal
        </button>
        <button v-if="server.session.terminalReady" class="btn" @click="o.run(() => api.closeTerminal(server!.id))"><Icon name="x" :size="12" />Close Terminal Connection</button>
        <button v-for="b in browsers" :key="b.label" class="btn" :disabled="!!o.blocker" v-tip="o.blocker ?? b.where" @click="o.run(b.open)">
          <Icon name="transfer" :size="12" />{{ b.label === "Files" ? "Browse Files" : b.label }}
        </button>
        <button v-if="server.sftp && server.mount.state !== 'mounted'" class="btn" :disabled="!!o.blocker" @click="o.run(() => api.uploadChoose(server!.id))">
          <Icon name="upload" :size="12" />Upload…
        </button>
      </div>

      <h3>Route</h3>
      <ol class="route">
        <li v-for="n in route" :key="n.key">
          <Icon :name="stepIcon(n)" :size="13" class="muted" />
          <span class="step"><span>{{ n.label }}</span><span v-if="n.detail" class="muted small selectable">{{ n.detail }}</span></span>
        </li>
      </ol>
      <dl class="small">
        <dt class="muted">Host</dt>
        <dd>
          <span class="selectable">{{ server.host }}</span>
          <button class="icon-btn grey" aria-label="Copy host" v-tip="'Copy host'" @click="api.copyText(server.host)"><Icon name="copy" :size="11" /></button>
        </dd>
        <dt class="muted">User</dt>
        <dd class="selectable">{{ server.sshUser }}</dd>
      </dl>

      <template v-if="modules.length || sqlite.length">
        <h3>Modules</h3>
        <ModuleLine v-for="m in modules" :key="m.key" :server="server" :item="m" stacked @favorites="favorites" />
        <div v-for="f in sqlite" :key="f.key" class="row small file">
          <Icon name="database" :size="12" class="muted" />{{ f.label }}<span class="muted ellipsis selectable">{{ f.target }}</span>
        </div>
      </template>

      <template v-for="k in aiKinds(server)" :key="k.key">
        <h3>AI access · {{ aiKindLabel(k.kind) }}</h3>
        <label v-for="a in k.sources" :key="a.id" class="row ai" v-tip="aiStateText(a)">
          <Icon name="sparkles" :size="12" class="muted" />
          <span class="step grow"><span>{{ aiSourceLabel(a) }}</span><span class="muted small ellipsis">{{ a.state === "busy" ? aiStateText(a) : a.target }}</span></span>
          <Switch
            small
            :model-value="a.state !== 'off'"
            :disabled="a.state === 'busy' || (a.state === 'off' && !!o.blocker)"
            @update:model-value="a.state === 'on' ? aiEnd(o, [a.id]) : aiAccess(o, [a.id])"
          />
        </label>
      </template>
    </div>
  </aside>
</template>

<style scoped>
.details { display: flex; flex-direction: column; min-height: 0; background: var(--bg); border-left: 0.5px solid var(--line-strong); }
header { gap: 6px; padding: 8px 10px 8px 12px; border-bottom: 0.5px solid var(--line); flex: none; }
.content { flex: 1; min-height: 0; overflow-y: auto; padding: 10px 14px 16px; }
.ai-line { margin-bottom: 8px; }
.pad { padding: 4px 14px; }
.state { gap: 7px; margin-bottom: 8px; }
.wrap { flex-wrap: wrap; gap: 6px; }
.msgs { display: flex; flex-direction: column; gap: 4px; margin-bottom: 8px; }
.msgs:not(:has(*)) { display: none; }
h3 { margin: 16px 0 5px; font-size: 11px; font-weight: 600; color: var(--muted); }
.route { list-style: none; margin: 0; padding: 0; }
.route li { position: relative; display: flex; gap: 8px; padding-bottom: 9px; }
.route li > .icon { margin-top: 2px; }
.route li:not(:last-child)::after { content: ""; position: absolute; left: 6px; top: 19px; bottom: 1px; width: 1px; background: var(--line-strong); }
.step { display: flex; flex-direction: column; min-width: 0; overflow-wrap: anywhere; }
dl { display: grid; grid-template-columns: auto 1fr; gap: 2px 10px; margin: 0; align-items: center; }
dd { margin: 0; min-width: 0; overflow-wrap: anywhere; }
.file, .ai { gap: 7px; padding: 5px 0; }
</style>
