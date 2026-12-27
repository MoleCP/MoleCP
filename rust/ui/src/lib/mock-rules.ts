// Browser mock of the data rules (ADR 0083): the shop database with team and own rules and a column that moved to
// another table. What a rule covers is a rough twin of `molecp_core::data_rule` for the examples only.
import type { DataRulesPending, DataRulesView, WaitingColumn } from "./api";
import { schemaOf } from "./mock-data";

interface State {
  team: string[];
  own: string[];
  pending: DataRulesPending[];
}
const states: Record<string, State> = {
  "shop-db1": { team: ["*.*.email", "finance.payments"], own: [], pending: [] },
  "shop-db1/mongodb": { team: ["*.*.email"], own: [], pending: [] },
  "shop-db1/elasticsearch": { team: ["*->email"], own: [], pending: [] },
  "shop-db1/redis": { team: ["session:*", "user:*->password"], own: [], pending: [] },
  "bi-dwh1": {
    team: ["dwh.customers.phone"],
    own: [],
    pending: [
      {
        database: null,
        lost: ["dwh.customers.phone"],
        waiting: [
          { name: "dwh.contacts.phone_number", kind: "varchar(40)", similar: true },
          { name: "dwh.contacts.customer_id", kind: "int(10)", similar: false },
          { name: "dwh.orders.channel", kind: "varchar(20)", similar: false },
        ],
        unmatched: [],
        lastSeen: 1795000000,
        revision: "r1",
      },
    ],
  },
};
const stateOf = (id: string) => (states[id] ??= { team: [], own: [], pending: [] });
const PERSONAL = /mail|phone|birth|iban|address|street/i;

function covers(rule: string, table: string, column?: string): boolean {
  if (/^db\d+\./.test(table)) {
    const [key, field] = rule.split("->");
    return (key === "*" || key === table.replace(/^db\d+\./, "")) && field === column?.toLowerCase();
  }
  if (table.startsWith("indices.")) {
    const [index, field] = rule.toLowerCase().split("->");
    if (index !== "*" && index !== table.slice(8).toLowerCase()) return false;
    return column === undefined ? field === undefined : `.${column.toLowerCase()}.`.includes(`.${field}.`);
  }
  const [s, t, c] = rule.toLowerCase().split(".");
  const [schema, ...rest] = table.toLowerCase().split(".");
  const name = rest.join(".");
  // a MongoDB collection with a dot in its name
  if (column === undefined && s === schema && `${t}.${c}` === name) return true;
  if (!(s === "*" || s === schema) || !(t === "*" || t === name)) return false;
  return column === undefined ? c === undefined : column.toLowerCase().split(".").includes(c ?? "");
}

function view(id: string): DataRulesView {
  const state = stateOf(id);
  const texts = [...state.team.map((text) => ({ text, team: true })), ...state.own.map((text) => ({ text, team: false }))];
  const schema = schemaOf(id);
  const engine = schema?.engine ?? "mysql";
  const tables = schema?.tables ?? [];
  const excluded: Record<string, number> = {};
  const suggestions: WaitingColumn[] = [];
  for (const t of tables) {
    const whole = texts.findIndex((r) => covers(r.text, t.qualifiedName));
    if (whole >= 0) {
      excluded[t.qualifiedName] = whole;
      continue;
    }
    for (const c of t.columns) {
      const i = texts.findIndex((r) => covers(r.text, t.qualifiedName, c.name));
      const name = `${t.qualifiedName}.${c.name}`;
      if (i >= 0) excluded[name] = i;
      else if (!t.view && PERSONAL.test(c.name)) suggestions.push({ name: engine === "redis" ? `${t.name}->${c.name}` : name, kind: c.type, similar: false });
    }
  }
  return {
    source: id,
    title: id,
    engine,
    reviewNew: false,
    rules: texts.map((r, i) => ({ ...r, column: r.text.includes("->") || r.text.split(".").length > 2, matches: Object.values(excluded).filter((x) => x === i).length })),
    excluded,
    pending: structuredClone(state.pending),
    suggestions,
    problem: null,
  };
}

export const mockRulesWaiting = () => Object.values(states).filter((s) => s.pending.length).length;

type Args = Record<string, unknown>;
export const rulesCommands: Record<string, (args: Args) => unknown> = {
  data_rules: (a) => view(String(a.sourceId)),
  data_rules_waiting: () => Object.keys(states).filter((id) => stateOf(id).pending.length).map(view),
  data_rules_change: (a) => {
    const state = stateOf(String(a.sourceId));
    const key = a.team ? "team" : "own";
    const remove = a.remove as string[];
    state[key] = [...new Set([...state[key].filter((r) => !remove.includes(r)), ...(a.add as string[])])];
    return view(String(a.sourceId));
  },
  data_rules_confirm: (a) => {
    stateOf(String(a.sourceId)).pending = [];
    return view(String(a.sourceId));
  },
  data_rules_discard: (a) => view(String(a.sourceId)),
  data_rules_grants: () => "GRANT SELECT (`id`, `country`) ON `shop`.`customers` TO 'ai_reader'@'%';\n",
};
