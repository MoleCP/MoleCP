// What the command palette lists (ADR 0061 addendum 2026-12-24): without a text the entries used last, then favorites
// and pages; with one the matches in groups, best first. Tables and saved queries come from the search of the Data
// page (`lib/dataSearch.ts`). Pure – `CommandPalette.vue` loads and runs.
import type { DataServer, DataTabState, IndexedTable, SavedQuery } from "./api-data";
import type { EntryGroup, PaletteEntry } from "./commands";
import { searchQueries, searchTables, type QueryHit, type TableHit } from "./dataSearch";
import { wordsQuery, type SearchQuery } from "./search";

export interface PaletteData {
  servers: DataServer[];
  index: IndexedTable[];
  queries: (serverId: string) => SavedQuery[];
  open: (tab: DataTabState) => void;
}

export interface PaletteRow {
  entry: PaletteEntry;
  /** Title above the row – the first of its group. */
  heading: string | null;
}

/** Entries the settings keep / the empty palette lists. */
const KEEP = 20;
const SHOW_RECENT = 6;

/** Order of the groups while their best entries match equally well, and how many of each are listed. */
const GROUPS: { id: EntryGroup; atMost: number }[] = [
  { id: "Favorites", atMost: 10 },
  { id: "Actions", atMost: 40 },
  { id: "Tables", atMost: 12 },
  { id: "Queries", atMost: 8 },
  { id: "Go to", atMost: 20 },
  { id: "Settings", atMost: 10 },
];

/** A first character that limits the search to some groups. */
export const PREFIXES: { char: string; what: string; groups: EntryGroup[] }[] = [
  { char: ">", what: "actions", groups: ["Favorites", "Actions"] },
  { char: "#", what: "tables and queries", groups: ["Tables", "Queries"] },
  { char: "/", what: "pages", groups: ["Go to", "Settings"] },
];

// MARK: Tables and saved queries

function tableEntry({ server, table }: TableHit, data: PaletteData): PaletteEntry {
  return {
    id: `table:${server.id}|${table}`, group: "Tables", title: table, detail: server.title, icon: "table", words: [], exact: [table.slice(table.lastIndexOf(".") + 1)],
    run: () => data.open({ serverId: server.id, table, pane: "data" }),
  };
}
function queryEntry({ server, query }: QueryHit, data: PaletteData): PaletteEntry {
  return {
    id: `query:${server.id}|${query.id}`, group: "Queries", title: query.name, detail: server.title, icon: "cursor", words: [],
    run: () => data.open({ serverId: server.id, table: null, pane: "query", query: query.id }),
  };
}

/** Matches by name; further words may name the connection – its name alone does not list all its tables. */
function dataEntries(q: SearchQuery, data: PaletteData): PaletteEntry[] {
  const matches = (name: string, server: DataServer) => {
    if (!q.matches(name, server.title)) return false;
    const [n, title] = [name.toLowerCase(), server.title.toLowerCase()];
    return q.empty || q.alternatives.some((terms) => terms.some((t) => n.includes(t)) && terms.every((t) => n.includes(t) || title.includes(t)));
  };
  return [
    ...searchTables(data.index, data.servers, matches).map((h) => tableEntry(h, data)),
    ...searchQueries(data.servers, data.queries, matches).map((h) => queryEntry(h, data)),
  ];
}

const isData = (id: string) => id.startsWith("table:") || id.startsWith("query:");

function dataEntry(id: string, data: PaletteData): PaletteEntry | undefined {
  const bar = id.indexOf("|");
  const server = data.servers.find((s) => s.id === id.slice(id.indexOf(":") + 1, bar));
  const name = id.slice(bar + 1);
  if (!server || bar < 0) return undefined;
  if (id.startsWith("table:")) return data.index.some((t) => t.name === name && t.servers.includes(server.id)) ? tableEntry({ server, table: name }, data) : undefined;
  const query = data.queries(server.id).find((q) => q.id === name);
  return query && queryEntry({ server, query }, data);
}

// MARK: Used last

/** The settings file is the user's to edit – anything odd is skipped. */
export function recentIds(saved: unknown): string[] {
  return Array.isArray(saved) ? saved.filter((id): id is string => typeof id === "string").slice(0, KEEP) : [];
}
export const recentNeedsData = (ids: string[]) => ids.some(isData);

/** The list after `id` ran; entries whose connection, favorite, table or query is gone leave it.
 *  @param data null while tables and queries are not read – theirs stay then */
export function remember(ids: string[], id: string, owners: { servers: string[]; favorites: string[] }, data: PaletteData | null): string[] {
  const prefixes = ["page:", "settings:", ...owners.favorites.map((f) => `fav:${f}:`), ...owners.servers.map((s) => `${s}:`)];
  const exists = (r: string) => (isData(r) ? !data || !!dataEntry(r, data) : prefixes.some((p) => r.startsWith(p)));
  return [id, ...ids.filter((r) => r !== id && exists(r))].slice(0, KEEP);
}

// MARK: List

/** How well an entry matches: 0 its name is the text, 1 every word starts a word of the title, 2 all in the title,
 *  3 only with further words (host, group, port). */
function quality(e: PaletteEntry, q: SearchQuery): number {
  const title = e.title.toLowerCase();
  const names = [title, ...(e.exact ?? []).map((n) => n.toLowerCase())];
  const startsWord = (term: string) => {
    for (let at = title.indexOf(term); at >= 0; at = title.indexOf(term, at + 1)) if (at === 0 || !/[\p{L}\p{N}]/u.test(title.charAt(at - 1))) return true;
    return false;
  };
  let best = 3;
  for (const terms of q.alternatives) {
    if (names.includes(terms.join(" "))) return 0;
    if (terms.every(startsWord)) best = 1;
    else if (best > 2 && terms.every((t) => title.includes(t))) best = 2;
  }
  return best;
}

function withHeadings(groups: { title: string; entries: PaletteEntry[] }[]): PaletteRow[] {
  return groups.flatMap((g) => g.entries.map((entry, i) => ({ entry, heading: i === 0 ? g.title : null })));
}

/** @param entries pages, settings, favorites and actions (`paletteEntries`) */
export function paletteRows(text: string, entries: PaletteEntry[], recent: string[], data: PaletteData): PaletteRow[] {
  const prefix = PREFIXES.find((p) => p.char === text.trimStart().charAt(0));
  const q = wordsQuery(prefix ? text.trimStart().slice(1) : text);
  if (q.empty && !prefix) {
    const byId = new Map(entries.map((e) => [e.id, e]));
    const used = recent
      .map((id) => (isData(id) ? dataEntry(id, data) : byId.get(id)))
      .filter((e): e is PaletteEntry => !!e && !e.ends)
      .slice(0, SHOW_RECENT);
    const rest = (group: EntryGroup) => entries.filter((e) => e.group === group && !used.includes(e));
    return withHeadings([{ title: "Recent", entries: used }, { title: "Favorites", entries: rest("Favorites") }, { title: "Go to", entries: rest("Go to") }]);
  }
  const wanted = (g: EntryGroup) => !prefix || prefix.groups.includes(g);
  const found = entries.filter((e) => wanted(e.group) && q.matches(e.title, e.detail, ...e.words));
  if (wanted("Tables")) found.push(...dataEntries(q, data));
  const age = new Map(recent.map((id, i) => [id, i]));
  // used lately only decides between equally good matches
  const rank = (e: PaletteEntry) => (q.empty ? 0 : quality(e, q)) * (KEEP + 1) + (age.get(e.id) ?? KEEP);
  const groups = GROUPS.map((g) => {
    const ranked = found.filter((e) => e.group === g.id).map((entry) => ({ entry, rank: rank(entry) })).sort((a, b) => a.rank - b.rank);
    const more = ranked.length > g.atMost;
    return { title: more ? `${g.id} – ${g.atMost} of ${ranked.length.toLocaleString("en-US")}` : g.id, best: ranked[0]?.rank ?? Infinity, entries: ranked.slice(0, g.atMost).map((r) => r.entry) };
  });
  return withHeadings(groups.sort((a, b) => a.best - b.best));
}
