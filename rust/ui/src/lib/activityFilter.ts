// Quick filters of the Activity page (ADR 0087). The live list is filtered here; a day file is filtered in Rust over
// the whole day (`molecp_catalog::mcp_log::Filter` – the same rules, keep both in step).
import type { IconName } from "../components/ui/Icon.vue";
import type { McpLogEntry } from "./api";

export type Chip = "problems" | "running" | "writes" | "changes";

/** Not OK, denied and rejected ones too – what the red badge counts. A call the user stopped is none. */
export const isProblem = (e: McpLogEntry) => e.status !== "running" && e.status !== "ok" && e.status !== "cancelled";

export const CHIPS: { id: Chip; label: string; icon: IconName; tip: string; matches: (e: McpLogEntry) => boolean }[] = [
  { id: "problems", label: "Problems", icon: "warning", tip: "Failed, denied, rejected and excluded calls", matches: isProblem },
  { id: "running", label: "Running", icon: "pulse", tip: "Calls that are not finished", matches: (e) => e.ms === undefined && e.status !== "unfinished" },
  { id: "writes", label: "Writes", icon: "pencil", tip: "Write calls you were asked about", matches: (e) => e.details?.write !== undefined },
  { id: "changes", label: "Changes", icon: "gear", tip: "Proposed configuration changes and their undo", matches: (e) => e.kind === "config" && e.tool !== "read_config" },
];

/** Tools of the user's own entries, and the detail that names the assistant's call they belong to (`mcp_log.rs`). */
const UNDO = "undo_change";
const REDO = "apply_again";
const OF_CALL = "of call";

/** An entry the user made on this page (undo of a change) – no assistant's call. */
export const byUser = (e: McpLogEntry) => e.session === 0 && (e.tool === UNDO || e.tool === REDO);

/** Ids of the changes that are undone now: the latest undo / apply again of each call counts. */
export function undoneCalls(entries: McpLogEntry[]): Set<string> {
  const out = new Set<string>();
  for (const e of entries.filter(byUser).sort((a, b) => a.time - b.time)) {
    const call = e.details?.[OF_CALL];
    if (!call) continue;
    if (e.tool === UNDO) out.add(call);
    else out.delete(call);
  }
  return out;
}
