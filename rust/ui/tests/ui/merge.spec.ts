import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

// Duplicate connections and merging (ADR 0086). "Duplicate" of shop-app1 makes a connection to the same server.
const dialog = (page: Page) => page.getByRole("dialog").filter({ hasText: "Merge connections" });
const row = (page: Page, name: string) => page.locator("[data-sort-row]").filter({ hasText: name });

async function duplicate(page: Page) {
  await page.goto("/#/?tab=connections");
  await row(page, "shop-app1").first().click();
  await page.getByRole("button", { name: "Duplicate", exact: true }).click();
  await expect(page.getByRole("button", { name: "1 possible duplicate" })).toBeVisible();
}

test("a duplicate is merged: one connection with both names, undo is offered", async ({ page }) => {
  await duplicate(page);
  await page.getByRole("button", { name: "Merge…" }).click();
  const d = dialog(page);
  // the copy is selected, the original should stay
  await d.getByRole("radio", { name: /^shop-app1 / }).check();
  await expect(d.getByText("is merged into shop-app1")).toBeVisible();
  await expect(d.getByText("in both → one").first()).toBeVisible();
  await d.getByRole("button", { name: "Merge and Save" }).click();
  await expect(d).toBeHidden();
  await expect(row(page, "shop-app1")).toHaveCount(1);
  await expect(page.getByText("also: shop-app1-copy")).toBeVisible();
  await expect(page.getByRole("button", { name: /possible duplicate/ })).toHaveCount(0);
  await page.getByRole("button", { name: "Undo…" }).click();
  await expect(page.getByRole("listbox", { name: "Versions" }).getByRole("option").first()).toContainText("Before two connections were merged");
});

test("an intended duplicate stays without a hint, the hint can come back", async ({ page }) => {
  await duplicate(page);
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await page.getByRole("button", { name: "It's Intended" }).click();
  await expect(page.getByRole("button", { name: /possible duplicate/ })).toHaveCount(0);
  await expect(page.getByText("(intended)")).toBeVisible();
  await page.getByRole("button", { name: "Show Hint Again" }).click();
  await expect(page.getByRole("button", { name: "1 possible duplicate" })).toBeVisible();
});

test("merge with… any connection: differing logins must be answered", async ({ page }) => {
  await page.goto("/#/?tab=connections");
  await row(page, "shop-app1").first().click();
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.getByRole("button", { name: "Duplicate", exact: true }).click();
  await page.locator(".frow").filter({ has: page.getByText("User", { exact: true }) }).getByRole("textbox").fill("deploy");
  await expect(page.getByText("(another login)")).toBeVisible();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await row(page, "shop-app1-copy").click({ button: "right" });
  await page.getByText("Merge with…").click();
  const d = dialog(page);
  await d.getByLabel("Merge with").selectOption({ label: "shop-app1 – same server" });
  await expect(d.getByText("The logins differ.")).toBeVisible();
  const merge = d.getByRole("button", { name: "Merge and Save" });
  await expect(merge).toBeDisabled();
  await d.getByRole("radio", { name: "deploy" }).check();
  await expect(merge).toBeEnabled();
});

test("the wizard names the connection to the same server and does not block", async ({ page }) => {
  await page.goto("/#/?tab=connections");
  await row(page, "shop-app1").first().click();
  await page.getByRole("button", { name: "New…" }).click();
  const wizard = page.getByRole("dialog");
  await wizard.getByRole("button", { name: /^Server/ }).click();
  await wizard.getByPlaceholder("ssh name, e.g. sales-db1").fill("another");
  await wizard.getByPlaceholder("e.g. db1.example.com").fill("APP1.shop.example.com");
  // another port is another server
  await expect(wizard.getByText("free", { exact: true })).toBeVisible();
  await expect(wizard.getByText("You already have a connection to this server")).toHaveCount(0);
  await wizard.getByPlaceholder("22", { exact: true }).fill("2222");
  await expect(wizard.getByText("You already have a connection to this server")).toBeVisible();
  await expect(wizard.getByRole("button", { name: "Next" })).toBeEnabled();
  await wizard.getByRole("button", { name: "Open shop-app1 Instead" }).click();
  await expect(wizard).toBeHidden();
  await expect(row(page, "shop-app1").first()).toHaveClass(/selected/);
});
