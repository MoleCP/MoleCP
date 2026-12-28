import { expect, test } from "./fixtures";

const NOTE = "This build does not check for new versions.";

test("Settings offers the update check", async ({ page }) => {
  await page.goto("/#/settings");
  await expect(page.getByRole("checkbox", { name: "Check for new versions" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Check Now" })).toBeVisible();
  await expect(page.getByText(NOTE)).toHaveCount(0);
});

test("a build without the update check only says so", async ({ page }) => {
  await page.goto("/?noupdates#/settings");
  await expect(page.getByText(NOTE)).toBeVisible();
  await expect(page.getByRole("checkbox", { name: "Check for new versions" })).toHaveCount(0);
  await expect(page.getByRole("checkbox", { name: "Show new versions in a popup at app start" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Check Now" })).toHaveCount(0);
});
