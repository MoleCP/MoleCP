<script setup lang="ts">
// The access requests of one AI assistant (ADR 0076): one request = a short question, several = one switch per row.
// More can join while it is open – the answer carries exactly the rows shown, and "Allow" pauses for a moment so a
// click meant for the old list never allows a new row. No Return / Escape shortcut (see DialogView).
import { computed, onBeforeUnmount, ref, watch } from "vue";
import type { AccessDecision, AccessRefusal, AccessRequest, AskMode, Dialog, DialogAnswer } from "../../lib/api";
import { dialogHint, dialogModes } from "../../lib/askMode";
import Icon, { type IconName } from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import Switch from "../ui/Switch.vue";

type AccessDialog = Extract<Dialog, { kind: "accessRequests" }>;
const props = defineProps<{ dialog: AccessDialog; sending: boolean }>();
const emit = defineEmits<{ answer: [answer: DialogAnswer]; resize: [] }>();

const JOIN_PAUSE = 1000;
const ICONS: Record<AccessRequest["kind"], IconName> = { database: "database", logs: "log", files: "folder", api: "braces", mcp: "plug" };
const REFUSALS: { value: AccessRefusal; title: string; icon: IconName }[] = [
  { value: "once", title: "Not this time", icon: "x" },
  { value: "session", title: "Not in this session", icon: "sparkles" },
  { value: "never", title: "Never – block for AI assistants", icon: "lock" },
];

const client = computed(() => props.dialog.requester ?? "An AI assistant");
const items = computed(() => props.dialog.items);
const only = computed(() => (items.value.length === 1 ? items.value[0] : undefined));

/** What the user chose per request; a row not selected in Connect starts switched off. */
const choices = ref<Record<number, { allow: boolean; refusal: AccessRefusal }>>({});
const choice = (r: AccessRequest) => choices.value[r.id] ?? { allow: !r.warning, refusal: "once" as const };
function choose(r: AccessRequest, change: Partial<{ allow: boolean; refusal: AccessRefusal }>) {
  choices.value = { ...choices.value, [r.id]: { ...choice(r), ...change } };
  emit("resize");
}
const allowed = computed(() => items.value.filter((r) => choice(r).allow).length);

const paused = ref(false);
let timer: number | undefined;
watch(
  () => items.value.map((r) => r.id),
  (now, before) => {
    if (!now.some((id) => !before.includes(id))) return;
    paused.value = true;
    window.clearTimeout(timer);
    timer = window.setTimeout(() => (paused.value = false), JOIN_PAUSE);
    emit("resize");
  },
);
onBeforeUnmount(() => window.clearTimeout(timer));

const mode = ref<AskMode>(props.dialog.mode);
/** `null` = the general setting stays in charge. */
const chosenMode = () => (mode.value === props.dialog.mode ? null : mode.value);
const modes = computed(() => dialogModes(props.dialog.timed));

function answer(decide: (r: AccessRequest) => Omit<AccessDecision, "id">) {
  emit("answer", { kind: "access", mode: chosenMode(), items: items.value.map((r) => ({ id: r.id, ...decide(r) })) });
}
const allowChosen = () => answer((r) => (choice(r).allow ? { allow: true, refusal: null } : { allow: false, refusal: choice(r).refusal }));
/** Nothing is allowed; a row that is switched off keeps how the user refused it. */
const allowNone = () => answer((r) => ({ allow: false, refusal: choice(r).allow ? "once" : choice(r).refusal }));
const refuse = (refusal: AccessRefusal) => answer(() => ({ allow: false, refusal }));
const refuseItems = computed<MenuItem[]>(() =>
  REFUSALS.flatMap((r) => [...(r.value === "never" ? [{ divider: true }] : []), { label: r.title, icon: r.icon, action: () => refuse(r.value) }]),
);

const question = computed(() => {
  switch (only.value?.kind) {
    case "logs": return "Allow log access?";
    case "files": return "Allow file access?";
    case "api": return "Allow API access?";
    case "mcp": return "Allow access to a remote MCP server?";
    default: return "Allow database connection?";
  }
});
const purpose = computed(() => {
  switch (only.value?.kind) {
    case "logs": return "to filter and count it on the server. Nothing is changed. Logs can contain personal data (addresses, user names).";
    case "files": return "to list folders and read files. Nothing is changed.";
    case "api": return "to call its reading operations. Calls that change data ask on their own.";
    case "mcp": return "to use its reading tools. Tools that change data ask on their own.";
    default: return "for read-only database queries.";
  }
});
</script>

<template>
  <div class="body">
    <Icon :name="only ? ICONS[only.kind] : 'sparkles'" :size="30" class="accent" />
    <div class="col grow text">
      <template v-if="only">
        <strong class="title">{{ question }}</strong>
        <span>“{{ client }}” wants to {{ only.open ? "use" : "connect to" }} <b>{{ only.title }}</b> {{ purpose }}</span>
        <span class="muted small">{{ only.detail }}</span>
        <span v-if="only.open" class="row small muted"><span class="dot green" />Already connected – stays connected</span>
        <span v-else>After that, you log in as usual.</span>
        <span v-if="only.warning" class="orange">{{ only.warning }}</span>
        <span v-if="only.note" class="muted">{{ only.note }}</span>
      </template>
      <template v-else>
        <strong class="title">{{ client }} asks for access to {{ items.length }} connections</strong>
        <div class="list">
          <div v-for="r in items" :key="r.id" class="req" :class="{ off: !choice(r).allow, fresh: r.fresh }">
            <Icon :name="ICONS[r.kind]" :size="16" />
            <div class="col what">
              <span><b>{{ r.title }}</b><span v-if="r.fresh" class="badge">New</span></span>
              <span class="small" :class="r.warning ? 'orange' : 'muted'">{{ r.detail }}<template v-if="r.warning"> · {{ r.warning }}</template></span>
              <span v-if="r.open" class="row small muted"><span class="dot green" />Already connected – stays connected</span>
              <span v-if="r.note" class="small muted">{{ r.note }}</span>
            </div>
            <Switch small :model-value="choice(r).allow" :aria-label="`Allow ${r.title}`" @update:model-value="choose(r, { allow: $event })" />
            <label v-if="!choice(r).allow" class="why small">Refuse:
              <select :value="choice(r).refusal" :aria-label="`How to refuse ${r.title}`" @change="choose(r, { refusal: ($event.target as HTMLSelectElement).value as AccessRefusal })">
                <option v-for="x in REFUSALS" :key="x.value" :value="x.value">{{ x.title }}</option>
              </select>
            </label>
          </div>
        </div>
      </template>
      <label class="mode">From now on:
        <select v-model="mode" aria-label="How often to ask" @change="emit('resize')">
          <option v-for="m in modes" :key="m.mode" :value="m.mode">{{ m.title }}</option>
        </select>
      </label>
      <span class="muted small hint">{{ dialogHint(mode, dialog.timed, client) }}</span>
      <span v-if="!only" class="muted small">After that, you log in as usual – with a security key, one touch per new connection.</span>
    </div>
  </div>
  <div class="buttons">
    <template v-if="only">
      <MenuButton :items="refuseItems" :disabled="sending" button-class="btn">Don't Allow<Icon name="chevronRight" :size="9" class="down" /></MenuButton>
      <button class="btn" :disabled="sending || paused" @click="answer(() => ({ allow: true, refusal: null }))">{{ only.open ? "Allow" : "Connect" }}</button>
    </template>
    <template v-else>
      <button class="btn" :disabled="sending" @click="allowNone">Don't Allow Any</button>
      <button class="btn" :disabled="sending || paused || !allowed" @click="allowChosen">{{ allowed ? `Allow ${allowed} of ${items.length}` : "Allow" }}</button>
    </template>
  </div>
</template>

<style scoped>
.body { flex: 1; display: flex; gap: 14px; padding: 18px 18px 8px; min-height: 0; overflow: hidden auto; scrollbar-gutter: stable; }
.text { gap: 6px; min-width: 0; overflow-wrap: anywhere; }
.title { font-size: 13.5px; }
.accent { color: var(--accent); }
.list { border: 0.5px solid var(--line-strong); border-radius: 8px; margin: 2px 0 4px; }
.req { display: grid; grid-template-columns: 18px minmax(0, 1fr) auto; gap: 3px 9px; align-items: center; padding: 8px 10px; }
.req + .req { border-top: 0.5px solid var(--line); }
.req.off > .icon, .req.off b { opacity: 0.6; }
.req.fresh { background: var(--accent-soft); }
.what { min-width: 0; }
.what .row, .text > .row { gap: 6px; }
.why { grid-column: 2 / -1; display: flex; align-items: center; gap: 6px; }
.badge { margin-left: 6px; padding: 0 5px; border-radius: 7px; background: var(--accent); color: #fff; font-size: 10px; }
.mode { display: flex; align-items: center; flex-wrap: wrap; gap: 7px; margin-top: 2px; }
.hint { margin-top: -3px; }
.buttons { display: flex; justify-content: flex-end; gap: 8px; padding: 10px 18px 16px; flex: none; }
.buttons :deep(.btn) { min-width: 72px; justify-content: center; }
.down { transform: rotate(90deg); }
</style>
