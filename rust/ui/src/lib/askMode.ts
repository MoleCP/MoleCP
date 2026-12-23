// How often AI assistants ask before they use a connection (ADR 0076) – the same words and icons in the request dialog,
// AI Assistants → Access, the setup and the menu bar panel. The tray menu uses `AskMode::title` in Rust.
import type { IconName } from "../components/ui/Icon.vue";
import type { AiGrantView, AskMode } from "./api";

export interface AskModeText {
  mode: AskMode;
  icon: IconName;
  title: string;
  /** Behind "AI:" in the panel. */
  short: string;
  detail: string;
}

export const ASK_MODES: AskModeText[] = [
  {
    mode: "once",
    icon: "askOnce",
    title: "Ask once",
    short: "ask once",
    detail: "Once connected, assistants may use it without asking again until it is disconnected.",
  },
  {
    mode: "task",
    icon: "askTask",
    title: "Ask for every task",
    short: "ask for every task",
    detail: "After each of your messages, assistants ask again before they use a connection. Tunnels stay connected.",
  },
  {
    mode: "close",
    icon: "askClose",
    title: "Ask for every task, then disconnect",
    short: "ask, then disconnect",
    detail:
      "Same, and tunnels an assistant opened are closed when the task ends. Tunnels that were already open stay open. " +
      "With a security key, reconnecting needs a touch each time.",
  },
];

/** The choices of the dialog. `timed`: this assistant does not report the end of a task. */
export function dialogModes(timed: boolean): { mode: AskMode; title: string }[] {
  const every = { once: "Ask once", task: "Ask every 30 minutes", close: "Ask every 30 minutes, then disconnect" };
  return ASK_MODES.map((m) => ({ mode: m.mode, title: timed ? every[m.mode] : m.title }));
}

/** What the choice means, under the select of the dialog. */
export function dialogHint(mode: AskMode, timed: boolean, client: string): string {
  if (mode === "once") return "No further questions until disconnected.";
  const again = timed
    ? `${client} does not tell MoleCP when a task ends, so it asks again after 30 minutes.`
    : `${client} asks again after your next message.`;
  const then = timed ? "Tunnels opened now are closed then." : "Tunnels opened now are closed when the task ends.";
  return `${again} ${mode === "close" ? then : "Tunnels stay connected."}`;
}

const clock = (unix: number) => new Date(unix * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

/** "Claude Code · closes after this task" */
export function grantText(g: AiGrantView): string {
  if (g.until !== null) return `${g.client} · ${g.closes ? "closes at" : "until"} ${clock(g.until)}`;
  return `${g.client} · ${g.closes ? "closes after this task" : "this task"}`;
}

/** "blocked today, 14:12" / "blocked 12 Dec" */
export function blockedText(unix: number): string {
  const d = new Date(unix * 1000);
  if (d.toDateString() === new Date().toDateString()) return `blocked today, ${clock(unix)}`;
  const year = d.getFullYear() === new Date().getFullYear() ? undefined : "numeric";
  return `blocked ${d.toLocaleDateString("en-GB", { day: "numeric", month: "short", year })}`;
}
