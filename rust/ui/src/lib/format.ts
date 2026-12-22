// Small presentation helpers (no business logic – that lives in Rust).
import type { ServerView } from "./api";
import { phraseQuery, wordsQuery } from "./search";

export function plural(n: number, word: string, many = `${word}s`): string {
  return `${n} ${n === 1 ? word : many}`;
}

export function bytes(n: number | null): string {
  if (n === null) return "–";
  if (n < 1000) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n;
  let i = -1;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
}

export function date(unix: number | null): string {
  if (unix === null) return "–";
  const d = new Date(unix * 1000);
  return d.toLocaleString(undefined, { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });
}

export function clock(seconds: number): string {
  const s = Math.ceil(seconds);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** "just now", "12 min ago", "3 h ago", "yesterday", the weekday within a week, else the date – the panel's recent
 *  rows (ADR 0071). Calendar days of the local time zone. */
export function agoText(unix: number, now = Date.now()): string {
  const seconds = Math.max(0, now / 1000 - unix);
  if (seconds < 60) return "just now";
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ago`;
  const then = new Date(unix * 1000);
  const today = new Date(now);
  const midnight = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((midnight(today) - midnight(then)) / 86_400_000);
  if (days === 0) return `${Math.floor(seconds / 3600)} h ago`;
  if (days === 1) return "yesterday";
  if (days < 7) return then.toLocaleDateString(undefined, { weekday: "short" });
  return then.toLocaleDateString(undefined, { day: "numeric", month: "short" });
}

/** Connect tab filter: name, host, group, a module's name or its local port (`33238`, `:33238`) contains the text or
 *  one of its `|` alternatives. */
export function matchesFilter(s: ServerView, filter: string): boolean {
  const modules = s.forwards.flatMap((f) => [f.label, f.portText ? `:${f.portText}` : ""]);
  const more = [s.sftp ? "mount" : "", ...s.fileModules.filter((f) => f.named).map((f) => f.key), ...s.ai.map((a) => a.module)];
  return phraseQuery(filter).matches(s.displayName, s.host, s.group, ...modules, ...more);
}

/** Panel search: every word of one `|` alternative in name, host or group (Catalog.search). */
export function matchesSearch(s: ServerView, text: string): boolean {
  const query = wordsQuery(text);
  return !query.empty && query.matches(s.displayName, s.host, s.group);
}

export function groupServers<T extends { group: string }>(order: string[], items: T[]): { name: string; items: T[] }[] {
  const map = new Map<string, T[]>();
  for (const name of order) map.set(name, []);
  for (const item of items) {
    const list = map.get(item.group) ?? [];
    list.push(item);
    map.set(item.group, list);
  }
  return [...map.entries()].filter(([, list]) => list.length > 0).map(([name, list]) => ({ name, items: list }));
}

/** Local ports of a server's active forwards ("33059 · 33060"). */
export function portsText(s: ServerView, sep = " · "): string {
  return s.forwards.map((f) => f.portText).filter(Boolean).join(sep);
}

export function basename(path: string): string {
  const parts = path.split("/").filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** "dev-password1/postgres" → "dev-password1 · postgres" (database source ids, ADR 0031; a server id stays as is). */
export function sourceTitle(id: string): string {
  const slash = id.indexOf("/");
  return slash < 0 ? id : `${id.slice(0, slash)} · ${id.slice(slash + 1)}`;
}
