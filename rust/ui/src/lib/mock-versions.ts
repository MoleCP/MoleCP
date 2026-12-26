// Browser mock of Connections → Versions… (ADR 0082): fixed examples plus the states saved in this page load. The
// comparison only looks at names and YAML-like lines – the real one is `molecp_core::versions`.
import type { ConnectionDraft, ConnectionVersion, DiffLine, ModuleDraft, VersionChange, VersionComparison, VersionReason } from "./api";

type State = ConnectionDraft[];
interface Stored {
  id: string;
  time: number;
  reason: VersionReason;
  state: State | null;
}
const copy = (s: State): State => JSON.parse(JSON.stringify(s)) as State;
const name = (d: ConnectionDraft) => d.aliasList[0] ?? "";
const teamLines = (m: ModuleDraft): string[] =>
  m.unassigned ? ["      unassigned: yes"] : m.ownTeams ? ["      teams:", ...m.teams.map((t) => `        - ${t}`)] : [];
const same = (a: ModuleDraft, b: ModuleDraft) => a.type === b.type && a.name === b.name;
const block = (d: ConnectionDraft): string[] => [
  `- id: ${d.uid || "…"}`, `  name: ${name(d)}`, `  group: ${d.group}`, `  host: ${d.host}`, "  modules:",
  ...d.modules.flatMap((m) => [`    - type: ${m.type}`, ...teamLines(m), ...(m.name ? [`      name: ${m.name}`] : []), ...(m.localPort ? [`      local-port: ${m.localPort}`] : [])]),
];

function compare(from: State, to: State, lines: boolean): VersionComparison {
  const changes: VersionChange[] = [];
  const all = (d: ConnectionDraft, state: "added" | "removed"): DiffLine[] => (lines ? block(d).map((text) => ({ state, text })) : []);
  for (const n of to) {
    const o = from.find((x) => name(x) === name(n));
    if (!o) {
      changes.push({ name: name(n), renamedFrom: null, risks: [], state: "added", labels: [], lines: all(n, "added") });
      continue;
    }
    const [a, z] = [block(o), block(n)];
    if (a.join("\n") === z.join("\n")) continue;
    const labels = [...(o.host !== n.host ? ["host"] : []), ...(o.group !== n.group ? ["group"] : [])];
    for (const m of n.modules) if (!o.modules.some((x) => same(x, m))) labels.push(`adds ${m.type} “${m.name}”`);
    for (const m of o.modules) if (!n.modules.some((x) => same(x, m))) labels.push(`removes ${m.type} “${m.name}”`);
    for (const m of n.modules) {
      const former = o.modules.find((x) => same(x, m));
      if (former && teamLines(former).join() !== teamLines(m).join()) labels.push(`changes ${m.type} “${m.name}”`);
    }
    const diff: DiffLine[] = [
      { state: "gap", count: 2 },
      ...a.filter((l) => !z.includes(l)).map((text): DiffLine => ({ state: "removed", text })),
      ...z.filter((l) => !a.includes(l)).map((text): DiffLine => ({ state: "added", text })),
    ];
    changes.push({ name: name(n), renamedFrom: null, risks: [], state: "changed", labels, lines: lines ? diff : [] });
  }
  for (const o of from) if (!to.some((x) => name(x) === name(o))) changes.push({ name: name(o), renamedFrom: null, risks: [], state: "removed", labels: [], lines: all(o, "removed") });
  return { changes, reordered: false };
}

let stored: Stored[] | null = null;
function list(current: State): Stored[] {
  if (stored) return stored;
  const hour = 3600;
  const now = Math.floor(Date.now() / 1000);
  const make = (ago: number, reason: VersionReason, state: State | null): Stored => ({ id: `${(now - ago) * 1000}-${reason}.yaml`, time: now - ago, reason, state });
  const beforeAi = copy(current);
  const server = beforeAi.find((d) => !d.jumpHost && d.host);
  if (server) server.host = `old-${server.host}`;
  const beforeImport = copy(beforeAi).slice(0, -2);
  const beforeEdit = copy(beforeImport);
  const edited = beforeEdit.find((d) => d.modules.length > 1);
  if (edited) edited.modules = edited.modules.slice(0, -1);
  stored = [make(2 * hour, "ai", beforeAi), make(26 * hour, "import", beforeImport), make(75 * hour, "edited", beforeEdit), make(200 * hour, "edited", null)];
  return stored;
}

/** A save in the mock: keeps the state before it. */
export function keepVersion(before: State, reason: VersionReason) {
  const all = list(before);
  const time = Math.max(Math.floor(Date.now() / 1000), (all[0]?.time ?? 0) + 1);
  all.unshift({ id: `${time * 1000}-${reason}.yaml`, time, reason, state: copy(before) });
  all.splice(20);
}

export function versionHandlers(current: () => State, restore: (s: State) => unknown) {
  const find = (id: unknown): State => {
    const state = list(current()).find((v) => v.id === id)?.state;
    if (!state) throw "This version no longer exists – only the newest ones are kept.";
    return state;
  };
  return {
    connections_versions: () => {
      let after: State | null = current();
      const versions = list(current()).map((v): ConnectionVersion => {
        const change = v.state && after ? compare(v.state, after, false) : null;
        after = v.state;
        return {
          id: v.id, time: v.time, reason: v.reason, connections: v.state?.length ?? null, change,
          problem: v.state ? null : "MoleCP cannot read this version: line 14: unexpected indentation.",
        };
      });
      return { versions, keep: 20, folder: "~/Library/Application Support/MoleCP/connection-versions" };
    },
    connections_version_diff: (a: Record<string, unknown>) => compare(current(), find(a["id"]), true),
    connections_version_restore: (a: Record<string, unknown>) => {
      const state = copy(find(a["id"]));
      keepVersion(current(), "restore");
      return restore(state);
    },
  };
}
