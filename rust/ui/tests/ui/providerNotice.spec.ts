import { expect, test } from "./fixtures";

const NOTICE = "What an assistant reads goes to its AI provider";

test("Access says where the data goes, also before AI access is on", async ({ page }) => {
  await page.goto("/#/?tab=access");
  const notice = page.getByRole("note").filter({ hasText: NOTICE });
  await expect(notice).toBeVisible();
  const exclude = notice.getByRole("button", { name: "Exclude Tables and Columns…" });
  await expect(exclude).toBeVisible();
  // the Data Catalog exists only while AI assistants are allowed
  await page.getByRole("checkbox", { name: /^Allow AI assistants/ }).click();
  await expect(notice).toBeVisible();
  await expect(exclude).toHaveCount(0);
  await page.getByRole("checkbox", { name: /^Allow AI assistants/ }).click();
  await exclude.click();
  await expect(page.getByPlaceholder(/table|catalog/i).first()).toBeVisible();
  await expect(notice).toHaveCount(0);
});

test("the setup says it too", async ({ page }) => {
  await page.goto("/#/setup");
  await page.getByText("AI assistants", { exact: false }).first().click();
  await expect(page.getByRole("note").filter({ hasText: NOTICE })).toBeVisible();
});
