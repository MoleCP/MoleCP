// Browser mock of Settings → General → Reset (ADR 0039) – neutral paths only.
import type { ResetPreview, ResetResult } from "./api";

type Args = Record<string, unknown>;

const CACHE: ResetPreview = {
  level: "cache",
  steps: [
    { title: "Data catalogs and file catalogs (incl. AI summaries)", detail: "~/Library/Application Support/MoleCP/catalog – collected again on the next connect / access", bytes: 412_300 },
    { title: "Logs (connections, mounts, MCP activity)", detail: "~/Library/Logs/MoleCP", bytes: 1_840_000 },
    { title: "Leftovers of early builds", detail: "~/Library/Application Support/MoleCP/backup-20261128", bytes: 7_400 },
  ],
  manual: [],
  uninstall: { text: "Then move MoleCP.app to the Trash.", command: null, path: "~/Applications/MoleCP.app" },
};

const ALL: ResetPreview = {
  level: "all",
  steps: [
    { title: "MCP entry in Claude Desktop", detail: "~/Library/Application Support/Claude/claude_desktop_config.json", bytes: 0 },
    { title: "Open at login", detail: "~/Library/LaunchAgents/local.molecp.autostart.plist", bytes: 0 },
    { title: "SSH export", detail: "~/.ssh/conf.d/generated-servers.conf, the Include in ~/.ssh/config (if nothing else is left in conf.d)", bytes: 6_200 },
    { title: "Saved passwords, passphrases and PINs", detail: "Keychain items “MoleCP” (master key of secrets.bin, former item)", bytes: 0 },
    { title: "Connections, glossary and data catalog", detail: "~/Library/Application Support/MoleCP", bytes: 512_000 },
    { title: "Web view data", detail: "~/Library/WebKit/local.molecp, ~/Library/Caches/local.molecp", bytes: 88_000 },
    { title: "Logs", detail: "~/Library/Logs/MoleCP", bytes: 1_840_000 },
    { title: "SSH config of the app, control sockets and terminal scripts", detail: "~/Library/Caches/MoleCP", bytes: 60_000 },
  ],
  manual: [{ title: "Claude Code keeps its own list – remove MoleCP there", command: "claude mcp remove --scope user MoleCP" }],
  uninstall: CACHE.uninstall,
};

export const resetHandlers: Record<string, (a: Args) => unknown> = {
  reset_preview: (a) => (a.level === "all" ? ALL : CACHE),
  reset_run: (a): ResetResult => {
    const preview = a.level === "all" ? ALL : CACHE;
    return { outcomes: preview.steps.map((s) => ({ title: s.title, error: null })), quitting: a.level === "all" };
  },
  reset_quit: () => undefined,
};
