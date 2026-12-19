// Browser mock of Monitor (ADR 0058): demo checks of the fictional shop in every state, the editor, test, export and
// import – neutral names only (example.com, 127.0.0.1 tunnels).
import type { CheckDraft, DependencyOption, MonitorCheckView, MonitorFolderView, MonitorImportReview, MonitorLevel, MonitorMessageView, MonitorTestResult, MonitorView } from "./api";
import { mockEmit } from "./mock-data";

type Args = Record<string, unknown>;
const str = (a: Args, k: string) => String(a[k] ?? "");
const now = () => Math.floor(Date.now() / 1000);
const spark = (pattern: string): MonitorCheckView["history"] =>
  [...pattern].map((c) => ({
    state: c === "o" ? "ok" : c === "b" ? "blocker" : c === "f" ? "failure" : c === "w" ? "warning" : c === "n" ? "notice" : "none",
    ms: c === "-" ? null : 120 + ((c.charCodeAt(0) * 37) % 200),
  }));

const base = (v: Partial<MonitorCheckView> & Pick<MonitorCheckView, "id" | "name" | "url" | "state" | "summary">): MonitorCheckView => ({
  dependency: null, matched: [], checkedAt: now() - 40, status: 200, ms: 142, cert: null, history: spark("oooooooooooooooooooo"),
  active: true, notify: true, mcp: "status", interval: 60, mutedUntil: null, checking: false, scriptRendered: false, hasPage: true,
  messages: [], folder: null, showFrom: null,
  ...v,
});

/** Messages like the runner keeps them: the history grouped by level (the current one first), times one interval apart. */
function messagesOf(c: MonitorCheckView): MonitorMessageView[] {
  const levels = c.history.map((h) => h.state).filter((s): s is MonitorLevel => s !== "none");
  if (!levels.length) return [];
  const end = c.checkedAt ?? now();
  const at = (i: number) => end - (levels.length - 1 - i) * c.interval;
  const byLevel = new Map<MonitorLevel, MonitorMessageView>();
  levels.forEach((level, i) => {
    const m = byLevel.get(level);
    const t = at(i);
    if (!m) {
      byLevel.set(level, {
        seq: byLevel.size, level, matched: level === "ok" ? [] : level === c.state ? c.matched : [level === "warning" ? "Slower than 2000 ms (2840 ms)" : "HTTP status 503"],
        count: 1, first: t, last: t, stretches: [[t, t]], status: level === c.state ? c.status : 200, msMin: 90, msMax: 310,
        hasPage: c.hasPage, pageDropped: false, current: false,
      });
      return;
    }
    m.count += 1;
    m.last = t;
    const lastStretch = m.stretches[m.stretches.length - 1];
    if (lastStretch && levels[i - 1] === level) lastStretch[1] = t;
    else m.stretches.push([t, t]);
  });
  const list = [...byLevel.values()].sort((a, b) => b.last - a.last);
  const first = list[0];
  if (first) first.current = true;
  return list;
}

const checks: MonitorCheckView[] = [
  base({ id: "m-checkout", name: "Shop checkout", url: "https://shop.example.com/checkout", state: "blocker", summary: "Unreachable – Failed to connect to shop.example.com port 443: Connection refused", matched: ["Unreachable – Failed to connect to shop.example.com port 443: Connection refused"], status: null, ms: null, history: spark("oooooooooooooooobbbb"), mcp: "content", hasPage: true }),
  base({ id: "m-billing", name: "Billing status", url: "http://127.0.0.1:{port}/status", dependency: "shop-prod+grafana", state: "failure", summary: "Text contains “degraded” (200 · 183 ms)", matched: ["Text contains “degraded”"], ms: 183, history: spark("ooooooooooooooooooff"), mcp: "content" }),
  base({ id: "m-partner", name: "Partner portal", url: "https://partner.example.com/", state: "warning", summary: "Redirected to https://partner.example.com/login (200 · 96 ms)", matched: ["Redirected to https://partner.example.com/login"], ms: 96, history: spark("oooooooooooooowwwwww"), cert: { expires: "2027-06-29", days: 203, subject: "CN = partner.example.com", issuer: "CN = Example CA 2" } }),
  base({ id: "m-docs", name: "Docs", url: "https://docs.example.com/", state: "notice", summary: "Certificate expires in 9 days (200 · 77 ms)", matched: ["Certificate expires in 9 days"], ms: 77, notify: false, mcp: "content", history: spark("oooooooooooooooooonn"), cert: { expires: "2026-12-17", days: 9, subject: "CN = docs.example.com", issuer: "CN = Example CA 1" } }),
  base({ id: "m-api", name: "API health", url: "https://api.shop.example.com/health", state: "ok", summary: "200 · 142 ms", cert: { expires: "2027-03-06", days: 88, subject: "CN = api.shop.example.com", issuer: "CN = Example CA 1" } }),
  base({ id: "m-grafana", name: "Grafana home", url: "http://127.0.0.1:{port}/", dependency: "shop-prod+grafana", state: "waiting", summary: "Paused – tunnel shop-prod+grafana is not connected", status: null, ms: null, history: spark("oooooooooo----------"), mcp: "off", interval: 300, hasPage: false }),
  base({ id: "m-status", name: "Status page", url: "https://status.example.com/api/v1", state: "login", summary: "Login missing – enter the value in the check", status: null, ms: null, history: spark("--------------------"), mcp: "off", interval: 900, hasPage: false }),
  base({ id: "m-reports", name: "Old reports", url: "http://127.0.0.1:{port}/reports", dependency: "reports1+web", state: "broken", summary: "Dependency reports1+web no longer exists", status: null, ms: null, history: spark("--------------------"), mcp: "off", hasPage: false }),
  base({ id: "m-wiki", name: "Wiki", url: "https://wiki.example.com/", state: "paused", summary: "Paused", active: false, mcp: "off" }),
];
// Folders (ADR 0058 addendum 2026-12-19): production collapsed by default in the panel, public pages as one line,
// internal tools hidden there; "Docs" shows itself from notice on (its own choice), "Uptime probe" has no folder
const folders: MonitorFolderView[] = [
  { id: "f-prod", name: "Production", showFrom: "warning", panel: "dropdown", counts: true, history: true, color: true, notify: "checks" },
  { id: "f-public", name: "Public pages", showFrom: "failure", panel: "line", counts: true, history: true, color: true, notify: "bundled" },
  { id: "f-internal", name: "Internal tools", showFrom: "blocker", panel: "hidden", counts: true, history: false, color: false, notify: "off" },
];
const inFolder: Record<string, [string, MonitorCheckView["showFrom"]]> = {
  "m-checkout": ["f-prod", null], "m-billing": ["f-prod", null], "m-api": ["f-prod", null],
  "m-partner": ["f-public", null], "m-docs": ["f-public", "notice"], "m-status": ["f-public", null],
  "m-grafana": ["f-internal", null], "m-reports": ["f-internal", null], "m-wiki": ["f-internal", null],
};
checks.forEach((c) => {
  const f = inFolder[c.id];
  if (f) [c.folder, c.showFrom] = f;
});
checks.push(base({ id: "m-uptime", name: "Uptime probe", url: "https://example.com/", state: "ok", summary: "200 · 64 ms", ms: 64, mcp: "off" }));

// Billing also went slow for a while before it failed – one more distinct message
const billing = checks.find((c) => c.id === "m-billing");
if (billing) billing.history = spark("ooowwwooooooooooooff");
checks.forEach((c) => (c.messages = messagesOf(c)));

const pages: Record<string, string> = {
  "m-billing": "Billing service\nStatus: degraded\nInvoice export delayed (queue 4,812)\nPayments: operational\nLast update 14:02",
  "m-partner": "Partner portal\nSign in\nE-mail\nPassword\nForgot your password?",
  "m-docs": "Shop documentation\nGetting started\nPlans: basic, plus, pro\nAPI reference",
  "m-api": "{\n  \"status\": \"ok\",\n  \"version\": \"4.2.1\"\n}",
  "m-checkout": "",
  "m-wiki": "Team wiki\nStart page",
};

// a copy, like the JSON the real event carries (a shared array mutated in place would not re-render)
const view = (): MonitorView => ({ enabled: true, loadError: null, folders: folders.map((f) => ({ ...f })), checks: checks.map((c) => ({ ...c })) });
const emit = () => mockEmit("monitor", view());

const draftOf = (c: MonitorCheckView): CheckDraft => ({
  id: c.id, name: c.name, url: c.url,
  dependency: c.dependency ? { connection: "uuid-shop-prod", module: c.dependency.split("+")[1] ?? "", label: c.dependency } : null,
  interval: c.interval, timeout: 10, active: c.active,
  auth: { kind: c.id === "m-status" ? "bearer" : c.id === "m-billing" ? "basic" : "none", user: c.id === "m-billing" ? "monitor" : "", tokenUrl: "", clientId: "", scope: "", keyIn: "", keyName: "", region: "", service: "", mtls: false },
  rules: [
    { level: "blocker", when: "unreachable", value: "" },
    ...(c.id === "m-billing" ? [{ level: "failure" as const, when: "text-contains", value: "degraded, service unavailable" }, { level: "failure" as const, when: "status", value: "5xx" }] : []),
    { level: "warning", when: "slower-than", value: "2000" },
    { level: "notice", when: "cert-expires", value: "14" },
  ],
  notify: { enabled: c.notify, from: "failure", after: 2, recovery: true },
  mcp: c.mcp,
  folder: c.folder,
  showFrom: c.showFrom,
  secretSaved: c.id === "m-billing",
});

const dependencies: DependencyOption[] = [
  { connection: "uuid-shop-prod", module: "grafana", label: "shop-prod+grafana", kind: "forward", port: 48300, group: "shop" },
  { connection: "uuid-shop-prod", module: "mysql", label: "shop-prod+mysql", kind: "database", port: 33238, group: "shop" },
  { connection: "uuid-shop-stage", module: "grafana", label: "shop-stage+grafana", kind: "forward", port: 48301, group: "shop" },
  { connection: "uuid-shop-stage", module: "admin", label: "shop-stage+admin", kind: "forward", port: 48310, group: "shop" },
  { connection: "uuid-finance", module: "reports", label: "finance-reports1+reports", kind: "forward", port: 48320, group: "finance" },
  { connection: "uuid-finance", module: "postgres", label: "finance-reports1+postgres", kind: "database", port: 48432, group: "finance" },
  { connection: "uuid-sales", module: "crm", label: "sales-crm1+crm", kind: "forward", port: 48330, group: "sales" },
  { connection: "uuid-mcp", module: "common", label: "dev-mcp+common", kind: "mcp", port: 48980, group: "dev" },
];

let pendingImport: MonitorImportReview | null = null;

export const monitorHandlers: Record<string, (a: Args) => unknown> = {
  monitor_state: () => view(),
  monitor_draft: (a) => {
    const id = a["id"] as string | null;
    if (!id) {
      return { id: "", name: "", url: "https://", dependency: null, interval: 60, timeout: 10, active: true, auth: { kind: "none", user: "", tokenUrl: "", clientId: "", scope: "", keyIn: "", keyName: "", region: "", service: "", mtls: false }, rules: [{ level: "blocker", when: "unreachable", value: "" }], notify: { enabled: true, from: "failure", after: 2, recovery: true }, mcp: "off", folder: null, showFrom: null, secretSaved: false } satisfies CheckDraft;
    }
    const c = checks.find((x) => x.id === id);
    if (!c) throw "The check no longer exists";
    return draftOf(c);
  },
  monitor_dependencies: () => dependencies,
  monitor_save: (a) => {
    const d = a["draft"] as CheckDraft;
    if (!d.name.trim()) throw "A check needs a name";
    if (!/^https?:\/\/[^\s/]+/.test(d.url)) throw `${d.name}: only http:// and https:// URLs are checked`;
    if (d.url.includes("{port}") && !d.dependency) throw `${d.name}: {port} needs a module the check depends on`;
    const existing = checks.find((c) => c.id === d.id);
    const id = existing?.id ?? `m-${Date.now()}`;
    const next = base({ id, name: d.name, url: d.url, dependency: d.dependency?.label ?? null, state: d.active ? "pending" : "paused", summary: d.active ? "Not checked yet" : "Paused", checkedAt: null, status: null, ms: null, history: [], active: d.active, notify: d.notify.enabled, mcp: d.mcp, interval: d.interval, hasPage: false, folder: d.folder, showFrom: d.showFrom });
    if (existing) checks.splice(checks.indexOf(existing), 1, next);
    else checks.push(next);
    emit();
    setTimeout(() => {
      Object.assign(next, { state: "ok", summary: "200 · 131 ms", checkedAt: now(), status: 200, ms: 131, history: spark("o"), hasPage: true });
      next.messages = messagesOf(next);
      pages[id] = "Demo page text";
      emit();
    }, 900);
    return id;
  },
  monitor_test: (a): MonitorTestResult => {
    const d = a["draft"] as CheckDraft;
    if (!/^https?:\/\/[^\s/]+/.test(d.url)) return { state: "error", summary: "only http:// and https:// URLs are checked", matched: [] };
    if (d.url.includes("degraded") || d.name.toLowerCase().includes("billing")) return { state: "failure", summary: "Text contains “degraded” (200 · 183 ms)", matched: ["Text contains “degraded”"] };
    return { state: "ok", summary: "200 · 118 ms", matched: [] };
  },
  monitor_delete: (a) => {
    const i = checks.findIndex((c) => c.id === str(a, "id"));
    if (i >= 0) checks.splice(i, 1);
    emit();
  },
  monitor_order: (a) => {
    const ids = a["ids"] as string[];
    const sorted = ids.map((id) => checks.find((c) => c.id === id)).filter((c): c is MonitorCheckView => !!c);
    if (sorted.length === checks.length) checks.splice(0, checks.length, ...sorted);
    emit();
  },
  monitor_set_active: (a) => {
    const c = checks.find((x) => x.id === str(a, "id"));
    if (c) Object.assign(c, a["active"] ? { active: true, state: "pending", summary: "Not checked yet" } : { active: false, state: "paused", summary: "Paused" });
    emit();
  },
  monitor_set_notify: (a) => {
    const c = checks.find((x) => x.id === str(a, "id"));
    if (c) c.notify = Boolean(a["enabled"]);
    emit();
  },
  monitor_set_mcp: (a) => {
    const c = checks.find((x) => x.id === str(a, "id"));
    if (c) c.mcp = str(a, "access") as MonitorCheckView["mcp"];
    emit();
  },
  monitor_mute: (a) => {
    const c = checks.find((x) => x.id === str(a, "id"));
    const minutes = a["minutes"] as number | null;
    if (c) c.mutedUntil = minutes ? now() + minutes * 60 : null;
    emit();
  },
  monitor_check_now: (a) => {
    const id = a["id"] as string | null;
    const list = checks.filter((c) => (id ? c.id === id : c.active));
    list.forEach((c) => (c.checking = true));
    emit();
    setTimeout(() => {
      list.forEach((c) => {
        Object.assign(c, { checking: false, checkedAt: now() });
        // the same result again: the current message counts up, nothing new is kept
        const m = c.messages.find((x) => x.current);
        const run = m?.stretches[m.stretches.length - 1];
        if (m && run) {
          m.count += 1;
          m.last = now();
          run[1] = now();
        }
      });
      emit();
    }, 700);
  },
  monitor_message_text: (a) => {
    const c = checks.find((x) => x.id === str(a, "id"));
    const m = c?.messages.find((x) => x.seq === Number(a["seq"]));
    if (!c || !m || !m.hasPage) return null;
    return m.current ? (pages[c.id] ?? null) : m.level === "ok" ? "All systems operational" : "Status: degraded performance";
  },
  monitor_open_page: (a) => {
    const c = checks.find((x) => x.id === str(a, "id"));
    if (!c) throw "The check no longer exists";
    if (c.dependency && c.state === "waiting") throw `Connect ${c.dependency} first – the page is reached through its tunnel.`;
    if (c.state === "broken") throw `The module ${c.dependency} no longer exists – choose another dependency (Edit).`;
  },
  monitor_export: (a) => ((a["ids"] as string[]).length ? "~/Downloads/monitors.yaml" : null),
  monitor_import_pick: () => {
    pendingImport = {
      fileName: "monitors_team.yaml",
      items: [
        { id: "m-billing", name: "Billing status", change: "changed", hosts: ["127.0.0.1"], needsLogin: true, broken: false, folder: "Production" },
        { id: "i-cdn", name: "CDN assets", change: "new", hosts: ["cdn.example.com"], needsLogin: false, broken: false, folder: "Production" },
        { id: "i-crm", name: "CRM login page", change: "new", hosts: ["127.0.0.1"], needsLogin: true, broken: true, folder: "Sales" },
        { id: "m-api", name: "API health", change: "same", hosts: ["api.shop.example.com"], needsLogin: false, broken: false, folder: null },
      ],
    };
    return pendingImport;
  },
  monitor_import_apply: (a) => {
    const ids = a["ids"] as string[];
    for (const item of pendingImport?.items ?? []) {
      if (!ids.includes(item.id) || item.change !== "new") continue;
      let folder = folders.find((f) => f.name.toLowerCase() === (item.folder ?? "").toLowerCase()) ?? null;
      if (item.folder && !folder) {
        folder = { id: `f-${Date.now()}`, name: item.folder, showFrom: "warning", panel: "dropdown", counts: true, history: true, color: true, notify: "checks" };
        folders.push(folder);
      }
      checks.push(base({ id: item.id, name: item.name, url: `https://${item.hosts[0]}/`, state: item.broken ? "broken" : "paused", summary: item.broken ? "Dependency sales-crm1+crm no longer exists" : "Paused", active: false, mcp: "off", hasPage: false, history: [], folder: folder?.id ?? null }));
    }
    pendingImport = null;
    emit();
    return ids.length;
  },
  monitor_folder_save: (a) => {
    const f = a["folder"] as MonitorFolderView;
    const name = f.name.trim();
    if (!name) throw "A folder needs a name";
    if (folders.some((o) => o.id !== f.id && o.name.toLowerCase() === name.toLowerCase())) throw `The folder name “${name}” is used twice`;
    const existing = folders.find((o) => o.id === f.id);
    const id = existing?.id ?? `f-${Date.now()}`;
    const next = { ...f, id, name };
    if (existing) folders.splice(folders.indexOf(existing), 1, next);
    else folders.push(next);
    emit();
    return id;
  },
  monitor_folder_delete: (a) => {
    const id = str(a, "id");
    const i = folders.findIndex((f) => f.id === id);
    if (i >= 0) folders.splice(i, 1);
    checks.forEach((c) => {
      if (c.folder === id) c.folder = null;
    });
    emit();
  },
  monitor_folder_order: (a) => {
    const sorted = (a["ids"] as string[]).map((id) => folders.find((f) => f.id === id)).filter((f): f is MonitorFolderView => !!f);
    if (sorted.length === folders.length) folders.splice(0, folders.length, ...sorted);
    emit();
  },
  monitor_move: (a) => {
    const ids = a["ids"] as string[];
    const folder = a["folder"] as string | null;
    const moving = checks.filter((c) => ids.includes(c.id));
    const rest = checks.filter((c) => !ids.includes(c.id));
    moving.forEach((c) => (c.folder = folder));
    let at = rest.length;
    for (let i = rest.length - 1; i >= 0; i--) {
      if (rest[i]?.folder === folder) {
        at = i + 1;
        break;
      }
    }
    rest.splice(at, 0, ...moving);
    checks.splice(0, checks.length, ...rest);
    emit();
  },
  monitor_folder_set_active: (a) => {
    for (const c of checks.filter((x) => x.folder === str(a, "id"))) monitorHandlers["monitor_set_active"]?.({ id: c.id, active: a["active"] });
  },
  monitor_folder_mute: (a) => {
    for (const c of checks.filter((x) => x.folder === str(a, "id"))) monitorHandlers["monitor_mute"]?.({ id: c.id, minutes: a["minutes"] });
  },
  monitor_folder_check_now: (a) => {
    for (const c of checks.filter((x) => x.folder === str(a, "id") && x.active)) monitorHandlers["monitor_check_now"]?.({ id: c.id });
  },
};
