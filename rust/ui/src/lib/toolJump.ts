// "Open in <tool>" on a value of an MCP answer (ADR 0075): which other tool of the server takes this value. Guessed from
// names – the column `id` of `search_tickets` fits `ticket_id` of `get_ticket`; the user's own choice comes first and is
// remembered (names only, never values). Only tools confirmed for read, and nothing runs by itself.
import type { McpTool } from "./api-data";

export interface ToolTarget {
  tool: string;
  field: string;
}

/** Choices kept in the settings. */
const REMEMBER_AT_MOST = 200;
const VERBS = new Set(["get", "list", "search", "find", "query", "show", "all", "by", "lookup", "read", "fetch", "details", "detail", "info"]);
/** Columns that identify a row – other names (status, type) appear in many tools without meaning the same thing. */
const IDENTIFIES = /(^|_)(id|key|uuid|number|no|code|email|login|username|slug)$/;

const words = (name: string) =>
  name
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter(Boolean);
const singular = (word: string) => (word.endsWith("ies") ? `${word.slice(0, -3)}y` : /[^s]s$/.test(word) ? word.slice(0, -1) : word);
/** What a tool is about: `search_tickets` → ticket */
const nouns = (tool: string) => words(tool).filter((w) => !VERBS.has(w)).map(singular);

function fields(tools: McpTool[], source: string): ToolTarget[] {
  return tools
    .filter((t) => t.runnable && t.name !== source)
    .flatMap((t) => t.fields.filter((f) => f.kind === "text" || f.kind === "integer" || f.kind === "number").map((f) => ({ tool: t.name, field: f.name })));
}

function score(source: string, column: string, target: ToolTarget, required: boolean): number {
  const from = words(column).join("_");
  const to = words(target.field).join("_");
  if (!IDENTIFIES.test(from)) return 0;
  const about = nouns(source);
  const bare = !from.includes("_");
  let points = 0;
  // `id` alone means the thing the source lists: ticket_id, or `id` of a tool about tickets
  if (bare && about.some((n) => to === `${n}_${from}`)) points = 4;
  else if (from === to && (!["id", "key", "number", "no", "code"].includes(from) || nouns(target.tool).some((n) => about.includes(n)))) points = 3;
  else if (!bare && to === from.slice(from.lastIndexOf("_") + 1) && nouns(target.tool).includes(singular(from.slice(0, from.lastIndexOf("_"))))) points = 3;
  return points && required ? points + 1 : points;
}

/** The best fitting tools for a value of `column` in the answer of `source`, best first. */
export function suggestTargets(tools: McpTool[], source: string, column: string, remembered: ToolTarget | null, atMost = 3): ToolTarget[] {
  const required = new Set(tools.flatMap((t) => t.fields.filter((f) => f.required).map((f) => `${t.name}|${f.name}`)));
  const rated = fields(tools, source)
    .map((target) => ({ target, points: same(target, remembered) ? 100 : score(source, column, target, required.has(`${target.tool}|${target.field}`)) }))
    .filter((r) => r.points > 0)
    .sort((a, b) => b.points - a.points);
  const found: ToolTarget[] = [];
  // one line per tool
  for (const { target } of rated) if (!found.some((f) => f.tool === target.tool)) found.push(target);
  return found.slice(0, atMost);
}

/** Every argument a value can go into – for "Open in Another Tool…". */
export const allTargets = fields;

const same = (a: ToolTarget, b: ToolTarget | null) => !!b && a.tool === b.tool && a.field === b.field;

export const jumpKey = (serverId: string, source: string, column: string) => `${serverId}|${source}|${column}`;

export function parseTarget(text: unknown): ToolTarget | null {
  if (typeof text !== "string") return null;
  const bar = text.indexOf("|");
  return bar > 0 ? { tool: text.slice(0, bar), field: text.slice(bar + 1) } : null;
}

/** The choices with this one last; the oldest go first. */
export function withChoice(all: Record<string, string> | undefined, key: string, target: ToolTarget): Record<string, string> {
  const entries = Object.entries(all ?? {}).filter(([k]) => k !== key);
  return Object.fromEntries([...entries.slice(1 - REMEMBER_AT_MOST), [key, `${target.tool}|${target.field}`]]);
}
