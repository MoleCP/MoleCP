// Screenshots of the mock UI for docs/guide/img via headless Google Chrome + DevTools protocol (dark mode, 2x) – no
// extra packages (Node's built-in fetch / WebSocket). Start the mock UI first (`cd rust/ui && npm run dev`, port 5199).
//   node docs/guide/shots.mjs docs/guide/img            all screenshots
//   node docs/guide/shots.mjs docs/guide/img connect    only some (names = file names without .png)
// Browser: MOLECP_CHROME=<path> (any Chromium: Chrome, Chromium, Brave; default: Google Chrome on macOS). With
// MOLECP_DEVTOOLS=1 the script attaches to a browser already started with --remote-debugging-port=9333 (e.g. Node in
// the Linux build container, the browser on the host).
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const BASE = process.env.MOLECP_UI_URL ?? "http://localhost:5199/";
const OUT = process.argv[2];
const ONLY = process.argv.slice(3);
const CHROME = process.env.MOLECP_CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const ATTACH = process.env.MOLECP_DEVTOOLS === "1";

// click the first element whose trimmed text equals / starts with `text` (buttons, rows, links)
const click = (text, selector = "button, a, [role=button], .row, .d-tree-row, li, div") => `(() => {
  const all = [...document.querySelectorAll(${JSON.stringify(selector)})];
  const el = all.find((e) => e.textContent.trim() === ${JSON.stringify(text)}) ?? all.find((e) => e.textContent.trim().startsWith(${JSON.stringify(text)}));
  if (!el) throw new Error("not found: " + ${JSON.stringify(text)});
  el.scrollIntoView({ block: "center" });
  el.click();
  return true;
})()`;

const SHOTS = {
  connect: { url: "#/?tab=connect", w: 1100, h: 1220, steps: [] },
  // the details pane (ADR 0072) – the window gets wider for it, here already wide enough
  "connect-details": { url: "#/?tab=connect", w: 1430, h: 760, steps: [click("shop-db1", "button.nm")] },
  // a favorite being edited beside the list (ADR 0074)
  "favorite-edit": { url: "#/?tab=connect", w: 1430, h: 760, steps: [click("Edit…", "button.link")] },
  // the command palette (ADR 0061): opened from the sidebar's search button, a search typed
  "command-palette": {
    url: "#/?tab=connect",
    w: 1100,
    h: 620,
    steps: [
      click("Search", "button.search"),
      `(() => { const i = document.querySelector(".palette input"); i.value = "shop"; i.dispatchEvent(new Event("input", { bubbles: true })); return true; })()`,
    ],
  },
  // connection map (plan 2026-12-connection-map.md): a server selected – its path, popover, the rest dimmed
  "connect-map": { url: "#/?tab=connect", w: 1100, h: 760, steps: [click("Map", "button"), click("shop-db1", "button.node")] },
  // Connections and the MCP configuration are Settings tabs (ADR 0045)
  connections: { url: "#/?tab=connections", w: 1100, h: 760, steps: [] },
  export: { url: "#/?tab=connections", w: 1100, h: 680, steps: [click("Export…", "button")] },
  // the team matrix (ADR 0078), scrolled to the connection two teams share
  teams: {
    url: "#/?tab=connections",
    w: 1100,
    h: 680,
    steps: [
      click("Teams…", "button"),
      `new Promise((r) => setTimeout(r, 300)).then(() => true)`,
      `(() => { const el = [...document.querySelectorAll(".sheet .head")].find((e) => e.textContent.includes("shop-app1")); el.scrollIntoView({ block: "center" }); return true; })()`,
    ],
  },
  "import-review": { url: "#/?tab=connections", w: 1100, h: 680, steps: [click("Import…", "button"), click("Foreign file", "button, div")] },
  "wizard-type": { url: "#/?tab=connections", w: 1100, h: 620, steps: [click("New…", "button")] },
  "mcp-remote": { url: "#/?tab=sources&section=remote", w: 1100, h: 520, steps: [] },
  // Sources → To Review (ADR 0061 addendum 2026-12-19): every waiting tool / operation in one list
  "sources-review": { url: "#/?tab=sources&section=review", w: 1100, h: 420, steps: [] },
  // log modules (ADR 0062): AI Assistants → Sources → Logs and a log in the Data page, grouped
  "mcp-logs": { url: "#/?tab=sources", w: 1100, h: 560, steps: [click("Logs", "button"), `new Promise((r) => setTimeout(r, 600)).then(() => true)`] },
  "data-logs": {
    url: "#/?tab=data",
    w: 1100,
    h: 640,
    steps: [
      `new Promise((r) => setTimeout(r, 2500)).then(() => true)`,
      click("", ".dt-active .dt-arrow"),
      click("web1 · access", ".cp-row span.d-ellipsis"),
      click("Connect", "button.d-btn"),
      `new Promise((r) => setTimeout(r, 1200)).then(() => true)`,
      click("Group by", "button"),
      `(() => { const i = document.querySelector("input[placeholder='field']"); i.value = "remote_addr"; i.dispatchEvent(new Event("input", { bubbles: true })); return true; })()`,
      click("Run", "button"),
      `new Promise((r) => setTimeout(r, 1200)).then(() => true)`,
      // the source menu may still be open – close it like a click elsewhere
      `(() => { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); document.querySelector(".d-tooltip-off, main, body").dispatchEvent(new MouseEvent("mousedown", { bubbles: true })); return true; })()`,
      `new Promise((r) => setTimeout(r, 300)).then(() => true)`,
    ],
  },
  "data-logs-live": {
    url: "#/?tab=data",
    w: 1100,
    h: 640,
    steps: [
      `new Promise((r) => setTimeout(r, 2500)).then(() => true)`,
      click("", ".dt-active .dt-arrow"),
      click("web1 · access", ".cp-row span.d-ellipsis"),
      click("Connect", "button.d-btn"),
      `new Promise((r) => setTimeout(r, 1200)).then(() => true)`,
      `(() => { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); document.querySelector("body").dispatchEvent(new MouseEvent("mousedown", { bubbles: true })); return true; })()`,
      click("Live", "button"),
      click("Start", "button"),
      `new Promise((r) => setTimeout(r, 6000)).then(() => true)`,
    ],
  },
  "mcp-files": { url: "#/?tab=sources&section=files", w: 1100, h: 620, steps: [`new Promise((r) => setTimeout(r, 600)).then(() => true)`] },
  // the mock simulates an assistant session – wait until a few calls ran
  "mcp-activity": { url: "#/?tab=activity", w: 1100, h: 600, steps: [`new Promise((r) => setTimeout(r, 15000)).then(() => true)`] },
  panel: { url: "#/panel", w: 420, h: 640, steps: [] },
  // README: the MCP part (AI assistants)
  // Glossary and Data Catalog are pages of the sidebar group AI Assistants (ADR 0061)
  "mcp-glossary": { url: "#/?tab=glossary", w: 1100, h: 600, steps: [`new Promise((r) => setTimeout(r, 600)).then(() => true)`] },
  "mcp-catalog": { url: "#/?tab=catalog", w: 1100, h: 600, steps: [`new Promise((r) => setTimeout(r, 600)).then(() => true)`, click("shop.orders", "*")] },
  // README: a connection reached through AWS Session Manager with an RDS database (ADR 0047)
  "connection-aws": { url: "#/?tab=connections", w: 1100, h: 760, steps: [click("billing-aws", "*")] },
  // README: the Data tab with a table
  "data-table": {
    url: "#/?tab=data",
    w: 1100,
    h: 640,
    steps: [`new Promise((r) => setTimeout(r, 2500)).then(() => true)`, click("shop", ".d-tree-row"), click("orders", ".d-tree-row")],
  },
  "mcp-approval": { url: "#/dialog/12", w: 500, h: 480, steps: [] },
  // a connection proposed by an AI assistant (ADR 0065)
  "mcp-config-change": { url: "#/dialog/17", w: 560, h: 530, steps: [] },
  // unlock password (ADR 0059): the dialog and Settings → Logins & Secrets → Unlock with, "Keychain or unlock password" picked
  "unlock-dialog": { url: "#/dialog/14", w: 440, h: 300, steps: [] },
  "unlock-mode": { url: "#/settings/logins", w: 980, h: 900, steps: [click("Keychain or unlock password", "label")] },
  "settings-mcp": { url: "#/?tab=access", w: 980, h: 660, steps: [] },
  // tabs of the Data page (ADR 0075): a table and a tool side by side
  "data-tabs": {
    url: "#/?tab=data",
    w: 1400,
    h: 680,
    steps: [
      `new Promise((r) => setTimeout(r, 2500)).then(() => true)`,
      click("shop", ".d-tree-row"),
      click("orders", ".d-tree-row"),
      click("", ".dt-plus"),
      `new Promise((r) => setTimeout(r, 500)).then(() => true)`,
      click("helpdesk · tickets", ".cp-row span.d-ellipsis"),
      `new Promise((r) => setTimeout(r, 1000)).then(() => true)`,
      click("search_tickets", ".d-sidebar:not([style*='none']) .d-tree-row"),
      `(() => { const i = document.querySelector("input[placeholder='required']"); i.value = "login"; i.dispatchEvent(new Event("input", { bubbles: true })); return true; })()`,
      click("Run", ".d-tool-form button.d-primary"),
      `new Promise((r) => setTimeout(r, 500)).then(() => true)`,
      click("", "button[aria-label='Two tabs side by side']"),
    ],
  },
  "data-mcp-tools": {
    url: "#/?tab=data",
    w: 1100,
    h: 640,
    steps: [
      `new Promise((r) => setTimeout(r, 2500)).then(() => true)`,
      click("", ".dt-active .dt-arrow"),
      click("shop-db1 · common", ".cp-row span.d-ellipsis"),
      // MCP servers start disconnected – "Connect to …?" opens the session (ADR 0036 addendum)
      click("Connect", ".d-modal button"),
      `new Promise((r) => setTimeout(r, 1500)).then(() => true)`,
      click("customer_lookup", ".d-tree-row"),
      `(() => { const s = [...document.querySelectorAll("select")].find((e) => [...e.options].some((o) => o.value === "vip")); s.value = "vip"; s.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`,
      `(() => { const i = document.querySelector("input[placeholder='default: 20']"); i.value = "8"; i.dispatchEvent(new Event("input", { bubbles: true })); return true; })()`,
      click("Run", "button"),
    ],
  },
};

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const profile = mkdtempSync(join(tmpdir(), "shots-"));
const chrome = ATTACH
  ? null
  : spawn(CHROME, ["--headless=new", "--disable-gpu", "--remote-debugging-port=9333", `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
try {
  let target;
  for (let i = 0; i < 50 && !target; i++) {
    await sleep(200);
    target = await fetch("http://127.0.0.1:9333/json").then((r) => r.json()).then((l) => l.find((t) => t.type === "page")).catch(() => undefined);
  }
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener("open", r));
  let id = 0;
  const pending = new Map();
  ws.addEventListener("message", (e) => {
    const m = JSON.parse(e.data);
    if (m.id && pending.has(m.id)) {
      pending.get(m.id)(m);
      pending.delete(m.id);
    }
  });
  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const n = ++id;
      pending.set(n, (m) => (m.error ? reject(new Error(`${method}: ${m.error.message}`)) : resolve(m.result)));
      ws.send(JSON.stringify({ id: n, method, params }));
    });
  const evaluate = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? "eval failed");
    return r.result.value;
  };
  await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
  // the guide shows the macOS wording ("Keychain") also when the browser runs on Linux (cloud sessions)
  await send("Emulation.setUserAgentOverride", { userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15", platform: "MacIntel" });
  for (const [name, shot] of Object.entries(SHOTS)) {
    if (ONLY.length && !ONLY.includes(name)) continue;
    await send("Emulation.setDeviceMetricsOverride", { width: shot.w, height: shot.h, deviceScaleFactor: 2, mobile: false });
    await send("Page.navigate", { url: "about:blank" });
    await sleep(200);
    await send("Page.navigate", { url: BASE + shot.url });
    await sleep(2500);
    for (const step of shot.steps) {
      await evaluate(step);
      await sleep(900);
    }
    await sleep(600);
    const { data } = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(OUT, `${name}.png`), Buffer.from(data, "base64"));
    console.log("wrote", name);
  }
  ws.close();
} finally {
  chrome?.kill();
  await sleep(300);
  rmSync(profile, { recursive: true, force: true });
}
