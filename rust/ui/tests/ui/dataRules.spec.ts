import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

// Data rules (ADR 0083): shop-db1 excludes every email column; in bi-dwh1 an excluded column has moved.
async function openCatalog(page: Page, server: string) {
  await page.goto("/#/?tab=catalog");
  await page.locator(".g-list-row").filter({ hasText: server }).first().click();
}

test("a column is excluded for the team and allowed again after a question", async ({ page }) => {
  await openCatalog(page, "shop-db1");
  await page.getByRole("cell", { name: "shop.customers", exact: false }).first().click();
  const email = page.getByRole("button", { name: "AI access of email" });
  await expect(email).toContainText("Excluded");
  const country = page.getByRole("button", { name: "AI access of id", exact: true });
  await country.click();
  // a very common name: only this table comes first
  await page.getByText("Exclude Only in shop.customers").first().click();
  await expect(country).toContainText("Excluded");
  await country.click();
  await page.getByText("Allow Again…").click();
  await page.getByRole("button", { name: "Remove Rule" }).click();
  await expect(country).toContainText("Allowed");
});

test("a moved column: new ones wait, the similar name is preselected, Apply closes the notice", async ({ page }) => {
  await openCatalog(page, "bi-dwh1");
  await expect(page.getByText("Excluded data has disappeared.")).toBeVisible();
  await page.locator(".rule-notes").getByRole("button", { name: "Review…" }).first().click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByLabel("AI access of dwh.contacts.phone_number")).toHaveValue("true");
  await expect(dialog.getByLabel("AI access of dwh.orders.channel")).toHaveValue("false");
  await dialog.getByRole("button", { name: "Apply" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByText("Excluded data has disappeared.")).toBeHidden();
});

test("Sources → To Review lists the database", async ({ page }) => {
  await page.goto("/#/?tab=sources");
  await page.getByRole("radio", { name: /To Review/ }).or(page.getByRole("button", { name: /To Review/ })).first().click();
  await expect(page.getByText("dwh.customers.phone")).toBeVisible();
});

test("Redis: key groups and hash fields", async ({ page }) => {
  await openCatalog(page, "redis");
  await expect(page.getByRole("button", { name: "AI access of db0.session:*" })).toContainText("Excluded");
  await page.getByRole("cell", { name: "db0.user:*" }).first().click();
  await expect(page.getByRole("button", { name: "AI access of password" })).toContainText("Excluded");
  await expect(page.getByRole("button", { name: "AI access of ttl" })).toHaveCount(0);
  await page.getByRole("button", { name: "AI access of email" }).click();
  await page.getByText("Exclude “email” in Every Key").first().click();
  await expect(page.getByRole("button", { name: "AI access of email" })).toContainText("Excluded");
});

test("MongoDB: nested fields and a collection with a dot in its name", async ({ page }) => {
  await openCatalog(page, "mongodb");
  await page.getByRole("cell", { name: "shop.reviews" }).first().click();
  await expect(page.getByRole("button", { name: "AI access of author.email" })).toContainText("Excluded");
  await page.getByRole("button", { name: "AI access of author.phone" }).click();
  await page.getByText("in Every Collection").first().click();
  await expect(page.getByRole("button", { name: "AI access of author.phone" })).toContainText("Excluded");
  await page.getByRole("button", { name: "AI access of shop.fs.files" }).click();
  await page.getByText("Exclude Collection").first().click();
  await expect(page.getByRole("button", { name: "AI access of shop.fs.files" })).toContainText("Excluded");
});

test("Elasticsearch: a field at any depth, a series of indexes", async ({ page }) => {
  await openCatalog(page, "elasticsearch");
  await page.getByRole("cell", { name: "indices.products" }).first().click();
  await expect(page.getByRole("button", { name: "AI access of supplier.email" })).toContainText("Excluded");
  await page.getByRole("button", { name: "AI access of price" }).click();
  await page.getByText("Exclude Only in products").first().click();
  await expect(page.getByRole("button", { name: "AI access of price" })).toContainText("Excluded");
  await page.getByRole("button", { name: "AI access of indices.orders-*" }).click();
  await page.getByText("Exclude Index").first().click();
  await expect(page.getByRole("button", { name: "AI access of indices.orders-*" })).toContainText("Excluded");
});
