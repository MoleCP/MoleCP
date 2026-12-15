// Setting up log modules (ADR 0062): presets applied to a module draft, the files "Detect Logs…" found per
// connection (kept while the editor is open – user 2026-12-15: every module read the server again, each read a login),
// and the names "Add Logs from Server…" suggests. The read itself stays a click (ADR 0055) – this only keeps its result.
import { reactive } from "vue";
import type { LogDetected, LogPresetView, ModuleDraft } from "./api";

/** Fills format, pattern, columns, separator and time field from a preset; the path only when none is set. A log
 *  table also gets its table and – when none is chosen – a database module of the connection. */
export function applyLogPreset(m: ModuleDraft, p: LogPresetView, databases: string[]) {
  Object.assign(m.logs, { format: p.format, pattern: p.pattern, columns: p.columns, delimiter: p.delimiter === "comma" ? "" : p.delimiter, timeField: p.timeField });
  if (p.format === "table") {
    const [db, table] = p.table.includes(".") ? [p.table.split(".")[0] ?? "", p.table] : ["", p.table];
    m.logs.table = table;
    if (!m.logs.database) m.logs.database = databases.find((d) => d === db) ?? databases[0] ?? "";
  } else if (p.path && !m.path.trim()) {
    m.path = p.path;
  }
}

/** The result of the last detection per saved connection name, until the editor closes or reads again. */
export const detections = reactive(new Map<string, { at: number; files: LogDetected[] }>());

/** Allowed module names: letters, digits, `.`, `_`, `-`, not starting with `-` (Rust `Connection::problem`). */
export const validModuleName = (name: string) => /^[A-Za-z0-9._][A-Za-z0-9._-]*$/.test(name);

const STRIP = [".log", ".jsonl", ".json", ".txt", ".csv"];
/** Folders that only say "logs" – no use in a name */
const PLAIN_DIRS = new Set(["log", "logs", "var"]);

/** A name for the module of `path`: the file name without its log extension, the folder in front when it tells more
 *  (`/var/log/nginx/error.log` → `nginx-error`), unique among `used`. */
export function suggestName(path: string, used: Set<string>): string {
  const parts = path.split("/").filter(Boolean);
  let base = parts.at(-1) ?? "log";
  for (const ext of STRIP) if (base.toLowerCase().endsWith(ext) && base.length > ext.length) base = base.slice(0, -ext.length);
  const dir = parts.at(-2) ?? "";
  if (dir && !PLAIN_DIRS.has(dir.toLowerCase()) && !base.toLowerCase().includes(dir.toLowerCase())) base = `${dir}-${base}`;
  base = base.replace(/[^A-Za-z0-9_-]+/g, "-").replace(/^-+/, "").replace(/-+$/, "") || "log";
  let name = base;
  for (let i = 2; used.has(name); i++) name = `${base}-${i}`;
  return name;
}

/** The folder a file is listed under: its parent's name (`/var/log` for files directly in it). */
export function folderOf(path: string): string {
  const dir = path.slice(0, path.lastIndexOf("/")) || "/";
  return dir === "/var/log" ? "/var/log" : (dir.split("/").filter(Boolean).at(-1) ?? dir);
}
