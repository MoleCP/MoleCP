// Small presentation helpers (no business logic – that lives in Rust).
import type { ServerView } from "./api";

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

/** Connect tab filter: name, host or group contains the text (Catalog.grouped). */
export function matchesFilter(s: ServerView, filter: string): boolean {
  const q = filter.trim().toLowerCase();
  if (!q) return true;
  return s.displayName.toLowerCase().includes(q) || s.host.toLowerCase().includes(q) || s.group.toLowerCase().includes(q);
}

/** Panel search: every word in name, host or group (Catalog.search). */
export function matchesSearch(s: ServerView, text: string): boolean {
  const words = text.toLowerCase().split(" ").filter(Boolean);
  if (!words.length) return false;
  const hay = `${s.displayName} ${s.host} ${s.group}`.toLowerCase();
  return words.every((w) => hay.includes(w));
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
