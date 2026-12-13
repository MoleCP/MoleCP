<script setup lang="ts">
// "Import from ~/.ssh/config" (ADR 0055): nothing is read until the user clicks "Read ~/.ssh/config" – then the
// config and every file it includes. Per host: tick, Team / Personal, team tags, group. "Continue" turns the choice
// into connection blocks (Rust) and hands them to the normal import review, which validates them like a file.
import { computed, ref } from "vue";
import { api, type SshConfigCandidate, type SshConfigChoice, type SshConfigRead } from "../../lib/api";
import { isWindows } from "../../lib/platform";
import { useConnections } from "../../stores/connections";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import Segmented from "../ui/Segmented.vue";
import Spinner from "../ui/Spinner.vue";

const emit = defineEmits<{ close: []; review: [fileName: string, blocks: string[]] }>();
const cs = useConnections();

interface Row {
  c: SshConfigCandidate;
  on: boolean;
  scope: "team" | "personal";
  tags: string;
  group: string;
}
const read = ref<SshConfigRead | null>(null);
const rows = ref<Row[]>([]);
const busy = ref(false);
const error = ref<string | null>(null);
const bulkScope = ref<"team" | "personal">("personal");
const bulkTags = ref("");
const bulkGroup = ref("Imported");

async function readConfig() {
  busy.value = true;
  error.value = null;
  try {
    read.value = await api.sshConfigRead();
    rows.value = read.value.candidates.map((c) => ({ c, on: !c.looksLikeGit && !c.exists, scope: "personal", tags: "", group: "Imported" }));
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

/** The `ssh:` options taken over (ADR 0056), as ssh's keywords. */
function sshSummary(c: SshConfigCandidate): string {
  const o = c.ssh;
  const parts: string[] = [];
  if (o.addressFamily) parts.push(`AddressFamily ${o.addressFamily}`);
  if (o.compression !== null) parts.push(`Compression ${o.compression ? "yes" : "no"}`);
  if (o.connectTimeout !== null) parts.push(`ConnectTimeout ${o.connectTimeout}`);
  if (o.keepalive !== null) parts.push(`ServerAliveInterval ${o.keepalive}`);
  const lists: [string, string[]][] = [["HostKeyAlgorithms", o.hostKeyAlgorithms], ["PubkeyAcceptedAlgorithms", o.pubkeyAlgorithms], ["KexAlgorithms", o.kexAlgorithms], ["Ciphers", o.ciphers]];
  for (const [k, v] of lists) if (v.length) parts.push(`${k} +${v.join(",")}`);
  return parts.join(", ");
}

/** Ticking a host that logs in through another host of the file ticks that one too – the import brings it along. */
function toggle(r: Row) {
  r.on = !r.on;
  if (r.on && r.c.via) {
    const jump = rows.value.find((x) => x.c.alias === r.c.via);
    if (jump && !jump.on) jump.on = true;
  }
}
function applyToTicked() {
  for (const r of rows.value.filter((x) => x.on)) {
    r.scope = bulkScope.value;
    r.tags = bulkTags.value;
    r.group = bulkGroup.value;
  }
}
const ticked = computed(() => rows.value.filter((r) => r.on));
const tagsOf = (text: string) => text.split(/[\s,]+/).filter(Boolean);
const summary = (c: SshConfigCandidate) =>
  [c.user ? `${c.user}@${c.host}` : c.host, c.port ? `:${c.port}` : "", c.key ? ` · ${c.key}` : ""].join("");

async function next() {
  busy.value = true;
  error.value = null;
  try {
    const choices: SshConfigChoice[] = ticked.value.map((r) => ({ alias: r.c.alias, scope: r.scope, teams: r.scope === "team" ? tagsOf(r.tags) : [], group: r.group.trim() }));
    const blocks = await api.sshConfigBlocks(ticked.value.map((r) => r.c), choices);
    emit("review", "~/.ssh/config", blocks);
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <Modal title="Import from ~/.ssh/config" :width="read ? 720 : 460" escape @close="emit('close')">
    <template v-if="!read">
      <p>Takes over servers you already reach with <span class="mono">ssh</span>: name, host, port, user, key, jump host and port forwards.</p>
      <p class="muted small">
        MoleCP reads <span class="mono">~/.ssh/config</span><template v-if="isWindows()"> (<span class="mono">%USERPROFILE%\.ssh\config</span>, the file
        the Windows OpenSSH client reads)</template> and the files it includes when you click – nothing else, and nothing is changed there.
        Commands in the file (ProxyCommand, LocalCommand, …) are never taken over.
      </p>
      <p v-if="error" class="red selectable">{{ error }}</p>
    </template>

    <template v-else>
      <p class="muted small">
        Read: <span class="mono">{{ read.files.join(", ") || "~/.ssh/config (not found)" }}</span>
        <template v-if="read.matchBlocks"> · {{ read.matchBlocks }} Match block{{ read.matchBlocks === 1 ? "" : "s" }} left out</template>
      </p>
      <p v-for="p in read.problems" :key="p" class="orange small row"><Icon name="warning" :size="12" />{{ p }}</p>
      <p v-if="!rows.length" class="muted">No host entries found – only <span class="mono">Host</span> lines with a plain name can be imported.</p>
      <template v-else>
        <div class="bulk row">
          <span class="muted small">For all ticked:</span>
          <Segmented v-model="bulkScope" :options="[{ value: 'team', label: 'Team' }, { value: 'personal', label: 'Personal' }]" />
          <input v-model="bulkTags" class="tags" placeholder="team tags" :disabled="bulkScope !== 'team'" v-tip="'Team tags, separated by commas – a team export takes every connection with the tag'" />
          <input v-model="bulkGroup" class="group" list="ssh-import-groups" placeholder="group" v-tip="'Only for the list – rows of one group are shown together'" />
          <button class="btn" @click="applyToTicked"><Icon name="check" />Apply</button>
        </div>
        <div class="list scroll">
          <div v-for="r in rows" :key="r.c.alias" class="host" :class="{ off: !r.on }">
            <div class="row">
              <input type="checkbox" :checked="r.on" :aria-label="`Import ${r.c.alias}`" @change="toggle(r)" />
              <b class="mono">{{ r.c.alias }}</b>
              <span class="muted small mono ellipsis grow">{{ summary(r.c) }}</span>
              <span v-if="r.c.via" class="chip" v-tip="'Logs in through this host – it is imported too and offered as a jump host'"><Icon name="branch" :size="11" />via {{ r.c.via }}</span>
              <span class="faint small">{{ r.c.file }}:{{ r.c.line }}</span>
            </div>
            <div v-if="r.on" class="row opts">
              <Segmented v-model="r.scope" :options="[{ value: 'team', label: 'Team' }, { value: 'personal', label: 'Personal' }]" />
              <input v-model="r.tags" class="tags" placeholder="team tags" :disabled="r.scope !== 'team'" />
              <input v-model="r.group" class="group" list="ssh-import-groups" placeholder="group" />
            </div>
            <div v-if="r.c.looksLikeGit" class="muted small">Looks like a code hosting login, not a server – not ticked.</div>
            <div v-if="r.c.exists" class="orange small">A connection with this name exists – the review shows what would change.</div>
            <div v-if="r.c.forwards.length" class="muted small">Port forwards: {{ r.c.forwards.map(([p, t]) => `${p} → ${t}`).join(", ") }}</div>
            <div v-if="sshSummary(r.c)" class="muted small">SSH options: {{ sshSummary(r.c) }}</div>
            <div v-for="n in r.c.notes" :key="n" class="orange small">{{ n }}</div>
            <div v-if="r.c.notTaken.length" class="faint small">Not taken over: {{ r.c.notTaken.join(", ") }}</div>
          </div>
        </div>
        <datalist id="ssh-import-groups"><option v-for="g in cs.allGroups" :key="g" :value="g" /></datalist>
      </template>
      <p v-if="error" class="red selectable">{{ error }}</p>
    </template>

    <template #footer>
      <button class="btn" @click="emit('close')">Cancel</button>
      <button v-if="!read" class="btn primary" :disabled="busy" @click="readConfig"><Spinner v-if="busy" /><Icon v-else name="search" />Read ~/.ssh/config</button>
      <button v-else class="btn primary" :disabled="busy || !ticked.length" @click="next"><Icon name="chevronRight" />Review {{ ticked.length }}</button>
    </template>
  </Modal>
</template>

<style scoped>
.bulk { gap: 6px; padding: 6px 0 8px; flex-wrap: wrap; }
.list { max-height: 52vh; display: flex; flex-direction: column; gap: 6px; }
.host { border: 0.5px solid var(--line-strong); border-radius: 8px; padding: 6px 10px; display: flex; flex-direction: column; gap: 3px; }
.host.off { opacity: 0.65; }
.opts { gap: 6px; padding-left: 22px; }
.tags { width: 160px; }
.group { width: 140px; }
.chip { display: inline-flex; align-items: center; gap: 3px; padding: 1px 6px; border-radius: 4px; background: var(--row-hover); font-size: 11px; white-space: nowrap; }
</style>
