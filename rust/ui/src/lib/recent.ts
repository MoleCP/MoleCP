// "Recent" (ADR 0071): module tunnels / mounts that were up before and are not now, newest first – the menu bar panel
// and the Connect page.
import type { RecentUse, ServerView } from "./api";
import type { useOverview } from "../stores/overview";

export interface RecentRow {
  key: string;
  use: RecentUse;
  server: ServerView;
}

export function recentRows(o: ReturnType<typeof useOverview>, limit: number): RecentRow[] {
  const rows: RecentRow[] = [];
  if (limit <= 0) return rows;
  for (const use of o.data?.recent ?? []) {
    const server = o.memberView(use.entry)[0];
    if (!server) continue;
    const mount = use.entry.endsWith(":mount");
    if (mount ? !server.sftp || server.mount.state === "mounted" || server.mount.state === "busy" : o.tunnelActive(server)) continue;
    rows.push({ key: use.entry, use, server });
    if (rows.length >= limit) break;
  }
  return rows;
}
