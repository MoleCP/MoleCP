// Which parts belong to which run_parallel call (ADR 0068) – used by the Activity list and the flow view. Batch numbers
// start again at b1 with every MCP session, and an assistant keeps its session number over an app restart (the relay
// reconnects, ADR 0069): "session + batch" can name several batches (2026-12-22: one batch without its calls, another
// one "16/12 done"). A part belongs to the latest call of that name that started before it.
import type { McpLogEntry } from "./api";

export const isPart = (e: McpLogEntry) => !!e.batch && e.part !== undefined;
const keyOf = (e: McpLogEntry) => `${e.session}:${e.batch ?? ""}`;

export interface Batches {
  /** The run_parallel call's id → its parts by number (an entry for every call, also without parts) */
  parts: Map<string, McpLogEntry[]>;
  /** A part's id → its run_parallel call; missing when that call is not among the entries */
  parent: Map<string, McpLogEntry>;
}

export function groupBatches(entries: McpLogEntry[]): Batches {
  const parts = new Map<string, McpLogEntry[]>();
  const parent = new Map<string, McpLogEntry>();
  const calls = new Map<string, McpLogEntry[]>();
  for (const e of entries) {
    if (e.tool !== "run_parallel" || !e.batch || isPart(e)) continue;
    calls.set(keyOf(e), [...(calls.get(keyOf(e)) ?? []), e]);
    parts.set(e.id, []);
  }
  for (const list of calls.values()) list.sort((a, b) => b.time - a.time);
  for (const e of entries) {
    if (!isPart(e)) continue;
    const call = calls.get(keyOf(e))?.find((c) => c.time <= e.time);
    if (!call) continue;
    parent.set(e.id, call);
    parts.get(call.id)?.push(e);
  }
  for (const list of parts.values()) list.sort((a, b) => (a.part ?? 0) - (b.part ?? 0));
  return { parts, parent };
}
