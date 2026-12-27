// Data rules for AI assistants (ADR 0083): the texts of rules the Data Catalog offers. The grammar and what a rule
// means are `molecp_core::data_rule` – nothing is decided here.

/** Names so common that "in every table" would close far too much. */
const COMMON = new Set([
  "id", "uid", "uuid", "name", "title", "status", "state", "type", "kind", "code", "value", "description", "comment", "note", "text",
  "data", "date", "created_at", "updated_at", "country", "city", "language", "amount", "total", "price", "count", "active", "enabled",
]);

/** `schema.table` as rules write it – PostgreSQL catalogs put the database first. Redis: the key pattern without the
 * database (`db0.user:*` → `user:*`), its rules count in every one. Elasticsearch: the index alone (names contain dots). */
export function ruleTable(qualifiedName: string, engine: string): string {
  if (engine === "redis") return qualifiedName.replace(/^db\d+\./, "");
  if (engine === "elasticsearch") return qualifiedName.replace(/^indices\./, "");
  const parts = qualifiedName.split(".");
  return engine === "postgresql" && parts.length > 2 ? parts.slice(1).join(".") : qualifiedName;
}

/** The last part of `schema.table.column` (`contact.email`, a nested column of ClickHouse, counts by its own name); of a
 * hash field `user:*->password` the field. */
export const columnOf = (name: string) => (name.includes("->") ? name.slice(name.indexOf("->") + 2) : (name.split(".").pop() ?? name));
export const inEveryTable = (column: string, engine = "") =>
  engine === "redis" ? `*->${column}` : engine === "elasticsearch" ? `*->${column.split(".").pop() ?? column}` : `*.*.${columnOf(column)}`;
/** The rule for a column of this table alone. Not possible for a collection with a dot in its name (`fs.files`). */
export const onlyHere = (table: string, column: string, engine = "") => (engine === "redis" || engine === "elasticsearch" ? `${table}->${column}` : `${table}.${columnOf(column)}`);

/** The rule offered first for a column: it follows the column into other tables, unless the name is too common. */
export function suggestedRule(table: string, column: string, engine = ""): string {
  const name = engine === "redis" ? column : columnOf(column);
  return COMMON.has(name.toLowerCase()) ? onlyHere(table, column, engine) : inEveryTable(column, engine);
}

/** What a rule can close: `*` alone (Redis keys without a prefix) would be the whole database. */
export const canExcludeTable = (table: string, engine: string) => engine !== "redis" || /[^*]/.test(table);
/** Which columns can have a rule: in Redis only the fields of hashes, not key, type or value. */
export const canExcludeColumn = (type: string, engine: string) => engine !== "redis" || type === "hash field";

/** What the pages call a table and a column of this engine. */
export function ruleWords(engine: string): { table: string; column: string; access: string } {
  if (engine === "redis") return { table: "Key", column: "Field", access: "ACL Command" };
  if (engine === "elasticsearch") return { table: "Index", column: "Field", access: "Role Request" };
  if (engine === "mongodb") return { table: "Collection", column: "Field", access: "Role Command" };
  return { table: "Table", column: "Column", access: "GRANT Statements" };
}

/** Placeholder and tip of the rule list in Connections. */
export function ruleHints(engine: string): { placeholder: string; tip: string } {
  const where = "Easier to pick in AI Assistants → Data Catalog. The Data tab shows you everything";
  if (engine === "redis")
    return {
      placeholder: "one per line: session:*, user:*:token, user:*->password",
      tip: `Keys AI assistants never read (* = any text, ? = one character) – user:*->password is one field of the hashes with such keys. ${where}`,
    };
  if (engine === "mongodb")
    return {
      placeholder: "one per line: shop.payment_data, shop.customers.phone, *.*.email",
      tip: `Collections and fields AI assistants never read – *.*.email is the field in every collection, at any depth of a document. ${where}`,
    };
  if (engine === "elasticsearch")
    return {
      placeholder: "one per line: payment-data, customers-*->phone, *->email",
      tip: `Indexes and fields AI assistants never read (* = any text) – *->email is the field in every index, at any depth of a document. ${where}`,
    };
  const table = engine === "sqlite" ? "main" : "shop";
  return {
    placeholder: `one per line: ${table}.payment_data, ${table}.customers.phone, *.*.email`,
    tip: `Tables and columns AI assistants never read – *.*.email is the column in every table. ${where}`,
  };
}

/** `schema.table.column` has three parts – no rule for a field of `fs.files` alone, or for a collection with two dots. */
export const isRule = (rule: string, engine: string) => engine === "redis" || engine === "elasticsearch" || rule.split(".").length <= 3;
