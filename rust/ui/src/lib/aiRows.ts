// AI access of log and file sources as module rows (ADR 0066): Connect and the menu bar panel show each source like a
// module tunnel; two or more of a kind fold into one row ("Logs" / "Files") whose state is remembered.
import { computed } from "vue";
import type { AiSourceView, ServerView, UiState } from "./api";
import { useSettings } from "../stores/settings";

export interface AiKindRows {
  kind: AiSourceView["kind"];
  sources: AiSourceView[];
  /** Key of the fold state: `<connection>:<kind>`. */
  key: string;
}

/** The AI sources of a connection by kind (logs first), only kinds that exist. */
export function aiKinds(s: ServerView): AiKindRows[] {
  return (["logs", "files"] as const)
    .map((kind) => ({ kind, sources: s.ai.filter((a) => a.kind === kind), key: `${s.id}:${kind}` }))
    .filter((k) => k.sources.length > 0);
}

export interface AiSummary {
  open: number;
  total: number;
  busy: boolean;
  /** Dot of a fold row: all open = green, some = green ring, none = grey. */
  dot: "green" | "ring" | "";
}

export function aiSummary(sources: AiSourceView[]): AiSummary {
  const open = sources.filter((a) => a.state === "on").length;
  const total = sources.length;
  return {
    open,
    total,
    busy: sources.some((a) => a.state === "busy"),
    dot: open === 0 ? "" : open === total ? "green" : "ring",
  };
}

export const aiKindLabel = (kind: AiSourceView["kind"]) => (kind === "logs" ? "Logs" : "Files");
export const aiIcon = (kind: AiSourceView["kind"]) => (kind === "logs" ? "log" : "folder");
export const aiDot = (a: AiSourceView) => ({ off: "", busy: "orange", on: "green" })[a.state];

/** What a source row says about the access (tooltip / second line). */
export function aiStateText(a: AiSourceView): string {
  if (a.state === "busy") return a.message ?? "Logging in…";
  if (a.state === "on") return a.message ?? "AI assistants can read it";
  return "Closed for AI assistants";
}

/** Unfolded fold rows, remembered in the settings (`ui`) across app runs. Fold rows start folded. */
export function useAiFold(key: "connectAiOpen" | "panelAiOpen") {
  const st = useSettings();
  const open = computed(() => new Set<string>((st.ui(key) as UiState[typeof key]) ?? []));
  return {
    isOpen: (k: string) => open.value.has(k),
    toggle(k: string) {
      const next = new Set(open.value);
      if (next.has(k)) next.delete(k);
      else next.add(k);
      st.setUi(key, [...next]);
    },
  };
}

/** Name of a source row: the log module / file module name; the unnamed files module and the mount by their type. */
export function aiSourceLabel(a: AiSourceView): string {
  if (a.kind === "files" && a.module === "files") return "Files";
  if (a.kind === "files" && a.module === "mount") return "Mount files";
  return a.module;
}
