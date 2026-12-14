<script setup lang="ts">
// A configuration change an AI assistant proposed (ADR 0065, kind `configChange`): what changes – as a summary
// (fields, modules / rules) or as YAML lines –, the risks the app found, the assistant's reason (its text, quoted) and
// the decision. Nothing is written before Apply; Apply is off while the item changed meanwhile (`conflict`).
// Like every dialog that pops up unasked: no Return/Escape on the decision buttons.
import { computed, nextTick, ref } from "vue";
import type { ConfigChange, DialogAnswer, DiffField } from "../../lib/api";
import Icon, { type IconName } from "../ui/Icon.vue";
import Segmented from "../ui/Segmented.vue";

const props = defineProps<{ dialog: ConfigChange; sending: boolean }>();
const emit = defineEmits<{ answer: [answer: DialogAnswer]; resize: [] }>();

const view = ref<"summary" | "yaml">("summary");
const option = ref(props.dialog.option?.value ?? false);
const noteOpen = ref(false);
const note = ref("");
const noteField = ref<HTMLInputElement | null>(null);

const who = computed(() => (props.dialog.requester ? `“${props.dialog.requester}”` : "An AI assistant"));
const verb = computed(() => ({ add: "add", extend: "extend", change: "change" })[props.dialog.change]);
const applyLabel = computed(() => {
  const noun = props.dialog.noun.charAt(0).toUpperCase() + props.dialog.noun.slice(1);
  return `${{ add: "Add", extend: "Extend", change: "Change" }[props.dialog.change]} ${noun}`;
});
const areaIcon = computed<IconName>(() => ({ connections: "server", monitor: "heartbeat", glossary: "book" } as const)[props.dialog.area]);
/** New items list every field; changes only the ones that differ. */
const shownFields = computed(() =>
  props.dialog.change === "add" ? props.dialog.fields.filter((f) => f.after !== null) : props.dialog.fields.filter((f) => f.state !== "same"),
);

const ITEM_ICON: Record<string, IconName> = {
  terminal: "terminal",
  files: "folder",
  mount: "drive",
  database: "database",
  forward: "transfer",
  mcp: "sparkles",
  logs: "log",
  api: "plug",
  folder: "folderLocal",
  rule: "checklist",
};
const itemIcon = (kind: string): IconName => ITEM_ICON[kind] ?? "list";
const MARK = { added: "+", removed: "–", changed: "~", same: "" } as const;
const fieldText = (f: DiffField) => `${f.field}: ${f.before ?? "–"} → ${f.after ?? "–"}`;

function decide(decision: "apply" | "decline" | "declineAll" | "editor") {
  emit("answer", { kind: "proposal", decision, note: note.value.trim() || null, option: option.value });
}
async function openNote() {
  noteOpen.value = true;
  await nextTick();
  noteField.value?.focus();
  emit("resize");
}
function setView(v: "summary" | "yaml") {
  view.value = v;
  void nextTick(() => emit("resize"));
}
</script>

<template>
  <div class="body cc">
    <div v-if="dialog.waiting > 0" class="queue">
      <Icon name="sparkles" :size="12" />
      <span>{{ dialog.waiting }} more {{ dialog.waiting === 1 ? "proposal" : "proposals" }} from {{ who }} waiting</span>
      <span class="spacer"></span>
      <button class="link small" :disabled="sending" @click="decide('declineAll')">Decline All from {{ dialog.requester ?? "this assistant" }}</button>
    </div>
    <div class="main">
      <Icon :name="dialog.risks.length ? 'warning' : 'sparkles'" :size="30" :class="dialog.risks.length ? 'orange' : 'accent'" class="ico" />
      <div class="col grow text">
        <strong class="title">{{ who }} wants to {{ verb }} the {{ dialog.noun }} “{{ dialog.item }}”{{ dialog.change === "add" ? " to MoleCP" : "" }}</strong>
        <div class="meta">
          <span class="kind" :class="dialog.change"><Icon :name="dialog.change === 'change' ? 'pencil' : 'plus'" :size="10" />{{ applyLabel.split(" ")[0] }}</span>
          <Icon :name="areaIcon" :size="12" /><span>{{ dialog.areaTitle }}</span>
          <template v-if="dialog.change !== 'add'"><span>·</span><span>{{ dialog.differences }} {{ dialog.differences === 1 ? "difference" : "differences" }}</span></template>
        </div>

        <div v-if="dialog.conflict" class="banner"><Icon name="warning" :size="13" /><span>{{ dialog.conflict }}</span></div>
        <div v-if="dialog.reason" class="note selectable"><b>{{ dialog.requester ?? "Assistant" }}'s note:</b> “{{ dialog.reason }}”</div>

        <div v-if="dialog.risks.length" class="risks">
          <div v-for="r in dialog.risks" :key="r" class="risk"><Icon name="warning" :size="13" /><span>{{ r }}</span></div>
        </div>
        <div v-if="dialog.notes.length" class="risks">
          <div v-for="n in dialog.notes" :key="n" class="info"><Icon name="info" :size="13" /><span>{{ n }}</span></div>
        </div>

        <div class="box">
          <div class="boxhead">
            <span class="section-title grow">{{ dialog.change === "add" ? dialog.noun : "Changes" }}</span>
            <Segmented
              :model-value="view"
              :options="[{ value: 'summary', label: 'Summary' }, { value: 'yaml', label: 'YAML' }]"
              @update:model-value="setView"
            />
          </div>
          <template v-if="view === 'summary'">
            <div v-if="dialog.change === 'add' && shownFields.length" class="kv selectable">
              <template v-for="f in shownFields" :key="f.field"><span class="l">{{ f.field }}</span><span class="v">{{ f.after }}</span></template>
            </div>
            <table v-else-if="shownFields.length" class="diff selectable">
              <thead><tr><th>Field</th><th>Now</th><th>Proposed</th></tr></thead>
              <tbody>
                <tr v-for="f in shownFields" :key="f.field">
                  <td class="f">{{ f.field }}</td>
                  <template v-if="f.words.length && f.before !== null && f.after !== null">
                    <td class="wd"><template v-for="(w, i) in f.words" :key="i"><del v-if="w.state === 'removed'">{{ w.text }}</del><span v-else-if="w.state !== 'added'">{{ w.text }}</span></template></td>
                    <td class="wd"><template v-for="(w, i) in f.words" :key="i"><ins v-if="w.state === 'added'">{{ w.text }}</ins><span v-else-if="w.state !== 'removed'">{{ w.text }}</span></template></td>
                  </template>
                  <template v-else>
                    <td><span v-if="f.before === null" class="none">–</span><span v-else class="was">{{ f.before }}</span></td>
                    <td><span v-if="f.after === null" class="none">–</span><span v-else class="now">{{ f.after }}</span></td>
                  </template>
                </tr>
              </tbody>
            </table>
            <div v-if="dialog.items.length" class="items" :class="{ top: shownFields.length }">
              <div class="section-title sub">{{ dialog.itemsTitle }}</div>
              <div v-for="(it, i) in dialog.items" :key="i" class="item" :class="it.state">
                <span class="mk">{{ MARK[it.state] }}</span>
                <span class="mi"><Icon :name="itemIcon(it.kind)" :size="13" /></span>
                <span class="col">
                  <span><span class="mn">{{ it.label }}</span> <span v-if="it.detail" class="md">{{ it.detail }}</span></span>
                  <span v-for="f in it.state === 'changed' ? it.fields.filter((x) => x.state !== 'same') : []" :key="f.field" class="md">{{ fieldText(f) }}</span>
                </span>
              </div>
            </div>
          </template>
          <div v-else class="ydiff selectable">
            <template v-for="(l, i) in dialog.lines" :key="i">
              <div v-if="l.state === 'gap'" class="gap">… {{ l.count }} unchanged {{ l.count === 1 ? "line" : "lines" }}</div>
              <div v-else :class="l.state">{{ l.state === "added" ? "+ " : l.state === "removed" ? "- " : "  " }}{{ l.text }}</div>
            </template>
          </div>
        </div>

        <label v-if="dialog.option" class="check"><input v-model="option" type="checkbox" :disabled="sending" /> {{ dialog.option.label }}</label>
        <div v-if="noteOpen" class="col notefield">
          <span class="small muted">Note to {{ dialog.requester ?? "the assistant" }} (sent back with your answer – optional)</span>
          <input ref="noteField" v-model="note" type="text" maxlength="500" :disabled="sending" />
        </div>
      </div>
    </div>
  </div>
  <div class="buttons cc-buttons">
    <button v-if="!noteOpen" class="link small" :disabled="sending" @click="openNote">Answer with a note…</button>
    <span class="spacer"></span>
    <button class="btn" :disabled="sending" @click="decide('decline')">Decline</button>
    <button
      v-if="dialog.editor"
      class="btn"
      :disabled="sending"
      v-tip="'Opens the proposal as an unsaved draft in Connections – you adjust and save it there'"
      @click="decide('editor')"
    ><Icon name="pencil" :size="12" />Open in Editor…</button>
    <button class="btn" :disabled="sending || !!dialog.conflict" @click="decide('apply')"><Icon name="check" :size="12" />{{ applyLabel }}</button>
  </div>
</template>

<style scoped>
.cc { flex: 1; display: flex; flex-direction: column; min-height: 0; overflow: hidden auto; scrollbar-gutter: stable; }
.queue { display: flex; align-items: center; gap: 8px; padding: 6px 18px; font-size: 11.5px; color: var(--muted); border-bottom: 0.5px solid var(--line); background: var(--row-hover); flex: none; }
.main { display: flex; gap: 14px; padding: 18px 18px 8px; }
.ico { flex: none; }
.accent { color: var(--accent); }
.text { gap: 8px; overflow-wrap: anywhere; }
.title { font-size: 13.5px; line-height: 1.35; }
.meta { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; font-size: 11.5px; color: var(--muted); }
.kind { display: inline-flex; align-items: center; gap: 3px; height: 18px; padding: 0 6px; border-radius: 9px; font-size: 11px; font-weight: 600; }
.kind.add { background: color-mix(in srgb, var(--green) 16%, transparent); color: color-mix(in srgb, var(--green) 75%, var(--fg)); }
.kind.extend { background: var(--accent-soft); color: var(--accent); }
.kind.change { background: color-mix(in srgb, var(--orange) 18%, transparent); color: color-mix(in srgb, var(--orange) 80%, var(--fg)); }
.note { border-left: 2.5px solid var(--line-strong); padding: 3px 0 3px 9px; color: var(--muted); font-size: 12px; }
.note b { font-weight: 600; }
.risks { display: flex; flex-direction: column; gap: 3px; }
.risk, .info, .banner { display: flex; gap: 6px; align-items: flex-start; font-size: 12px; }
.risk { color: var(--orange); }
.info { color: var(--muted); }
.risk :deep(svg), .info :deep(svg), .banner :deep(svg) { flex: none; margin-top: 1px; }
.banner { padding: 7px 10px; border-radius: 7px; background: color-mix(in srgb, var(--orange) 14%, transparent); color: color-mix(in srgb, var(--orange) 70%, var(--fg)); }
.box { border: 0.5px solid var(--line-strong); border-radius: 7px; overflow: hidden; }
.boxhead { display: flex; align-items: center; gap: 8px; padding: 4px 8px; border-bottom: 0.5px solid var(--line); background: var(--row-hover); }
.kv { display: grid; grid-template-columns: 110px 1fr; column-gap: 10px; row-gap: 3px; padding: 7px 10px; font-size: 12px; }
.kv .l { color: var(--muted); text-align: right; }
.kv .v { min-width: 0; overflow-wrap: anywhere; white-space: pre-line; }
table.diff { width: 100%; border-collapse: collapse; font-size: 12px; }
table.diff th { text-align: left; font-weight: 600; font-size: 10.5px; text-transform: uppercase; color: var(--muted); padding: 4px 10px; border-bottom: 0.5px solid var(--line); }
table.diff td { padding: 4px 10px; border-bottom: 0.5px solid var(--line); vertical-align: top; overflow-wrap: anywhere; white-space: pre-line; }
table.diff tr:last-child td { border-bottom: none; }
table.diff td.f { color: var(--muted); white-space: nowrap; width: 90px; }
.was { color: var(--red); text-decoration: line-through; text-decoration-color: color-mix(in srgb, var(--red) 60%, transparent); }
.now { color: color-mix(in srgb, var(--green) 80%, var(--fg)); }
.none { color: var(--faint); font-style: italic; }
.wd del { background: color-mix(in srgb, var(--red) 16%, transparent); color: var(--red); border-radius: 2px; }
.wd ins { background: color-mix(in srgb, var(--green) 18%, transparent); color: color-mix(in srgb, var(--green) 75%, var(--fg)); text-decoration: none; border-radius: 2px; }
.items { display: flex; flex-direction: column; }
.items.top { border-top: 0.5px solid var(--line); }
.sub { padding: 5px 10px 2px; }
.item { display: grid; grid-template-columns: 16px 18px 1fr; gap: 6px; align-items: start; padding: 5px 10px; font-size: 12px; border-bottom: 0.5px solid var(--line); }
.item:last-child { border-bottom: none; }
.mk { font-family: var(--mono); font-weight: 700; text-align: center; }
.mi { color: var(--accent); display: inline-flex; padding-top: 1px; }
.mn { font-weight: 500; }
.md { color: var(--muted); font-size: 11.5px; }
.item.added { background: color-mix(in srgb, var(--green) 8%, transparent); }
.item.added .mk { color: var(--green); }
.item.removed { background: color-mix(in srgb, var(--red) 7%, transparent); }
.item.removed .mk { color: var(--red); }
.item.removed .mn, .item.removed .md { text-decoration: line-through; color: var(--muted); }
.item.changed .mk { color: var(--orange); }
.item.same { color: var(--muted); }
.item.same .mi { color: var(--faint); }
.ydiff { font: 11.5px/1.55 var(--mono); padding: 6px 0; max-height: 360px; overflow: auto; }
.ydiff div { padding: 0 10px; white-space: pre; }
.ydiff .added { background: color-mix(in srgb, var(--green) 14%, transparent); }
.ydiff .removed { background: color-mix(in srgb, var(--red) 12%, transparent); }
.ydiff .same { color: var(--muted); }
.ydiff .gap { color: var(--faint); background: var(--row-hover); }
.notefield { gap: 4px; }
.notefield input { width: 100%; height: 24px; }
.cc-buttons { display: flex; align-items: center; justify-content: flex-end; gap: 8px; padding: 10px 18px 16px; flex: none; }
.cc-buttons .btn { min-width: 72px; justify-content: center; }
</style>
