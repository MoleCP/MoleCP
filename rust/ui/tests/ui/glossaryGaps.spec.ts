import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

// "Asked, but not explained" (ADR 0084)
async function openList(page: Page) {
  await page.goto("/#/?tab=glossary");
  await page.getByRole("button", { name: /Asked, but not explained/ }).click();
}
const row = (page: Page, word: string) => page.getByRole("group", { name: word, exact: true });

test("a word becomes an alias, and Undo takes it back", async ({ page }) => {
  await openList(page);
  await row(page, "Mahnung").getByRole("button", { name: "Alias of Open invoice" }).click();
  await expect(row(page, "Mahnung")).toBeHidden();
  await expect(page.getByRole("button", { name: "Save" })).toBeEnabled();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(row(page, "Mahnung")).toBeVisible();

  await row(page, "trial").getByRole("button", { name: "Add as Alias…" }).click();
  await page.getByPlaceholder("Search terms").last().fill("conv");
  await page.locator(".g-pick").filter({ hasText: "Conversion" }).click();
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("button", { name: "Save" })).toBeDisabled();
  await expect(row(page, "trial")).toBeHidden();
});

test("a new term starts with the questions and the tables read next", async ({ page }) => {
  await openList(page);
  await row(page, "churn").getByRole("button", { name: "Add Term" }).click();
  await expect(page.getByLabel("Term", { exact: true })).toHaveValue("churn");
  await expect(page.getByText("“why did churn go up in november”")).toBeVisible();
  await page.getByRole("button", { name: "Add shop.subscriptions" }).click();
  await expect(page.getByRole("button", { name: "Database of shop.subscriptions" })).toBeVisible();
  await page.getByRole("button", { name: "Back to the List" }).click();
  await expect(row(page, "refund")).toBeVisible();
  await expect(row(page, "churn")).toBeHidden();
});

test("ignored words and words asked once", async ({ page }) => {
  await openList(page);
  await expect(row(page, "winback")).toBeHidden();
  await page.getByRole("button", { name: "Asked only once (2)" }).click();
  await expect(row(page, "winback")).toBeVisible();
  await page.getByRole("button", { name: "Ignore refund" }).click();
  await expect(row(page, "refund")).toBeHidden();
  await page.getByRole("button", { name: "Ignored (2)" }).click();
  await page.getByRole("button", { name: "Show refund again" }).click();
  await expect(row(page, "refund")).toBeVisible();
});

test("switched off it says what is kept before it is switched on", async ({ page }) => {
  await openList(page);
  await page.getByRole("button", { name: "Switch Off…" }).click();
  await page.getByRole("button", { name: "Switch Off and Remove" }).click();
  await expect(page.getByText("Find out which words are missing")).toBeVisible();
  await expect(page.getByText("Search texts can contain personal data")).toBeVisible();
  await page.getByLabel("Days searches are kept").selectOption("90");
  await page.getByRole("button", { name: "Switch On" }).click();
  await expect(page.getByText("No unexplained words")).toBeVisible();
  await expect(page.getByLabel("Days searches are kept")).toHaveValue("90");
});
