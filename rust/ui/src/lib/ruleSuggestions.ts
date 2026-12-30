// "Add Data Rule…" on the Activity page (ADR 0087): names to exclude, taken from the statement the assistant sent. Only
// a starting point for the field – Rust checks the rule (`DataRules::check`), and the user picks and sends it.

/** Databases whose rules are `schema.table[.column]`. */
const SQL_ENGINES = ["mysql", "mariadb", "postgresql", "clickhouse", "sqlite"];
export const hasTableRules = (engine: string | undefined) => !!engine && SQL_ENGINES.includes(engine);

/** One part of a name: quoted (`a`, "a", [a]) or plain. */
const PART = "(?:`[^`]+`|\"[^\"]+\"|\\[[^\\]]+\\]|[\\p{L}_][\\p{L}\\p{N}_$]*)";
const TABLE = new RegExp(`\\b(?:from|join)\\s+(${PART}(?:\\s*\\.\\s*${PART}){0,2})`, "giu");
const plain = (part: string) => part.trim().replace(/^[`"[]|[`"\]]$/g, "");

/** `schema.table` of every table after FROM / JOIN; a name without schema gets the one the engine uses. */
export function ruleSuggestions(sql: string, engine: string, database: string | undefined): string[] {
  const code = sql.replace(/'(?:[^']|'')*'/g, "''").replace(/--[^\n]*|\/\*[\s\S]*?\*\//g, " ");
  const schema = engine === "postgresql" ? "public" : engine === "sqlite" ? "main" : database;
  const out = new Set<string>();
  for (const match of code.matchAll(TABLE)) {
    const parts = (match[1] ?? "").split(".").map(plain).filter(Boolean);
    const table = parts[parts.length - 1];
    const owner = parts.length > 1 ? parts[parts.length - 2] : schema;
    if (table && owner) out.add(`${owner}.${table}`);
  }
  return [...out];
}
