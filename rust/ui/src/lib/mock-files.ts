// Browser mock of the file sources (ADR 0037, AI Assistants → Sources → File Sources) – fake folders of the demo connections and a
// local folder, neutral names only.
import type { FileEntryView, FileSourceView, FileSourcesView } from "./api";
import { mockEmit } from "./mock-data";
import { phraseQuery } from "./search";

type Args = Record<string, unknown>;
const str = (a: Args, k: string) => String(a[k] ?? "");

const now = new Date("2026-11-27T09:12:00Z").toISOString();
const sources: FileSourceView[] = [
  { id: "files:reports-sftp1", title: "reports-sftp1 · files", kind: "sftp", connection: "reports-sftp1", ai: "auto", connect: true, start: "/mnt/reports", accessed: false, since: null, busy: null, updated: now, root: "/mnt/reports", entries: 5, files: 4, hashed: 2, summaries: 1, limit: null, hidden: false, summaryPolicy: null, maxAgeHours: null, maxFileSizeMb: null },
  { id: "files:partner-sftp1/mount", title: "partner-sftp1 · mount", kind: "sftp", connection: "partner-sftp1", ai: "named", connect: true, start: "/upload", accessed: false, since: null, busy: null, updated: "", root: "", entries: 0, files: 0, hashed: 0, summaries: 0, limit: null, hidden: false, summaryPolicy: null, maxAgeHours: null, maxFileSizeMb: null },
  { id: "files:legacy-reports1", title: "legacy-reports1 · files", kind: "scp", connection: "legacy-reports1", ai: "auto", connect: true, start: "", accessed: false, since: null, busy: null, updated: "", root: "", entries: 0, files: 0, hashed: 0, summaries: 0, limit: null, hidden: false, summaryPolicy: null, maxAgeHours: null, maxFileSizeMb: null },
];
const local = (): FileSourceView[] => [
  {
    id: "local:team-drive/shared", title: "team-drive · shared", kind: "local", connection: "", ai: "auto", connect: true,
    start: "/Users/demo/Library/CloudStorage/Dropbox/Team", accessed: accessed.has("local:team-drive/shared"),
    since: accessed.has("local:team-drive/shared") ? now : null, busy: null, updated: now, root: "/Users/demo/Library/CloudStorage/Dropbox/Team",
    entries: 3, files: 3, hashed: 1, summaries: 0, limit: null, hidden: false, summaryPolicy: "never", maxAgeHours: 72, maxFileSizeMb: 25,
  },
];
const accessed = new Set<string>();

const entries: Record<string, FileEntryView[]> = {
  "files:reports-sftp1": [
    { path: "2026", kind: "dir", size: null, modified: now, sha256: null, summaryState: "none", summary: null, summaryBy: null, summaryWritten: null },
    { path: "2026/reports_2026-11-20.csv", kind: "file", size: 4_102_333, modified: now, sha256: "9f2c1d4e7a…", summaryState: "current", summary: "Daily revenue per shop and plan (basic, plus, pro) for November 2026 – 14 columns, one row per shop and day.", summaryBy: "Claude Code", summaryWritten: now },
    { path: "archive", kind: "dir", size: null, modified: now, sha256: null, summaryState: "none", summary: null, summaryBy: null, summaryWritten: null },
    { path: "archive/2025-q4.csv", kind: "file", size: 812_004, modified: now, sha256: "1b7e…", summaryState: "none", summary: null, summaryBy: null, summaryWritten: null },
    { path: "README.md", kind: "file", size: 2_481, modified: now, sha256: null, summaryState: "none", summary: null, summaryBy: null, summaryWritten: null },
  ],
};

function view(): FileSourcesView {
  return {
    sources: [...sources.map((s) => ({ ...s, accessed: accessed.has(s.id), since: accessed.has(s.id) ? now : null })), ...local()],
  };
}

function changed(): FileSourcesView {
  mockEmit("files-changed", {});
  return view();
}

export const fileHandlers: Record<string, (a: Args) => unknown> = {
  file_sources: () => view(),
  file_source_access: (a) => {
    accessed.add(str(a, "id"));
    changed();
    return "Access granted. Metadata from 2026-11-27 09:12 UTC (5 entries) – not older than 24 h, so it was kept.";
  },
  file_source_end_access: (a) => {
    accessed.delete(str(a, "id"));
    return changed();
  },
  file_source_refresh: (a) => {
    accessed.add(str(a, "id"));
    changed();
    return a["checksums"] ? "5 entries, 4 files with a checksum" : "5 entries, 2 files with a checksum";
  },
  file_source_clear: (a) => {
    const s = sources.find((x) => x.id === str(a, "id"));
    if (s) Object.assign(s, { updated: "", entries: 0, files: 0, hashed: 0, summaries: 0 });
    delete entries[str(a, "id")];
    return changed();
  },
  file_source_clear_summaries: (a) => {
    const s = sources.find((x) => x.id === str(a, "id"));
    if (s) s.summaries = 0;
    for (const e of entries[str(a, "id")] ?? []) Object.assign(e, { summary: null, summaryState: "none", summaryBy: null, summaryWritten: null });
    return changed();
  },
  file_source_entries: (a) => {
    const query = phraseQuery(str(a, "filter"));
    return (entries[str(a, "id")] ?? []).filter((e) => (!a["summaries"] || e.summary) && query.matches(e.path));
  },
  catalog_clear_all: () => {
    for (const s of sources) Object.assign(s, { updated: "", entries: 0, files: 0, hashed: 0, summaries: 0 });
    changed();
    return null;
  },
};
