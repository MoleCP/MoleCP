import type { MainPage, SettingsTab } from "../../src/lib/api";
import { expect, test } from "./fixtures";

// Records, so a new page or tab without a test does not compile (`lib/route.ts` itself needs a window).
const PAGES: Record<MainPage, true> = {
  connect: true, data: true, monitor: true, activity: true, glossary: true, catalog: true, sources: true, access: true,
  connections: true, export: true, requirements: true,
};
const TABS: Record<SettingsTab, true> = { general: true, logins: true, network: true, tools: true };

// Every window and page opens with content and without an error, light and dark.
const WINDOWS = ["#/panel", "#/activity", "#/setup", "#/update", ...Object.keys(TABS).map((t) => `#/settings/${t}`)];

for (const colorScheme of ["light", "dark"] as const) {
  test.describe(colorScheme, () => {
    test.use({ colorScheme });
    for (const route of [...Object.keys(PAGES).map((p) => `#/?tab=${p}`), ...WINDOWS]) {
      test(`opens ${route}`, async ({ page }) => {
        await page.goto(`/${route}`);
        await expect(page.locator("html")).toHaveAttribute("data-theme", colorScheme);
        await expect(page.getByRole("button").first()).toBeVisible();
        await expect.poll(async () => (await page.locator("#app").innerText()).length).toBeGreaterThan(80);
        // late work (lists, reviews) may fail too
        await page.waitForLoadState("networkidle");
      });
    }
  });
}
