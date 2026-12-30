import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

// The Activity page (ADR 0040, 0087) against the simulated assistant of `lib/mock-mcplog.ts`.
const open = async (page: Page) => {
  await page.goto("/#/?tab=activity");
  await expect(page.locator(".entry").first()).toBeVisible();
};
const chip = (page: Page, name: string) => page.locator(".quick").filter({ hasText: name });
const row = (page: Page, text: string) => page.locator(".entry").filter({ hasText: text }).first();

test("quick filters and the search in error texts", async ({ page }) => {
  await open(page);
  await chip(page, "Changes").click();
  await expect(page.locator(".entry")).toHaveCount(3);
  await chip(page, "Problems").click();
  await expect(page.locator(".entry .status.ok")).toHaveCount(0);
  await chip(page, "All").click();
  await page.getByLabel("Filter").fill("payment_data is not available");
  await expect(page.locator(".entry")).toHaveCount(1);
  await page.getByRole("button", { name: "Clear filter" }).click();
  await expect(page.getByLabel("Filter")).toHaveValue("");
});

test("tasks: one row per task, the latest is open, the rest folds out", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Tasks", exact: true }).click();
  await expect(page.locator(".task").first()).toHaveAttribute("aria-expanded", "true");
  const codex = page.locator(".task").filter({ hasText: "Codex" });
  await expect(codex).toContainText("4 call(s)");
  await codex.click();
  await expect(row(page, "read_config")).toBeVisible();
  await expect(page.locator(".task").filter({ hasText: "Claude Desktop" }).first()).toContainText("whole session");
});

test("actions: block with undo, ask again, a data rule from the statement", async ({ page }) => {
  await open(page);
  await page.getByLabel("Filter").fill("access_files reports1");
  await row(page, "reports1/logs").click();
  await expect(page.locator(".why")).toContainText("You did not allow the access");
  await page.getByRole("button", { name: "Let It Ask Again" }).click();
  await expect(page.getByRole("status")).toContainText("shows the dialog again");

  await page.getByLabel("Filter").fill("GROUP BY plan");
  await row(page, "shop.subscriptions").click({ button: "right" });
  await page.getByText("Block for AI Assistants").first().click();
  await expect(page.getByRole("status")).toContainText("shop-db1 is blocked");
  await page.getByRole("status").getByRole("button", { name: "Undo" }).click();
  await expect(page.getByRole("status")).toContainText("allowed again");

  await row(page, "shop.subscriptions").click();
  await page.getByRole("button", { name: "Add Data Rule…" }).click();
  await expect(page.getByLabel("Rule", { exact: true })).toHaveValue("shop.subscriptions");
  await page.getByRole("button", { name: "Add Rule" }).click();
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.getByRole("status")).toContainText("shop.subscriptions");
});

test("a past day: the overview filters the whole day", async ({ page }) => {
  await open(page);
  await page.locator("select").first().selectOption("2026-11-26");
  await expect(page.getByText("Calls per hour")).toBeVisible();
  await page.getByText("sent the same").click();
  await expect(page.locator(".entry")).toHaveCount(14);
  await page.getByRole("button", { name: "Clear filter" }).click();
  await page.getByRole("button", { name: /^14:00/ }).click();
  await expect(page.locator(".filters")).toContainText("14:00–15:00");
  await expect(page.locator(".entry").first()).toBeVisible();
  await page.getByRole("button", { name: "Hide Overview" }).click();
  await expect(page.getByText("Calls per hour")).toBeHidden();
});

test("an applied change is undone and applied again; one edited since is not", async ({ page }) => {
  await open(page);
  await chip(page, "Changes").click();
  const stats = row(page, "Connections · stats1");
  await stats.click();
  await expect(page.locator(".detail table")).toContainText("2222");
  await page.getByRole("button", { name: "Undo…" }).click();
  await page.getByRole("button", { name: "Undo Change" }).click();
  await expect(page.getByRole("button", { name: "Apply Again" })).toBeVisible();
  await expect(page.locator(".entry .status").filter({ hasText: "Undone" })).toHaveCount(1);
  await row(page, "Connections · web1").click();
  await expect(page.locator(".detail")).toContainText("changed again after this");
  await expect(page.getByRole("button", { name: "Undo…" })).toHaveCount(0);
  await page.getByRole("button", { name: "Compare in Versions…" }).click();
  await expect(page.getByText("Before", { exact: false }).first()).toBeVisible();
});
