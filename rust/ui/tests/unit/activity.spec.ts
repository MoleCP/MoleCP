import { expect, test } from "@playwright/test";
import type { McpLogEntry } from "../../src/lib/api";
import { CHIPS, undoneCalls, type Chip } from "../../src/lib/activityFilter";
import { reasonOf } from "../../src/lib/activityReason";
import { groupTasks } from "../../src/lib/activityTasks";
import { ruleSuggestions } from "../../src/lib/ruleSuggestions";

const call = (id: string, time: number, more: Partial<McpLogEntry> = {}): McpLogEntry => ({
  id, time, client: "Claude Code", session: 7, tool: "query", kind: "database", target: "db1", status: "ok", ms: 10, ...more,
});

test("quick filters: a stopped call is no problem, a denied one is", () => {
  const ids = (chip: Chip, list: McpLogEntry[]) => list.filter(CHIPS.find((c) => c.id === chip)!.matches).map((e) => e.id);
  const list = [
    call("ok", 1), call("err", 2, { status: "error" }), call("no", 3, { status: "denied" }), call("stop", 4, { status: "cancelled" }),
    call("run", 5, { status: "running", ms: undefined }), call("write", 6, { details: { write: "allowed" } }),
    call("read", 7, { kind: "config", tool: "read_config" }), call("change", 8, { kind: "config", tool: "propose_config_change" }),
  ];
  expect(ids("problems", list)).toEqual(["err", "no"]);
  expect(ids("running", list)).toEqual(["run"]);
  expect(ids("writes", list)).toEqual(["write"]);
  expect(ids("changes", list)).toEqual(["change"]);
});

test("tasks: grouped as reported, calls without a report by session, newest group first", () => {
  const groups = groupTasks([
    call("a", 100, { task: 90 }), call("b", 200, { task: 90, status: "error", target: "db2" }), call("c", 300, { task: 290, ms: undefined, status: "running" }),
    call("d", 250, { client: "Claude Desktop", session: 8 }), call("e", 9_000_000, { client: "Claude Desktop", session: 8, kind: "catalog", target: "db1" }),
  ]);
  expect(groups.map((g) => g.calls.map((c) => c.id))).toEqual([["e", "d"], ["c"], ["b", "a"]]);
  expect(groups.map((g) => g.reported)).toEqual([false, true, true]);
  expect(groups[2]).toMatchObject({ problems: 1, running: 0, from: 100, to: 210, targets: [{ name: "db1" }, { name: "db2" }] });
  expect(groups[0]!.targets.map((t) => t.name)).toEqual(["db1"]);
});

test("undo: the latest of undo and apply again counts", () => {
  const own = (id: string, time: number, tool: string, of: string) => call(id, time, { session: 0, client: "You", kind: "config", tool, details: { "of call": of } });
  expect([...undoneCalls([own("2", 2, "apply_again", "x"), own("1", 1, "undo_change", "x"), own("3", 3, "undo_change", "y")])]).toEqual(["y"]);
  // an assistant cannot mark a call as undone
  expect(undoneCalls([call("1", 1, { tool: "undo_change", details: { "of call": "x" } })]).size).toBe(0);
});

test("rule suggestions come from FROM and JOIN only", () => {
  const sql = "SELECT 'from secret.x', a -- from other.y\nFROM `shop`.`orders` o JOIN customers c ON 1=1 JOIN shop.orders p";
  expect(ruleSuggestions(sql, "mysql", "shop")).toEqual(["shop.orders", "shop.customers"]);
  expect(ruleSuggestions("select * from users", "postgresql", "app")).toEqual(["public.users"]);
  expect(ruleSuggestions('select * from "app"."sales"."plan data"', "postgresql", undefined)).toEqual(["sales.plan data"]);
  expect(ruleSuggestions("select * from users", "mysql", undefined)).toEqual([]);
  expect(ruleSuggestions("select 1", "mysql", "shop")).toEqual([]);
});

test("the reason names what the user decided", () => {
  const title = (e: Partial<McpLogEntry>) => reasonOf(call("x", 1, e))?.title ?? null;
  expect(title({})).toBeNull();
  expect(reasonOf(call("x", 1, { status: "denied", details: { refusal: "session" } }))?.action).toBe("askAgain");
  expect(title({ status: "denied", details: { write: "denied" } })).toContain("write call");
  expect(title({ status: "denied", kind: "config", details: { outcome: "expired" } })).toBe("No answer");
  expect(title({ status: "rejected" })).toContain("read-only");
});
