import { expect, test as base } from "@playwright/test";

/** Every test fails on an uncaught error, a console error or a request that leaves this computer (strict CSP: all
 *  assets are bundled). */
export const test = base.extend<{ clean: void }>({
  clean: [
    async ({ page }, use) => {
      const problems: string[] = [];
      page.on("pageerror", (e) => problems.push(`uncaught: ${e.message}`));
      page.on("console", (m) => {
        if (m.type() === "error" || (m.type() === "warning" && m.text().startsWith("[Vue warn]"))) problems.push(`${m.type()}: ${m.text()}`);
      });
      page.on("request", (r) => {
        const url = new URL(r.url());
        if (/^(https?|wss?):$/.test(url.protocol) && url.hostname !== "127.0.0.1") problems.push(`request to ${url.host}`);
      });
      await use();
      expect(problems).toEqual([]);
    },
    { auto: true },
  ],
});
export { expect };
