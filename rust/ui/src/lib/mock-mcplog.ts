// Browser mock of the MCP activity log (ADR 0040, the Activity tab): a simulated AI assistant session calls tools
// every few seconds while recording is on, so the live list and the flow view move in `npm run dev`. Neutral names.
import type { McpLogEntry, McpLogState, Settings } from "./api";
import { mockEmit } from "./mock-data";

type Args = Record<string, unknown>;

interface Script {
  client: string;
  session: number;
  tool: string;
  kind: McpLogEntry["kind"];
  target?: string;
  request?: string;
  details?: Record<string, string>;
  status?: McpLogEntry["status"];
  ms: number;
  bytes: number;
  error?: string;
}

const SCRIPT: Script[] = [
  { client: "Claude Code", session: 4711, tool: "find_data", kind: "catalog", request: "cancelled subscriptions per plan", ms: 40, bytes: 1850 },
  { client: "Claude Code", session: 4711, tool: "describe_table", kind: "catalog", target: "shop-db1", request: "shop.subscriptions", ms: 25, bytes: 2210 },
  { client: "Claude Code", session: 4711, tool: "connect_server", kind: "database", target: "shop-db1", details: { approval: "active" }, ms: 120, bytes: 41 },
  {
    client: "Claude Code", session: 4711, tool: "query", kind: "database", target: "shop-db1",
    request: "SELECT plan, COUNT(*) AS cancelled\nFROM shop.subscriptions\nWHERE cancelled_at >= '2026-11-01'\nGROUP BY plan\nORDER BY cancelled DESC",
    details: { database: "shop", user: "report_ro" }, ms: 1400, bytes: 210,
  },
  { client: "Grok Build (Cursor)", session: 5120, tool: "find_files", kind: "files", target: "files:reports-sftp1", request: "churn report november", ms: 60, bytes: 640 },
  { client: "Grok Build (Cursor)", session: 5120, tool: "access_files", kind: "files", target: "files:reports-sftp1", ms: 2600, bytes: 120 },
  { client: "Grok Build (Cursor)", session: 5120, tool: "read_file", kind: "files", target: "files:reports-sftp1", request: "2026/reports_2026-11-20.csv", details: { size: "4102333", sha256: "9f2c1d4e7a0b55e1c3d9a8f6b2e47c1d0a9e8f7b6c5d4e3f2a1b0c9d8e7f6a5b" }, ms: 900, bytes: 2_400_000 },
  { client: "Claude Code", session: 4711, tool: "shop-db1__common__search_docs", kind: "remote", target: "shop-db1 · common", request: '{"query":"refund policy for plus plans"}', details: { tool: "search_docs" }, ms: 1800, bytes: 3400 },
  {
    client: "Grok Build (Cursor)", session: 5120, tool: "query", kind: "database", target: "shop-db1", request: "SELECT status, SUM(amount) FROM shop.payments GROUP BY status",
    details: { database: "shop", user: "report_ro" }, status: "error", error: "ERROR 1054 (42S22) at line 4: Unknown column 'status' in 'field list'", ms: 95, bytes: 260,
  },
  { client: "Claude Code", session: 4711, tool: "query", kind: "database", target: "bi-dwh1", request: "DELETE FROM sales.orders WHERE id = 1", status: "rejected", error: "Rejected: only SELECT, SHOW, DESCRIBE, EXPLAIN and WITH … SELECT are allowed", ms: 15, bytes: 192 },
  { client: "Claude Code", session: 4711, tool: "api_call", kind: "api", target: "billing-api · billing", request: "listInvoices GET /invoices", ms: 310, bytes: 5_200 },
  { client: "Claude Code", session: 4711, tool: "api_call", kind: "api", target: "billing-api/billing", request: "DELETE /customers/{id}", details: { excluded: "team rule DELETE /**" }, status: "excluded", error: "This operation is not available. api_list shows the operations you can use.", ms: 3, bytes: 140 },
  { client: "Grok Build (Cursor)", session: 5120, tool: "connect_server", kind: "database", target: "stats1", details: { approval: "denied" }, status: "denied", error: "The user did not allow connecting stats1.", ms: 4200, bytes: 160 },
  { client: "Claude Desktop", session: 6230, tool: "query", kind: "database", target: "crm-db1", request: "SELECT COUNT(*) FROM crm.tickets WHERE status = 'open'", details: { database: "crm" }, ms: 220, bytes: 312 },
  { client: "Claude Desktop", session: 6230, tool: "list_files", kind: "files", target: "files:partner-sftp1/mount", request: "/upload", ms: 140, bytes: 1_800 },
  { client: "Claude Desktop", session: 6230, tool: "refresh_catalog", kind: "database", target: "crm-db1", ms: 2400, bytes: 180 },
  { client: "Claude Code", session: 4711, tool: "aggregate_logs", kind: "logs", target: "log:web1/access", request: "status = 404 · from 24h · count by remote_addr · top 10", details: { mode: "full", files: "2", transferred: "18432" }, ms: 1800, bytes: 1_100 },
  { client: "Claude Code", session: 4711, tool: "search_logs", kind: "logs", target: "log:web1/access", request: 'path contains "/checkout" · status >= 500 · from 1h · limit 50', details: { mode: "full", files: "1", transferred: "64210" }, ms: 950, bytes: 7_400 },
  {
    client: "Claude Code", session: 4711, tool: "aggregate_logs", kind: "logs", target: "log:web1/access", request: "from 7d · count by status",
    details: { mode: "full", files: "8", transferred: "2140" }, ms: 20_000, bytes: 2_600,
  },
];

const DAY = new Date().toISOString().slice(0, 10);

export function mcpLogHandlers(settings: () => Settings): Record<string, (a: Args) => unknown> {
  let entries: McpLogEntry[] = [];
  let next = 0;
  let step = 0;
  let files: { day: string; bytes: number }[] = [{ day: DAY, bytes: 0 }, { day: "2026-11-26", bytes: 18_400 }];
  const older: McpLogEntry[] = SCRIPT.slice(0, 6).map((s, i) => ({
    id: `9-${i}`, time: Date.parse("2026-11-26T14:00:00") + i * 90_000, client: s.client, session: 3300, tool: s.tool, kind: s.kind,
    target: s.target, request: s.request, details: s.details, status: s.status ?? "ok", error: s.error, ms: s.ms, bytes: s.bytes,
  }));

  // one session of a former build (an AI client kept its MCP process across an app update)
  let outdated: McpLogState["outdatedSessions"] = [{ pid: 4711, client: "Claude", build: null }];
  // live while MCP is on; day files only with "Write log files" (ADR 0040 addendum 2026-11-30)
  const recording = () => settings().mcpEnabled;
  const state = (): McpLogState => ({
    enabled: settings().mcpLogEnabled,
    mcpEnabled: settings().mcpEnabled,
    days: settings().mcpLogDays,
    recent: entries.slice(),
    files: files.filter((f) => f.bytes > 0 || f.day !== DAY),
    folder: "~/Library/Logs/MoleCP",
    outdatedSessions: outdated,
  });

  function call() {
    if (!recording()) return;
    const s = SCRIPT[step++ % SCRIPT.length]!;
    const entry: McpLogEntry = {
      id: `${s.session}-${++next}`, time: Date.now(), client: s.client, session: s.session, tool: s.tool, kind: s.kind,
      target: s.target, request: s.request, details: s.details, status: s.status === "denied" ? "denied" : "running",
    };
    entries = [...entries, entry].slice(-500);
    mockEmit("mcp-log", { entries: [entry] });
    window.setTimeout(() => {
      if (!entries.some((e) => e.id === entry.id && e.ms === undefined)) return; // stopped meanwhile
      const done: McpLogEntry = { ...entry, status: s.status ?? "ok", error: s.error, ms: s.ms, bytes: s.bytes };
      entries = entries.map((e) => (e.id === done.id ? done : e));
      const today = files.find((f) => f.day === DAY);
      if (today && settings().mcpLogEnabled) today.bytes += 320;
      mockEmit("mcp-log", { entries: [done] });
    }, s.ms > 10_000 ? s.ms : Math.min(s.ms, 3500));
  }
  window.setInterval(call, 2800);

  return {
    mcp_log_state: () => state(),
    mcp_sessions_end: () => {
      outdated = [];
      return state();
    },
    mcp_log_day: (a) => {
      const day = String(a.day ?? "");
      const before = typeof a.before === "number" ? a.before : null;
      const list = day === DAY ? entries.filter((e) => e.ms !== undefined) : day === "2026-11-26" ? older : [];
      return list.filter((e) => before === null || e.time < before).sort((x, y) => y.time - x.time).slice(0, Number(a.limit ?? 200));
    },
    mcp_log_delete: () => {
      entries = entries.filter((e) => e.ms === undefined);
      files = [{ day: DAY, bytes: 0 }];
      return state();
    },
    mcp_log_open_folder: () => undefined,
    mcp_log_cancel: (a) => {
      const running = entries.find((e) => e.id === a.call && e.ms === undefined);
      if (!running) return false;
      window.setTimeout(() => {
        const done: McpLogEntry = {
          ...running, status: "cancelled", error: "Cancelled by the user in MoleCP.", ms: Date.now() - running.time, bytes: 64,
          details: { ...running.details, cancelled: "by the user" },
        };
        entries = entries.map((e) => (e.id === done.id ? done : e));
        mockEmit("mcp-log", { entries: [done] });
      }, 400);
      return true;
    },
  };
}
