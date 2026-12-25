import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

// Teams (ADR 0078) on shop-app1, which two teams share: billing is finance's, grafana sales', reporting has no team yet.
const matrix = (page: Page) => page.getByRole("table").filter({ hasText: "Connection / module" });
/** A module of shop-app1 – other connections have modules of the same name. */
const rowOf = (page: Page, name: string) => matrix(page).getByRole("rowgroup").filter({ hasText: "shop-app1" }).getByRole("row").filter({ hasText: name });

async function openMatrix(page: Page) {
  await page.goto("/#/?tab=connections");
  await page.getByRole("button", { name: /^Teams…/ }).click();
  await expect(matrix(page)).toBeVisible();
}

test("matrix: assigning a module takes it out of “Without team”, Done saves it", async ({ page }) => {
  await openMatrix(page);
  await page.getByRole("button", { name: /^Without team/ }).click();
  const reporting = rowOf(page, "reporting");
  await expect(matrix(page).getByRole("row").filter({ hasText: "No team yet" })).toHaveCount(1);
  await reporting.getByRole("button", { name: /for finance$/ }).click();
  // the row stays while it is edited, only its mark goes
  await expect(reporting.getByRole("button", { name: /for finance$/ })).toHaveAttribute("aria-pressed", "true");
  await expect(reporting.getByRole("button", { name: /for sales$/ })).toHaveAttribute("aria-pressed", "false");
  await expect(reporting).not.toContainText("No team yet");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(matrix(page)).toBeHidden();
  await expect(page.getByRole("button", { name: "Save", exact: true })).toBeDisabled();
  await page.getByRole("button", { name: /^Teams…/ }).click();
  await expect(rowOf(page, "reporting").getByRole("button", { name: /for finance$/ })).toHaveAttribute("aria-pressed", "true");
});

test("matrix: without its last team a module is for nobody, not for everyone", async ({ page }) => {
  await openMatrix(page);
  const billing = rowOf(page, "billing");
  await billing.getByRole("button", { name: /for finance$/ }).click();
  await expect(billing).toContainText("No team yet");
  await expect(billing.getByRole("button", { name: /for all teams$/ })).toHaveAttribute("aria-pressed", "false");
  await expect(billing.getByRole("button", { name: /for sales$/ })).toHaveAttribute("aria-pressed", "false");
});

test("matrix: at least one, at most four teams side by side", async ({ page }) => {
  await openMatrix(page);
  const columns = page.getByRole("checkbox", { name: /^Show .* as a column$/ });
  const all = await columns.count();
  expect(all).toBeGreaterThan(1);
  expect(await page.getByRole("checkbox", { name: /^Show .* as a column$/, checked: true }).count()).toBe(Math.min(4, all));
  await page.getByRole("button", { name: "sales", exact: true }).click();
  const last = page.getByRole("checkbox", { name: "Show sales as a column" });
  await expect(last).toBeChecked();
  await expect(last).toBeDisabled();
  await expect(matrix(page).getByRole("columnheader", { name: "finance" })).toHaveCount(0);
});

test("matrix: a team is renamed everywhere, a taken name is refused", async ({ page }) => {
  await openMatrix(page);
  const rename = async (name: string) => {
    await page.getByRole("button", { name: "Rename team sales" }).click();
    const field = page.getByRole("textbox", { name: "New name of team sales" });
    await field.fill(name);
    await field.press("Enter");
  };
  await rename("finance");
  await expect(page.getByText("Team “finance” exists already.")).toBeVisible();
  await rename("retail");
  await expect(matrix(page).getByRole("columnheader", { name: "retail" })).toBeVisible();
  await expect(matrix(page).getByRole("columnheader", { name: "sales" })).toHaveCount(0);
  await expect(rowOf(page, "grafana").getByRole("button", { name: /for retail$/ })).toHaveAttribute("aria-pressed", "true");
});

test("export names modules without a team, Assign… lists them in the matrix", async ({ page }) => {
  await page.goto("/#/?tab=connections");
  await page.getByRole("button", { name: "Export…" }).click();
  await expect(page.getByText(/1 module has no team yet/)).toBeVisible();
  await page.getByRole("button", { name: "Assign…" }).click();
  await expect(rowOf(page, "reporting")).toContainText("No team yet");
  await expect(rowOf(page, "billing")).toHaveCount(0);
});

test("a change in the matrix is kept as a version", async ({ page }) => {
  await openMatrix(page);
  await rowOf(page, "reporting").getByRole("button", { name: /for sales$/ }).click();
  await page.getByRole("button", { name: "Done" }).click();
  await page.getByRole("button", { name: "Versions…" }).click();
  const newest = page.getByRole("listbox", { name: "Versions" }).getByRole("option").first();
  await expect(newest).toContainText("Before an edit");
  await expect(newest).toContainText("shop-app1");
});

test("module editor: the team list, without the last team nobody, Same as copies another module", async ({ page }) => {
  await page.goto("/#/?tab=connections");
  await page.getByText("shop-app1", { exact: true }).first().click();
  await page.getByRole("button", { name: "No team", exact: true }).click();
  const [finance, sales] = [page.getByRole("checkbox", { name: "finance", exact: true }), page.getByRole("checkbox", { name: "sales", exact: true })];
  await expect(page.getByText(/^No team yet – in no single team's export/)).toBeVisible();
  await finance.check();
  await expect(page.getByText("Only for finance.")).toBeVisible();
  await finance.uncheck();
  await expect(page.getByText(/^No team yet/)).toBeVisible();
  await expect(sales).not.toBeChecked();
  await page.getByRole("button", { name: "Same as grafana" }).click();
  await expect(page.getByText("Only for sales.")).toBeVisible();
  await page.getByRole("button", { name: "All teams", exact: true }).click();
  await expect(page.getByText(/^Every team of the connection/)).toBeVisible();
  await expect(finance).toBeChecked();
});

test("wizard: new modules wait for a team as soon as there are two", async ({ page }) => {
  await page.goto("/#/?tab=connections");
  await page.getByRole("button", { name: "New…" }).click();
  const wizard = page.getByRole("dialog");
  await wizard.getByRole("button", { name: /^Server/ }).click();
  await wizard.getByPlaceholder(/^ssh name/).fill("web9");
  await wizard.getByPlaceholder(/^e\.g\. db1/).fill("web9.example.com");
  await wizard.getByRole("button", { name: "Next" }).click();
  await wizard.getByRole("button", { name: "Next" }).click();
  const addTeam = async (name: string) => {
    const field = wizard.getByPlaceholder("add team…");
    await field.fill(name);
    await field.press("Enter");
  };
  await addTeam("finance");
  // one team: nothing to choose
  await expect(wizard.getByText("Who gets which module?")).toHaveCount(0);
  await addTeam("sales");
  const terminal = wizard.getByRole("row").filter({ hasText: "Terminal" });
  await expect(terminal).toContainText("No team yet");
  await terminal.getByRole("button", { name: "Terminal for sales" }).click();
  await expect(terminal.getByRole("button", { name: "Terminal for finance" })).toHaveAttribute("aria-pressed", "false");
  await wizard.getByRole("button", { name: "Every module for all teams" }).click();
  await expect(terminal.getByRole("button", { name: "Terminal for all teams" })).toHaveAttribute("aria-pressed", "true");
});
