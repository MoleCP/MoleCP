// Tables (data catalogs on this computer) and saved queries by name, over the sources of the Data page – one rule for
// its picker (`ConnectionPicker.vue`) and the command palette (`lib/commands.ts`). Pure: `stores/dataShared.ts` loads.
import type { DataServer, IndexedTable, SavedQuery } from "./api-data";

export interface TableHit {
  server: DataServer;
  /** As the index names it – PostgreSQL without its database. */
  table: string;
}
export interface QueryHit {
  server: DataServer;
  query: SavedQuery;
}
type Matches = (name: string, server: DataServer) => boolean;

export function searchTables(index: IndexedTable[], servers: DataServer[], matches: Matches, atMost = Infinity): TableHit[] {
  const byId = new Map(servers.map((s) => [s.id, s]));
  const hits: TableHit[] = [];
  for (const t of index) {
    for (const id of t.servers) {
      const server = byId.get(id);
      if (!server || !matches(t.name, server)) continue;
      hits.push({ server, table: t.name });
      if (hits.length >= atMost) return hits;
    }
  }
  return hits;
}

/** Query tabs with text – the empty first tab of every connection is no saved query. */
export function searchQueries(servers: DataServer[], list: (id: string) => SavedQuery[], matches: Matches, atMost = Infinity): QueryHit[] {
  const hits: QueryHit[] = [];
  for (const server of servers) {
    for (const query of list(server.id)) {
      if (!query.sql.trim() || !matches(query.name, server)) continue;
      hits.push({ server, query });
      if (hits.length >= atMost) return hits;
    }
  }
  return hits;
}
