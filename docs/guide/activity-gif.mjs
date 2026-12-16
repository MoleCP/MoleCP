// Animated GIF of the Activity tab for the README (docs/guide/img/mcp-activity.gif): records the mock UI over the
// DevTools protocol (dark mode, 2x, real time) and encodes the frames with ffmpeg (one 128-colour palette, no dither –
// the flat dark UI stays sharp and small). Start the mock UI first (`cd rust/ui && npm run dev`, port 5199); the mock
// simulates an assistant session, so the flow view moves by itself.
//   node docs/guide/activity-gif.mjs docs/guide/img/mcp-activity.gif
// Browser: MOLECP_CHROME=<path> (any Chromium; default: Google Chrome on macOS) or MOLECP_DEVTOOLS=1 to attach to a
// browser already started with --remote-debugging-port=9333 (as shots.mjs). Needs ffmpeg in PATH.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const BASE = process.env.MOLECP_UI_URL ?? "http://localhost:5199/";
const OUT = process.argv[2];
const CHROME = process.env.MOLECP_CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const ATTACH = process.env.MOLECP_DEVTOOLS === "1";
// 1280 px wide: the sidebar (ADR 0061) takes ≈200 px, the call list keeps its columns. The GIF is scaled to OUT_W
// (2× the README's 860 px) – sharp there, a third smaller than the 2× capture.
const [W, H, SCALE, FPS, SECONDS, WARMUP_MS, OUT_W] = [1280, 720, 2, 7, 16, 14_000, 1720];
if (!OUT) {
  console.error("usage: node docs/guide/activity-gif.mjs <out.gif>");
  process.exit(2);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const work = mkdtempSync(join(tmpdir(), "activity-gif-"));
const chrome = ATTACH
  ? null
  : spawn(CHROME, ["--headless=new", "--disable-gpu", "--remote-debugging-port=9333", `--user-data-dir=${join(work, "profile")}`, "about:blank"], { stdio: "ignore" });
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
  await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
  await send("Emulation.setDeviceMetricsOverride", { width: W, height: H, deviceScaleFactor: SCALE, mobile: false });
  await send("Emulation.setLocaleOverride", { locale: "en-GB" }); // 24 h times keep the time column on one line
  await send("Page.navigate", { url: "about:blank" });
  await sleep(200);
  await send("Page.navigate", { url: `${BASE}#/?tab=activity` });
  await sleep(WARMUP_MS); // a few calls ran – the flow view has nodes
  // the mock lists an outdated assistant session – end it so its banner does not distract
  await send("Runtime.evaluate", {
    expression: `[...document.querySelectorAll("button")].find((b) => b.textContent.includes("End Old Sessions"))?.click()`,
  });
  await sleep(1500);
  const frames = FPS * SECONDS;
  const start = Date.now();
  for (let i = 0; i < frames; i++) {
    const { data } = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(work, `f${String(i).padStart(4, "0")}.png`), Buffer.from(data, "base64"));
    const wait = start + ((i + 1) * 1000) / FPS - Date.now();
    if (wait > 0) await sleep(wait);
  }
  ws.close();
  // a 2× screenshot can take longer than a frame: play the frames at the rate they were taken, so the GIF runs in
  // real time instead of fast-forward
  const fps = (frames / ((Date.now() - start) / 1000)).toFixed(2);
  const filter = `scale=${OUT_W}:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=128:stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle`;
  const ff = spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-framerate", fps, "-i", join(work, "f%04d.png"), "-vf", filter, "-loop", "0", OUT], { stdio: "inherit" });
  if (ff.status !== 0) throw new Error("ffmpeg failed");
  console.log("wrote", OUT, `(${frames} frames at ${fps} fps)`);
} finally {
  chrome?.kill();
  await sleep(300);
  rmSync(work, { recursive: true, force: true });
}
