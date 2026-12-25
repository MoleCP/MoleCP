import { expect, test } from "@playwright/test";
import type { DataServer, DataTabState, IndexedTable, SavedQuery } from "../../src/lib/api-data";
import type { PaletteEntry } from "../../src/lib/commands";
import { paletteRows, recentIds, remember, type PaletteData } from "../../src/lib/paletteSearch";

const opened: DataTabState[] = [];
const data: PaletteData = {
  servers: [{ id: "shop", title: "shop" } as DataServer],
  index: [{ name: "shop.orders", servers: ["shop", "not-in-connect"] } as IndexedTable, { name: "shop.old_orders", servers: ["shop"] } as IndexedTable],
  queries: () => [{ id: "q1", name: "Open orders", sql: "SELECT 1" } as SavedQuery, { id: "q2", name: "orders empty", sql: " " } as SavedQuery],
  open: (t) => void opened.push(t),
};
const entry = (id: string, title: string, more: Partial<PaletteEntry> = {}): PaletteEntry => ({ id, group: "Actions", title, icon: "table", words: [], run: () => undefined, ...more });
const ids = (text: string, entries: PaletteEntry[], recent: string[] = []) => paletteRows(text, entries, recent, data).map((r) => r.entry.id);

test("an exact name wins over what was used last", () => {
  const entries = [entry("a", "orders archive"), entry("b", "orders")];
  expect(ids("> orders", entries, ["a"])).toEqual(["b", "a"]);
  // equally good: used last first
  expect(ids("> ord", entries, ["b"])).toEqual(["b", "a"]);
});

test("nothing that ends or locks is listed under Recent", () => {
  const entries = [entry("lock", "Lock and disconnect", { ends: true }), entry("t", "Open Terminal")];
  expect(ids("", entries, ["lock", "t"])).toEqual(["t"]);
  expect(ids("lock", entries, ["lock"])).toContain("lock");
});

test("tables and queries: only sources of the Data page, no empty query, the server's name alone finds none", () => {
  expect(ids("# orders", [])).toEqual(["table:shop|shop.orders", "table:shop|shop.old_orders", "query:shop|q1"]);
  expect(paletteRows("# zzz", [], [], data)).toEqual([]);
  paletteRows("#open", [], [], data)[0]?.entry.run();
  expect(opened).toEqual([{ serverId: "shop", table: null, pane: "query", query: "q1" }]);
});

test("the remembered list drops what is gone and survives a damaged setting", () => {
  const owners = { servers: ["shop"], favorites: [] };
  expect(remember(["gone:terminal", "shop:terminal", "table:shop|dropped"], "page:data", owners, data)).toEqual(["page:data", "shop:terminal"]);
  // tables not read yet: theirs stay
  expect(remember(["table:shop|dropped"], "page:data", owners, null)).toEqual(["page:data", "table:shop|dropped"]);
  expect(recentIds("x")).toEqual([]);
  expect(recentIds([1, "a", null])).toEqual(["a"]);
});
