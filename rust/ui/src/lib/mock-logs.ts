// Browser mock of the log modules (ADR 0062, AI Assistants → Sources → Logs) – neutral demo connections only.
import type { LogCatalog, LogSourceView } from "./api";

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

export const logHandlers: Record<string, (a: Args) => unknown> = {
  log_sources: () => sources,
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
