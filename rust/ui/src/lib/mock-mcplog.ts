// Browser mock of the MCP activity log (ADR 0040, the Activity tab): a simulated AI assistant session calls tools
// every few seconds while recording is on, so the live list and the flow view move in `npm run dev`. Neutral names.
import { CHIPS } from "./activityFilter";
import type { ActivityChange, ActivityDayFilter, ActivityOverview, McpLogEntry, McpLogState, Settings } from "./api";
import { mockEmit } from "./mock-data";
import { wordsQuery } from "./search";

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
    details: { engine: "mysql", database: "shop", user: "report_ro" }, ms: 1400, bytes: 210,
  },
  { client: "Grok Build (Cursor)", session: 5120, tool: "find_files", kind: "files", target: "files:reports-sftp1", request: "churn report november", ms: 60, bytes: 640 },
  { client: "Grok Build (Cursor)", session: 5120, tool: "access_files", kind: "files", target: "files:reports-sftp1", ms: 2600, bytes: 120 },
  { client: "Grok Build (Cursor)", session: 5120, tool: "read_file", kind: "files", target: "files:reports-sftp1", request: "2026/reports_2026-11-20.csv", details: { size: "4102333", sha256: "9f2c1d4e7a0b55e1c3d9a8f6b2e47c1d0a9e8f7b6c5d4e3f2a1b0c9d8e7f6a5b" }, ms: 900, bytes: 2_400_000 },
  { client: "Claude Code", session: 4711, tool: "shop-db1__common__search_docs", kind: "remote", target: "shop-db1 · common", request: '{"query":"refund policy for plus plans"}', details: { tool: "search_docs" }, ms: 1800, bytes: 3400 },
  {
    client: "Grok Build (Cursor)", session: 5120, tool: "query", kind: "database", target: "shop-db1", request: "SELECT status, SUM(amount) FROM shop.payments GROUP BY status",
    details: { engine: "mysql", database: "shop", user: "report_ro" }, status: "error", error: "ERROR 1054 (42S22) at line 4: Unknown column 'status' in 'field list'", ms: 95, bytes: 260,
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

/** Connection of a target, like the app resolves it. */
const connectionOf = (s: { kind: McpLogEntry["kind"]; target?: string }) =>
  ["database", "files", "logs", "api", "remote"].includes(s.kind) ? s.target?.replace(/^\w+:/, "").split(/[/ ]/)[0] : undefined;

/** Today's earlier calls: two tasks of Claude Code, one of Codex with applied changes, a session without reports. */
function earlier(): McpLogEntry[] {
  const now = Date.now();
  const at = (minutes: number) => now - minutes * 60_000;
  const change = (item: string) => ({ area: "connections", item, before: "x", after: "y" });
  const list: Omit<McpLogEntry, "id">[] = [
    { time: at(58), client: "Claude Code", session: 4711, task: at(59), tool: "find_data", kind: "catalog", request: "cancelled subscriptions by plan", status: "ok", ms: 40, bytes: 1840 },
    { time: at(57), client: "Claude Code", session: 4711, task: at(59), tool: "query", kind: "database", target: "shop-db1", request: "SELECT plan, COUNT(*) FROM shop.subscriptions GROUP BY plan", details: { engine: "mysql", database: "shop" }, status: "ok", ms: 1400, bytes: 210 },
    { time: at(45), client: "Codex", session: 6033, task: at(46), tool: "read_config", kind: "config", target: "Connections · stats1", status: "ok", ms: 12, bytes: 1900 },
    { time: at(44), client: "Codex", session: 6033, task: at(46), tool: "propose_config_change", kind: "config", target: "Connections · stats1", request: "change", details: { change: "change", differences: "port, adds Forward “grafana”", outcome: "applied" }, change: change("stats1"), status: "ok", ms: 14_200, bytes: 210 },
    { time: at(43), client: "Codex", session: 6033, task: at(46), tool: "propose_config_change", kind: "config", target: "Connections · web1", request: "change", details: { change: "change", differences: "host", outcome: "applied" }, change: change("web1"), status: "ok", ms: 9100, bytes: 198 },
    { time: at(42), client: "Codex", session: 6033, task: at(46), tool: "propose_config_change", kind: "config", target: "Monitor · Shop checkout", request: "change", details: { change: "change", differences: "interval", outcome: "applied" }, change: { ...change("shop"), area: "monitor" }, status: "ok", ms: 11_300, bytes: 180 },
    { time: at(20), client: "Claude Desktop", session: 6230, tool: "access_files", kind: "files", target: "files:reports1/logs", details: { approval: "denied", refusal: "session" }, status: "denied", error: "The user refused reports1/logs for this session.", ms: 8100, bytes: 61 },
    { time: at(19), client: "Claude Desktop", session: 6230, tool: "api_call", kind: "api", target: "billing-api · billing", request: "PATCH /invoices/{id}", details: { write: "allowed" }, status: "ok", ms: 390, bytes: 540 },
    { time: at(9), client: "Claude Code", session: 4711, task: at(10), tool: "query", kind: "database", target: "finance-db1", request: "SELECT iban, amount FROM finance.payment_data LIMIT 20", details: { engine: "mysql", excluded: "rule finance.payment_data" }, status: "excluded", error: "Refused: finance.payment_data is not available.", ms: 3, bytes: 96 },
  ];
  return list.map((e, i) => ({ ...e, id: `e-${i}`, connection: connectionOf(e) }));
}

/** An older day: 09:00–17:00, one query repeated 14 times. */
function pastDay(day: string): McpLogEntry[] {
  const [y, m, d] = day.split("-").map(Number);
  const start = new Date(y ?? 0, (m ?? 1) - 1, d ?? 1, 9).getTime();
  const out: McpLogEntry[] = [];
  const add = (time: number, s: Script, n: number) =>
    out.push({ id: `9-${n}`, time, client: s.client, session: s.session, tool: s.tool, kind: s.kind, target: s.target, connection: connectionOf(s), request: s.request, details: s.details, status: s.status ?? "ok", error: s.error, ms: s.ms, bytes: s.bytes });
  for (let i = 0; i < 130; i++) add(start + Math.round((i / 130 + 0.03 * Math.sin(i)) * 8 * 3_600_000), SCRIPT[(i * 7) % SCRIPT.length]!, i);
  for (let i = 0; i < 14; i++) {
    add(start + 5.4 * 3_600_000 + i * 7000, { client: "Codex", session: 3410, tool: "query", kind: "database", target: "finance-db1", request: "SELECT status FROM finance.invoices WHERE id = 8812", details: { engine: "mysql" }, ms: 38 + i, bytes: 74 }, 200 + i);
  }
  return out.sort((a, b) => a.time - b.time);
}

const targetKey = (e: McpLogEntry) => (e.kind === "catalog" ? "catalog:" : `${e.kind}:${e.target ?? ""}`);

/** `mcp_log::Filter` of the app. */
function show(list: McpLogEntry[], f: ActivityDayFilter): McpLogEntry[] {
  const query = wordsQuery(f.text ?? "");
  const chip = CHIPS.find((c) => c.id === f.chip);
  return list.filter(
    (e) =>
      (!chip || chip.matches(e)) &&
      (!f.clients?.length || f.clients.includes(e.client)) &&
      (!f.targets?.length || f.targets.includes(targetKey(e))) &&
      (f.from == null || e.time >= f.from) &&
      (f.to == null || e.time < f.to) &&
      (f.request == null || e.request === f.request) &&
      query.matches(e.tool, e.target, e.request, e.client, e.error, ...Object.values(e.details ?? {})),
  );
}

function overviewOf(list: McpLogEntry[]): ActivityOverview {
  const count = (id: string) => list.filter(CHIPS.find((c) => c.id === id)!.matches).length;
  const problem = CHIPS[0]!.matches;
  const top = (key: (e: McpLogEntry) => string, value: (e: McpLogEntry) => number) => {
    const m = new Map<string, number>();
    for (const e of list) m.set(key(e), (m.get(key(e)) ?? 0) + value(e));
    return [...m].map(([name, n]) => ({ name, count: n })).sort((a, b) => b.count - a.count).slice(0, 5);
  };
  const same = list.filter((e) => e.session === 3410);
  return {
    calls: list.length, problems: count("problems"), writes: count("writes"), changes: count("changes"),
    hours: Array.from({ length: 24 }, (_, h) => {
      const calls = list.filter((e) => new Date(e.time).getHours() === h);
      const problems = calls.filter(problem).length;
      return { ok: calls.length - problems, problems };
    }),
    targets: top(targetKey, () => 1),
    clients: top((e) => e.client, (e) => e.bytes ?? 0),
    slowest: list.slice().sort((a, b) => (b.ms ?? 0) - (a.ms ?? 0)).slice(0, 5),
    repeated: same.length > 9 ? { client: "Codex", tool: "query", target: targetKey(same[0]!), request: same[0]!.request ?? "", count: same.length, spanMs: same[same.length - 1]!.time - same[0]!.time } : null,
  };
}

/** What the applied changes of `earlier()` did; web1 was edited again since. */
const CHANGES: Record<string, ActivityChange> = {
  stats1: {
    area: "connections", kind: "change", connection: "stats1", state: "applied", since: [],
    fields: [{ field: "port", before: "22", after: "2222", state: "changed", words: [] }],
    items: [{ kind: "forward", label: "Forward “grafana”", state: "added", detail: "48300 → 127.0.0.1:3000", fields: [] }],
    lines: [{ state: "same", text: "- name: stats1" }, { state: "removed", text: "  port: 22" }, { state: "added", text: "  port: 2222" }],
  },
  web1: {
    area: "connections", kind: "change", connection: "web1", state: "changed", since: ["host"],
    fields: [{ field: "host", before: "web1.example.com", after: "web1-new.example.com", state: "changed", words: [] }], items: [],
    lines: [{ state: "removed", text: "  host: web1.example.com" }, { state: "added", text: "  host: web1-new.example.com" }],
  },
  shop: {
    area: "monitor", kind: "change", connection: null, state: "fixed", since: [],
    fields: [{ field: "interval", before: "5 min", after: "1 min", state: "changed", words: [] }], items: [],
    lines: [{ state: "removed", text: "  interval: 300" }, { state: "added", text: "  interval: 60" }],
  },
};

const DAY = new Date().toISOString().slice(0, 10);

export function mcpLogHandlers(settings: () => Settings): Record<string, (a: Args) => unknown> {
  let entries: McpLogEntry[] = earlier();
  const task = Date.now(); // the task the simulated calls of Claude Code belong to
  let next = 0;
  let step = 0;
  let files: { day: string; bytes: number }[] = [{ day: DAY, bytes: 0 }, { day: "2026-11-26", bytes: 18_400 }];
  const older = pastDay("2026-11-26");

  // live while MCP is on; day files only with "Write log files" (ADR 0040 addendum 2026-11-30)
  const recording = () => settings().mcpEnabled;
  const state = (): McpLogState => ({
    enabled: settings().mcpLogEnabled,
    mcpEnabled: settings().mcpEnabled,
    days: settings().mcpLogDays,
    recent: entries.slice(),
    files: files.filter((f) => f.bytes > 0 || f.day !== DAY),
    folder: "~/Library/Logs/MoleCP",
  });

  function call() {
    if (!recording()) return;
    const s = SCRIPT[step++ % SCRIPT.length]!;
    const entry: McpLogEntry = {
      id: `${s.session}-${++next}`, time: Date.now(), client: s.client, session: s.session, tool: s.tool, kind: s.kind,
      task: s.session === 6230 ? undefined : task, connection: connectionOf(s),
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

  // a run_parallel batch (ADR 0068): six log searches, at most 4 at once – parts 5 and 6 wait for a free place
  const BATCH: { target: string; wait: number; run: number; status?: McpLogEntry["status"]; error?: string; bytes: number }[] = [
    { target: "web1/access", wait: 0, run: 5300, bytes: 12_044 },
    { target: "web2/access", wait: 0, run: 14_800, bytes: 210 },
    { target: "web3/access", wait: 0, run: 9600, bytes: 35_100 },
    { target: "api1/nginx", wait: 0, run: 2100, status: "error", error: "Permission denied – the login needs read access to the log (e.g. the group adm); MoleCP never uses sudo", bytes: 230 },
    { target: "shop1/access", wait: 2100, run: 8000, bytes: 205 },
    { target: "shop2/access", wait: 5300, run: 16_000, bytes: 310 },
  ];
  let batchNo = 0;
  function batch() {
    if (!recording()) return;
    const session = 4711;
    const id = `b${++batchNo}`;
    const t0 = Date.now();
    const parent: McpLogEntry = {
      id: `${session}-${++next}`, time: t0, client: "Claude Code", session, task, tool: "run_parallel", kind: "batch",
      request: `search_logs × ${BATCH.length}`, details: { calls: String(BATCH.length) }, status: "running", batch: id,
    };
    const parts: McpLogEntry[] = BATCH.map((b, i) => ({
      id: `${session}-${++next}`, time: t0 + 5, client: "Claude Code", session, task, tool: "search_logs", kind: "logs", target: b.target, connection: b.target.split("/")[0],
      request: 'text "203.0.113.7" · from "7d"', details: { mode: "full" }, status: "running", batch: id, part: i + 1,
    }));
    entries = [...entries, parent, ...parts].slice(-500);
    mockEmit("mcp-log", { entries: [parent, ...parts] });
    const finish = (e: McpLogEntry, done: Partial<McpLogEntry>) => {
      const next = { ...e, ...done };
      entries = entries.map((x) => (x.id === next.id ? next : x));
      mockEmit("mcp-log", { entries: [next] });
    };
    BATCH.forEach((b, i) => {
      window.setTimeout(() => finish(parts[i]!, { status: b.status ?? "ok", error: b.error, ms: b.wait + b.run, bytes: b.bytes, waitedMs: b.wait || undefined }), b.wait + b.run);
    });
    // the batch call answers after its wait (here 20 s) with the finished parts; the last one is collected later
    window.setTimeout(() => finish(parent, { status: "ok", ms: 20_000, bytes: 48_211 }), 20_000);
  }
  window.setTimeout(batch, 1500);
  window.setInterval(batch, 45_000);

  return {
    mcp_log_state: () => state(),
    mcp_log_day: (a) => {
      const day = String(a.day ?? "");
      const before = typeof a.before === "number" ? a.before : null;
      const list = day === DAY ? entries.filter((e) => e.ms !== undefined) : day === "2026-11-26" ? older : [];
      return show(list, (a.filter ?? {}) as ActivityDayFilter).filter((e) => before === null || e.time < before).sort((x, y) => y.time - x.time).slice(0, Number(a.limit ?? 200));
    },
    mcp_log_overview: (a) => overviewOf(a.day === DAY ? entries.filter((e) => e.ms !== undefined) : older),
    mcp_log_change: (a) => CHANGES[entries.find((e) => e.id === a.id)?.change?.item ?? ""],
    mcp_log_undo: (a) => {
      const entry = entries.find((e) => e.id === a.id)!;
      const item = entry.change!.item;
      CHANGES[item] = { ...CHANGES[item]!, state: a.again ? "applied" : "undone" };
      const own: McpLogEntry = {
        id: `0-${++next}`, time: Date.now(), client: "You", session: 0, tool: a.again ? "apply_again" : "undo_change", kind: "config",
        target: entry.target, details: { "of call": entry.id }, status: "ok", ms: 0,
      };
      entries = [...entries, own];
      mockEmit("mcp-log", { entries: [own] });
      return CHANGES[item];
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
