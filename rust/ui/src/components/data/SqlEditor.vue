<script setup lang="ts">
// SQL editor (CodeMirror 6): token colors, completion of tables/columns (the engine's SQLCompletion – ranking kept,
// `filter: false`), ⌘↩ / F9 run, Esc shows all suggestions when no list is open (Esc closes an open list), ↑/↓ choose,
// Return/Tab insert. `singleLine`: the WHERE filter – Return submits, pasted line breaks become spaces.
import { onBeforeUnmount, onMounted, ref, watch } from "vue";
import { Compartment, EditorSelection, EditorState, Prec, type Extension } from "@codemirror/state";
import { EditorView, keymap, placeholder as placeholderExt, drawSelection, tooltips } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { syntaxHighlighting, bracketMatching } from "@codemirror/language";
import { sql, MySQL, PostgreSQL } from "@codemirror/lang-sql";
import {
  autocompletion,
  acceptCompletion,
  closeCompletion,
  completionKeymap,
  completionStatus,
  startCompletion,
  type CompletionContext,
  type CompletionResult,
} from "@codemirror/autocomplete";
import { classHighlighter } from "@lezer/highlight";
import { dataApi, type Engine, type FunctionHint, type Suggestions } from "../../lib/api-data";

const props = withDefaults(
  defineProps<{
    modelValue: string;
    engine: Engine;
    /** Identity of the document (query tab): a new one resets undo and puts the caret at the end */
    docId?: string;
    singleLine?: boolean;
    placeholder?: string;
    focusOnSwitch?: boolean;
    complete?: ((text: string, cursor: number, manual: boolean) => Promise<Suggestions | null>) | null;
  }>(),
  { docId: "", singleLine: false, placeholder: "", focusOnSwitch: true, complete: null },
);
const emit = defineEmits<{
  "update:modelValue": [string];
  run: [];
  submit: [];
  selection: [{ from: number; to: number }];
  hint: [FunctionHint | null];
}>();

const host = ref<HTMLElement | null>(null);
let view: EditorView | null = null;
const language = new Compartment();
let hintTimer: number | undefined;
let hintRequest = 0;

function dialect(engine: Engine): Extension {
  return sql({ dialect: engine === "postgresql" ? PostgreSQL : MySQL, upperCaseKeywords: true });
}

async function source(context: CompletionContext): Promise<CompletionResult | null> {
  if (!props.complete) return null;
  const suggestions = await props.complete(context.state.doc.toString(), context.pos, context.explicit);
  if (!suggestions || context.aborted) return null;
  return {
    from: suggestions.from,
    to: suggestions.to,
    filter: false,
    options: suggestions.items.map((item) => ({ label: item.text, detail: item.detail, type: item.kind })),
  };
}

function updateHint(v: EditorView) {
  window.clearTimeout(hintTimer);
  const selection = v.state.selection.main;
  if (!v.hasFocus || !selection.empty) {
    emit("hint", null);
    return;
  }
  const text = v.state.doc.toString();
  const cursor = selection.head;
  const request = ++hintRequest;
  hintTimer = window.setTimeout(async () => {
    try {
      const hint = await dataApi.functionHint(props.engine, text, cursor);
      if (request === hintRequest) emit("hint", hint);
    } catch {
      /* help is optional */
    }
  }, 120);
}

function runOrSubmit(): boolean {
  if (props.singleLine) emit("submit");
  else emit("run");
  return true;
}

const keys = Prec.highest(
  keymap.of([
    { key: "Mod-Enter", run: () => runOrSubmit() },
    { key: "F9", run: () => runOrSubmit() },
    {
      key: "Escape",
      run: (v) => {
        if (completionStatus(v.state) !== null) return closeCompletion(v);
        if (!props.complete) return false;
        return startCompletion(v);
      },
    },
    { key: "Tab", run: (v) => (completionStatus(v.state) === "active" ? acceptCompletion(v) : false) },
    {
      key: "Enter",
      run: (v) => {
        if (completionStatus(v.state) === "active") return acceptCompletion(v);
        if (props.singleLine) {
          emit("submit");
          return true;
        }
        return false;
      },
    },
  ]),
);

const oneLine = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || tr.newDoc.lines === 1) return tr;
  const text = tr.newDoc.toString().replace(/\r?\n/g, " ");
  return [tr, { changes: { from: 0, to: tr.newDoc.length, insert: text }, sequential: true }];
});

function extensions(): Extension[] {
  const list: Extension[] = [
    keys,
    history(),
    drawSelection(),
    bracketMatching(),
    language.of(dialect(props.engine)),
    syntaxHighlighting(classHighlighter),
    // Completion popups live in <body>: inside the editor they sat in the filter bar's stacking context and the grid
    // below covered them (WebKitGTK, Linux test 2026-11-25). Fixed position – the panes scroll on their own.
    tooltips({ parent: document.body, position: "fixed" }),
    autocompletion({ override: [source], activateOnTyping: true, icons: true, maxRenderedOptions: 60, defaultKeymap: false, interactionDelay: 0 }),
    keymap.of([...completionKeymap.filter((k) => k.key !== "Escape" && k.key !== "Enter"), ...historyKeymap, ...defaultKeymap]),
    EditorView.updateListener.of((update) => {
      if (update.docChanged) {
        const text = update.state.doc.toString();
        if (text !== props.modelValue) emit("update:modelValue", text);
      }
      if (update.selectionSet || update.docChanged || update.focusChanged) {
        const main = update.state.selection.main;
        emit("selection", { from: main.from, to: main.to });
        updateHint(update.view);
      }
    }),
    EditorView.contentAttributes.of({ spellcheck: "false", autocorrect: "off", autocapitalize: "off" }),
  ];
  if (props.placeholder) list.push(placeholderExt(props.placeholder));
  if (props.singleLine) list.push(oneLine);
  else list.push(EditorView.lineWrapping);
  return list;
}

function newState(text: string): EditorState {
  return EditorState.create({ doc: text, selection: EditorSelection.cursor(text.length), extensions: extensions() });
}

onMounted(() => {
  if (!host.value) return;
  view = new EditorView({ state: newState(props.modelValue), parent: host.value });
});

onBeforeUnmount(() => {
  window.clearTimeout(hintTimer);
  view?.destroy();
  view = null;
});

watch(
  () => props.docId,
  () => {
    if (!view) return;
    view.setState(newState(props.modelValue));
    emit("selection", { from: props.modelValue.length, to: props.modelValue.length });
    if (props.focusOnSwitch) requestAnimationFrame(() => view?.focus());
  },
);

watch(
  () => props.engine,
  (engine) => view?.dispatch({ effects: language.reconfigure(dialect(engine)) }),
);

// text set from outside (quick filter, history, reset): caret to the end, start of the line visible
watch(
  () => props.modelValue,
  (text) => {
    if (!view || view.state.doc.toString() === text) return;
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text }, selection: EditorSelection.cursor(text.length) });
    if (props.singleLine) requestAnimationFrame(() => view && (view.scrollDOM.scrollLeft = 0));
  },
);

function focus() {
  view?.focus();
}
defineExpose({ focus });
</script>

<template>
  <div ref="host" class="d-sql-editor" :class="{ 'd-single': singleLine }" />
</template>

<style>
.d-sql-editor {
  min-width: 0;
  min-height: 0;
  background: var(--d-control);
}
.d-sql-editor .cm-editor {
  height: 100%;
  font-family: var(--d-mono);
  font-size: 12.5px;
  color: var(--d-fg);
  background: var(--d-control);
}
.d-sql-editor .cm-editor.cm-focused {
  outline: none;
}
.d-sql-editor .cm-scroller {
  font-family: var(--d-mono);
  line-height: 1.5;
}
.d-sql-editor .cm-content {
  padding: 6px 0;
  caret-color: var(--d-fg);
}
.d-sql-editor .cm-line {
  padding: 0 6px;
}
.d-sql-editor .cm-cursor {
  border-left-color: var(--d-fg);
}
.d-sql-editor .cm-selectionBackground,
.d-sql-editor .cm-focused .cm-selectionBackground,
.d-sql-editor .cm-content ::selection {
  background: var(--d-sel-strong) !important;
}
.d-sql-editor .cm-placeholder {
  color: var(--d-faint);
}
.d-sql-editor .cm-matchingBracket {
  background: var(--d-accent-soft);
  outline: none;
}
.d-sql-editor.d-single {
  height: 22px;
  border: 1px solid var(--d-line);
  border-radius: 5px;
  overflow: hidden;
}
.d-sql-editor.d-single:focus-within {
  border-color: var(--d-accent);
  box-shadow: 0 0 0 2.5px var(--d-accent-soft);
}
.d-sql-editor.d-single .cm-content {
  padding: 1px 0;
}
.d-sql-editor.d-single .cm-scroller {
  overflow-x: auto;
  overflow-y: hidden;
  scrollbar-width: none;
  line-height: 18px;
}
.d-sql-editor.d-single .cm-scroller::-webkit-scrollbar {
  display: none;
}
/* completion popup */
.cm-tooltip.cm-tooltip-autocomplete {
  background: var(--d-bar);
  border: none;
  border-radius: 6px;
  box-shadow: var(--d-shadow);
  padding: 4px 0;
  font-family: var(--d-mono);
}
.cm-tooltip.cm-tooltip-autocomplete > ul {
  font-family: var(--d-mono);
  font-size: 12.5px;
  max-height: 200px;
  min-width: 300px;
  max-width: 460px;
}
.cm-tooltip.cm-tooltip-autocomplete > ul > li {
  padding: 1px 10px 1px 4px;
  line-height: 18px;
  color: var(--d-fg);
}
.cm-tooltip.cm-tooltip-autocomplete > ul > li[aria-selected] {
  background: var(--d-accent);
  color: #fff;
}
.cm-tooltip-autocomplete .cm-completionDetail {
  font-family: var(--d-sans);
  font-size: 11px;
  font-style: normal;
  color: var(--d-muted);
  margin-left: 12px;
}
.cm-tooltip-autocomplete li[aria-selected] .cm-completionDetail {
  color: rgba(255, 255, 255, 0.82);
}
.cm-tooltip-autocomplete .cm-completionIcon {
  width: 1.4em;
  opacity: 1;
  font-family: var(--d-mono);
  font-size: 10px;
  font-weight: 700;
  padding-right: 4px;
}
.cm-completionIcon-column::after {
  content: "C";
  color: var(--d-number);
}
.cm-completionIcon-table::after {
  content: "T";
  color: var(--d-text);
}
.cm-completionIcon-schema::after {
  content: "D";
  color: var(--d-date);
}
.cm-completionIcon-function::after {
  content: "f";
  color: var(--d-function);
}
.cm-completionIcon-keyword::after {
  content: "K";
  color: var(--d-keyword);
}
li[aria-selected] .cm-completionIcon::after {
  color: #fff;
}
.cm-completionMatchedText {
  text-decoration: none;
  font-weight: 700;
}
</style>
