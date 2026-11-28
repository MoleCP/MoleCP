// Prints docs/guide/user-guide.html to a PDF through the DevTools protocol (Page.printToPDF) – for browsers whose
// `--print-to-pdf` command line hangs (Brave on Linux, 2026-11-28). No extra packages (Node's fetch / WebSocket).
//   MOLECP_DEVTOOLS=1 node docs/guide/pdf.mjs <page url> <out.pdf>
// The browser must run with --remote-debugging-port=9333 (headless is fine); `docs/guide/render.sh` does it for you
// when MOLECP_PDF_VIA=devtools is set. The page's @page rule (A4, margins) decides the paper size.
import { writeFileSync } from "node:fs";

const [url, out] = process.argv.slice(2);
if (!url || !out) {
  console.error("usage: node docs/guide/pdf.mjs <page url> <out.pdf>");
  process.exit(2);
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let target;
for (let i = 0; i < 50 && !target; i++) {
  target = await fetch("http://127.0.0.1:9333/json")
    .then((r) => r.json())
    .then((l) => l.find((t) => t.type === "page"))
    .catch(() => undefined);
  if (!target) await sleep(200);
}
if (!target) {
  console.error("No browser on 127.0.0.1:9333 (start it with --remote-debugging-port=9333)");
  process.exit(1);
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

await send("Page.enable");
const loaded = new Promise((r) => ws.addEventListener("message", (e) => JSON.parse(e.data).method === "Page.loadEventFired" && r()));
await send("Page.navigate", { url });
await loaded;
await sleep(800); // images decoded
const { data } = await send("Page.printToPDF", {
  printBackground: true,
  preferCSSPageSize: true,
  displayHeaderFooter: false,
});
writeFileSync(out, Buffer.from(data, "base64"));
console.log("wrote", out);
ws.close();
