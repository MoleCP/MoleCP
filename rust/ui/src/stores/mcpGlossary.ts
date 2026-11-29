// Glossary editor state (GlossaryStore port): entries of the current file, editable drafts, problems, file switch,
// catalog index for the table picker. The engine reads/writes glossary.yaml and validates again on save; it
// announces changes on disk (`glossary-file-changed`) – with unsaved drafts the user decides.
import { defineStore } from "pinia";
import { computed, ref, watch } from "vue";
import { errorText, mcpApi, onDataEvent, type CatalogServer, type GlossaryEntry, type GlossaryState, type IndexedTable } from "../lib/api-data";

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

/** A scope / binding value as shown: the database's title when the catalog knows it. */
export interface ScopeOption {
  value: string;
  label: string;
}

/** Problems that prevent saving (GlossaryEntry.problems – the engine checks again on save). */
export function problemsOf(entry: GlossaryEntry, all: GlossaryEntry[]): string[] {
  const list: string[] = [];
  const name = entry.term.trim();
  if (!name) list.push("Term is required");
  if (name && all.some((e) => e.id !== entry.id && e.term.trim().toLowerCase() === name.toLowerCase())) list.push(`Term “${name}” is used twice`);
  // PostgreSQL catalogs name tables database.schema.table.
  for (const table of tableList(entry)) if (![2, 3].includes(table.split(".").filter(Boolean).length)) list.push(`Table “${table}” must be written as schema.table (PostgreSQL: database.schema.table)`);
  if (entry.always && !entry.instructions.trim()) list.push("“Apply to every question” needs instructions");
  for (const value of [...scopeList(entry), ...entry.tables.map((t) => t.source).filter((s) => s.trim())]) if (!isScopeName(value)) list.push(scopeProblem(value));
  return list;
}

export const useGlossary = defineStore("mcp-glossary", () => {
  const state = ref<GlossaryState | null>(null);
  const drafts = ref<GlossaryEntry[]>([]);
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
    drafts,
    () => {
      if (!resetting) dirty.value = true;
    },
    { deep: true, flush: "sync" },
  );

  const problems = computed(() => drafts.value.map((entry) => ({ entry, problems: problemsOf(entry, drafts.value) })).filter((p) => p.problems.length));
  const topics = computed(() => [...new Set(drafts.value.map((d) => d.topic.trim()).filter(Boolean))]);
  const selected = computed(() => drafts.value.find((d) => d.id === selectedId.value) ?? null);
  const indexMap = computed(() => new Map(catalogIndex.value.map((t) => [t.name.toLowerCase(), t])));
  /** Groups in order of appearance, filtered by the search text */
  const sections = computed(() => {
    const query = filter.value.trim().toLowerCase();
    const out: { name: string; entries: GlossaryEntry[] }[] = [];
    for (const entry of drafts.value) {
      const tables = entry.tables.map((t) => `${t.name} ${t.source}`).join(" ");
      if (query && ![entry.term, entry.aliases, entry.topic, entry.description, entry.instructions, tables, entry.scopes.join(" ")].some((v) => v.toLowerCase().includes(query))) continue;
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
    const words = tablePickerFilter.value.toLowerCase().split(" ").filter(Boolean);
    return catalogIndex.value
      .filter((t) => words.every((w) => t.name.toLowerCase().includes(w)))
      .map((t) => t.name)
      .sort((a, b) => (words.length ? a.length - b.length : 0) || a.localeCompare(b))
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

  async function reload() {
    try {
      apply(await mcpApi.glossaryLoad());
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

  function add() {
    const entry = emptyEntry();
    entry.topic = selected.value?.topic ?? "";
    drafts.value.push(entry);
    selectedId.value = entry.id;
    filter.value = "";
  }

  /** MCP tab → Data Catalog → "Add to Glossary": a new term for this table */
  function addTable(table: string) {
    const entry = emptyEntry();
    entry.term = table.split(".").pop() ?? table;
    entry.tables = [{ name: table, source: "" }];
    drafts.value.push(entry);
    selectedId.value = entry.id;
    filter.value = "";
  }

  function duplicate() {
    const current = selected.value;
    if (!current) return;
    const copy: GlossaryEntry = { ...clone(current), id: newId(), term: current.term + " copy" };
    copy.columns = copy.columns.map((c) => ({ ...c, id: newId() }));
    drafts.value.push(copy);
    selectedId.value = copy.id;
  }

  function remove() {
    const index = drafts.value.findIndex((d) => d.id === selectedId.value);
    if (index < 0) return;
    drafts.value.splice(index, 1);
    selectedId.value = drafts.value[index]?.id ?? drafts.value[drafts.value.length - 1]?.id ?? null;
  }

  async function save() {
    if (problems.value.length) return;
    try {
      apply(await mcpApi.glossarySave(drafts.value));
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
      const next = await mcpApi.glossarySaveAs(drafts.value);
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
      await mcpApi.glossaryExport(drafts.value);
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
    if (wasEmpty && !problems.value.length) await save();
  }

  return {
    state,
    drafts,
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
    duplicate,
    remove,
    save,
    useExistingFile,
    saveToNewFile,
    useOwnCopy,
    exportFile,
    importFile,
  };
});
