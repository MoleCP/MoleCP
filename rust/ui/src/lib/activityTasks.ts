// "Tasks" view of the Activity page (ADR 0087): calls grouped by the user's task – as the coding agent's hook reported
// it (ADR 0076). Calls without a report are grouped by session and say so; nothing is guessed from pauses.
import type { McpLogEntry } from "./api";
import { isProblem } from "./activityFilter";

export interface TaskGroup {
  key: string;
  client: string;
  session: number;
  /** The client reported the task – else the group is the whole session. */
  reported: boolean;
  /** Every call of the task, newest first (also those a filter hides). */
  calls: McpLogEntry[];
  from: number;
  to: number;
  running: number;
  problems: number;
  /** What it worked on, without catalog and glossary, first used first. */
  targets: { kind: McpLogEntry["kind"]; name: string }[];
}

export const taskKey = (e: McpLogEntry) => `${e.client}|${e.session}|${e.task ?? ""}`;
const running = (e: McpLogEntry) => e.ms === undefined && e.status !== "unfinished";

/** Groups in the order of their latest call, newest first. */
export function groupTasks(entries: McpLogEntry[]): TaskGroup[] {
  const groups = new Map<string, McpLogEntry[]>();
  for (const e of entries) {
    const list = groups.get(taskKey(e));
    if (list) list.push(e);
    else groups.set(taskKey(e), [e]);
  }
  return [...groups.entries()]
    .map(([key, list]) => {
      const calls = list.slice().sort((a, b) => b.time - a.time);
      const oldest = calls[calls.length - 1]!;
      const targets = new Map<string, TaskGroup["targets"][number]>();
      for (const e of calls.slice().reverse()) {
        if (e.target && e.kind !== "catalog" && e.kind !== "batch") targets.set(`${e.kind}:${e.target}`, { kind: e.kind, name: e.target });
      }
      return {
        key,
        client: oldest.client,
        session: oldest.session,
        reported: oldest.task !== undefined,
        calls,
        from: oldest.time,
        to: Math.max(...calls.map((e) => e.time + (e.ms ?? 0))),
        running: calls.filter(running).length,
        problems: calls.filter(isProblem).length,
        targets: [...targets.values()],
      };
    })
    .sort((a, b) => b.calls[0]!.time - a.calls[0]!.time);
}
