import { expect, test } from "@playwright/test";
import type { ConnectionDraft, ModuleDraft } from "../../src/lib/api";
import { copyTeams, moduleForTeam, moduleTeams, setAllTeams, setModuleTeam, unassigned } from "../../src/stores/connections";

// Who gets a module in a team export (ADR 0063, 0078). A mistake here hands a team something it must not have.
const module = (more: Partial<ModuleDraft> = {}) => ({ type: "terminal", scope: "inherit", ownTeams: false, teams: [], unassigned: false, ...more }) as unknown as ModuleDraft;
const connection = (teams: string[], more: Partial<ConnectionDraft> = {}) => ({ scope: "team", teams, modules: [], ...more }) as unknown as ConnectionDraft;

test("unticking the last team leaves the module without a team – never for all teams", () => {
  const d = connection(["finance", "sales"]);
  const m = module();
  expect(moduleTeams(d, m)).toEqual(["finance", "sales"]);
  setModuleTeam(d, m, "finance", false);
  expect(m).toMatchObject({ ownTeams: true, teams: ["sales"], unassigned: false });
  setModuleTeam(d, m, "sales", false);
  expect(m).toMatchObject({ ownTeams: false, teams: [], unassigned: true });
  expect(unassigned(d, m)).toBe(true);
  expect(["finance", "sales"].some((t) => moduleForTeam(d, m, t))).toBe(false);
  // a team the connection gets later does not get it either
  d.teams.push("ops");
  expect(moduleForTeam(d, m, "ops")).toBe(false);
});

test("all teams follows the connection, selected teams do not", () => {
  const d = connection(["finance", "sales"]);
  const [all, selected] = [module({ unassigned: true }), module()];
  setAllTeams(d, all, true);
  setAllTeams(d, selected, false);
  d.teams.push("ops");
  expect([moduleForTeam(d, all, "ops"), moduleForTeam(d, selected, "ops")]).toEqual([true, false]);
  expect(all.unassigned).toBe(false);
});

test("a personal module belongs to no team; Same as copies the choice, not the list", () => {
  const d = connection(["finance"]);
  expect(moduleForTeam(d, module({ scope: "personal" }), "finance")).toBe(false);
  expect(unassigned(d, module({ scope: "personal", unassigned: true }))).toBe(false);
  const [from, to] = [module({ ownTeams: true, teams: ["finance"] }), module({ unassigned: true })];
  copyTeams(from, to);
  from.teams.push("sales");
  expect(to).toMatchObject({ ownTeams: true, teams: ["finance"], unassigned: false });
});
