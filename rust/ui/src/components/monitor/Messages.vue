<script setup lang="ts">
// A check's messages (ADR 0058 addendum 2026-12-18): its distinct results since MoleCP started, last seen first – the
// same result again only counts up (user, 2026-12-18: "click through a server's messages, but don't keep the same
// message twice"). ‹ / › or ← / → step through them, the chips jump; each shows the page text of its last time, which
// is what the rules matched against. Copy sits at the text it copies, not next to Close (user: a grey button next to
// the blue one reads as "close" and got the clicks).
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, type MonitorCheckView, type MonitorMessageView } from "../../lib/api";
import { seenAt, seenSpan, STATE_LOOK } from "../../lib/monitorLevels";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";

const props = defineProps<{ check: MonitorCheckView; canOpen: boolean; seq: number | null }>();
const emit = defineEmits<{ close: []; open: [] }>();

const list = computed(() => props.check.messages);
const chosen = ref<number | null>(props.seq);
/** The chosen message – or the current one when none is chosen or the chosen one was dropped (≤ 10 per check). */
const message = computed<MonitorMessageView | null>(
  () => list.value.find((m) => m.seq === chosen.value) ?? list.value.find((m) => m.current) ?? list.value[0] ?? null,
);
const index = computed(() => (message.value ? list.value.indexOf(message.value) : -1));

function step(by: number) {
  const next = list.value[index.value + by];
  if (next) chosen.value = next.seq;
}
function key(e: KeyboardEvent) {
  if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
  if (e.key === "ArrowLeft") step(-1);
  else if (e.key === "ArrowRight") step(1);
  else return;
  e.preventDefault();
}
onMounted(() => window.addEventListener("keydown", key));
onBeforeUnmount(() => window.removeEventListener("keydown", key));

const text = ref<string | null>(null);
const loaded = ref(false);
// a new time of the same message brings a new page text
watch(
  () => [props.check.id, message.value?.seq, message.value?.last] as const,
  async ([id, seq]) => {
    loaded.value = false;
    text.value = null;
    if (seq === undefined) return;
    try {
      const t = await api.monitorMessageText(id, seq);
      if (message.value?.seq === seq) text.value = t;
    } finally {
      loaded.value = true;
    }
  },
  { immediate: true },
);

const copied = ref(false);
let copiedTimer = 0;
async function copy() {
  if (text.value === null) return;
  await api.copyText(text.value);
  copied.value = true;
  window.clearTimeout(copiedTimer);
  copiedTimer = window.setTimeout(() => (copied.value = false), 1500);
}
onBeforeUnmount(() => window.clearTimeout(copiedTimer));

const rule = (m: MonitorMessageView) => m.matched[0] ?? "No rule matched";
const answer = (m: MonitorMessageView) => {
  const status = m.status === null ? "No answer" : `HTTP ${m.status}`;
  if (m.msMin === null || m.msMax === null) return status;
  return `${status} · ${m.msMin === m.msMax ? m.msMin : `${m.msMin}–${m.msMax}`} ms`;
};
const stretches = (m: MonitorMessageView) => m.stretches.map(([a, b]) => seenSpan(a, b)).join("\n");
</script>

<template>
  <Modal :title="`Messages – ${check.name}`" :width="680" escape @close="emit('close')">
    <p class="url">
      <button
        v-if="canOpen"
        class="link mono"
        v-tip="check.dependency ? `Open in the browser – {port} is the local port of ${check.dependency} (needs its tunnel)` : 'Open in the browser'"
        @click="emit('open')"
      ><Icon name="openExternal" /><span class="ellipsis">{{ check.url }}</span></button>
      <span v-else class="selectable mono ellipsis">{{ check.url }}</span>
    </p>

    <p v-if="!message" class="muted">No messages yet – the check has not answered since MoleCP started.</p>
    <template v-else>
      <div class="row nav">
        <div class="chips row">
          <button
            v-for="m in list"
            :key="m.seq"
            class="chip"
            :class="{ on: m.seq === message.seq }"
            :aria-label="`${STATE_LOOK[m.level].title}: ${rule(m)}, ${m.count} times`"
            v-tip="`${rule(m)} · ${seenSpan(m.first, m.last)}`"
            @click="chosen = m.seq"
          >
            <Icon :name="STATE_LOOK[m.level].icon" :size="12" :style="{ color: STATE_LOOK[m.level].color }" />{{ STATE_LOOK[m.level].title }}<span class="muted">×{{ m.count }}</span>
          </button>
        </div>
        <span class="spacer" />
        <button class="btn small" aria-label="Newer message" v-tip="'Newer (←)'" :disabled="index <= 0" @click="step(-1)"><Icon name="chevronLeft" :size="12" /></button>
        <span class="muted small pos">{{ index + 1 }} of {{ list.length }}</span>
        <button class="btn small" aria-label="Older message" v-tip="'Older (→)'" :disabled="index >= list.length - 1" @click="step(1)"><Icon name="chevronRight" :size="12" /></button>
      </div>

      <div class="row head">
        <Icon :name="STATE_LOOK[message.level].icon" :size="16" :style="{ color: STATE_LOOK[message.level].color }" />
        <strong>{{ STATE_LOOK[message.level].title }}</strong>
        <span class="selectable ellipsis">· {{ rule(message) }}</span>
        <span v-if="message.current" class="muted small nowrap">· last result</span>
      </div>
      <div class="facts">
        <span class="muted">Seen</span>
        <span>
          <strong>{{ message.count }}×</strong> · {{ seenSpan(message.first, message.last) }}
          <span v-if="message.stretches.length > 1" class="muted" v-tip="stretches(message)"> · in {{ message.stretches.length }} runs</span>
        </span>
        <span class="muted">Answer</span><span>{{ answer(message) }}</span>
        <template v-if="message.matched.length > 1">
          <span class="muted">Also</span><span class="selectable">{{ message.matched.slice(1).join(" · ") }}</span>
        </template>
      </div>

      <div class="row texthead">
        <span class="muted small grow">Page text of the last time ({{ seenAt(message.last) }}) – what the rules matched against</span>
        <button class="link small copy" :class="{ done: copied }" :disabled="text === null" :aria-label="copied ? 'Copied' : 'Copy the page text'" @click="copy">
          <Icon :name="copied ? 'check' : 'copy'" :size="12" />{{ copied ? "Copied" : "Copy" }}
        </button>
      </div>
      <pre v-if="text !== null" class="page selectable">{{ text }}</pre>
      <p v-else-if="message.pageDropped" class="muted empty">The page text was dropped to save memory – the messages seen most recently keep theirs.</p>
      <p v-else-if="!message.hasPage" class="muted empty">No page – the check got no answer.</p>
      <p v-else-if="loaded" class="muted empty">The page text is no longer kept.</p>
    </template>
    <template #footer>
      <button class="btn" @click="emit('close')">Close</button>
    </template>
  </Modal>
</template>

<style scoped>
.url { display: flex; min-width: 0; margin: 0 0 8px; }
.url .link { padding: 0; text-align: left; min-width: 0; display: inline-flex; align-items: center; gap: 4px; }
.nav { gap: 6px; align-items: flex-start; padding-bottom: 10px; margin-bottom: 10px; border-bottom: 0.5px solid var(--line); }
.chips { gap: 4px; flex-wrap: wrap; min-width: 0; }
.chip { display: inline-flex; align-items: center; gap: 4px; height: 22px; padding: 0 8px; border-radius: 6px; border: 0.5px solid var(--line); background: none; color: var(--fg); font-size: 11.5px; }
.chip.on { border-color: var(--accent); background: var(--row-select); }
.pos { min-width: 44px; text-align: center; line-height: 19px; }
.head { gap: 6px; min-width: 0; margin-bottom: 6px; }
.facts { display: grid; grid-template-columns: 70px 1fr; gap: 3px 10px; margin-bottom: 10px; }
.texthead { gap: 8px; }
.copy { display: inline-flex; align-items: center; gap: 4px; }
.copy.done { color: var(--green); }
.nowrap { white-space: nowrap; }
.page { white-space: pre-wrap; word-break: break-word; font-family: var(--mono); font-size: 11.5px; max-height: 360px; overflow: auto; background: var(--field); border: 0.5px solid var(--line); border-radius: 6px; padding: 8px; margin: 6px 0 0; }
.empty { margin: 6px 0 0; }
</style>
