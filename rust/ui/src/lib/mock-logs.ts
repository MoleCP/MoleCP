// Browser mock of the log modules (ADR 0062, AI Assistants → Sources → Logs) – neutral demo connections only.
import type { LogCatalog, LogPresetView, LogPreview, LogSourceView, ModuleDraft } from "./api";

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
  log_source_end_access: (a) => Object.assign(find(a), { accessed: false, mode: null }),
  log_source_forget: (a) => Object.assign(find(a), { catalog: null, updated: "" }),
};
