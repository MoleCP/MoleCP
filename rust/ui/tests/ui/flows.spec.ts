import { expect, test } from "./fixtures";

test("command palette: opens a table by keyboard, then lists it under Recent", async ({ page }) => {
  await page.goto("/#/?tab=connect");
  await page.getByRole("button", { name: /^Search and actions/ }).click();
  const palette = page.getByRole("dialog", { name: "Search and actions" });
  const field = palette.getByRole("textbox");
  await field.fill("# orders");
  const first = palette.getByRole("option").first();
  await expect(first).toContainText("orders");
  await expect(first).toHaveAttribute("aria-selected", "true");
  await field.press("ArrowDown");
  await expect(first).toHaveAttribute("aria-selected", "false");
  await field.press("ArrowUp");
  await field.press("Enter");
  await expect(palette).toBeHidden();
  await expect(page.getByRole("tablist", { name: "Data tabs" }).getByRole("tab", { selected: true })).toContainText("orders");

  await page.getByRole("button", { name: /^Search and actions/ }).click();
  await expect(palette.locator(".heading").first()).toHaveText("Recent");
  await expect(palette.getByRole("option").first()).toContainText("orders");
  await palette.getByRole("textbox").press("Escape");
  await expect(palette).toBeHidden();
});

test("command palette: locking never becomes the first row of Recent", async ({ page }) => {
  await page.goto("/#/?tab=connect");
  const open = () => page.getByRole("button", { name: /^Search and actions/ }).click();
  await open();
  const palette = page.getByRole("dialog", { name: "Search and actions" });
  await palette.getByRole("textbox").fill("> lock now");
  await palette.getByRole("option", { name: /Lock Now/ }).click();
  await open();
  await expect(palette.getByRole("option").first()).toBeVisible();
  await expect(palette.getByRole("option", { name: /Lock/ })).toHaveCount(0);
});

test("versions of the connections: compare, restore, undo", async ({ page }) => {
  await page.goto("/#/?tab=connections");
  await page.getByRole("button", { name: "Versions…" }).click();
  const versions = page.getByRole("listbox", { name: "Versions" }).getByRole("option");
  await versions.filter({ hasText: "Before an import" }).click();
  await expect(page.getByText("What restoring it changes")).toBeVisible();
  await page.getByRole("button", { name: /shop-db1/ }).filter({ hasText: "changed" }).click();
  await expect(page.getByText("host: old-shop-db1.example.com")).toBeVisible();
  // an unreadable version cannot be restored
  await versions.filter({ hasText: "cannot read" }).click();
  const restore = page.getByRole("button", { name: "Restore", exact: true });
  await expect(restore).toBeDisabled();
  await versions.filter({ hasText: "Before an import" }).click();
  await restore.click();
  await expect(versions).toHaveCount(0);
  await page.getByRole("button", { name: "Undo…" }).click();
  await expect(versions.first()).toHaveAttribute("aria-selected", "true");
  await expect(versions.first()).toContainText("Before a version was restored");
});

test("restoring a version asks before unsaved edits are dropped", async ({ page }) => {
  await page.goto("/#/?tab=connections");
  await page.getByRole("button", { name: "Duplicate" }).click();
  await page.getByRole("button", { name: "Versions…" }).click();
  const versions = page.getByRole("listbox", { name: "Versions" }).getByRole("option");
  await versions.first().click();
  await page.getByRole("button", { name: "Restore", exact: true }).click();
  const drop = page.getByRole("button", { name: "Drop Changes and Restore" });
  await expect(drop).toBeVisible();
  await expect(versions.first()).toBeVisible();
  await drop.click();
  await expect(versions).toHaveCount(0);
});

test("Query tab: Explain shows a plan, a history entry opens in a tab of its own and does not run", async ({ page }) => {
  await page.goto("/#/?tab=data");
  await page.getByRole("button", { name: "Query", exact: true }).click();
  await page.getByRole("button", { name: "Explain" }).click();
  await expect(page.getByText("Plan – the query did not run")).toBeVisible();
  await expect(page.locator(".d-plan-facts")).toContainText("Full table scan");

  const tabs = page.locator(".d-qtab");
  const before = await tabs.count();
  await page.getByRole("button", { name: "History" }).click();
  await page.getByRole("textbox", { name: "Find query" }).fill("statsu|invoices");
  const entries = page.locator(".d-qh-take");
  await expect(entries).toHaveCount(2);
  await entries.filter({ hasText: "invoices" }).click();
  await expect(tabs).toHaveCount(before + 1);
  await expect(page.locator(".cm-content").first()).toContainText("finance.invoices");
  await expect(page.getByText("Plan – the query did not run")).toBeHidden();
});

test("tunnels lost together are one row in the panel, Reconnect clears it", async ({ page }) => {
  await page.goto("/?dropped#/panel");
  const row = page.locator(".arow").filter({ hasText: "Connection through SalesJump lost" });
  await expect(row).toHaveCount(1);
  await expect(row).toContainText("5 tunnels");
  await expect(page.locator(".arow").filter({ hasText: "connections failed" })).toHaveCount(0);
  await row.getByRole("button", { name: "Reconnect" }).click();
  await expect(row).toHaveCount(0);
});

test("Elasticsearch: https by default, an API key instead of a user, filter as text", async ({ page }) => {
  await page.goto("/#/?tab=connections");
  await page.getByText("shop-db1", { exact: true }).first().click();
  // the pencil on the database tile
  await page.locator(".tile").filter({ hasText: "Database" }).first().locator(".icon-btn").first().click();
  const module = page.locator(".module").filter({ hasText: "Engine" }).first();
  await module.getByLabel("Engine").selectOption("elasticsearch");
  await expect(module.locator("select").filter({ hasText: "on (https)" })).toHaveValue("require");
  await expect(module.getByPlaceholder("one per line: payment-data")).toBeVisible();

  await page.goto("/#/?tab=catalog");
  await page.locator(".g-list-row").filter({ hasText: "elasticsearch" }).first().click();
  await page.locator("select").filter({ hasText: "New Login…" }).first().selectOption("new");
  await expect(page.getByPlaceholder("empty = API key")).toBeVisible();
  await expect(page.getByText("API key", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Cancel" }).click();

  await page.getByRole("button", { name: /^Search and actions/ }).click();
  const palette = page.getByRole("dialog", { name: "Search and actions" });
  await palette.getByRole("textbox").fill("# products");
  await palette.getByRole("option").filter({ hasText: "elasticsearch" }).first().click();
  // the page before is gone
  await expect(page.getByText("Collected automatically")).toHaveCount(0);
  await expect(page.getByText("QUERY", { exact: true })).toBeVisible();
  await expect(page.getByText("Plan ", { exact: false }).first()).toBeVisible();
});
