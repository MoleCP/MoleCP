// Glossary editor state (GlossaryStore port): entries of the edited file, editable drafts, problems, the list of
// glossary files (main + further ones, each optionally dedicated to a connection/database – ADR 0044), file switch,
// catalog index for the table picker. The engine reads/writes glossary.yaml and validates again on save; it
// announces changes on disk (`glossary-file-changed`) – with unsaved drafts the user decides.
import { defineStore } from "pinia";
import { computed, ref, watch } from "vue";
import { errorText, mcpApi, onDataEvent, type CatalogServer, type GlossaryEntry, type GlossaryState, type IndexedTable } from "../lib/api-data";
import { useGlossaryGaps } from "./glossaryGaps";
import { phraseQuery, wordsQuery } from "../lib/search";

/** Deep copy that also works on Vue proxies (structuredClone throws on them) */
const clone = <T>(value: T): T => JSON.parse(JSON.stringify(value)) as T;


let idCounter = 0;
const newId = () => `new-${Date.now().toString(36)}-${++idCounter}`;

export function emptyEntry(): GlossaryEntry {
  return { id: newId(), topic: "", term: "", aliases: "", description: "", scopes: [], tables: [], columns: [], example: "", instructions: "", always: false };
}

export const titleOf = (entry: GlossaryEntry) => (entry.term.trim() ? entry.term : "(unnamed)");
export const aliasList = (entry: GlossaryEntry) => entry.aliases.split(",").map((a) => a.trim()).filter(Boolean);
export const tableList = (entry: GlossaryEntry) => entry.tables.map((t) => t.name.trim()).filter(Boolean);
export const scopeList = (entry: GlossaryEntry) => entry.scopes.map((s) => s.trim()).filter(Boolean);

/** Same rule as `SourceScope::parse` (connection names: letters, digits, . _ -, not starting with -) – the engine
 * checks again on save. */
const NAME = /^[\p{L}\p{N}._][\p{L}\p{N}._-]*$/u;
export function isScopeName(value: string): boolean {
  const parts = value.trim().split("/");
  return parts.length <= 2 && parts.every((p) => NAME.test(p));
}
const scopeProblem = (value: string) => `“${value.trim()}” is not a connection or connection/module name (letters, digits, . _ -)`;

/** `outer` is the same or a wider scope than `inner` (`reports1` covers `reports1/mysql`) – SourceScope::covers */
export function covers(outer: string, inner: string): boolean {
  const [oc, om] = outer.trim().toLowerCase().split("/");
  const [ic, im] = inner.trim().toLowerCase().split("/");
  return oc === ic && (om === undefined || om === im);
}
const outsideProblem = (value: string, file: string[]) => `“${value.trim()}” is outside the glossary's scope (${file.join(", ")})`;

/** A scope / binding value as shown: the database's title when the catalog knows it. */
export interface ScopeOption {
  value: string;
  label: string;
}

/** Problems that prevent saving (GlossaryEntry.problems – the engine checks again on save). */
export function problemsOf(entry: GlossaryEntry, all: GlossaryEntry[], fileScopes: string[] = []): string[] {
  const list: string[] = [];
  const name = entry.term.trim();
  if (!name) list.push("Term is required");
  if (name && all.some((e) => e.id !== entry.id && e.term.trim().toLowerCase() === name.toLowerCase())) list.push(`Term “${name}” is used twice`);
  // PostgreSQL catalogs name tables database.schema.table.
  for (const table of tableList(entry)) if (![2, 3].includes(table.split(".").filter(Boolean).length)) list.push(`Table “${table}” must be written as schema.table (PostgreSQL: database.schema.table)`);
  if (entry.always && !entry.instructions.trim()) list.push("“Apply to every question” needs instructions");
  for (const value of [...scopeList(entry), ...entry.tables.map((t) => t.source).filter((s) => s.trim())]) if (!isScopeName(value)) list.push(scopeProblem(value));
  const file = fileScopes.map((s) => s.trim()).filter(Boolean);
  if (file.length) for (const value of scopeList(entry)) if (isScopeName(value) && !file.some((f) => covers(f, value))) list.push(outsideProblem(value, file));
  return list;
}

export const useGlossary = defineStore("mcp-glossary", () => {
  const state = ref<GlossaryState | null>(null);
  const drafts = ref<GlossaryEntry[]>([]);
  /** Scope of the whole edited file (ADR 0044); [] = global */
  const draftScopes = ref<string[]>([]);
  const selectedId = ref<string | null>(null);
  const dirty = ref(false);
  const filter = ref("");
  const changedOnDisk = ref(false);
  const alert = ref<{ title: string; message: string } | null>(null);
  const catalogIndex = ref<IndexedTable[]>([]);
  const databases = ref<CatalogServer[]>([]);
  const tablePickerOpen = ref(false);
  const tablePickerFilter = ref("");
  const showColumnNotes = ref(false);
  const showExample = ref(false);
  let resetting = false;
  let started = false;

  watch(
    [drafts, draftScopes],
    () => {
      if (!resetting) dirty.value = true;
    },
    { deep: true, flush: "sync" },
  );

  const problems = computed(() => drafts.value.map((entry) => ({ entry, problems: problemsOf(entry, drafts.value, draftScopes.value) })).filter((p) => p.problems.length));
  const fileProblems = computed(() => draftScopes.value.filter((s) => s.trim() && !isScopeName(s)).map(scopeProblem));
  const blocked = computed(() => problems.value.length > 0 || fileProblems.value.length > 0);
  const topics = computed(() => [...new Set(drafts.value.map((d) => d.topic.trim()).filter(Boolean))]);
  const selected = computed(() => drafts.value.find((d) => d.id === selectedId.value) ?? null);
  const indexMap = computed(() => new Map(catalogIndex.value.map((t) => [t.name.toLowerCase(), t])));
  /** Groups in order of appearance, filtered by the search text */
  const sections = computed(() => {
    const query = phraseQuery(filter.value);
    const out: { name: string; entries: GlossaryEntry[] }[] = [];
    for (const entry of drafts.value) {
      const tables = entry.tables.map((t) => `${t.name} ${t.source}`).join(" ");
      if (!query.matches(entry.term, entry.aliases, entry.topic, entry.description, entry.instructions, tables, entry.scopes.join(" "))) continue;
      const name = entry.topic.trim() || "other";
      const section = out.find((s) => s.name === name);
      if (section) section.entries.push(entry);
      else out.push({ name, entries: [entry] });
    }
    return out;
  });
  /** Catalog tables matching the picker's search (all words, any order), shortest first */
  const pickerResults = computed(() => {
    // Without a filter the whole catalog is listed (a short catalog left an empty, unexplained list).
    const query = wordsQuery(tablePickerFilter.value);
    return catalogIndex.value
      .filter((t) => query.matches(t.name))
      .map((t) => t.name)
      .sort((a, b) => (query.empty ? 0 : a.length - b.length) || a.localeCompare(b))
      .slice(0, 80);
  });

  /** "Used for" choices: every connection with a database, plus each database of connections with several. */
  const scopeOptions = computed<ScopeOption[]>(() => {
    const out: ScopeOption[] = [];
    const list = databases.value;
    for (const server of [...new Set(list.map((d) => d.server))]) {
      const own = list.filter((d) => d.server === server);
      out.push({ value: server, label: own.length > 1 ? `${server} (all databases)` : server });
      if (own.length > 1) for (const d of own) if (d.module) out.push({ value: `${server}/${d.module}`, label: `${server} · ${d.module}` });
    }
    return out;
  });
  /** Choices for a term's own "Used for": inside a dedicated glossary only its connections/databases */
  const termScopeOptions = computed(() => {
    const file = draftScopes.value.map((s) => s.trim()).filter(Boolean);
    return file.length ? scopeOptions.value.filter((o) => file.some((f) => covers(f, o.value))) : scopeOptions.value;
  });
  const scopeLabel = (value: string) => scopeOptions.value.find((o) => o.value.toLowerCase() === value.trim().toLowerCase())?.label ?? value.trim();
  /** Database sources that have the table (catalog) – the choices for binding it; remote MCP servers are no find_data sources */
  const sourcesOf = (table: string) => (indexed(table)?.servers ?? []).filter((s) => !s.startsWith("mcp:"));

  function apply(next: GlossaryState) {
    state.value = next;
    changedOnDisk.value = false;
    resetDrafts();
  }

  function resetDrafts() {
    resetting = true;
    drafts.value = clone(state.value?.entries ?? []);
    draftScopes.value = [...(state.value?.scopes ?? [])];
    resetting = false;
    dirty.value = false;
    if (!selectedId.value || !drafts.value.some((d) => d.id === selectedId.value)) selectedId.value = drafts.value[0]?.id ?? null;
  }

  async function start() {
    if (!started) {
      started = true;
      onDataEvent("glossary-file-changed", () => {
        if (dirty.value) changedOnDisk.value = true;
        else void reload();
      });
      onDataEvent("catalog-overview-changed", () => void refreshCatalogIndex());
    }
    if (!state.value) await reload();
    await refreshCatalogIndex();
  }

  async function reload(index?: number) {
    try {
      apply(await mcpApi.glossaryLoad(index));
    } catch (e) {
      alert.value = { title: "Could not read the glossary", message: errorText(e) };
    }
  }

  async function refreshCatalogIndex() {
    try {
      catalogIndex.value = await mcpApi.catalogIndex();
    } catch {
      /* keep the old index */
    }
    try {
      databases.value = (await mcpApi.catalogServers()).filter((s) => s.kind === "database");
    } catch {
      /* keep the old list */
    }
  }

  const indexed = (table: string) => indexMap.value.get(table.trim().toLowerCase());
  /** Column names of the given tables (menu "Add Column Note") */
  function columnsOf(tables: string[]): string[] {
    const names: string[] = [];
    for (const t of tables) for (const c of indexed(t)?.columns ?? []) if (!names.includes(c)) names.push(c);
    return names;
  }
  const termsFor = (table: string) => drafts.value.filter((d) => tableList(d).some((t) => t.toLowerCase() === table.toLowerCase()));

  /** Shows a new term, also while "Asked, but not explained" is open – not a watcher on `selectedId`: loading selects the
   *  first term and closed the list the user had just opened. */
  function show(id: string) {
    selectedId.value = id;
    useGlossaryGaps().open = false;
  }

  function add() {
    const entry = emptyEntry();
    entry.topic = selected.value?.topic ?? "";
    drafts.value.push(entry);
    show(entry.id);
    filter.value = "";
  }

  /** AI Assistants → Data Catalog → "Add to Glossary": a new term for this table */
  function addTable(table: string) {
    const entry = emptyEntry();
    entry.term = table.split(".").pop() ?? table;
    entry.tables = [{ name: table, source: "" }];
    drafts.value.push(entry);
    show(entry.id);
    filter.value = "";
  }

  /** "Asked, but not explained" → Add Term (ADR 0084); returns the id of the new draft */
  function addWord(word: string): string {
    const entry = emptyEntry();
    entry.term = word;
    drafts.value.push(entry);
    show(entry.id);
    filter.value = "";
    return entry.id;
  }

  function duplicate() {
    const current = selected.value;
    if (!current) return;
    const copy: GlossaryEntry = { ...clone(current), id: newId(), term: current.term + " copy" };
    copy.columns = copy.columns.map((c) => ({ ...c, id: newId() }));
    drafts.value.push(copy);
    show(copy.id);
  }

  function remove() {
    const index = drafts.value.findIndex((d) => d.id === selectedId.value);
    if (index < 0) return;
    drafts.value.splice(index, 1);
    selectedId.value = drafts.value[index]?.id ?? drafts.value[drafts.value.length - 1]?.id ?? null;
  }

  /** Another glossary file (only without unsaved changes – the view disables the switch then) */
  async function openFile(index: number) {
    if (dirty.value || index === state.value?.fileIndex) return;
    await reload(index);
  }

  async function addFile(create: boolean) {
    try {
      const next = await mcpApi.glossaryAddFile(create);
      if (next) apply(next);
    } catch (e) {
      alert.value = { title: create ? "Could not create the glossary" : "Not a valid glossary", message: errorText(e) };
    }
  }

  async function removeFile() {
    try {
      apply(await mcpApi.glossaryRemoveFile());
    } catch (e) {
      alert.value = { title: "Could not remove the glossary", message: errorText(e) };
    }
  }

  async function save() {
    if (blocked.value) return;
    try {
      apply(await mcpApi.glossarySave(drafts.value, draftScopes.value));
      void useGlossaryGaps().load(); // the badge: saved terms explain words
    } catch (e) {
      alert.value = { title: "Could not save the glossary", message: errorText(e) };
    }
  }

  async function useExistingFile() {
    try {
      const next = await mcpApi.glossaryUseFile();
      if (next) apply(next);
    } catch (e) {
      alert.value = { title: "Not a valid glossary", message: errorText(e) };
    }
  }

  async function saveToNewFile() {
    try {
      const next = await mcpApi.glossarySaveAs(drafts.value, draftScopes.value);
      if (next) apply(next);
    } catch (e) {
      alert.value = { title: "Could not save the glossary", message: errorText(e) };
    }
  }

  async function useOwnCopy() {
    try {
      apply(await mcpApi.glossaryUseOwnCopy());
    } catch (e) {
      alert.value = { title: "Could not read the glossary", message: errorText(e) };
    }
  }

  async function exportFile() {
    try {
      await mcpApi.glossaryExport(drafts.value, draftScopes.value);
    } catch (e) {
      alert.value = { title: "Export failed", message: errorText(e) };
    }
  }

  /** Merges a received glossary.yaml into the drafts (same term = replaced); the first import is saved at once. */
  async function importFile() {
    let imported: GlossaryEntry[] | null;
    try {
      imported = await mcpApi.glossaryImport();
    } catch (e) {
      alert.value = { title: "Import failed", message: errorText(e) };
      return;
    }
    if (!imported) return;
    const wasEmpty = !state.value?.entries.length;
    for (const entry of imported) {
      const index = drafts.value.findIndex((d) => d.term.trim().toLowerCase() === entry.term.trim().toLowerCase());
      const existing = drafts.value[index];
      if (existing) drafts.value[index] = { ...entry, id: existing.id };
      else drafts.value.push({ ...entry, id: newId() });
    }
    if (wasEmpty && !blocked.value) await save();
  }

  return {
    state,
    drafts,
    draftScopes,
    fileProblems,
    blocked,
    termScopeOptions,
    selectedId,
    dirty,
    filter,
    changedOnDisk,
    alert,
    catalogIndex,
    databases,
    scopeOptions,
    scopeLabel,
    sourcesOf,
    tablePickerOpen,
    tablePickerFilter,
    showColumnNotes,
    showExample,
    problems,
    topics,
    selected,
    sections,
    pickerResults,
    start,
    reload,
    resetDrafts,
    refreshCatalogIndex,
    indexed,
    columnsOf,
    termsFor,
    add,
    addTable,
    addWord,
    duplicate,
    remove,
    save,
    openFile,
    addFile,
    removeFile,
    useExistingFile,
    saveToNewFile,
    useOwnCopy,
    exportFile,
    importFile,
  };
});
