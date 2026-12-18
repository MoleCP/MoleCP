// Monitor (ADR 0058): one icon and one color per state – used by the tab, the editor, the panel line.
import type { IconName } from "../components/ui/Icon.vue";
import type { MonitorState } from "./api";

export interface StateLook {
  title: string;
  icon: IconName;
  /** CSS color */
  color: string;
}

export const STATE_LOOK: Record<MonitorState, StateLook> = {
  blocker: { title: "Blocker", icon: "xOctagon", color: "var(--lvl-blocker)" },
  failure: { title: "Failure", icon: "xCircle", color: "var(--lvl-failure)" },
  warning: { title: "Warning", icon: "warning", color: "var(--lvl-warning)" },
  notice: { title: "Notice", icon: "info", color: "var(--lvl-notice)" },
  ok: { title: "OK", icon: "checkCircle", color: "var(--green)" },
  paused: { title: "Paused", icon: "pause", color: "var(--muted)" },
  waiting: { title: "Waiting for tunnel", icon: "pause", color: "var(--muted)" },
  broken: { title: "Broken", icon: "linkOff", color: "var(--muted)" },
  login: { title: "Login missing", icon: "key", color: "var(--orange)" },
  locked: { title: "Locked", icon: "lock", color: "var(--muted)" },
  pending: { title: "Not checked yet", icon: "ellipsis", color: "var(--muted)" },
};

/** Color of a history bar (`none` = not run). */
export const barColor = (state: string) =>
  state === "none" ? "var(--line-strong)" : (STATE_LOOK[state as MonitorState]?.color ?? "var(--line-strong)");

export const CONDITIONS: { value: string; label: string; needs: "none" | "words" | "codes" | "number"; placeholder?: string; unit?: string }[] = [
  { value: "unreachable", label: "Unreachable / timeout", needs: "none" },
  { value: "text-contains", label: "Text contains", needs: "words", placeholder: "degraded, maintenance" },
  { value: "text-missing", label: "Text missing", needs: "words", placeholder: "\"status\":\"ok\"" },
  { value: "status", label: "HTTP status", needs: "codes", placeholder: "5xx, 404" },
  { value: "slower-than", label: "Slower than", needs: "number", placeholder: "2000", unit: "ms" },
  { value: "redirected", label: "Redirected elsewhere", needs: "none" },
  { value: "cert-expires", label: "Certificate expires in", needs: "number", placeholder: "14", unit: "days" },
  { value: "changed", label: "Page changed", needs: "none" },
];

const sameDay = (a: Date, b: Date) => a.toDateString() === b.toDateString();

/** A message's time: "14:02" today, "yesterday 23:10", else date and time. */
export function seenAt(unix: number, now = new Date()): string {
  const d = new Date(unix * 1000);
  const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  if (sameDay(d, now)) return time;
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  return sameDay(d, yesterday) ? `yesterday ${time}` : `${d.toLocaleDateString()} ${time}`;
}

/** First – last time of a message ("09:12 – 09:42"), one time when it was seen once. */
export function seenSpan(first: number, last: number): string {
  return first === last ? seenAt(first) : `${seenAt(first)} – ${seenAt(last)}`;
}
