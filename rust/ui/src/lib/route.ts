// Hash routes: one bundle for every window (Rust loads index.html#/<route> per window).
//   #/                   main window (optional ?tab=connect|data|servers|mcp|activity)
//   #/panel              menu bar panel (macOS)
//   #/settings[/<tab>]   settings window
//   #/browser/<id>[/sftp] file browser window
//   #/dialog/<id>        askpass / approval dialog window
//   #/activity           MCP activity in its own window (ADR 0040)
import { ref } from "vue";
import type { MainTab, SettingsTab } from "./api";

export type Route =
  | { name: "main"; tab: MainTab | null; section: string | null }
  | { name: "panel" }
  | { name: "settings"; tab: SettingsTab | null }
  | { name: "browser"; server: string; sftp: boolean }
  | { name: "dialog"; id: number }
  | { name: "data"; windowId: string }
  | { name: "activity" };

const tabs: MainTab[] = ["connect", "data", "servers", "mcp", "activity"];
const settingsTabs: SettingsTab[] = ["general", "ssh", "secrets", "sftp", "databases", "mcp", "requirements"];

export function parse(hash: string): Route {
  const [path = "", query = ""] = hash.replace(/^#/, "").split("?");
  const parts = path.split("/").filter(Boolean).map(decodeURIComponent);
  switch (parts[0]) {
    case "panel":
      return { name: "panel" };
    case "settings": {
      const t = parts[1] as SettingsTab | undefined;
      return { name: "settings", tab: t && settingsTabs.includes(t) ? t : null };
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
      return { name: "main", tab: t && tabs.includes(t) ? t : null, section: params.get("section") };
    }
  }
}

export const route = ref<Route>(parse(window.location.hash));
window.addEventListener("hashchange", () => {
  route.value = parse(window.location.hash);
});
