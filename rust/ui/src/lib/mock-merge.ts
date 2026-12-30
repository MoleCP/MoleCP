// Browser mock of duplicate connections and merging (ADR 0086): enough for the hint and the dialog – the real rules are
// `molecp_core::merge`.
import type { ConnectionDraft, DuplicatePair, MergeChoices, MergePreview, MergeRow, MergeSideInfo, ModuleDraft } from "./api";

type State = ConnectionDraft[];
const copy = <T>(x: T): T => JSON.parse(JSON.stringify(x)) as T;
const name = (d: ConnectionDraft) => d.aliasList[0] ?? "";
const place = (d: ConnectionDraft) => [d.host.trim().toLowerCase(), d.port.trim() || "22", d.via, d.cloud].join("|");
const login = (d: ConnectionDraft) => [d.user, d.key, d.auth].join("|");
const thing = (m: ModuleDraft) => [m.type, m.engine, m.target, m.url, m.path].join("|");
const intended = new Set<string>();
const pair = (a: string, b: string) => [a, b].sort().join(" ");
const info = (d: ConnectionDraft): MergeSideInfo => ({
  name: name(d), address: `${d.host}${d.via ? ` via ${d.via}` : ""}`, login: d.user || "your default identity", group: d.group,
  hostKeys: d.hostKey ? [d.hostKey] : [], mount: null, modules: d.modules.length,
});

export function mergeHandlers(current: () => State, store: (s: State) => unknown) {
  function run(a: Record<string, unknown>): { preview: MergePreview; state: State } {
    const state = copy(current());
    const kept = state.find((d) => d.uid === a["keep"]);
    const other = state.find((d) => d.uid === a["other"]);
    if (!kept || !other || kept === other) throw "The connection no longer exists – reload the connections.";
    const choices = a["choices"] as MergeChoices;
    const [k, o] = [info(kept), info(other)];
    const row = (d: ConnectionDraft, m: ModuleDraft, fate: MergeRow["fate"]): MergeRow => ({
      type: m.type, name: m.name, detail: m.target || m.path || m.url, localPort: Number(m.localPort) || null, teams: m.ownTeams ? m.teams : d.teams, personal: m.scope === "personal", fate,
      droppedPort: null, index: null, from: null,
    });
    const rows = kept.modules.map((m) => row(kept, m, "kept"));
    other.modules.forEach((m, index) => {
      const twin = kept.modules.findIndex((x) => thing(x) === thing(m));
      const same = rows[twin];
      if (same) {
        same.fate = "both";
        same.teams = [...new Set([...same.teams, ...other.teams])];
        if (m.localPort && m.localPort !== kept.modules[twin]?.localPort) same.droppedPort = Number(m.localPort);
        return;
      }
      const r = row(other, m, "added");
      if (kept.modules.some((x) => x.type === m.type && x.name === m.name)) {
        const from = m.name || m.type;
        m.name = choices.names[index] ?? `${from}-2`;
        Object.assign(r, { fate: "renamed", name: m.name, from, index });
      }
      kept.modules.push(m);
      rows.push(r);
    });
    const preview: MergePreview = {
      kept: k, other: o, rows,
      addressDiffers: place(kept) !== place(other), loginDiffers: login(kept) !== login(other), groupDiffers: kept.group !== other.group,
      hostKeyDiffers: !!kept.hostKey && !!other.hostKey && kept.hostKey !== other.hostKey, mountDiffers: false,
      becomesTeam: kept.scope !== other.scope, notTaken: [], moves: { favorites: [], databaseLogins: 0, queries: 0 },
      open: { tunnels: 0, mount: false, logins: 0 }, glossaryTerms: 0, problem: null,
    };
    kept.aliasList = [...new Set([...kept.aliasList, ...other.aliasList])].filter(Boolean);
    kept.teams = [...new Set([...kept.teams, ...other.teams])];
    kept.jumpHost ||= other.jumpHost;
    if (choices.address === "other") Object.assign(kept, { host: other.host, port: other.port, via: other.via });
    if (choices.login === "other") Object.assign(kept, { user: other.user, key: other.key, auth: other.auth });
    if (choices.group === "other") kept.group = other.group;
    return { preview, state: state.filter((d) => d !== other) };
  }
  return {
    connections_duplicates: (a: Record<string, unknown>): DuplicatePair[] => {
      const list = a["drafts"] as State;
      return list.flatMap((x, i) =>
        list.slice(i + 1).filter((y) => x.host.trim() && place(x) === place(y)).map((y) => ({ a: x.id, b: y.id, sameLogin: login(x) === login(y), intended: intended.has(pair(x.uid, y.uid)) })),
      );
    },
    connections_duplicate_intended: (a: Record<string, unknown>) => {
      const key = pair(String(a["a"]), String(a["b"]));
      if (a["on"] === true) intended.add(key);
      else intended.delete(key);
    },
    connections_merge_preview: (a: Record<string, unknown>) => run(a).preview,
    connections_merge: (a: Record<string, unknown>) => store(run(a).state),
  };
}
