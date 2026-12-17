// Context menus of the result grid (ResultGrid.Coordinator.menuNeedsUpdate / headerItems port).
import type { SortKey } from "../../lib/api-data";
import { keys } from "../../lib/platform";
import { commaList, short } from "./dataFormat";
import { menuIcon, type MenuItem } from "./menu";

export interface GridMenuContext {
  columns: string[];
  hidden: string[];
  order: SortKey[];
  /** Server-side sort with header menu items (Data grid); false = query result */
  serverSort: boolean;
  quickFilter: boolean;
  openInQuery: boolean;
  exportable: boolean;
  onSetOrder: (order: SortKey[]) => void;
  onHide: (names: string[]) => void;
  onFilter: (column: string, values: (string | null)[]) => void;
  onCopyText: (text: string) => void;
  onCopyRows: (rows: number[]) => void;
  onShowValue: (row: number, column: number) => void;
  onOpenInQuery: (rows: number[]) => void;
  onExport: (rows: number[]) => void;
}

export function headerMenu(ctx: GridMenuContext, column: number | null): MenuItem[] {
  const items: MenuItem[] = [];
  const name = column !== null ? ctx.columns[column] : undefined;
  if (name !== undefined) {
    if (ctx.serverSort) {
      const current = ctx.order;
      items.push({ label: `Sort by “${name}” Ascending`, icon: menuIcon("arrow-up"), action: () => ctx.onSetOrder([{ column: name, descending: false }]) });
      items.push({ label: `Sort by “${name}” Descending`, icon: menuIcon("arrow-down"), action: () => ctx.onSetOrder([{ column: name, descending: true }]) });
      if (current.length && !current.some((k) => k.column === name)) {
        items.push({ label: `Then by “${name}” Ascending`, icon: menuIcon("arrow-up"), hint: `${keys("⇧")}-Click`, action: () => ctx.onSetOrder([...current, { column: name, descending: false }]) });
        items.push({ label: `Then by “${name}” Descending`, icon: menuIcon("arrow-down"), action: () => ctx.onSetOrder([...current, { column: name, descending: true }]) });
      }
      if (current.some((k) => k.column === name) && current.length > 1)
        items.push({ label: `Remove “${name}” from the Sort`, icon: menuIcon("x"), action: () => ctx.onSetOrder(current.filter((k) => k.column !== name)) });
      items.push({ label: "Clear Sort", icon: menuIcon("x-circle"), action: current.length ? () => ctx.onSetOrder([]) : undefined });
      items.push({ separator: true });
    }
    items.push({ label: `Hide “${name}”`, icon: menuIcon("eye-off"), action: () => ctx.onHide([...ctx.hidden, name]) });
    items.push({ separator: true });
  }
  const visible = ctx.columns.filter((c) => !ctx.hidden.includes(c));
  for (const columnName of ctx.columns) {
    const shown = !ctx.hidden.includes(columnName);
    // keep at least one column
    const last = shown && visible.length === 1;
    items.push({
      label: columnName,
      checked: shown,
      disabled: last,
      action: last ? undefined : () => ctx.onHide(shown ? [...ctx.hidden, columnName] : ctx.hidden.filter((h) => h !== columnName)),
    });
  }
  items.push({ separator: true });
  items.push({ label: "Show All Columns", icon: menuIcon("eye"), action: ctx.hidden.length ? () => ctx.onHide([]) : undefined });
  return items;
}

export function cellMenu(ctx: GridMenuContext, rows: (string | null)[][], selected: number[], row: number, column: number | null): MenuItem[] {
  const items: MenuItem[] = [];
  const name = column !== null ? ctx.columns[column] : undefined;
  if (column !== null && name !== undefined) {
    const value = rows[row]?.[column] ?? null;
    const values = selected.map((r) => rows[r]?.[column] ?? null);
    items.push({ label: "Show Value…", icon: menuIcon("search"), action: () => ctx.onShowValue(row, column) });
    items.push({ separator: true });
    items.push({ label: "Copy Value", icon: menuIcon("copy"), action: () => ctx.onCopyText(value ?? "NULL") });
    if (selected.length > 1) items.push({ label: `Copy “${name}” of ${selected.length} Rows (comma separated)`, icon: menuIcon("copy"), action: () => ctx.onCopyText(commaList(values)) });
    items.push({ separator: true });
    if (ctx.quickFilter) {
      const title = selected.length > 1 ? `Filter: ${name} IN (${selected.length} values)` : value === null ? `Filter: ${name} IS NULL` : `Filter: ${name} = ${short(value)}`;
      items.push({ label: title, icon: menuIcon("filter"), action: () => ctx.onFilter(name, selected.length > 1 ? values : [value]) });
      items.push({ separator: true });
    }
    items.push({ label: `Hide Column “${name}”`, icon: menuIcon("eye-off"), action: () => ctx.onHide([...ctx.hidden, name]) });
    items.push({ separator: true });
  }
  items.push({ label: selected.length > 1 ? `Copy ${selected.length} Rows` : "Copy Row", icon: menuIcon("copy"), action: () => ctx.onCopyRows(selected) });
  if (ctx.openInQuery) items.push({ label: selected.length > 1 ? `Open ${selected.length} Rows in Query` : "Open Row in Query", icon: menuIcon("open-query"), action: () => ctx.onOpenInQuery(selected) });
  if (ctx.exportable) items.push({ label: selected.length > 1 ? `Export ${selected.length} Rows…` : "Export Row…", icon: menuIcon("export"), action: () => ctx.onExport(selected) });
  return items;
}
