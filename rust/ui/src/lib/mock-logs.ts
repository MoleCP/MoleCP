// Browser mock of the log modules (ADR 0062, AI Assistants → Sources → Logs) – neutral demo connections only.
import type { LogCatalog, LogDataState, LogLivePoll, LogLiveRow, LogPresetView, LogPreview, LogRunArgs, LogRunView, LogSourceView, ModuleDraft } from "./api";
import type { DataServer } from "./api-data";

type Args = Record<string, unknown>;
const str = (a: Args, k: string) => String(a[k] ?? "");

const updated = "2026-12-12T08:40:00Z";
const accessCatalog: LogCatalog = {
  format: "pattern",
  fields: [
    { name: "remote_addr", kind: "ip", percent: 100 },
    { name: "time", kind: "time", percent: 100 },
    { name: "method", kind: "text", percent: 100 },
    { name: "path", kind: "text", percent: 100 },
    { name: "status", kind: "number", percent: 100 },
    { name: "bytes", kind: "number", percent: 98 },
    { name: "referer", kind: "text", percent: 100 },
    { name: "user_agent", kind: "text", percent: 100 },
  ],
  timeField: "time",
  timeLayout: "%d/%b/%Y:%H:%M:%S %z",
  files: [
    { path: "/var/log/nginx/access.log.2.gz", size: 4_812_330, compressed: true, first: null, last: null },
    { path: "/var/log/nginx/access.log.1", size: 31_402_118, compressed: false, first: null, last: null },
    { path: "/var/log/nginx/access.log", size: 12_004_771, compressed: false, first: 1_797_033_600_000, last: 1_797_064_800_000 },
  ],
  mode: "full",
  sampledLines: 400,
  parsedPercent: 100,
  updated: 1_797_064_800,
};
const auditCatalog: LogCatalog = {
  format: "json",
  fields: [
    { name: "audit_record.timestamp", kind: "time", percent: 100 },
    { name: "audit_record.name", kind: "text", percent: 100 },
    { name: "audit_record.user", kind: "text", percent: 100 },
    { name: "audit_record.host", kind: "text", percent: 96 },
    { name: "audit_record.ip", kind: "ip", percent: 96 },
    { name: "audit_record.db", kind: "text", percent: 71 },
    { name: "audit_record.status", kind: "number", percent: 100 },
    { name: "audit_record.sqltext", kind: "text", percent: 64 },
  ],
  timeField: "audit_record.timestamp",
  timeLayout: null,
  files: [{ path: "/var/lib/mysql/audit.log", size: 88_120_400, compressed: false, first: 1_796_980_000_000, last: 1_797_064_700_000 }],
  mode: "reduced",
  sampledLines: 400,
  parsedPercent: 100,
  updated: 1_797_064_000,
};

const base = { connect: true, accessed: false, mode: null, maxTransferMb: 200, maxSeconds: 300, maxRows: 200, maskIps: false } as const;
const sources: LogSourceView[] = [
  { ...base, id: "log:web1/access", title: "web1 · access", connection: "web1", module: "access", format: "pattern", path: "/var/log/nginx/access.log", table: "", ai: "auto", updated, catalog: accessCatalog },
  { ...base, id: "log:web1/errors", title: "web1 · errors", connection: "web1", module: "errors", format: "pattern", path: "/var/log/nginx/error.log", table: "", ai: "named", updated: "", catalog: null },
  { ...base, id: "log:db1/audit", title: "db1 · audit", connection: "db1", module: "audit", format: "json", path: "/var/lib/mysql/audit.log", table: "", ai: "auto", maskIps: true, maxTransferMb: 500, updated, catalog: auditCatalog },
  { ...base, id: "log:db1/slow", title: "db1 · slow", connection: "db1", module: "slow", format: "table", path: "", table: "mysql/slow_log", ai: "auto", updated: "", catalog: null },
];

const find = (a: Args) => {
  const s = sources.find((x) => x.id === str(a, "id"));
  if (!s) throw new Error("Unknown log source");
  return s;
};

const COMBINED = '{remote_addr} - {remote_user} [{time_local:%d/%b/%Y:%H:%M:%S %z}] "{request}" {status} {body_bytes_sent} {http_referer:quoted} {http_user_agent:quoted}';
const preset = (p: Partial<LogPresetView> & Pick<LogPresetView, "id" | "label" | "format">): LogPresetView => ({
  pattern: "", columns: "", delimiter: "comma", timeField: "", table: "", path: "", note: "", ...p,
});
// a few of molecp_logs::presets::PRESETS – the real list comes from Rust
const presets: LogPresetView[] = [
  preset({ id: "combined", label: "Web access log – Combined Log Format (nginx, Apache)", format: "pattern", pattern: COMBINED, timeField: "time_local", path: "/var/log/nginx/access.log" }),
  preset({ id: "nginx-error", label: "nginx error log", format: "pattern", pattern: "{time:%Y/%m/%d %H:%M:%S} [{level}] {pid}#{tid}: {message}", timeField: "time", path: "/var/log/nginx/error.log" }),
  preset({ id: "json", label: "JSON lines (any service)", format: "json", note: "One JSON object per line – nested keys become dotted fields (audit_record.user)." }),
  preset({ id: "logfmt", label: "logfmt (key=value)", format: "logfmt" }),
  preset({ id: "syslog", label: "syslog (RFC 3164)", format: "pattern", pattern: "{time:%b %e %H:%M:%S} {host} {program}: {message}", timeField: "time", path: "/var/log/syslog" }),
  preset({ id: "csv", label: "csv", format: "csv", note: "Without columns the first line is the header." }),
  preset({ id: "text", label: "Plain text", format: "text", note: "Each line is one field “line”; a leading time is recognized." }),
  preset({ id: "mysql-slow", label: "MySQL slow query log (table)", format: "table", table: "mysql.slow_log", timeField: "start_time", note: "log_output = TABLE" }),
];

const previewLines = [
  '192.0.2.10 - - [12/Dec/2026:08:39:58 +0000] "GET /shop/plans HTTP/1.1" 200 5120 "-" "Mozilla/5.0"',
  '198.51.100.7 - - [12/Dec/2026:08:39:59 +0000] "GET /wp-login.php HTTP/1.1" 404 162 "-" "scanner/1.0"',
  '192.0.2.44 - - [12/Dec/2026:08:40:00 +0000] "POST /api/cart HTTP/1.1" 201 88 "https://shop.example.com/" "Mozilla/5.0"',
];
function preview(m: ModuleDraft): LogPreview {
  const read = m.logs.format === "pattern" && m.logs.pattern.includes("{remote_addr}");
  return {
    mode: "full",
    timeField: read ? "time_local" : null,
    parsedPercent: read ? 100 : 0,
    fields: read ? accessCatalog.fields : [],
    lines: previewLines.map((line) => {
      const p = /^(\S+) - (\S+) \[([^\]]+)\] "([^"]*)" (\d+) (\d+) "([^"]*)" "([^"]*)"$/.exec(line);
      return {
        line,
        fields: read && p ? { remote_addr: p[1], remote_user: null, time_local: p[3], request: p[4], status: Number(p[5]), body_bytes_sent: Number(p[6]), http_referer: p[7] === "-" ? "" : p[7], http_user_agent: p[8] } : null,
        time: read && p ? "2026-12-12T08:40:00Z" : null,
      };
    }),
  };
}

/** Log sources in the Data tab's server list (files only; connected = the Data tab's own session). */
const dataOpen = new Set<string>();
export function mockLogServers(): DataServer[] {
  return sources
    .filter((s) => s.format !== "table")
    .map((s) => ({ id: s.id, server: s.connection, title: s.title, kind: "log" as const, engine: null, tunnel: dataOpen.has(s.id) ? { state: "connected" as const } : { state: "disconnected" as const, blocker: null } }));
}
const dataState = (a: Args): LogDataState => {
  const s = find(a);
  return { connected: dataOpen.has(s.id), mode: dataOpen.has(s.id) ? (s.catalog?.mode === "reduced" ? "reduced" : "full") : null, source: s };
};
const ADDRS = ["192.0.2.10", "198.51.100.7", "192.0.2.44", "203.0.113.9", "198.51.100.23"];
const PATHS = ["/shop/plans", "/wp-login.php", "/api/cart", "/shop/plans/pro", "/.env", "/api/orders"];
function accessRows(n: number) {
  const base = Date.parse("2026-12-12T08:40:00Z");
  return Array.from({ length: n }, (_, i) => {
    const path = PATHS[(i * 7) % PATHS.length] ?? "/";
    const status = path === "/wp-login.php" || path === "/.env" ? 404 : i % 11 === 0 ? 500 : 200;
    return {
      t: base - i * 37_000,
      r: { remote_addr: ADDRS[(i * 3) % ADDRS.length], remote_user: null, time_local: "", request: `GET ${path} HTTP/1.1`, status, body_bytes_sent: 120 + ((i * 97) % 5000), http_referer: "", http_user_agent: status === 404 ? "scanner/1.0" : "Mozilla/5.0" } as Record<string, unknown>,
    };
  });
}
function run(kind: string, args: LogRunArgs): LogRunView {
  let rows = accessRows(1800);
  for (const c of args.conditions ?? []) rows = rows.filter((r) => (c.op === "!=" ? r.r[c.field] !== c.value : c.op === "contains" ? String(r.r[c.field] ?? "").includes(String(c.value)) : r.r[c.field] === c.value));
  if (args.text) rows = rows.filter((r) => JSON.stringify(r.r).includes(args.text ?? ""));
  const outcome = { scanned: 48_102, parsed: 48_102, unparsed: 0, matched: rows.length, first: rows.at(-1)?.t ?? null, last: rows[0]?.t ?? null, rows: [] as LogRunView["outcome"]["rows"], groups: [] as LogRunView["outcome"]["groups"], other: 0, capped: false, samples: [] };
  if (kind === "search") outcome.rows = rows.slice(0, args.limit ?? 500);
  else {
    const counts = new Map<string, { k: unknown[]; n: number }>();
    for (const r of rows) {
      const k = (args.group_by ?? []).map((f) => r.r[f] ?? null);
      const key = JSON.stringify(k);
      const g = counts.get(key) ?? { k, n: 0 };
      g.n++;
      counts.set(key, g);
    }
    const all = [...counts.values()].sort((a, b) => b.n - a.n).map((g) => ({ ...g, v: g.n }));
    outcome.groups = all.slice(0, args.top ?? 20);
    outcome.other = all.slice(args.top ?? 20).reduce((sum, g) => sum + g.n, 0);
  }
  return { mode: "full", files: ["/var/log/nginx/access.log", "/var/log/nginx/access.log.1"], transferred: kind === "search" ? 186_000 : 2_300, limitsReached: [], partial: false, columns: kind === "search" ? ["remote_addr", "remote_user", "request", "status", "body_bytes_sent", "http_referer", "http_user_agent"] : [], outcome };
}

// live view: a few new lines per second while "running" (sequence numbers count every matching line)
interface MockLive { started: number; interval: number; made: number; rows: LogLiveRow[]; args: LogRunArgs; running: boolean; note: string | null }
const live = new Map<string, MockLive>();
function liveRows(l: MockLive) {
  const due = Math.floor(((Date.now() - l.started) / 1000) * 3) + 40;
  while (l.made < due) {
    const i = l.made++;
    const path = PATHS[(i * 5) % PATHS.length] ?? "/";
    const status = path === "/.env" || path === "/wp-login.php" ? 404 : i % 13 === 0 ? 502 : 200;
    const r: Record<string, unknown> = { remote_addr: ADDRS[(i * 3) % ADDRS.length], remote_user: null, request: `GET ${path} HTTP/1.1`, status, body_bytes_sent: 120 + ((i * 97) % 5000), http_user_agent: status === 404 ? "scanner/1.0" : "Mozilla/5.0" };
    const ok = (l.args.conditions ?? []).every((c) => (c.op === "!=" ? r[c.field] !== c.value : c.op === "contains" ? String(r[c.field] ?? "").includes(String(c.value)) : r[c.field] === c.value)) && (!l.args.text || JSON.stringify(r).includes(l.args.text));
    if (ok) l.rows.push({ seq: (l.rows.at(-1)?.seq ?? 0) + 1, t: Date.now() - 1500 + (i % 3) * 400, r });
  }
  if (l.rows.length > 5000) l.rows.splice(0, l.rows.length - 5000);
}
function livePoll(id: string, after: number): LogLivePoll | null {
  const l = live.get(id);
  if (!l) return null;
  if (l.running) liveRows(l);
  const rows = l.rows.filter((r) => r.seq > after).slice(-1000);
  return { running: l.running, error: null, note: l.note, rows, last: l.rows.at(-1)?.seq ?? 0, gap: false, lines: l.made, matched: l.rows.at(-1)?.seq ?? 0, unparsed: 0, transferred: l.made * 180, skipped: 0, rotations: 0, mode: "full", interval: l.interval, file: "/var/log/nginx/access.log" };
}

export const logHandlers: Record<string, (a: Args) => unknown> = {
  log_sources: () => sources,
  log_presets: () => presets,
  log_preview: (a) => {
    const m = a["module"] as ModuleDraft;
    if (!str(a, "connection")) throw new Error("Save the connection first – the preview logs in with it");
    return preview(m);
  },
  log_source_refresh: (a) => {
    const s = find(a);
    if (s.format === "table") throw new Error("This log is a database table – it is read with SQL");
    s.accessed = true;
    s.mode = s.catalog?.mode === "reduced" ? "reduced" : "full";
    s.catalog ??= { ...accessCatalog, format: s.format, files: [{ path: s.path, size: 2_400_118, compressed: false, first: null, last: null }], mode: s.mode };
    s.updated = new Date().toISOString();
    return s;
  },
  log_detect: () => [
    { path: "/var/log/nginx/access.log", size: 12_004_771, modified: 1_797_064_800, preset: "combined", label: "Web access log – Combined Log Format (nginx, Apache)", percent: 100, error: null, rotated: 13 },
    { path: "/var/log/nginx/error.log", size: 220_118, modified: 1_797_063_000, preset: "nginx-error", label: "nginx error log", percent: 100, error: null, rotated: 13 },
    { path: "/var/log/nginx/shop.access.log", size: 3_880_100, modified: 1_797_062_000, preset: "combined", label: "Web access log – Combined Log Format (nginx, Apache)", percent: 100, error: null, rotated: 6 },
    { path: "/var/log/syslog", size: 6_400_000, modified: 1_797_064_700, preset: "syslog", label: "syslog (RFC 3164)", percent: 96, error: null, rotated: 4 },
    { path: "/var/log/auth.log", size: 88_100, modified: 1_797_064_000, preset: null, label: null, percent: 0, error: "Permission denied – the login may need the group adm", rotated: 0 },
    { path: "/var/log/app/events.json", size: 4_880_002, modified: 1_797_060_000, preset: "json", label: "JSON lines (any service)", percent: 100, error: null, rotated: 0 },
    { path: "/var/log/app/worker.log", size: 140_200, modified: 1_797_050_000, preset: null, label: null, percent: 0, error: null, rotated: 2 },
  ],
  log_setup_end: () => undefined,
  log_data_state: (a) => dataState(a),
  log_data_open: (a) => {
    dataOpen.add(find(a).id);
    return dataState(a);
  },
  log_data_refresh: (a) => {
    const s = find(a);
    if (s.format === "table") throw new Error("A log table has no field list here – open its database module");
    dataOpen.add(s.id);
    s.catalog ??= { ...accessCatalog, format: s.format, files: [{ path: s.path, size: 2_400_118, compressed: false, first: null, last: null }], mode: "full" };
    s.catalog.updated = Math.floor(Date.now() / 1000);
    s.updated = new Date().toISOString();
    return dataState(a);
  },
  log_data_close: (a) => {
    dataOpen.delete(find(a).id);
    live.delete(find(a).id);
    return dataState(a);
  },
  log_data_run: (a) => {
    dataOpen.add(find(a).id);
    return run(str(a, "kind"), (a["args"] ?? {}) as LogRunArgs);
  },
  log_live_start: (a) => {
    const s = find(a);
    if (!dataOpen.has(s.id)) throw new Error("Connect first");
    const args = (a["args"] ?? {}) as LogRunArgs;
    live.set(s.id, { started: Date.now(), interval: args.interval ?? 2, made: 0, rows: [], args, running: true, note: null });
    return livePoll(s.id, 0);
  },
  log_live_poll: (a) => livePoll(find(a).id, Number(a["after"] ?? 0)),
  log_live_stop: (a) => {
    const l = live.get(find(a).id);
    if (l) Object.assign(l, { running: false, note: "Stopped" });
  },
  log_source_end_access: (a) => Object.assign(find(a), { accessed: false, mode: null }),
  log_source_forget: (a) => Object.assign(find(a), { catalog: null, updated: "" }),
};
