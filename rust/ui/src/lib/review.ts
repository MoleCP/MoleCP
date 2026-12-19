// Review rules of AI Assistants → Sources (ADR 0034, 0060), shared by the cards (RemoteServerCard, ApiModuleCard) and
// Sources → To Review: what a tool / operation shows as its choice, and what "Confirm" sends. One implementation, so
// both places confirm exactly the same decisions.
import type { ApiAccess, ApiOperationView, RemoteToolView, ToolAccess } from "./api";

/** A new tool the server does not mark (no readOnlyHint) gets no suggestion: the MCP default would be "may write", and
 *  one "Confirm" took that for all 74 tools of a server, none reached the assistant (2026-12-15). The user chooses. */
export const toolOpen = (t: RemoteToolView): boolean => t.state === "new" && t.readOnlyHint === null;

/** The shown choice: the user's pending one, else the decision / suggestion – null while the user must choose. */
export const toolChoice = (t: RemoteToolView, choices: Record<string, ToolAccess>): ToolAccess | null =>
  choices[t.name] ?? (toolOpen(t) ? null : t.access);

/** Tools a "Confirm" sends: own choices, and the suggestions of the server-marked and changed tools – never an open one. */
export function toolDecisions(tools: RemoteToolView[], choices: Record<string, ToolAccess>): { tool: string; access: ToolAccess }[] {
  return tools.flatMap((t) => {
    const access = toolChoice(t, choices);
    return access !== null && (t.state !== "confirmed" || choices[t.name] !== undefined) ? [{ tool: t.name, access }] : [];
  });
}

/** The shown choice of an API operation: the user's pending one, else the decision / proposal. */
export const operationChoice = (o: ApiOperationView, choices: Record<string, ApiAccess>): ApiAccess => choices[o.id] ?? o.choice;

/** Operations a "Confirm" sends: pending ones and own changes – never one the connections file excludes. */
export function operationDecisions(ops: ApiOperationView[], choices: Record<string, ApiAccess>): { operation: string; access: ApiAccess }[] {
  return ops
    .filter((o) => !o.locked && (o.pending || choices[o.id] !== undefined))
    .map((o) => ({ operation: o.id, access: operationChoice(o, choices) }));
}
