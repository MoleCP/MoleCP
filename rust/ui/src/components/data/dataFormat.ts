// Display helpers of the Data / MCP views (no SQL, no security logic – the engine builds and checks statements).
import type { ColumnKind, ColumnMarks, Engine } from "../../lib/api-data";

/** Row estimate in the table tree: 950, 12k, 3.4M */
export function compactRows(rows: number): string {
  if (rows < 1000) return String(rows);
  if (rows < 1_000_000) return `${Math.round(rows / 1000)}k`;
  return `${(rows / 1_000_000).toFixed(1)}M`;
}

/** 1,234,567 */
export function groupedNumber(value: number): string {
  return value.toLocaleString("en-US");
}

/** Table and index sizes: 512 B, 16 KB, 1.5 MB, 3.2 GB (binary units, as MySQL tools show them) */
export function byteSize(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${unit === 0 || value >= 100 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

/** Quoted values of an ENUM/SET type: enum('a','b') → ['a', 'b'] (quotes kept, as the tooltip shows them) */
export function enumValues(type: string): string[] {
  return type.match(/'(?:[^'\\]|''|\\.)*'/g) ?? [];
}

export function isEnumLike(type: string): boolean {
  const lower = type.toLowerCase();
  return lower.startsWith("enum(") || lower.startsWith("set(");
}

/** `enum('S','M',…)` → `enum(7)` – the full type is in the tooltip */
export function shortType(type: string): string {
  const lower = type.toLowerCase();
  for (const prefix of ["enum(", "set("]) {
    if (lower.startsWith(prefix)) return `${type.slice(0, prefix.length - 1)}(${enumValues(type).length})`;
  }
  return type;
}

/** Kind of a declared type for colors (ColumnKind.of) – display only */
export function kindOfType(type: string | undefined | null): ColumnKind {
  const t = (type ?? "").toLowerCase().trim();
  if (!t) return "other";
  if (t.endsWith("[]")) return "other";
  if (t.startsWith("tinyint(1)") || t.startsWith("bool")) return "bool";
  if (["date", "time", "timestamp", "interval", "year"].some((p) => t.startsWith(p))) return "date";
  if (["tinyint", "smallint", "mediumint", "bigint", "int", "integer", "serial", "bigserial", "smallserial", "bit", "oid"].some((p) => t === p || t.startsWith(p + "(") || t.startsWith(p + " ")))
    return "integer";
  if (["decimal", "numeric", "float", "double", "real", "money"].some((p) => t.startsWith(p))) return "decimal";
  if (t.startsWith("json")) return "json";
  if (t.includes("blob") || t.includes("binary") || t === "bytea") return "binary";
  if (t.startsWith("enum") || t.startsWith("set(")) return "enumeration";
  if (t.includes("char") || t.includes("text") || t === "uuid" || t === "name" || t === "citext" || t === "inet") return "text";
  return "other";
}

export function kindClass(kind: ColumnKind | undefined): string {
  return `k-${kind ?? "other"}`;
}

/** CSS color of a key kind (PRIMARY / UNIQUE / INDEX / FULLTEXT / SPATIAL or PRI / UNI / MUL) – HeidiSQL colors */
export function keyColor(kind: string): string {
  switch (kind.toUpperCase()) {
    case "PRIMARY":
    case "PRI":
      return "var(--d-key-primary)";
    case "UNIQUE":
    case "UNI":
      return "var(--d-key-unique)";
    case "INDEX":
    case "MUL":
      return "var(--d-key-index)";
    case "FULLTEXT":
      return "var(--d-key-fulltext)";
    case "SPATIAL":
      return "var(--d-key-spatial)";
    default:
      return "var(--d-muted)";
  }
}

/** Header symbols of a column: [color, faded] per key mark plus foreign key */
export function markSymbols(mark: ColumnMarks | undefined): { kind: "key" | "link"; color: string; faded: boolean }[] {
  if (!mark) return [];
  const out: { kind: "key" | "link"; color: string; faded: boolean }[] = [];
  if (mark.primary) out.push({ kind: "key", color: keyColor("PRIMARY"), faded: false });
  if (mark.unique) out.push({ kind: "key", color: keyColor("UNIQUE"), faded: false });
  if (mark.indexed) out.push({ kind: "key", color: keyColor("INDEX"), faded: false });
  if (mark.fulltext) out.push({ kind: "key", color: keyColor("FULLTEXT"), faded: false });
  if (mark.spatial) out.push({ kind: "key", color: keyColor("SPATIAL"), faded: false });
  if (mark.inIndex && !mark.primary && !mark.unique && !mark.indexed && !mark.fulltext && !mark.spatial)
    out.push({ kind: "key", color: keyColor("INDEX"), faded: true });
  if (mark.foreignKey) out.push({ kind: "link", color: "var(--d-fk)", faded: false });
  return out;
}

export function noteKind(note: string): string {
  if (note.startsWith("Primary")) return "PRIMARY";
  if (note.startsWith("Unique")) return "UNIQUE";
  if (note.startsWith("Fulltext")) return "FULLTEXT";
  if (note.startsWith("Spatial")) return "SPATIAL";
  if (note.startsWith("Foreign")) return "";
  return "INDEX";
}

export function seconds(ms: number | null): string {
  return ms === null ? "" : `${(ms / 1000).toFixed(2)} s`;
}

export function dateText(iso: string): string {
  const d = new Date(iso);
  if (isNaN(d.getTime())) return iso;
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** Age of a time for a caption: "just now", "12 min ago", "3 h ago", "2 days ago" ("" when unreadable). */
export function ageText(iso: string, now: number): string {
  const at = new Date(iso).getTime();
  if (isNaN(at)) return "";
  const minutes = Math.max(0, Math.floor((now - at) / 60000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 48) return `${hours} h ago`;
  return `${Math.floor(hours / 24)} days ago`;
}

export const engineTitle = (engine: Engine | null) =>
  engine === "postgresql" ? "PostgreSQL" : engine === "mysql" ? "MySQL" : engine === "clickhouse" ? "ClickHouse" : engine === "sqlite" ? "SQLite" : engine === "mongodb" ? "MongoDB" : engine === "redis" ? "Redis" : engine === "elasticsearch" ? "Elasticsearch" : "SQL database";

/** One grid line: first 300 characters, line breaks / tabs as symbols (the tooltip shows the full value) */
export function flatValue(value: string): string {
  const cut = value.length > 300 ? value.slice(0, 300) + "…" : value;
  return cut.replace(/\r?\n/g, "⏎").replace(/\t/g, "⇥");
}

/** Clipboard text of one value in a tab-separated copy */
export function tsv(value: string | null): string {
  return (value ?? "NULL").replace(/\t/g, " ").replace(/\n/g, " ");
}

/** "a, 'b', NULL" – "Copy “col” of n Rows (comma separated)": clipboard only, never sent to a server */
export function commaList(values: (string | null)[]): string {
  return values
    .map((v) => (v === null ? "NULL" : /^-?[0-9]+(\.[0-9]+)?$/.test(v) ? v : `'${v.replace(/'/g, "''")}'`))
    .join(", ");
}

/** A piece of colored text; `color` is a CSS color (a `var(--d-…)`), none = the surrounding color. */
export interface ColoredSegment {
  text: string;
  color?: string;
}

/** Keys, strings, numbers, true/false/null of JSON formatted by the engine (ValueTextView.colorJSON) – shared by
 *  the value viewer and the grid tooltip so both show the same colors. */
export function jsonSegments(source: string): ColoredSegment[] {
  const out: ColoredSegment[] = [];
  const re = /("(?:[^"\\]|\\.)*")(\s*:)?|\b(true|false|null)\b|(-?\b\d+(?:\.\d+)?(?:[eE][-+]?\d+)?\b)/g;
  let last = 0;
  for (const m of source.matchAll(re)) {
    if (m.index > last) out.push({ text: source.slice(last, m.index) });
    const [, string, colon, keyword, number] = m;
    if (string !== undefined) {
      out.push({ text: string, color: colon ? "var(--d-identifier)" : "var(--d-text)" });
      if (colon) out.push({ text: colon });
    } else if (keyword !== undefined) {
      out.push({ text: keyword, color: "var(--d-keyword)" });
    } else if (number !== undefined) {
      out.push({ text: number, color: "var(--d-number)" });
    }
    last = m.index + m[0].length;
  }
  if (last < source.length) out.push({ text: source.slice(last) });
  return out;
}

function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

/** `jsonSegments` as HTML (value viewer: one `v-html` instead of thousands of nodes for big values) */
export function jsonHtml(source: string): string {
  return jsonSegments(source)
    .map((s) => (s.color ? `<span style="color:${s.color}">${escapeHtml(s.text)}</span>` : escapeHtml(s.text)))
    .join("");
}

export function short(value: string, max = 30): string {
  return value.length > max ? value.slice(0, max) + "…" : value;
}
