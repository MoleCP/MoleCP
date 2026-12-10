// Hash routes: one bundle for every window (Rust loads index.html#/<route> per window).
//   #/                   main window (optional ?tab=connect|data|activity, Data: &section=databases|glossary|catalog)
//   #/panel              menu bar panel (macOS)
//   #/settings[/<tab>[/<section>]] settings window (Connections: servers|export, MCP: general|remote|files)
//   #/browser/<id>[/sftp] file browser window
//   #/dialog/<id>        askpass / approval dialog window
//   #/activity           MCP activity in its own window (ADR 0040)
//   #/setup              setup wizard (first start, Settings → General → Run Setup Again)
//   #/update             What's new window of a newer version (app start, panel link, Settings → General)
import { ref } from "vue";
import type { DataSection, MainTab, SettingsSection, SettingsTab } from "./api";

/** Settings → Connections opened at a host key pin (refused host key, known_hosts conflict – ADR 0050). */
export interface HostKeyPinTarget {
  connection: string;
  field: "hostKey" | "endpointHostKey";
  /** Changes with every request, so the same target twice still navigates. */
  nonce: string;
}

export type Route =
  | { name: "main"; tab: MainTab | null; section: DataSection | null }
  | { name: "panel" }
  | { name: "settings"; tab: SettingsTab | null; section: SettingsSection | null; pin: HostKeyPinTarget | null }
  | { name: "browser"; server: string; sftp: boolean }
  | { name: "dialog"; id: number }
  | { name: "data"; windowId: string }
  | { name: "activity" }
  | { name: "setup" }
  | { name: "update" };

const tabs: MainTab[] = ["connect", "data", "monitor", "activity"];
const dataSections: DataSection[] = ["databases", "glossary", "catalog"];
const settingsTabs: SettingsTab[] = ["general", "ssh", "secrets", "sftp", "databases", "connections", "mcp", "requirements"];
/** Sections per settings tab – anything else is ignored. */
const settingsSections: Partial<Record<SettingsTab, SettingsSection[]>> = {
  connections: ["servers", "export"],
  mcp: ["general", "remote", "files"],
};

export function parse(hash: string): Route {
  const [path = "", query = ""] = hash.replace(/^#/, "").split("?");
  const parts = path.split("/").filter(Boolean).map(decodeURIComponent);
  switch (parts[0]) {
    case "panel":
      return { name: "panel" };
    case "setup":
      return { name: "setup" };
    case "update":
      return { name: "update" };
    case "settings": {
      const t = parts[1] as SettingsTab | undefined;
      const tab = t && settingsTabs.includes(t) ? t : null;
      const s = parts[2] as SettingsSection | undefined;
      const section = tab && s && settingsSections[tab]?.includes(s) ? s : null;
      const params = new URLSearchParams(query);
      const connection = params.get("connection");
      const focus = params.get("focus");
      const field: HostKeyPinTarget["field"] | null = focus === "hostKey" || focus === "endpointHostKey" ? focus : null;
      const pin: HostKeyPinTarget | null =
        tab === "connections" && connection && field ? { connection, field, nonce: params.get("n") ?? "" } : null;
      return { name: "settings", tab, section, pin };
    }
    case "browser":
      return { name: "browser", server: parts[1] ?? "", sftp: parts[2] === "sftp" };
    case "dialog":
      return { name: "dialog", id: Number(parts[1] ?? 0) };
    case "data":
      return { name: "data", windowId: parts[1] ?? "" };
    case "activity":
      return { name: "activity" };
    default: {
      const params = new URLSearchParams(query);
      const t = params.get("tab") as MainTab | null;
      const s = params.get("section") as DataSection | null;
      return {
        name: "main",
        tab: t && tabs.includes(t) ? t : null,
        section: t === "data" && s && dataSections.includes(s) ? s : null,
      };
    }
  }
}

export const route = ref<Route>(parse(window.location.hash));
window.addEventListener("hashchange", () => {
  route.value = parse(window.location.hash);
});

/** The main window's `?tab=…&section=…` is a one-time request (panel buttons, "Open in Query", "Show…" in Settings):
 *  once applied it leaves the URL. It stayed before, and a reload (right click → Reload) switched back to that tab –
 *  e.g. from Activity to Data (user 2026-12-02). Without it the next request for the same tab is a hash change again. */
export function consumeMainQuery() {
  if (route.value.name !== "main" || !window.location.hash.includes("?")) return;
  history.replaceState(history.state, "", `${window.location.pathname}${window.location.search}#/`);
  route.value = { name: "main", tab: null, section: null };
}
