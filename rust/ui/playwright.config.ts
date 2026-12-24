import { defineConfig } from "@playwright/test";

// Frontend tests (ADR 0081): `unit` = pure logic of src/lib without a browser, `ui` = the pages against the mocks
// (`lib/mock*.ts`) in Chromium. Nothing here starts the app, a login or a connection.
const PORT = 5197;
// A build of its own, not the dev server: Vite refuses a second one while `npm run dev` runs in the same folder.
const OUT = "node_modules/.cache/ui-tests";

export default defineConfig({
  fullyParallel: true,
  forbidOnly: !!process.env["CI"],
  // no retries: a test that fails now and then is to be fixed, not hidden
  retries: 0,
  timeout: 20_000,
  expect: { timeout: 7_000 },
  reporter: process.env["CI"] ? [["github"], ["list"]] : "list",
  use: { baseURL: `http://127.0.0.1:${PORT}`, viewport: { width: 1250, height: 800 }, locale: "en-US", timezoneId: "UTC", screenshot: "only-on-failure" },
  projects: [
    { name: "unit", testDir: "tests/unit" },
    { name: "ui", testDir: "tests/ui", use: { browserName: "chromium" } },
  ],
  webServer: {
    command: `npx vite build --logLevel warn --outDir ${OUT} && npx vite preview --outDir ${OUT} --host 127.0.0.1 --port ${PORT} --strictPort`,
    // keeps Vue's warnings – the tests fail on them
    env: { NODE_ENV: "development" },
    port: PORT,
    reuseExistingServer: false,
  },
});
