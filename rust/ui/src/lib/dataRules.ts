// Data rules for AI assistants (ADR 0083): the texts of rules the Data Catalog offers. The grammar and what a rule
// means are `molecp_core::data_rule` – nothing is decided here.

/** Names so common that "in every table" would close far too much. */
const COMMON = new Set([
  "id", "uid", "uuid", "name", "title", "status", "state", "type", "kind", "code", "value", "description", "comment", "note", "text",
  "data", "date", "created_at", "updated_at", "country", "city", "language", "amount", "total", "price", "count", "active", "enabled",
]);

/** `schema.table` as rules write it – PostgreSQL catalogs put the database first. */
export function ruleTable(qualifiedName: string, engine: string): string {
  const parts = qualifiedName.split(".");
  return engine === "postgresql" && parts.length > 2 ? parts.slice(1).join(".") : qualifiedName;
}

export const inEveryTable = (column: string) => `*.*.${column}`;
/** The last part of `schema.table.column`. */
export const columnOf = (name: string) => name.split(".").pop() ?? name;

/** The rule offered first for a column: it follows the column into other tables, unless the name is too common. */
export function suggestedRule(table: string, column: string): string {
  return COMMON.has(column.toLowerCase()) ? `${table}.${column}` : inEveryTable(column);
}
